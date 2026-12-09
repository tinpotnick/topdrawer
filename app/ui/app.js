// Top Drawer interface. Drawing only: every change and every read goes
// through `call`, which reaches the Rust shell. No keys are handled here.

const tauri = window.__TAURI__;

async function call(command, args = {}) {
  if (tauri) return tauri.core.invoke('call', { command, args });
  // Development bridge (shell/examples/bridge.rs).
  const reply = await (await fetch('/call', { method: 'POST', body: JSON.stringify({ command, args }) })).json();
  if ('error' in reply) throw reply.error;
  return reply.ok;
}

/// Things only the platform layer can do; absent in the development bridge.
async function platform(command, args = {}) {
  if (!tauri) throw 'Not available here.';
  return tauri.core.invoke(command, args);
}

const LOCK_AFTER_HIDDEN_MS = 2 * 60 * 1000;
const LOCK_AFTER_IDLE_MS = 5 * 60 * 1000;
const CLEAR_CLIPBOARD_MS = 30 * 1000;

const app = document.getElementById('app');
const layer = document.getElementById('layer');
let overview = null;
let deviceLock = false;

// ---- small helpers ---------------------------------------------------------

function h(spec, props, ...children) {
  const [tag, ...classes] = spec.split('.');
  const el = document.createElement(tag || 'div');
  if (classes.length) el.className = classes.join(' ');
  for (const [key, value] of Object.entries(props || {})) {
    if (value === null || value === undefined || value === false) continue;
    if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else if (key in el && key !== 'list') el[key] = value;
    else el.setAttribute(key, value === true ? '' : value);
  }
  for (const child of children.flat()) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child);
  }
  return el;
}

const ICONS = {
  drawer: '<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 12h18M10 8h4M10 16h4"/>',
  policy: '<path d="M12 3l7 3v5c0 4.5-2.9 8.3-7 10-4.1-1.7-7-5.5-7-10V6z"/><path d="M9 12l2 2 4-4"/>',
  login: '<circle cx="8" cy="14" r="4"/><path d="M11 11l9-9M16 6l3 3M14 8l2 2"/>',
  identity: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><circle cx="9" cy="11" r="2"/><path d="M6 16c.6-1.5 1.7-2 3-2s2.4.5 3 2M15 10h3M15 14h3"/>',
  note: '<path d="M6 3h9l4 4v14H6z"/><path d="M15 3v4h4M9 12h7M9 16h5"/>',
  other: '<rect x="4" y="4" width="16" height="16" rx="3"/><path d="M8 9h8M8 13h8M8 17h4"/>',
  lock: '<rect x="5" y="11" width="14" height="10" rx="2.5"/><path d="M8 11V8a4 4 0 018 0v3"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 012-2h9"/>',
  eye: '<path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  eyeOff: '<path d="M3 3l18 18M10.6 5.7A9.5 9.5 0 0112 5.5C18.4 5.5 22 12 22 12a17 17 0 01-3.2 4M6.3 6.3C3.6 8.2 2 12 2 12s3.6 6.5 10 6.5c1.5 0 2.8-.3 4-.8"/><path d="M9.9 9.9a3 3 0 004.2 4.2"/>',
  more: '<circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/>',
  history: '<path d="M4 12a8 8 0 108-8 8 8 0 00-6 2.7L4 9"/><path d="M4 4v5h5M12 8v4l3 2"/>',
};

function icon(name, size = 22) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  for (const [key, value] of Object.entries({
    viewBox: '0 0 24 24', width: size, height: size, fill: 'none', stroke: 'currentColor',
    'stroke-width': 1.8, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  })) svg.setAttribute(key, value);
  svg.innerHTML = ICONS[name] || ICONS.other; // fixed strings above, never data
  return svg;
}

const glyph = (type) => h('span.glyph', null, icon(ICONS[type] ? type : 'other'));

function today() {
  const now = new Date();
  const two = (n) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

const dayFormat = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', year: 'numeric' });

function showDate(iso) {
  const [y, m, d] = iso.split('-').map(Number);
  return dayFormat.format(new Date(y, m - 1, d));
}

function showTime(ms) {
  return new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }).format(new Date(ms));
}

const DUE_WORDS = {
  renewal: ['Renews', 'Renewal was'],
  expires: ['Expires', 'Expired'],
  due: ['Due', 'Was due'],
};

function dueText(due) {
  const [ahead, behind] = DUE_WORDS[due.field] || DUE_WORDS.due;
  const n = Math.abs(due.days);
  if (due.days === 0) return `${ahead} today`;
  if (due.days === 1) return `${ahead} tomorrow`;
  if (due.days === -1) return `${behind} yesterday`;
  const span = n < 60 ? `${n} days` : n < 730 ? `${Math.round(n / 30.4)} months` : `${Math.round(n / 365.25)} years`;
  return due.days > 0 ? `${ahead} in ${span}` : `${behind} ${span} ago`;
}

function dueTag(due) {
  if (!due) return null;
  const urgency = due.days < 0 ? 'late' : due.days <= 14 ? 'soon' : '';
  return h(`span.tag${urgency ? '.' + urgency : ''}`, null, dueText(due));
}

function byline(by) {
  return by.you ? 'you' : `${by.person} (${by.device})`;
}

let toastTimer;
function toast(message) {
  const el = document.getElementById('toast');
  el.textContent = message;
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('show'), 1800);
}

let clipboardTimer;
async function copy(text, secret) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    toast('Could not copy');
    return;
  }
  clearTimeout(clipboardTimer);
  if (secret) {
    // Best effort: another app may have read it already.
    clipboardTimer = setTimeout(() => navigator.clipboard.writeText('').catch(() => {}), CLEAR_CLIPBOARD_MS);
    toast('Copied. Clears in 30 seconds');
  } else {
    toast('Copied');
  }
}

function closeSheet() {
  layer.replaceChildren();
}

function sheet(title, ...content) {
  const box = h('div.sheet', { role: 'dialog', 'aria-modal': 'true', 'aria-label': title }, h('h3', null, title), ...content);
  layer.replaceChildren(box);
  box.querySelector('input, select, textarea, button')?.focus();
  return box;
}

layer.addEventListener('click', (e) => { if (e.target === layer) closeSheet(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeSheet(); });

/// Run a form's work with its button disabled, showing any error in place.
function submit(form, errorLine, work) {
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const button = e.submitter || form.querySelector('button[type=submit]');
    button.disabled = true;
    errorLine.textContent = '';
    try {
      await work();
    } catch (err) {
      errorLine.textContent = String(err);
    } finally {
      button.disabled = false;
    }
  });
}

function input(label, props) {
  const control = h(props.long ? 'textarea' : 'input', { type: props.long ? null : 'text', ...props, long: null });
  return [h('label.field', null, h('span', null, label), control), control];
}

function confirmSheet(title, message, actionLabel, action) {
  const errorLine = h('p.error');
  sheet(title, h('p.soft', null, message), errorLine,
    h('div.actions', null,
      h('button.btn', { onclick: closeSheet }, 'Cancel'),
      h('button.btn.danger', { onclick: async () => {
        try { await action(); closeSheet(); } catch (err) { errorLine.textContent = String(err); }
      } }, actionLabel)));
}

/// Replace the screen. Conditional parts may be false or null.
function draw(...parts) {
  app.replaceChildren(...parts.flat().filter((p) => p !== null && p !== undefined && p !== false));
}

// ---- navigation ------------------------------------------------------------
//
// Each screen is a history entry, so the system back button and gesture work.

const screens = { home: showHome, item: showItem, edit: showEdit };

function go(screen, params = {}, replace = false) {
  const state = { screen, ...params };
  if (replace) history.replaceState(state, '');
  else history.pushState(state, '');
  render();
}

async function render() {
  closeSheet();
  const state = history.state?.screen ? history.state : { screen: 'home' };
  try {
    overview = await call('overview', { today: today() });
    await screens[state.screen](state);
  } catch (err) {
    if (String(err).includes('locked')) return start();
    if (state.screen !== 'home') return go('home', {}, true);
    app.replaceChildren(h('p.error', null, String(err)));
  }
  window.scrollTo(0, 0);
}

window.addEventListener('popstate', () => { if (overview) render(); });

// ---- first run and lock ----------------------------------------------------

async function start() {
  overview = null;
  closeSheet();
  const status = await call('status');
  if (status.state === 'open') return render();
  if (status.state === 'locked') return showLock(status.lock);
  showSetup();
}

function gate(...content) {
  app.replaceChildren(h('div.gate', null, h('div.mark', null, icon('drawer', 44)), ...content));
}

function showSetup() {
  const phone = /Android|iPhone|iPad/.test(navigator.userAgent);
  const [personField, person] = input('Your name', { autocomplete: 'given-name', placeholder: 'Bob' });
  const [deviceField, device] = input('This device', { value: phone ? 'Phone' : 'Laptop' });
  const [passField, pass] = input('Passphrase', { type: 'password', autocomplete: 'new-password' });
  const [againField, again] = input('Passphrase again', { type: 'password', autocomplete: 'new-password' });
  const errorLine = h('p.error');
  const form = h('form', null,
    personField, deviceField,
    deviceLock
      ? h('p.small', null, 'Top Drawer will ask for your fingerprint, face or screen lock each time it opens.')
      : [passField, againField,
         h('p.small', null, 'The passphrase unlocks Top Drawer on this device. It cannot be recovered if you forget it.')],
    errorLine,
    h('button.btn.primary.wide', { type: 'submit' }, 'Start'));
  submit(form, errorLine, async () => {
    const args = { person: person.value, device: device.value, space: 'Mine' };
    if (deviceLock) {
      await platform('device_setup', { args });
    } else {
      if (pass.value !== again.value) throw 'The two passphrases are not the same.';
      await call('setup', { ...args, passphrase: pass.value });
    }
    history.replaceState({ screen: 'home' }, '');
    await render();
  });
  gate(h('h1', null, 'Top Drawer'),
    h('p', null, 'The household’s important details, kept on your own devices and shared by passing a file.'),
    form);
  person.focus();
}

function showLock(kind) {
  const errorLine = h('p.error');
  if (kind === 'device') {
    const unlock = async () => {
      errorLine.textContent = '';
      try {
        await platform('device_unlock');
        await render();
      } catch (err) {
        errorLine.textContent = String(err);
      }
    };
    gate(h('h1', null, 'Top Drawer'), errorLine, h('button.btn.primary.wide', { onclick: unlock }, 'Unlock'));
    unlock();
    return;
  }
  const [passField, pass] = input('Passphrase', { type: 'password', autocomplete: 'current-password' });
  const form = h('form', null, passField, errorLine, h('button.btn.primary.wide', { type: 'submit' }, 'Unlock'));
  submit(form, errorLine, async () => {
    await call('unlock', { passphrase: pass.value });
    await render();
  });
  gate(h('h1', null, 'Top Drawer'), form);
  pass.focus();
}

async function lock() {
  if (!overview) return;
  await call('lock');
  start();
}

let hiddenAt = 0;
let idleTimer;
document.addEventListener('visibilitychange', () => {
  if (document.hidden) hiddenAt = Date.now();
  else if (hiddenAt && Date.now() - hiddenAt > LOCK_AFTER_HIDDEN_MS) lock();
});
function touched() {
  clearTimeout(idleTimer);
  idleTimer = setTimeout(lock, LOCK_AFTER_IDLE_MS);
}
for (const event of ['pointerdown', 'keydown']) document.addEventListener(event, touched, { passive: true });

// ---- home: spaces and their items ------------------------------------------

function currentSpace() {
  const wanted = localStorage.getItem('space');
  return overview.spaces.find((s) => s.id === wanted) || overview.spaces[0];
}

async function showHome() {
  const space = currentSpace();
  const list = await call('space', { space: space.id, today: today() });

  const chips = h('div.chips', null,
    overview.spaces.map((s) => h('button.chip', {
      'aria-pressed': String(s.id === space.id),
      onclick: () => { localStorage.setItem('space', s.id); render(); },
    }, s.name)),
    h('button.chip.add', { onclick: newSpace }, '+ New space'));

  const coming = overview.coming_up.length > 0 && h('section.section', null,
    h('h2', null, 'Coming up'),
    h('div.card', null, overview.coming_up.map((c) => h('button.row', {
      onclick: () => { localStorage.setItem('space', c.space); go('item', { space: c.space, item: c.id }); },
    }, glyph(c.type),
      h('span.text', null, h('div.title', null, c.title),
        h('div.sub', null, `${showDate(c.due.date)} · ${c.space_name}`)),
      dueTag(c.due)))));

  const rows = h('div.card');
  const drawRows = (filter) => {
    const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
    const shown = list.items.filter((it) => {
      const text = `${it.title} ${it.summary || ''}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
    rows.replaceChildren(...shown.map((it) => h('button.row', {
      onclick: () => go('item', { space: space.id, item: it.id }),
    }, glyph(it.type),
      h('span.text', null, h('div.title', null, it.title), it.summary && h('div.sub', null, it.summary)),
      it.conflict ? h('span.tag.clash', null, 'Check') : dueTag(it.due))));
    if (shown.length === 0) rows.append(h('div.empty', null, 'Nothing matches.'));
  };

  const search = h('input.search', { type: 'search', placeholder: `Search ${space.name}`, 'aria-label': `Search ${space.name}`, oninput: () => drawRows(search.value) });
  const count = `${list.items.length} ${list.items.length === 1 ? 'item' : 'items'}`;
  const where = space.devices === 1 ? 'only on this device' : `on ${space.devices} devices`;

  let body;
  if (list.items.length === 0) {
    body = h('div.card', null, h('div.empty', null,
      h('strong', null, `Nothing in ${space.name} yet`),
      'Add an insurance policy, a login, a passport number or a note.'));
  } else {
    drawRows('');
    body = [list.items.length > 6 && search, rows];
  }

  draw(
    h('header.bar', null,
      h('div.wordmark.grow', null, icon('drawer', 26), 'Top Drawer'),
      h('button.icon-btn', { 'aria-label': 'Lock', title: 'Lock', onclick: lock }, icon('lock'))),
    chips,
    coming,
    h('section.section', null,
      h('div.space-line', null,
        h('p.small.soft', null, `${count} · ${where}`),
        h('button.icon-btn', { 'aria-label': `More for ${space.name}`, onclick: () => spaceMenu(space) }, icon('more'))),
      body),
    h('button.fab', { onclick: () => pickType(space) }, icon('plus'), 'Add'));
}

function nameSheet(title, value, action, onSave) {
  const [field, name] = input('Name', { value, placeholder: 'Home' });
  const errorLine = h('p.error');
  const form = h('form', null, field, errorLine,
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.primary', { type: 'submit' }, action)));
  submit(form, errorLine, async () => { await onSave(name.value); closeSheet(); render(); });
  sheet(title, form);
  name.select();
}

function newSpace() {
  nameSheet('New space', '', 'Create', async (name) => {
    localStorage.setItem('space', await call('new_space', { name }));
  });
}

function spaceMenu(space) {
  sheet(space.name,
    h('p.soft.small', null, 'The name is yours alone: other people in a shared space can call it what they like.'),
    h('button.btn.wide', {
      onclick: () => nameSheet('Rename space', space.name, 'Save', (name) => call('rename_space', { space: space.id, name })),
    }, 'Rename'),
    h('button.btn.wide', { onclick: closeSheet }, 'Close'));
}

function pickType(space) {
  sheet(`Add to ${space.name}`,
    h('div.card', null, overview.templates.map((t) => h('button.row', {
      onclick: () => go('edit', { space: space.id, type: t.name }),
    }, glyph(t.name), h('span.text', null, h('div.title', null, t.label))))),
    h('button.btn.wide', { onclick: closeSheet }, 'Cancel'));
}

// ---- one item --------------------------------------------------------------

function typeLabel(type) {
  return overview.templates.find((t) => t.name === type)?.label || 'Item';
}

function spaceName(id) {
  return overview.spaces.find((s) => s.id === id)?.name || '';
}

async function showItem({ space, item: id }) {
  const item = await call('item', { space, item: id, today: today() });

  const rows = item.fields.filter((f) => f.name !== 'title').map((f) => {
    const value = h(`div.value${f.kind === 'secret' ? '.secret' : ''}`, null,
      f.kind === 'secret' ? '••••••••••' : f.kind === 'date' ? showDate(f.value) : f.value);
    const reveal = () => call('reveal', { space, item: id, field: f.name });
    let shown = false;
    const eye = f.kind === 'secret' && h('button.icon-btn', { 'aria-label': `Show ${f.label}`, onclick: async () => {
      shown = !shown;
      value.textContent = shown ? await reveal() : '••••••••••';
      eye.replaceChildren(icon(shown ? 'eyeOff' : 'eye', 20));
      eye.setAttribute('aria-label', `${shown ? 'Hide' : 'Show'} ${f.label}`);
    } }, icon('eye', 20));
    const meta = [];
    if (f.days !== null) meta.push(dueTag({ field: f.name, days: f.days }));
    if (f.conflicts > 0) meta.push(h('span.tag.clash', null, 'Edited on two devices'));
    if (f.edits > 1 || f.conflicts > 0) {
      meta.push(h('button.link', { onclick: () => showHistory(space, id, f) },
        f.conflicts > 0 ? 'Compare' : `Changed ${showTime(f.changed.at)} by ${byline(f.changed.by)}`));
    }
    return h('div.value-row', null,
      h('div.text', null, h('div.label', null, f.label), value, meta.length > 0 && h('div.meta', null, meta)),
      eye,
      h('button.icon-btn', { 'aria-label': `Copy ${f.label}`, onclick: async () => {
        copy(f.kind === 'secret' ? await reveal() : f.value, f.kind === 'secret');
      } }, icon('copy', 20)));
  });

  const others = overview.spaces.filter((s) => s.id !== space);
  draw(
    h('header.bar', null,
      h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back')),
      h('div.grow'),
      h('button.btn', { onclick: () => go('edit', { space, item: id }) }, 'Edit')),
    h('div.item-head', null, glyph(item.type),
      h('div', null, h('h1', null, item.title), h('p.soft.small', null, `${typeLabel(item.type)} · ${spaceName(space)}`))),
    rows.length > 0 ? h('div.card', null, rows) : h('div.card', null, h('div.empty', null, 'Nothing else recorded.')),
    h('div.actions', null,
      others.length > 0 && h('button.btn', { onclick: () => moveSheet(space, item, others) }, 'Move…'),
      h('button.btn.danger', { onclick: () => confirmSheet(`Delete “${item.title}”?`,
        'It goes from every device in this space the next time they sync.', 'Delete',
        async () => { await call('delete_item', { space, item: id }); toast('Deleted'); history.back(); }) }, 'Delete')));
}

function moveSheet(space, item, others) {
  const errorLine = h('p.error');
  sheet(`Move “${item.title}”`,
    h('p.soft.small', null, `It leaves ${spaceName(space)} and starts afresh in the space you choose, without its history.`
      + (overview.spaces.find((s) => s.id === space)?.devices > 1 ? ` Anyone who already has it in ${spaceName(space)} has seen it.` : '')),
    h('div.card', null, others.map((s) => h('button.row', { onclick: async () => {
      try {
        const moved = await call('move_item', { space, item: item.id, to: s.id });
        localStorage.setItem('space', s.id);
        toast(`Moved to ${s.name}`);
        go('item', { space: s.id, item: moved }, true);
      } catch (err) {
        errorLine.textContent = String(err);
      }
    } }, h('span.text', null, h('div.title', null, s.name))))),
    errorLine,
    h('button.btn.wide', { onclick: closeSheet }, 'Cancel'));
}

async function showHistory(space, id, field, reveal = false) {
  const writes = await call('history', { space, item: id, field: field.name, reveal });
  const secret = field.kind === 'secret';
  const clash = writes.some((w) => w.conflict);
  sheet(field.label,
    clash && h('p.small', null, 'This was changed on two devices before they had synced. The later change is in use; the other is kept here.'),
    h('div.card', null, writes.map((w) => h('div.write', null,
      h('div.value', null, w.removed ? h('span.soft', null, 'Removed') : w.hidden ? '••••••••••' : w.kind === 'date' ? showDate(w.value) : w.value),
      h('div.meta', null,
        w.current && h('span.tag', null, 'In use'),
        w.conflict && h('span.tag.clash', null, 'Other edit'),
        `${showTime(w.at)} by ${byline(w.by)}`,
        !w.current && !w.removed && !w.hidden && h('button.link', { onclick: async () => {
          await call('save_item', { space, item: id, set: [{ name: field.name, kind: w.kind, value: w.value, long: true }] });
          toast('Put back');
          render();
        } }, 'Use this'))))),
    secret && !reveal && h('button.btn.wide', { onclick: () => showHistory(space, id, field, true) }, 'Show the values'),
    h('button.btn.wide', { onclick: closeSheet }, 'Close'));
}

// ---- adding and editing ----------------------------------------------------

const KINDS = [['text', 'Text'], ['secret', 'Secret'], ['date', 'Date'], ['int', 'Whole number'], ['url', 'Web address']];
const INPUT_TYPE = { text: 'text', secret: 'password', date: 'date', int: 'text', url: 'url' };

async function showEdit({ space, item: id, type }) {
  const item = id ? await call('item', { space, item: id }) : { type, fields: [] };
  const template = overview.templates.find((t) => t.name === item.type);

  // The type's fields in order, then whatever else the item holds.
  const rows = (template?.fields || []).map((f) => ({ ...f, current: item.fields.find((x) => x.name === f.name) }));
  for (const f of item.fields) {
    if (!rows.some((r) => r.name === f.name)) rows.push({ name: f.name, label: f.label, kind: f.kind, long: f.long, current: f });
  }
  for (const row of rows) if (row.current) { row.kind = row.current.kind; row.long = row.long || row.current.long; }

  const fields = h('div', { style: 'display:contents' });
  const addRow = (row) => {
    const keptSecret = row.kind === 'secret' && row.current;
    row.control = h(row.long ? 'textarea' : 'input', {
      type: row.long ? null : INPUT_TYPE[row.kind],
      value: keptSecret ? '' : row.current?.value ?? '',
      placeholder: keptSecret ? 'Unchanged: type to replace it' : null,
      inputMode: row.kind === 'int' ? 'numeric' : null,
      autocomplete: row.kind === 'secret' ? 'off' : null,
      autocapitalize: row.kind === 'secret' || row.kind === 'url' ? 'off' : null,
      'aria-label': row.label,
    });
    if (row.kind !== 'text') row.control.setAttribute('spellcheck', 'false');
    const show = row.kind === 'secret' && h('button.link.small', { type: 'button', onclick: async () => {
      if (row.control.type === 'password') {
        if (keptSecret && !row.control.value) row.control.value = await call('reveal', { space, item: id, field: row.name });
        row.control.type = 'text';
        show.textContent = 'Hide';
      } else {
        row.control.type = 'password';
        show.textContent = 'Show';
      }
    } }, 'Show');
    fields.append(h('div.field', null,
      h('div.field-head', null, h('span', null, row.label), show),
      row.control));
  };
  rows.forEach(addRow);

  const addField = () => {
    const [labelField, label] = input('What is it called?', { placeholder: 'Account number' });
    const kind = h('select', { 'aria-label': 'Kind' }, KINDS.map(([value, text]) => h('option', { value }, text)));
    const errorLine = h('p.error');
    const form = h('form', null, labelField, h('label.field', null, h('span', null, 'Kind'), kind), errorLine,
      h('div.actions', null,
        h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
        h('button.btn.primary', { type: 'submit' }, 'Add')));
    submit(form, errorLine, async () => {
      const name = label.value.trim();
      if (!name) throw 'Give the field a name.';
      if (rows.some((r) => r.name.toLowerCase() === name.toLowerCase() || r.label.toLowerCase() === name.toLowerCase())) throw 'There is already a field with that name.';
      const row = { name, label: name, kind: kind.value, long: false };
      rows.push(row);
      addRow(row);
      closeSheet();
      row.control.focus();
    });
    sheet('Add a field', form);
  };

  const errorLine = h('p.error');
  const save = h('button.btn.primary', { type: 'submit' }, 'Save');
  save.setAttribute('form', 'edit');
  const form = h('form', { id: 'edit' }, fields,
    h('button.btn.wide', { type: 'button', onclick: addField }, icon('plus', 18), 'Add a field'),
    errorLine);
  submit(form, errorLine, async () => {
    const set = [];
    for (const row of rows) {
      const value = row.control.value;
      // An untouched secret is not sent, so it stays as it is.
      if (row.kind === 'secret' && row.current && value === '') continue;
      if (!row.current && value.trim() === '') continue;
      set.push({ name: row.name, kind: row.kind, value, long: row.long });
    }
    const saved = await call('save_item', { space, item: id, type: item.type, set });
    toast('Saved');
    if (id) history.back();
    else go('item', { space, item: saved }, true);
  });

  draw(
    h('header.bar', null,
      h('button.icon-btn', { 'aria-label': 'Cancel', onclick: () => history.back() }, icon('back')),
      h('h1.grow', null, id ? 'Edit' : `New ${typeLabel(item.type).toLowerCase()}`),
      save),
    form);
  if (!id) rows[0]?.control.focus();
}

// ---- go --------------------------------------------------------------------

(async () => {
  try {
    deviceLock = tauri ? (await platform('platform')).device_lock : false;
  } catch {
    deviceLock = false;
  }
  // A page that is starting has nobody known to be in front of it, even if
  // the app behind it was left unlocked.
  await call('lock');
  start();
  touched();
})();
