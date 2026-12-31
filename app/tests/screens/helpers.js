// What every screen test starts from: devices that are each a bridge
// process with a store of its own in a scratch folder, and pages that fail
// the test if the interface throws or logs an error.
import { test as base, expect } from '@playwright/test';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const BRIDGE = path.join(root, 'target/debug/examples/bridge');
const UI = path.join(root, 'app/ui');

export const WIDE = { width: 1180, height: 800 };
export const PHONE = { width: 400, height: 860 };
export const PASSPHRASE = 'correct horse';
export const today = () => new Date().toISOString().slice(0, 10);
export const inDays = (n) => new Date(Date.now() + n * 86400000).toISOString().slice(0, 10);

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

class Device {
  constructor(port, dir, child) {
    Object.assign(this, { port, dir, child, url: `http://127.0.0.1:${port}/` });
  }

  /// One of the shell's commands, as the interface would call it.
  async call(command, args = {}) {
    const reply = await (await fetch(`${this.url}call`, { method: 'POST', body: JSON.stringify({ command, args }) })).json();
    if ('error' in reply) throw new Error(`${command}: ${reply.error}`);
    return reply.ok;
  }

  /// First run, without the screens. Gives the id of the first space.
  async setUp(person = 'Bob', device = 'Laptop') {
    await this.call('setup', { person, device, space: 'Mine', passphrase: PASSPHRASE });
    this.space = (await this.overview()).spaces[0].id;
    return this.space;
  }

  overview() {
    return this.call('overview', { today: today() });
  }

  /// Add an item: fields as { name: value } or { name: [kind, value] }.
  add(space, type, fields) {
    const set = Object.entries(fields).map(([name, v]) => (Array.isArray(v) ? { name, kind: v[0], value: v[1] } : { name, kind: 'text', value: v }));
    return this.call('save_item', { space, type, set });
  }

  /// A file for the others in a space, as base64.
  async send(space) {
    return (await this.call('send', { space })).data;
  }

  open(data) {
    return this.call('open_file', { data });
  }
}

/// Let `other` into `space` on `owner`, then swap files so that each has
/// heard from the other.
export async function pair(owner, other, space) {
  const invite = await other.call('join_start');
  await owner.call('admit_read', { space, code: invite.code });
  const admitted = await owner.call('admit', { space, code: invite.code, person: null });
  await other.call('join_card', { code: admitted.code });
  await other.open(admitted.welcome);
  await owner.open(await other.send(space));
  await other.open(await owner.send(space));
}

/// Open a device's screens and get past the first-run or unlock screen.
export async function signIn(page, device, person = 'Bob', name = 'Laptop') {
  await page.goto(device.url);
  await page.waitForSelector('.gate form');
  const labels = await page.$$eval('.gate form label.field span', (s) => s.map((x) => x.textContent));
  const inputs = await page.$$('.gate form input');
  for (const [i, label] of labels.entries()) {
    await inputs[i].fill(/your name/i.test(label) ? person : /device/i.test(label) ? name : PASSPHRASE);
  }
  await page.click('.gate form button[type=submit]');
  await page.waitForSelector('.fab, .list-top', { timeout: 60_000 });
}

/// Stand in for the desktop app's own layer (app/src-tauri), which the
/// bridge does not have: saving files, the clipboard, and the Downloads
/// folder, here a list of { name, at, data }. The shell's commands still
/// go to the real bridge. What the page asked of it is in `window.__fake`.
export async function fakeDesktop(page, files = []) {
  await page.addInitScript((files) => {
    const fake = { files, calls: [], saved: [] };
    window.__fake = fake;
    window.__TAURI__ = { event: { listen: async () => {} }, app: { onBackButtonPress: async (press) => { fake.back = press; } }, core: { invoke: async (command, args) => {
      if (command === 'call') {
        const reply = await (await fetch('/call', { method: 'POST', body: JSON.stringify(args) })).json();
        if ('error' in reply) throw reply.error;
        return reply.ok;
      }
      fake.calls.push(command);
      switch (command) {
        case 'platform': return { files: true, copy_file: true };
        case 'about': return { version: '9.9.9' };
        case 'open_link': fake.opened = args.which; return {};
        case 'open_site': fake.site = args; return {};
        case 'open_attached': fake.attached = args; return {};
        // A file the app was opened with: handed over once, as the real layer does.
        case 'take_file': { const data = fake.openedWith || null; const problem = fake.problem || undefined; fake.openedWith = null; fake.problem = null; return { data, problem }; }
        case 'choose_place': return { chosen: true };
        case 'save_file': fake.saved.push(args.name); return { name: args.name, place: 'your Downloads folder' };
        case 'arrived': return { files: fake.files.map(({ name, at }) => ({ name, at })) };
        case 'take_arrived': return { data: fake.files.find((f) => f.name === args.name).data };
        case 'bin_arrived': fake.files = fake.files.filter((f) => f.name !== args.name); return {};
        default: return {};
      }
    } } };
  }, files);
}

/// The strips at the top of a space's list, by their headings.
export const strips = (page) => page.$$eval('.nudge strong', (n) => n.map((x) => x.textContent));

export const test = base.extend({
  /// `await device()` starts a fresh device. All are stopped afterwards.
  device: async ({}, use) => {
    const started = [];
    await use(async () => {
      const port = await freePort();
      const dir = mkdtempSync(path.join(os.tmpdir(), 'topdrawer-screens-'));
      const child = spawn(BRIDGE, [dir, UI, String(port)], { stdio: 'ignore' });
      const made = new Device(port, dir, child);
      started.push(made);
      for (let tries = 0; ; tries += 1) {
        try { await made.call('status'); break; } catch (err) {
          if (tries > 100) throw new Error(`the bridge did not start: ${err}`);
          await new Promise((r) => setTimeout(r, 50));
        }
      }
      return made;
    });
    for (const d of started) {
      d.child.kill();
      rmSync(d.dir, { recursive: true, force: true });
    }
  },

  /// Any error thrown or logged by the interface fails the test.
  context: async ({ context }, use) => {
    const errors = [];
    context.on('page', (page) => {
      page.on('pageerror', (e) => errors.push(String(e)));
      page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
    });
    await use(context);
    expect(errors, 'errors from the interface').toEqual([]);
  },
});

export { expect };
