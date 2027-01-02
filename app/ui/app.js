// Top Drawer interface. Drawing only: every change and every read goes
// through `call`, which reaches the Rust shell. No keys are handled here.

import { findPage, straighten, clean, turn } from './scan.js';

const tauri = window.__TAURI__;

async function ask(command, args = {}) {
  if (tauri) return tauri.core.invoke('call', { command, args });
  // Development bridge (shell/examples/bridge.rs).
  const reply = await (await fetch('/call', { method: 'POST', body: JSON.stringify({ command, args }) })).json();
  if ('error' in reply) throw reply.error;
  return reply.ok;
}

// What is asked while locked, or to unlock: never a reason to ask to unlock.
const AT_THE_DOOR = ['status', 'lock', 'unlock', 'setup', 'platform', 'device_unlock', 'device_setup'];

/// Whatever is asked for, if the store turns out to have locked itself in
/// the meantime, the person is asked to unlock and it is asked again.
/// Nothing they had typed is lost for it.
async function unlocked(command, work) {
  try {
    return await work();
  } catch (err) {
    if (!overview || AT_THE_DOOR.includes(command) || !String(err).includes('Top Drawer is locked')) throw err;
    await unlockOver();
    return work();
  }
}

const call = (command, args = {}) => unlocked(command, () => ask(command, args));

/// Things only the platform layer can do; absent in the development bridge.
async function platform(command, args = {}) {
  if (!tauri) throw 'Not available here.';
  return unlocked(command, () => tauri.core.invoke(command, args));
}

const LOCK_AFTER_HIDDEN_MS = 2 * 60 * 1000;
const LOCK_AFTER_IDLE_MS = 5 * 60 * 1000;
// The store locks itself when it has been asked nothing for five minutes.
// Someone typing asks it nothing, so it is told now and then that they are
// still here.
const STILL_HERE_MS = 60 * 1000;
const CLEAR_CLIPBOARD_MS = 30 * 1000;

const app = document.getElementById('app');
const layer = document.getElementById('layer');
const side = document.getElementById('side');
const listPane = document.getElementById('list');
const cover = document.getElementById('cover');

// On a wide window (a computer, a tablet on its side) the screen is laid
// out in columns: spaces and the device's own actions, then what is in the
// space, then the thing that is open. On a narrow one it is one column.
const wideWindow = matchMedia('(min-width: 900px)');
const isWide = () => document.body.classList.contains('wide');
// Screens that belong to the device's backup.
const BACKUP_SCREENS = ['backup', 'words', 'paper', 'restore'];
// What belongs to the whole device, not to a space, has the window to
// itself beside the first column: the list of a space is put away.
const DEVICE_SCREENS = [...BACKUP_SCREENS, 'join', 'coming', 'move'];
function setSolo() {
  const alone = !!layer.dataset.menu || DEVICE_SCREENS.includes(history.state?.screen);
  document.body.classList.toggle('solo', isWide() && alone);
}
const fill = (el, ...parts) => el.replaceChildren(...parts.flat(3).filter((p) => p !== null && p !== undefined && p !== false));
let overview = null;
let deviceLock = false;
let phoneReminders = false;
let desktopNotices = false;
let colourBars = false;
// On a computer: files live in folders, and one can be put on the clipboard.
let desktopFiles = false;
let copyFile = false;
// Whether to offer turning the phone's notifications on.
let offerReminders = false;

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
  sort: '<path d="M4 7h13M4 12h9M4 17h5M18 10v9M15 16l3 3 3-3"/>',
  note: '<path d="M6 3h9l4 4v14H6z"/><path d="M15 3v4h4M9 12h7M9 16h5"/>',
  document: '<path d="M6 3h9l4 4v14H6z"/><path d="M15 3v4h4"/>',
  picture: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><circle cx="9" cy="10" r="1.5"/><path d="M4 17l5-4 4 3 3-2 4 3"/>',
  other: '<rect x="4" y="4" width="16" height="16" rx="3"/><path d="M8 9h8M8 13h8M8 17h4"/>',
  lock: '<rect x="5" y="11" width="14" height="10" rx="2.5"/><path d="M8 11V8a4 4 0 018 0v3"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  open: '<path d="M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 01-2 2H6a2 2 0 01-2-2V8a2 2 0 012-2h4"/>',
  pin: '<path d="M9 4h6l-1 6 3 3v2H7v-2l3-3zM12 15v6"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 012-2h9"/>',
  eye: '<path d="M2 12s3.6-6.5 10-6.5S22 12 22 12s-3.6 6.5-10 6.5S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  eyeOff: '<path d="M3 3l18 18M10.6 5.7A9.5 9.5 0 0112 5.5C18.4 5.5 22 12 22 12a17 17 0 01-3.2 4M6.3 6.3C3.6 8.2 2 12 2 12s3.6 6.5 10 6.5c1.5 0 2.8-.3 4-.8"/><path d="M9.9 9.9a3 3 0 004.2 4.2"/>',
  menu: '<path d="M4 7h16M4 12h16M4 17h16"/>',
  more: '<circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/>',
  history: '<path d="M4 12a8 8 0 108-8 8 8 0 00-6 2.7L4 9"/><path d="M4 4v5h5M12 8v4l3 2"/>',
  people: '<circle cx="9" cy="8" r="3.2"/><path d="M3 19c.5-3.2 2.8-5 6-5s5.500 1.800 6 5M16 5.200a3.200 3.200 0 010 5.600M18 14.300c1.700.700 2.700 2.300 3 4.700"/>',
  send: '<path d="M12 15V4M7.500 8.500L12 4l4.500 4.500M5 14v4a2 2 0 002 2h10a2 2 0 002-2v-4"/>',
  receive: '<path d="M12 4v11M7.500 10.500L12 15l4.500-4.500M5 14v4a2 2 0 002 2h10a2 2 0 002-2v-4"/>',
  device: '<rect x="7" y="3" width="10" height="18" rx="2.500"/><path d="M11 18h2"/>',
  check: '<path d="M5 12.500l4.500 4.500L19 7.500"/>',
  next: '<path d="M9 5l7 7-7 7"/>',
  subscription: '<path d="M17 3.500l3 3-3 3"/><path d="M4 11.500v-1a4 4 0 014-4h12M7 20.500l-3-3 3-3"/><path d="M20 12.500v1a4 4 0 01-4 4H4"/>',
  undo: '<path d="M8 5L4 9l4 4"/><path d="M4 9h10a6 6 0 010 12h-3"/>',
  edit: '<path d="M4 20l1-4.500L15.500 5a2.100 2.100 0 013 0l.500.500a2.100 2.100 0 010 3L8.500 19z"/><path d="M13.500 7l3.500 3.500"/>',
  search: '<circle cx="11" cy="11" r="6.500"/><path d="M20 20l-4.200-4.200"/>',
  move: '<path d="M4 12h15M13 6l6 6-6 6"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  light: '<path d="M13 3L5 13.500h6L10 21l8-10.500h-6z"/>',
  bin: '<path d="M5 7h14M10 7V4.500h4V7M7 7l.800 12.500h8.400L17 7M10 11v5M14 11v5"/>',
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

/// The short form for a large figure: "23 days", "Today", "Overdue".
function dueShort(days) {
  if (days < 0) return 'Overdue';
  if (days === 0) return 'Today';
  if (days === 1) return 'Tomorrow';
  return days < 60 ? `${days} days` : days < 730 ? `${Math.round(days / 30.4)} months` : `${Math.round(days / 365.25)} years`;
}

function dueTag(due, short = false) {
  if (!due) return null;
  const urgency = due.level ? (due.level === 'late' || due.level === 'soon' ? due.level : '')
    : due.days < 0 ? 'late' : due.days <= 14 ? 'soon' : '';
  return h(`span.tag${urgency ? '.' + urgency : ''}`, null, short ? dueShort(due.days) : dueText(due));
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

// Files cross to the Rust side as base64url text, already sealed.
function toB64(bytes) {
  let text = '';
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(text).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function fromB64(text) {
  return Uint8Array.from(atob(text.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
}

function stamp() {
  const now = new Date();
  const two = (n) => String(n).padStart(2, '0');
  return `${today()}-${two(now.getHours())}${two(now.getMinutes())}`;
}

function ago(ms) {
  const minutes = Math.round((Date.now() - ms) / 60000);
  if (minutes < 2) return 'just now';
  if (minutes < 60) return `${minutes} minutes ago`;
  if (minutes < 36 * 60) return `${Math.round(minutes / 60)} hours ago`.replace(/^1 hours/, '1 hour');
  if (minutes < 60 * 24 * 60) return `${Math.round(minutes / 1440)} days ago`;
  return `on ${dayFormat.format(new Date(ms))}`;
}

const count = (n, one, many) => `${n} ${n === 1 ? one : many || one + 's'}`;

/// A QR code from rows of 1s and 0s. Always dark on white, whatever the theme.
function qrCode(rows, label) {
  const quiet = 4;
  const size = rows.length + 2 * quiet;
  let d = '';
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) if (row[x] === '1') d += `M${x + quiet} ${y + quiet}h1v1h-1z`;
  });
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', `0 0 ${size} ${size}`);
  svg.setAttribute('shape-rendering', 'crispEdges');
  svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', label);
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', d);
  svg.append(path);
  // A code with a long key in it has many more squares, and is shown as
  // large as the screen allows so that each is big enough for a camera.
  return h(rows.length > 80 ? 'div.qr.fine' : 'div.qr', null, svg);
}

/// Hand a sealed file to the person to send: the share sheet on a phone,
/// the Downloads folder on a computer.
async function sendFile(name, data, plain = false) {
  if (!tauri) {
    const link = h('a', { href: URL.createObjectURL(new Blob([fromB64(data)])), download: name });
    link.click();
    return `Downloaded as ${name}.`;
  }
  const done = await platform('save_file', { name, data, plain });
  return done.name ? `Saved as ${done.name} in ${done.place}.` : null;
}

/// On a computer, two ways to get the file just saved into a message or a
/// shared folder: copy it, then paste it there; or open its folder.
function fileActions() {
  if (!desktopFiles) return null;
  const act = (command, done) => async () => {
    try { await platform(command); if (done) toast(done); } catch (err) { toast(String(err)); }
  };
  return h('div.actions', null,
    copyFile && h('button.btn.primary', { onclick: act('copy_saved', 'Copied. Now paste it where it should go.') }, icon('copy', 18), 'Copy the file'),
    h('button.btn', { onclick: act('show_saved') }, 'Show in folder'));
}

// ---- files that turn up in Downloads (a computer) ----------------------------
//
// A file downloaded from a message lands in the Downloads folder. Top Drawer
// offers to open one it has not dealt with, so nobody has to go looking.

const ARRIVED_WITHIN_MS = 3 * 24 * 60 * 60 * 1000;
let arrivedShown = '';

// Names dealt with: opened, set aside, or found not to be for this device.
// Kept for this person and device, since two copies on one computer (as in
// development) share the page's storage.
const seenKey = () => `seen-files:${overview?.person}:${overview?.device}`;
function seenFiles() {
  try { return JSON.parse(localStorage.getItem(seenKey()) || '{}'); } catch { return {}; }
}
function seenFile(name) {
  localStorage.setItem(seenKey(), JSON.stringify({ ...seenFiles(), [name]: Date.now() }));
}

/// The newest file this device is waiting for: changes from another device
/// in a space that is here, or the welcome for a join under way. Never a
/// file this device made itself, and never a backup: bringing one back is
/// something to set out to do, from Backup.
async function arrival() {
  if (!desktopFiles || !overview) return null;
  try {
    const { files } = await platform('arrived');
    const seen = seenFiles();
    // Forget names that are no longer there.
    const still = Object.fromEntries(Object.entries(seen).filter(([name]) => files.some((f) => f.name === name)));
    if (Object.keys(still).length !== Object.keys(seen).length) localStorage.setItem(seenKey(), JSON.stringify(still));
    for (const f of files) {
      if (still[f.name] || Date.now() - f.at >= ARRIVED_WITHIN_MS) continue;
      const got = await platform('take_arrived', { name: f.name });
      if ((await call('peek_file', { data: got.data })).wanted) return f;
      seenFile(f.name);
    }
    return null;
  } catch {
    return null;
  }
}

async function openArrival(name) {
  try {
    const got = await platform('take_arrived', { name });
    seenFile(name);
    await takeIn(got.data, name);
  } catch (err) {
    sheet('That file could not be opened', h('p', null, String(err)),
      h('div.actions', null,
        h('button.btn', { onclick: () => { seenFile(name); closeSheet(); render(); } }, 'Do not ask again'),
        h('button.btn.primary', { onclick: closeSheet }, 'Close')));
  }
}

/// Offered once a file from Downloads has been taken in: it is no use now.
function binButton(name) {
  if (!name) return null;
  const button = h('button.btn.wide', { onclick: async () => {
    try { await platform('bin_arrived', { name }); button.replaceWith(h('p.soft.small', null, 'Moved to the bin.')); } catch (err) { toast(String(err)); }
  } }, icon('bin', 18), 'Move the file to the bin');
  return button;
}

// Coming back to the window may be after downloading a file.
window.addEventListener('focus', async () => {
  const screen = history.state?.screen || 'home';
  if (!desktopFiles || !overview || layer.firstChild) return;
  if (screen !== 'home' && !(isWide() && screen === 'item')) return;
  const found = await arrival();
  if ((found?.name || '') !== arrivedShown) render();
});

/// For a file that is meant to be kept, such as a backup. A computer asks
/// where to put it before the file is made, so saying no makes nothing.
/// Gives what `make` gave and what to tell the person, or null if they
/// backed out.
async function keepFile(name, make, plain = false) {
  if (tauri && !(await platform('choose_place', { name })).chosen) return null;
  const file = await make();
  return { file, said: await sendFile(typeof name === 'function' ? name(file) : name, file.data, plain) };
}

/// Ask for a file; gives its bytes as text, or null if none was chosen.
function pickFile() {
  return new Promise((resolve, reject) => {
    const picker = h('input', { type: 'file' });
    picker.addEventListener('change', async () => {
      try {
        const file = picker.files[0];
        if (!file) return resolve(null);
        if (file.size > 64 * 1024 * 1024) throw 'That file is too large to be a Top Drawer file.';
        resolve(toB64(new Uint8Array(await file.arrayBuffer())));
      } catch (err) {
        reject(err);
      }
    });
    picker.addEventListener('cancel', () => resolve(null));
    picker.click();
  });
}

function closeSheet() {
  const wasMenu = layer.dataset.menu;
  layer.replaceChildren();
  delete layer.dataset.menu;
  setSolo();
  if (wasMenu && overview && isWide()) drawSide(history.state || {});
}

/// A panel over what is on screen. On a phone it rises from the bottom. On
/// a wide window nothing pops up: it takes the last column, like any other
/// thing that is opened, with a way back at the top.
function sheet(title, ...content) {
  const wide = isWide();
  const box = h('div.sheet', { role: wide ? 'region' : 'dialog', 'aria-modal': wide ? null : 'true', 'aria-label': title, tabIndex: -1 },
    wide ? h('header.bar', null, h('button.icon-btn', { 'aria-label': 'Back', onclick: closeSheet }, icon('back'))) : h('div.grab'),
    h('h2', null, title), ...content);
  return over(box);
}

/// Put a panel in the layer over what is on screen.
function over(box) {
  const wide = isWide();
  // A panel opened from "This device" still belongs to it; any other does not.
  const fromMenu = layer.dataset.menu && layer.contains(document.activeElement);
  if (layer.dataset.menu && !fromMenu) {
    delete layer.dataset.menu;
    setSolo();
    if (overview && wide) drawSide(history.state || {});
  }
  layer.replaceChildren(box);
  // Typing starts in the first field; otherwise focus just moves inside.
  (box.querySelector('input, select, textarea') || box).focus();
  return box;
}

layer.addEventListener('click', (e) => { if (e.target === layer && !isWide()) closeSheet(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !unlocking) closeSheet(); });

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
  app.className = '';
  if (motion) {
    void app.offsetWidth; // so the same movement can run twice in a row
    app.className = `in-${isWide() ? 'fade' : motion}`;
  }
  motion = '';
  paintBars();
}

/// Tell the phone what colour is at the top and bottom of the screen, so
/// the bars around it match.
let barsPainted = '';
function paintBars() {
  if (!colourBars) return;
  const dot = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const read = (colour) => {
    dot.clearRect(0, 0, 1, 1);
    dot.fillStyle = colour;
    dot.fillRect(0, 0, 1, 1);
    const [r, g, b] = dot.getImageData(0, 0, 1, 1).data;
    return { hex: '#' + [r, g, b].map((n) => n.toString(16).padStart(2, '0')).join(''), light: 0.299 * r + 0.587 * g + 0.114 * b > 150 };
  };
  const hero = app.querySelector(':scope > .hero');
  const page = read(getComputedStyle(document.body).backgroundColor);
  const top = hero ? read(getComputedStyle(hero).backgroundColor) : page;
  const args = { top: top.hex, bottom: page.hex, topLight: top.light, bottomLight: page.light };
  const text = JSON.stringify(args);
  if (text === barsPainted) return;
  barsPainted = text;
  platform('set_bars', args).catch(() => { barsPainted = ''; });
}

/// How the next screen arrives: 'fwd', 'back', 'fade', or '' for no movement.
let motion = '';

/// Each space has a colour of its own, by its place in the list.
function setHue(spaceId) {
  const at = overview ? overview.spaces.findIndex((s) => s.id === spaceId) : -1;
  document.documentElement.dataset.hue = String(Math.max(at, 0) % 6);
}

/// A screen of steps: a heading, then its parts spaced evenly.
function drawFlow(top, ...parts) {
  draw(top, h('div.flow', null, ...parts));
}

// ---- navigation ------------------------------------------------------------
//
// Each screen is a history entry, so the system back button and gesture work.

const screens = {
  home: showHome, item: showItem, edit: showEdit, renew: showRenew, members: showMembers, admit: showAdmit, join: showJoin,
  backup: showBackup, words: showWords, paper: showPaper, restore: showRestore, coming: showComing, move: showMove,
};

function go(screen, params = {}, replace = false) {
  const state = { screen, ...params };
  if (replace) history.replaceState(state, '');
  else history.pushState(state, '');
  motion = replace ? 'fade' : 'fwd';
  render();
}

async function render() {
  typed = false;
  closeSheet();
  const state = history.state?.screen ? history.state : { screen: 'home' };
  try {
    overview = await call('overview', { today: today() });
    const wide = wideWindow.matches;
    document.body.className = wide ? 'wide' : '';
    setSolo();
    if (wide && state.space && overview.spaces.some((s) => s.id === state.space)) localStorage.setItem('space', state.space);
    setHue(state.space || (wide || state.screen === 'home' ? currentSpace().id : null));
    if (wide) drawSide(state); else side.replaceChildren();
    if (wide) await showHome(state); else listPane.replaceChildren();
    await setReminders();
    // Words and backup files are dropped as soon as their screens are left.
    if (state.screen !== 'words') newWords = null;
    if (state.screen !== 'paper') paper = null;
    if (state.screen !== 'restore') restoring = null;
    if (state.screen !== 'move') movingOut = null;
    if (wide && state.screen === 'home') drawNothingOpen();
    else await screens[state.screen](state);
    checkInbox();
  } catch (err) {
    if (String(err).includes('locked')) return start();
    if (state.screen !== 'home') return go('home', {}, true);
    app.replaceChildren(h('p.error', null, String(err)));
  }
  window.scrollTo(0, 0);
  app.scrollTop = 0;
}

// Lay the screen out again when the window is made wide or narrow, but not
// in the middle of typing something in.
wideWindow.addEventListener('change', () => { if (overview && history.state?.screen !== 'edit') render(); });

// On a computer: Ctrl+F to search, Ctrl+N to add, Ctrl+L to lock.
document.addEventListener('keydown', (e) => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || !overview || layer.firstChild) return;
  const key = e.key.toLowerCase();
  const search = document.querySelector('.find input');
  if (key === 'f' && search) { e.preventDefault(); search.focus(); search.select(); }
  else if (key === 'n' && (history.state?.screen || 'home') !== 'edit') { e.preventDefault(); pickType(currentSpace()); }
  else if (key === 'l') { e.preventDefault(); lock(); }
});

window.addEventListener('popstate', () => { if (overview && !unlocking) { motion = 'back'; render(); } });

/// The phone's back button or gesture: one step back from wherever this
/// is. A panel over the screen closes; a screen goes back to the one
/// before; a list narrowed to a category goes back to the categories, and
/// those to the items. Only from the first screen does the app go away.
/// Gives whether there was a step to take.
let homeBack = null;
function stepBack() {
  // Locked, or asking to unlock: there is nothing to go back to.
  if (!overview || unlocking) return false;
  if (layer.firstChild) { closeSheet(); return true; }
  const screen = history.state?.screen || 'home';
  if (screen !== 'home') { history.back(); return true; }
  return !!homeBack && homeBack();
}
// The page takes the back button over from Tauri, which would otherwise
// go by the history alone and so close the app from under an open panel.
tauri?.app?.onBackButtonPress?.(() => { if (!stepBack()) platform('leave').catch(() => {}); });


// ---- reminders with the app shut --------------------------------------------

const REMIND_AT_HOUR = 9;
let remindersSet = '';

/// On a computer: say what has come due since it was last said. Each thing is
/// said once as it starts reminding, once when it turns amber and once when
/// it is overdue. Only while the app is open and unlocked.
async function tellDesktop() {
  const key = (c) => `${c.id}:${c.due.level}`;
  let told = [];
  try { told = JSON.parse(localStorage.getItem('told') || '[]'); } catch { /* start afresh */ }
  const fresh = overview.coming_up.filter((c) => !told.includes(key(c)));
  if (fresh.length === 0) return;
  for (const c of fresh.slice(0, 3)) await platform('notify', { title: c.title, body: `${dueText(c.due)} · ${c.space_name}` });
  if (fresh.length > 3) await platform('notify', { title: 'Top Drawer', body: `${fresh.length - 3} more things are coming due.` });
  localStorage.setItem('told', JSON.stringify(overview.coming_up.map(key)));
}

/// Tell the phone what to say, and on which mornings. Titles and dates only.
async function setReminders() {
  if (desktopNotices) tellDesktop().catch(() => {});
  if (!phoneReminders) return;
  try {
    const list = await call('reminders', { today: today() });
    const morning = new Date();
    morning.setHours(REMIND_AT_HOUR, 0, 0, 0);
    const items = list.map((n) => {
      // A steady number for each, so setting it again replaces it.
      let id = 0;
      for (const c of n.key) id = (id * 31 + c.charCodeAt(0)) | 0;
      const at = new Date(morning);
      at.setDate(at.getDate() + n.from_now);
      return { id: Math.abs(id), at: at.getTime(), title: n.title, body: dueText({ field: n.field, days: n.before }) };
    });
    // Offered once, on the home screen, when there is something to say.
    offerReminders = items.length > 0 && !localStorage.getItem('reminders-asked')
      && !(await platform('reminders_allowed', { ask: false })).allowed;
    const text = JSON.stringify(items);
    if (text === remindersSet) return;
    await platform('set_reminders', { items: text });
    remindersSet = text;
  } catch {
    // Reminders are a help, never a reason to stop the screen being drawn.
  }
}

// ---- first run and lock ----------------------------------------------------

async function start() {
  overview = null;
  typed = false;
  closeSheet();
  const status = await call('status');
  if (status.state === 'open') return render();
  if (status.state === 'locked') return showLock(status.lock);
  showSetup();
}

function gate(...content) {
  document.body.className = '';
  side.replaceChildren();
  listPane.replaceChildren();
  app.className = 'in-fade';
  setHue(null);
  app.replaceChildren(h('div.gate', null, h('div.mark', null, icon('drawer', 44)), ...content));
  paintBars();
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

/// What unlocks this device: a button for its own lock, or a box for the
/// passphrase. `then` runs once it is open.
function unlockWith(kind, then) {
  const errorLine = h('p.error');
  if (kind === 'device') {
    const unlock = async () => {
      errorLine.textContent = '';
      try {
        await platform('device_unlock');
        await then();
      } catch (err) {
        errorLine.textContent = String(err);
      }
    };
    return { content: [errorLine, h('button.btn.primary.wide', { onclick: unlock }, 'Unlock')], begin: unlock };
  }
  const [passField, pass] = input('Passphrase', { type: 'password', autocomplete: 'current-password' });
  const form = h('form', null, passField, errorLine, h('button.btn.primary.wide', { type: 'submit' }, 'Unlock'));
  submit(form, errorLine, async () => {
    await ask('unlock', { passphrase: pass.value });
    await then();
  });
  return { content: [form], begin: () => pass.focus() };
}

function showLock(kind) {
  const { content, begin } = unlockWith(kind, render);
  gate(h('h1', null, 'Top Drawer'), ...content);
  begin();
}

// Something has been typed into a form since the screen was drawn.
let typed = false;
document.addEventListener('input', (e) => { if (e.target.closest?.('form')) typed = true; });
const unsaved = () => typed && !!document.querySelector('#app form, #layer form');

// Set while the lock is drawn over a screen that is being kept.
let unlocking = null;

/// Lock over the top of what is on screen, and take the cover away again
/// once unlocked: for when something half typed would otherwise be lost.
/// Nothing underneath can be seen or reached meanwhile.
function unlockOver() {
  if (unlocking) return unlocking;
  const under = [side, listPane, app, layer];
  unlocking = (async () => {
    for (const part of under) part.inert = true;
    const { lock: kind } = await ask('status');
    await new Promise((resolve) => {
      const { content, begin } = unlockWith(kind, resolve);
      cover.replaceChildren(h('div.gate', null, h('div.mark', null, icon('drawer', 44)), h('h1', null, 'Top Drawer'),
        h('p', null, 'What you were doing is still here.'), ...content));
      begin();
    });
    cover.replaceChildren();
    for (const part of under) part.inert = false;
    unlocking = null;
    touched();
    checkInbox();
  })();
  return unlocking;
}

async function lock() {
  if (!overview || unlocking) return;
  await ask('lock');
  if (unsaved()) unlockOver(); else start();
}

let hiddenAt = 0;
// On a computer, a file opened while Top Drawer is already running.
tauri?.event?.listen('inbox', () => { inboxDue = true; checkInbox(); });

let idleTimer;
document.addEventListener('visibilitychange', async () => {
  if (document.hidden) { hiddenAt = Date.now(); return; }
  // Coming back may be because a file was opened with the app. If it is
  // time to lock, that is done first: the file waits for the unlock.
  inboxDue = true;
  if (hiddenAt && Date.now() - hiddenAt > LOCK_AFTER_HIDDEN_MS) await lock();
  checkInbox();
});
// Some phones bring the app forward without saying it had been hidden.
window.addEventListener('focus', () => { inboxDue = true; checkInbox(); });
let toldHere = 0;
function touched() {
  clearTimeout(idleTimer);
  idleTimer = setTimeout(lock, LOCK_AFTER_IDLE_MS);
  if (overview && !unlocking && Date.now() - toldHere > STILL_HERE_MS) {
    toldHere = Date.now();
    ask('status').catch(() => {});
  }
}
// `input` as well: an on-screen keyboard does not always report its keys.
for (const event of ['pointerdown', 'keydown', 'input']) document.addEventListener(event, touched, { passive: true });

// ---- home: spaces and their items ------------------------------------------

function currentSpace() {
  const wanted = localStorage.getItem('space');
  return overview.spaces.find((s) => s.id === wanted) || overview.spaces[0];
}

/// The first column of a wide window: the spaces, then what belongs to the
/// whole device.
function drawSide(state) {
  const here = currentSpace();
  const soonest = overview.coming_up[0];
  const button = (name, label, onclick, more) => h('button.side-btn', { onclick, ...more }, icon(name, 20), h('span.name', null, label));
  fill(side,
    h('div.side-brand', null, icon('drawer', 24), 'Top Drawer'),
    // What is due in any space: it belongs to the device, like Backup.
    soonest && h('button.side-btn', { 'aria-pressed': String(state.screen === 'coming' && !layer.dataset.menu), onclick: () => go('coming', {}, state.screen === 'coming') },
      icon('policy', 20), h('span.name', null, 'Coming up'), h(`span.alert.${soonest.due.level}`, null, dueShort(soonest.due.days))),
    h('div.side-label', null, 'Spaces'),
    overview.spaces.map((s) => h('button.side-btn', {
      'aria-current': String(s.id === here.id),
      'aria-label': dueIn(s.id) ? `${s.name}: something is coming up` : s.name,
      onclick: () => { localStorage.setItem('space', s.id); go('home', {}, state.screen === 'home'); },
    }, h('span.name', null, s.name), dueIn(s.id) && h('span.dot'), h('span.n', null, String(s.items)))),
    button('plus', 'New space', addSpace),
    h('div.side-gap'),
    // Backup is here only while it wants attention; otherwise it is under
    // "This device" with the other things that are not for every day.
    backupDue() && h('button.side-btn', { 'aria-pressed': String(BACKUP_SCREENS.includes(state.screen) && !layer.dataset.menu), onclick: () => go('backup') }, icon('drawer', 20),
      h('span.name', null, 'Backup'), h('span.alert', null, backupDue())),
    button('menu', 'This device', deviceMenu, { 'aria-pressed': String(!!layer.dataset.menu || state.screen === 'move' || (!backupDue() && BACKUP_SCREENS.includes(state.screen))) }),
    button('lock', 'Lock', lock),
    h('div.side-who', null, `${overview.person} · ${overview.device}`));
}

/// Whether anything in a space is coming up.
const dueIn = (spaceId) => overview.coming_up.some((c) => c.space === spaceId);

/// Everything that is coming up, in every space, soonest first.
async function showComing() {
  const rows = overview.coming_up.map((c) => h('button.row', {
    onclick: () => { localStorage.setItem('space', c.space); go('item', { space: c.space, item: c.id }); },
  }, glyph(c.type),
    h('span.text', null, h('div.title', null, c.title), h('div.sub', null, `${showDate(c.due.date)} · in ${c.space_name}`)),
    dueTag(c.due, true),
    h('span.chev', null, icon('next', 20))));
  draw(
    h('header.bar', null, h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back'))),
    h('h1', null, 'Coming up'),
    h('p.lead', null, 'Renewals and dates that are near, in all your spaces.'),
    rows.length > 0 ? h('div.card', null, rows) : h('div.empty', null, h('strong', null, 'Nothing is coming up'), 'Dates appear here as they get near.'));
}

/// The last column of a wide window when nothing is open in it.
function drawNothingOpen() {
  const space = currentSpace();
  draw(h('div.nothing', null, h('span.glyph', null, icon('drawer', 30)),
    h('strong', null, space.items > 0 ? 'Choose something from the list' : `Nothing in ${space.name} yet`),
    h('span', null, space.items > 0 ? 'It opens here.' : 'Add an insurance policy, a login, a passport number or a note.'),
    h('button.btn.primary', { onclick: () => pickType(space) }, icon('plus', 20), 'Add')));
}

/// Open an item. On a wide window, moving from one to the next does not
/// pile up steps for the back button.
function openItem(space, item) {
  go('item', { space, item }, isWide() && history.state?.screen === 'item');
}

// What was typed in the search box, kept while the list is drawn again.
let finding = { space: '', text: '' };
// Which kind of item the list is narrowed to, for as long as the app is open.
let sifting = { space: '', type: 'all' };
const MANY = 6;
const KIND_NAMES = [['login', 'Logins'], ['policy', 'Policies'], ['subscription', 'Subscriptions'], ['identity', 'IDs'], ['note', 'Notes']];
const KIND_ONE = { Logins: 'login', Policies: 'policy', Subscriptions: 'subscription', IDs: 'ID', Notes: 'note' };
const categoryKey = (it) => (it.category || '').trim().toLowerCase();
/// The categories in a list of items, in letter order, each with its
/// items; what has no category comes last, under a name of its own.
function categoriesOf(items) {
  const found = new Map();
  for (const it of items) {
    const key = categoryKey(it);
    if (!found.has(key)) found.set(key, { key, name: key === '' ? 'No category' : it.category.trim(), items: [] });
    found.get(key).items.push(it);
  }
  return [...found.values()].sort((x, y) => (x.key === '') - (y.key === '') || x.name.localeCompare(y.name, undefined, { sensitivity: 'base' }));
}
const ORDERS = [['az', 'A to Z'], ['due', 'Due soonest'], ['changed', 'Recently changed']];
const ORDER_SHORT = { az: 'A to Z', due: 'Due', changed: 'Changed' };
const byTitle = (x, y) => x.title.localeCompare(y.title, undefined, { sensitivity: 'base', numeric: true });
/// The letter an item is filed under: its first, without any accent, or #
/// for one that starts with a figure or a mark.
function letterOf(title) {
  const first = title.trim().normalize('NFD').charAt(0).toUpperCase();
  return first >= 'A' && first <= 'Z' ? first : '#';
}

/// The letters down the right edge of a long list. Pressing one goes to
/// it; a finger drawn down the rail goes through them, with the letter
/// shown large beside it. The one being read is marked as the list moves.
function letterRail(rows) {
  const rail = h('nav.rail', { 'aria-label': 'Jump to a letter', hidden: true });
  const bubble = h('div.rail-letter', { hidden: true, 'aria-hidden': 'true' });
  let groups = [];
  const stuck = () => (isWide() ? listPane.getBoundingClientRect().top : 0) + 4;
  const place = () => {
    if (rail.hidden) return;
    const box = (isWide() ? listPane : app).getBoundingClientRect();
    rail.style.left = `${Math.round(Math.min(box.right, innerWidth) - rail.offsetWidth - 2)}px`;
    bubble.style.left = `${Math.round(Math.min(box.right, innerWidth) - rail.offsetWidth - 62)}px`;
  };
  const mark = () => {
    if (!rail.isConnected) return stop();
    if (rail.hidden) return;
    // It waits until the letters have come up level with it, so that it
    // never lies over what is above the list.
    rail.classList.toggle('wait', groups.length > 0 && groups[0].head.getBoundingClientRect().top > rail.getBoundingClientRect().bottom);
    let current = groups[0];
    for (const group of groups) if (group.head.getBoundingClientRect().top <= stuck() + 8) current = group;
    // Near the end the list cannot move far enough to bring a late letter
    // to the top. The one that was asked for is still the one marked,
    // until the list is moved again.
    if (chosen && groups.includes(chosen) && Math.abs(where() - chosenAt) < 2) current = chosen; else chosen = null;
    for (const group of groups) group.button.setAttribute('aria-current', String(group === current));
  };
  let chosen = null;
  let chosenAt = 0;
  const where = () => (isWide() ? listPane.scrollTop : window.scrollY);
  const jump = (group) => {
    const top = group.head.getBoundingClientRect().top - stuck();
    if (isWide()) listPane.scrollTop += top; else window.scrollBy(0, top);
    chosen = group;
    chosenAt = where();
    mark();
  };
  // A finger drawn along the rail: whichever letter it is level with.
  const under = (e) => {
    const box = rail.getBoundingClientRect();
    const at = Math.floor(((e.clientY - box.top) / box.height) * groups.length);
    return groups[Math.min(groups.length - 1, Math.max(0, at))];
  };
  let drawing = false;
  const scrub = (e) => {
    const group = under(e);
    if (!group) return;
    jump(group);
    bubble.textContent = group.letter;
    bubble.style.top = `${Math.round(group.button.getBoundingClientRect().top - 14)}px`;
    bubble.hidden = false;
  };
  rail.addEventListener('pointerdown', (e) => { drawing = true; try { rail.setPointerCapture(e.pointerId); } catch { /* not a real finger */ } scrub(e); });
  rail.addEventListener('pointermove', (e) => { if (drawing) scrub(e); });
  const lift = () => { drawing = false; bubble.hidden = true; };
  rail.addEventListener('pointerup', lift);
  rail.addEventListener('pointercancel', lift);
  const onScroll = () => mark();
  const stop = () => {
    window.removeEventListener('scroll', onScroll);
    listPane.removeEventListener('scroll', onScroll);
    window.removeEventListener('resize', place);
    bubble.remove();
  };
  window.addEventListener('scroll', onScroll, { passive: true });
  listPane.addEventListener('scroll', onScroll, { passive: true });
  window.addEventListener('resize', place);
  return {
    rail,
    show(letters) {
      groups = letters;
      rail.hidden = groups.length === 0;
      rows.classList.toggle('railed', !rail.hidden);
      // Keyboard and switch users press a letter; the pointer does the same through the rail itself.
      rail.replaceChildren(...groups.map((group) => {
        group.button = h('button', { type: 'button', 'aria-label': `Go to ${group.letter === '#' ? 'figures' : group.letter}`, onclick: () => jump(group) }, group.letter);
        return group.button;
      }));
      if (!bubble.isConnected) document.body.append(bubble);
      // Placed once it is on the page and has a size.
      requestAnimationFrame(() => { place(); mark(); });
    },
  };
}


async function showHome(state = {}) {
  const space = currentSpace();
  const list = await call('space', { space: space.id, today: today() });

  const shared = space.devices > 1;
  const items = count(list.items.length, 'item');
  const where = !shared ? 'only on this device'
    : space.people === 1 ? `on your ${space.devices} devices`
    : `${count(space.people, 'person', 'people')}, ${space.devices} devices`;

  const hero = h('header.hero.over', null,
    h('div.tabs-line', null,
      h('div.tabs', null,
        overview.spaces.map((s) => h('button.tab', {
          'aria-pressed': String(s.id === space.id),
          onclick: () => { localStorage.setItem('space', s.id); motion = 'fade'; render(); },
        }, s.name, s.id !== space.id && dueIn(s.id) && h('span.dot'))),
        h('button.tab.add', { 'aria-label': 'New space', title: 'New space', onclick: addSpace }, icon('plus', 20))),
      h('button.icon-btn', { 'aria-label': backupDue() ? 'Top Drawer on this device: the backup needs attention' : 'Top Drawer on this device', title: 'This device', onclick: deviceMenu },
        icon('menu'), backupDue() && h('span.dot')),
      h('button.icon-btn', { 'aria-label': 'Lock', title: 'Lock', onclick: lock }, icon('lock'))),
    h('div.hero-line', null,
      h('div.grow', null,
        h('h1', null, space.name),
        shared
          ? h('button.where', { onclick: () => go('members', { space: space.id }) }, `${items} · ${where}`)
          : h('p.where', null, `${items} · ${where}`)),
      h('button.icon-btn', { 'aria-label': `More for ${space.name}`, onclick: () => spaceMenu(space) }, icon('more'))));

  const notices = [
    overview.joining && h('button.nudge', { onclick: () => go('join') }, glyph('people'),
      h('span.text', null, h('strong', null, 'Joining a space'),
        h('span', null, overview.joining.from ? `Waiting for the file from ${overview.joining.from.person}.` : 'Not finished yet.')),
      h('span.go', null, 'Continue')),
    overview.moving && h('button.nudge', { onclick: () => go('move') }, glyph('device'),
      h('span.text', null, h('strong', null, 'Moving from another device'),
        h('span', null, overview.moving.scanned ? 'Waiting for the file from the old device.' : 'Not finished yet.')),
      h('span.go', null, 'Continue')),
    overview.moved && h('button.nudge.warn', { onclick: () => go('move') }, glyph('device'),
      h('span.text', null, h('strong', null, `This device was moved to ${overview.moved.device}`),
        h('span', null, 'Once the new device has everything, clear this one.')),
      h('span.go', null, 'Finish')),
    // A device with nothing on it yet may be taking over from another.
    !overview.moving && !overview.moved && !overview.joining && overview.spaces.length === 1 && !shared && list.items.length === 0
      && h('button.nudge', { onclick: () => go('move') }, glyph('device'),
        h('span.text', null, h('strong', null, 'Had Top Drawer on another device?'),
          h('span', null, 'Bring everything across from it in one go.')),
        h('span.go', null, 'Move')),
    !space.member && h('div.nudge.warn', null,
      h('span.text', null, h('strong', null, 'This device was removed from this space'),
        h('span', null, 'It keeps what it already had. Nothing new will arrive, and changes made here go nowhere.'))),
  ];
  if (offerReminders) {
    const answered = () => { localStorage.setItem('reminders-asked', '1'); offerReminders = false; strip.remove(); };
    const strip = h('div.nudge', null, glyph('policy'),
      h('div.text', null, h('strong', null, 'Remind you when Top Drawer is shut?'),
        h('span', null, 'Your phone will ask if Top Drawer may show notifications. '),
        h('button.link', { onclick: answered }, 'Not now')),
      h('button.go', { onclick: () => { answered(); platform('reminders_allowed', { ask: true }).catch(() => {}); } }, 'Turn on'));
    notices.push(strip);
  }
  const found = await arrival();
  arrivedShown = found?.name || '';
  if (found) {
    notices.push(h('div.nudge', null, glyph('receive'),
      h('div.text', null, h('strong', null, 'A file has arrived'),
        h('span', null, `${found.name}, ${ago(found.at)}. `),
        h('button.link', { onclick: () => { seenFile(found.name); render(); } }, 'Not this one')),
      h('button.go', { onclick: () => openArrival(found.name) }, 'Open')));
  }
  // Backup belongs to the device, not the space, so it is not repeated in
  // every space: a wide window shows it in the first column, a phone marks
  // ☰. Only "nothing is backed up at all" is said here, on a phone.
  const due = backupDue();
  if (due && !overview.backup.made && !isWide()) {
    notices.push(h('button.nudge', { onclick: () => go('backup') }, glyph('drawer'),
      h('span.text', null, h('strong', null, 'Nothing here is backed up'),
        h('span', null, 'If this device is lost, what is only on it is lost too.')),
      h('span.go', null, 'Set up')));
  }
  // Only when there is something to send. Opening a file is under ☰ (or in
  // the first column), and a file with nothing new can still be sent from ⋯.
  const sync = shared && space.member && space.to_send > 0 && h('div.nudge', null, glyph('send'),
    h('div.text', null,
      h('strong', null, `${count(space.to_send, 'change')} to send`),
      // Who is still to get them: a device that never sends a file back
      // stays here, and this says which.
      h('span', null, space.waiting.length === 1
        ? `${space.waiting[0]} does not have ${space.to_send === 1 ? 'it' : 'them'} yet.`
        : `${space.waiting.length} devices do not have ${space.to_send === 1 ? 'it' : 'them'} yet.`)),
    h('button.go', { onclick: () => sendChanges(space) }, 'Send'));

  // Only what is in this space. What is due elsewhere is in the first
  // column of a wide window; a phone marks the other space's tab and says
  // here how many there are.
  const mine = overview.coming_up.filter((c) => c.space === space.id);
  const elsewhere = isWide() ? [] : overview.spaces.filter((s) => s.id !== space.id && dueIn(s.id));
  // A file is owed just to say what has arrived here.
  const owed = shared && space.member && space.owes && space.to_send === 0 && h('div.nudge', null, glyph('send'),
    h('div.text', null,
      h('strong', null, 'Send a file back'),
      h('span', null, `This device has taken in ${count(space.owes.files, 'file')} without sending one. The others cannot tell it is up to date until it does.`)),
    h('button.go.plain', { onclick: () => sendChanges(space) }, 'Send'));

  const coming = mine.length + elsewhere.length > 0 && h('section.section', null,
    h('h2', null, 'Coming up'),
    mine.length > 0 && h('div.cards', null, mine.map((c) => h('button.due-card', {
      onclick: () => openItem(c.space, c.id),
    }, h(`span.big.${c.due.level}`, null, dueShort(c.due.days)),
      h('span.title', null, c.title),
      h('span.sub', null, showDate(c.due.date))))),
    elsewhere.map((s) => {
      const n = overview.coming_up.filter((c) => c.space === s.id).length;
      return h('button.link.more-in', { onclick: () => { localStorage.setItem('space', s.id); motion = 'fade'; render(); } },
        `${n}${mine.length > 0 ? ' more' : ''} in ${s.name}`);
    }));

  const subs = list.subscriptions;
  const paying = subs.counted.length + subs.missed.length > 0 && h('button.nudge', { onclick: () => subscriptionsSheet(space, subs) }, glyph('subscription'),
    h('span.text', null, h('strong', null, 'Subscriptions'),
      h('span', null, subs.totals.length > 0
        ? subs.totals.map((t) => `${t.monthly} a month`).join(' and ') + (subs.missed.length > 0 ? `, with ${subs.missed.length} not counted` : '')
        : 'No costs to add up yet')),
    h('span.chev', null, icon('next', 20)));

  // Pinned items have a list of their own above the rest.
  const rows = h('div.lists');
  // The kinds and the order are there whenever there is anything to list,
  // always the same ones, so that nobody has to work out when they appear.
  const tools = list.items.length > 0;
  if (sifting.space !== space.id) sifting = { space: space.id, type: 'all', view: 'items', category: null };
  // Categories as the household has named them. The same word in another
  // case is the same category; the first spelling met is the one shown.
  const cats = categoriesOf(list.items);
  const sorted = cats.some((c) => c.key !== '');
  if (!sorted) { sifting.view = 'items'; sifting.category = null; }
  if (sifting.category !== null && !cats.some((c) => c.key === sifting.category)) sifting.category = null;
  let order = tools ? (localStorage.getItem('order') || 'az') : 'az';
  if (!ORDERS.some(([value]) => value === order)) order = 'az';
  const rail = letterRail(rows);
  const drawRows = () => {
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    // The grid of categories, until something is typed: a search looks
    // through everything, whichever view it was started from.
    const grid = sifting.view === 'categories' && words.length === 0;
    const within = sifting.view === 'items' ? sifting.category : null;
    const inCategory = list.items.filter((it) => within === null || categoryKey(it) === within);
    // Kinds and categories are two separate ways in: inside a category
    // there are no kinds to pick.
    if (within !== null) sifting.type = 'all';
    const kind = sifting.type;
    chips.hidden = within !== null;
    for (const chip of chips.children) chip.setAttribute('aria-pressed', String(chip.dataset.kind === kind));
    cards.hidden = !grid;
    rows.hidden = grid;
    if (sift) sift.hidden = grid;
    picked.hidden = grid || within === null;
    if (within !== null) pickedName.textContent = cats.find((c) => c.key === within).name;
    if (grid) {
      if (coming) coming.hidden = true;
      drawCards();
      rail.show([]);
      return;
    }
    const shown = inCategory.filter((it) => {
      const text = `${it.title} ${it.summary || ''} ${it.category || ''}`.toLowerCase();
      return (kind === 'all' || it.type === kind) && words.every((w) => text.includes(w));
    });
    if (order === 'due') shown.sort((x, y) => (x.due ? x.due.days : Infinity) - (y.due ? y.due.days : Infinity) || byTitle(x, y));
    else if (order === 'changed') shown.sort((x, y) => y.changed - x.changed || byTitle(x, y));
    else shown.sort((x, y) => letterOf(x.title).localeCompare(letterOf(y.title)) || byTitle(x, y));
    const card = (items) => h('div.card', null, items.map((it) => h('button.row', {
      'aria-current': String(it.id === state.item),
      onclick: () => openItem(space.id, it.id),
    }, glyph(it.type),
      h('span.text', null, h('div.title', null, it.title), it.summary && h('div.sub', null, it.summary)),
      it.conflict ? h('span.tag.clash', null, 'Check') : it.due && it.due.level !== 'none' && dueTag(it.due, true),
      h('span.chev', null, icon('next', 20)))));
    const pinned = shown.filter((it) => it.pinned);
    const rest = shown.filter((it) => !it.pinned);
    // What is coming up gives way as soon as the list is being narrowed,
    // searched or reordered, so that what was asked for is at the top.
    const plain = words.length === 0 && kind === 'all' && order === 'az' && within === null;
    if (coming) coming.hidden = !plain;
    const lettered = order === 'az' && rest.length >= MANY;
    const letters = [];
    const listed = [];
    if (lettered) {
      for (const it of rest) {
        const letter = letterOf(it.title);
        if (letters[letters.length - 1]?.letter !== letter) letters.push({ letter, items: [] });
        letters[letters.length - 1].items.push(it);
      }
      for (const group of letters) {
        group.head = h('h2.letter', null, group.letter);
        listed.push(group.head, card(group.items));
      }
    } else if (rest.length > 0) {
      listed.push(h('h2', null, list.items.some((it) => it.pinned) ? 'Everything else' : coming && plain ? 'Everything' : `In ${space.name}`), card(rest));
    }
    rows.replaceChildren(
      ...(pinned.length > 0 ? [h('h2', null, 'Pinned'), card(pinned)] : []),
      ...listed);
    if (shown.length === 0) rows.append(h('div.card', null, h('div.empty', null,
      words.length === 0 && kind !== 'all' ? `No ${KIND_NAMES.find(([type]) => type === kind)[1].toLowerCase().replace('ids', 'IDs')} in ${space.name}.` : 'Nothing matches.')));
    rail.show(letters);
  };

  const search = h('input', {
    type: 'search', placeholder: `Search ${space.name}`, 'aria-label': `Search ${space.name}`,
    value: finding.space === space.id ? finding.text : '',
    oninput: () => { finding = { space: space.id, text: search.value }; drawRows(); },
  });

  // One row under the search: what kind to show, and in what order.
  const chips = h('div.chips', { role: 'group', 'aria-label': 'Show' },
    [['all', 'All'], ...KIND_NAMES].map(([type, label]) => h('button.chip', {
      type: 'button', 'data-kind': type, 'aria-pressed': String(sifting.type === type),
      onclick: () => { sifting.type = type; drawRows(); },
    }, label)));

  // The space by category: a card for each, and one for what has none.
  const cards = h('div.cat-grid', { hidden: true });
  const drawCards = () => cards.replaceChildren(...cats.map((c) => {
    const kinds = KIND_NAMES.map(([type, label]) => [c.items.filter((it) => it.type === type).length, label])
      .filter(([n]) => n > 0).map(([n, label]) => `${n} ${n === 1 ? KIND_ONE[label] : label.toLowerCase()}`).join(', ');
    const due = c.items.some((it) => it.due && (it.due.level === 'soon' || it.due.level === 'late'));
    return h('button.cat', { type: 'button', onclick: () => { sifting.view = 'items'; sifting.category = c.key; sifting.type = 'all'; setView(); drawRows(); window.scrollTo(0, 0); listPane.scrollTop = 0; } },
      h('span.cat-top', null,
        h('span.glyph', { 'aria-hidden': 'true' }, c.key === '' ? icon('more', 22) : h('span.initial', null, c.name.charAt(0).toUpperCase())),
        due && h('span.tag.soon', null, 'Due soon')),
      h('span.cat-count', null, count(c.items.length, 'item')),
      h('span.cat-name', null, c.name),
      h('span.cat-sub', null, kinds));
  }));
  // Shown above the list while it is narrowed to one category.
  const pickedName = h('strong');
  const picked = h('div.picked', { hidden: true }, h('span', null, 'Category: ', pickedName),
    h('button.link', { type: 'button', onclick: () => { sifting.category = null; drawRows(); } }, 'Show all'));
  // Items or Categories, at the end of the search. Only once something
  // has been given a category.
  const view = (name, label) => h('button', { type: 'button', 'aria-pressed': 'false', 'data-view': name,
    onclick: () => { sifting.view = name; if (name === 'categories') sifting.category = null; setView(); drawRows(); } }, label);
  const views = sorted && h('div.views', { role: 'group', 'aria-label': 'View' }, view('items', 'Items'), view('categories', 'Categories'));
  const setView = () => { if (views) for (const b of views.children) b.setAttribute('aria-pressed', String(b.dataset.view === sifting.view)); };
  setView();
  const find = h('div.find', null, h('label', null, icon('search', 20), search), views);
  // One step back within the list, for the phone's back button: out of a
  // category to the categories, and from those to the items.
  homeBack = () => {
    if (!rows.isConnected) return false;
    if (sifting.view === 'items' && sifting.category !== null) { sifting.category = null; sifting.view = 'categories'; }
    else if (sifting.view === 'categories') sifting.view = 'items';
    else return false;
    setView();
    drawRows();
    return true;
  };

  // The order: a small button that says which it is, with the phone's own
  // list of choices behind it.
  const said = h('span', { 'aria-hidden': 'true' }, ORDER_SHORT[order]);
  const sorter = h('select', { 'aria-label': 'Sort', onchange: () => { order = sorter.value; said.textContent = ORDER_SHORT[order]; localStorage.setItem('order', order); drawRows(); } },
    ORDERS.map(([value, label]) => h('option', { value, selected: value === order }, label)));
  const sift = tools && h('div.sift', null, chips, h('label.sorter', null, icon('sort', 18), said, sorter));

  let body;
  if (list.items.length === 0) {
    body = h('div.empty', null,
      h('strong', null, `Nothing in ${space.name} yet`),
      'Add an insurance policy, a login, a passport number or a note.');
  } else {
    drawRows();
    body = [picked, cards, rows, rail.rail];
  }
  const old = list.old.length > 0 && h('button.link.center.old', { onclick: () => oldSheet(space, list.old) }, `Old (${list.old.length})`);

  if (isWide()) {
    fill(listPane,
      h('header.list-top', null,
        h('div.grow', null,
          h('h1', null, space.name),
          shared
            ? h('button.link.small', { onclick: () => go('members', { space: space.id }) }, `${items} · ${where}`)
            : h('p.soft.small', null, `${items} · ${where}`)),
        h('button.icon-btn', { 'aria-label': `More for ${space.name}`, onclick: () => spaceMenu(space) }, icon('more')),
        h('button.btn.primary.add', { title: 'Add (Ctrl+N)', onclick: () => pickType(space) }, icon('plus', 20), 'Add')),
      find,
      sift,
      notices, sync, owed, coming, paying,
      h('section.section', null, body),
      old);
    return;
  }

  draw(
    hero,
    find,
    sift,
    notices,
    sync,
    owed,
    coming,
    paying,
    h('section.section', null, body),
    old,
    h('button.fab', { 'aria-label': `Add to ${space.name}`, title: 'Add', onclick: () => pickType(space) }, icon('plus', 28)));
  app.classList.add('has-fab');
}

/// What the subscriptions in a space come to, and which were left out.
function subscriptionsSheet(space, subs) {
  const open = (it) => { closeSheet(); go('item', { space: space.id, item: it.id }); };
  sheet('Subscriptions',
    subs.totals.map((t) => h('div.total', null,
      h('div', null, h('strong', null, t.monthly), h('span', null, 'a month')),
      h('div', null, h('strong', null, t.yearly), h('span', null, 'a year')))),
    subs.counted.length > 0 && h('div.card', null, subs.counted.map((it) => h('button.row', { onclick: () => open(it) },
      h('span.text', null, h('div.title', null, it.title), h('div.sub', null, it.cost)),
      h('span.amount', null, it.monthly),
      h('span.chev', null, icon('next', 20))))),
    subs.counted.length > 0 && h('p.soft.small', null, 'The figure on the right is what each comes to a month. Ones you have stopped are left out.'),
    subs.missed.length > 0 && [
      h('h3', null, 'Not counted'),
      h('div.card', null, subs.missed.map((it) => h('button.row', { onclick: () => open(it) },
        h('span.text', null, h('div.title', null, it.title), h('div.sub', null, `${it.why}.`)),
        h('span.chev', null, icon('next', 20))))),
      h('p.soft.small', null, 'Open one and set its cost as just an amount, and say whether it is paid every month or every year.'),
    ],
    h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
}

/// Things that were closed: no longer needed, or replaced.
function oldSheet(space, old) {
  sheet('Old',
    h('p.soft.small', null, `No longer needed, or replaced. They stay here in case you want them again.`),
    h('div.card', null, old.map((it) => h('button.row', { onclick: () => go('item', { space: space.id, item: it.id }) }, glyph(it.type),
      h('span.text', null, h('div.title', null, it.title),
        h('div.sub', null, `Closed ${showDate(it.closed.date)}`)),
      h('span.chev', null, icon('next', 20))))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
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
    // Show the new space, not whatever was open in the old one.
    if (history.state?.screen && history.state.screen !== 'home') history.pushState({ screen: 'home' }, '');
  });
}

function addSpace() {
  sheet('New space',
    h('div.card', null,
      h('button.row', { onclick: newSpace }, glyph('drawer'),
        h('span.text', null, h('div.title', null, 'Start a new space'),
          h('div.sub.wrap', null, 'Yours alone until you let someone in.'))),
      h('button.row', { onclick: () => go('join') }, glyph('people'),
        h('span.text', null, h('div.title', null, 'Join a space'),
          h('div.sub.wrap', null, 'One that somebody else, or another device of yours, already has.')))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
}

function spaceMenu(space) {
  sheet(space.name,
    h('div.card', null,
      space.member && h('button.row', { onclick: () => go('admit', { space: space.id }) }, glyph('plus'),
        h('span.text', null, h('div.title', null, 'Add a person or device'),
          h('div.sub.wrap', null, 'They will see everything in this space.'))),
      h('button.row', { onclick: () => go('members', { space: space.id }) }, glyph('people'),
        h('span.text', null, h('div.title', null, 'People and devices'))),
      space.member && space.devices > 1 && h('button.row', { onclick: () => { closeSheet(); sendChanges(space); } }, glyph('send'),
        h('span.text', null, h('div.title', null, 'Send a file'),
          h('div.sub.wrap', null, space.to_send > 0
            ? `${count(space.to_send, 'change')} the others do not have yet.`
            : space.unconfirmed > 0
              ? `Nothing new since your last file. ${space.waiting.join(', ')} ${space.waiting.length === 1 ? 'has' : 'have'} not sent one back yet, so send again if that file went astray.`
              : 'Nothing new, but it tells the others this device is up to date.'))),
      h('button.row', {
        onclick: () => nameSheet('Rename space', space.name, 'Save', (name) => call('rename_space', { space: space.id, name })),
      }, glyph('note'),
        h('span.text', null, h('div.title', null, 'Rename'),
          h('div.sub.wrap', null, 'The name is yours alone. Others can call the space what they like.'))),
      overview.spaces.length > 1 && h('button.row', { onclick: () => forgetSpace(space) }, glyph('other'),
        h('span.text', null, h('div.title', null, 'Take off this device'),
          h('div.sub.wrap', null, 'Removes this device’s copy of the space.')))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
}

/// Things that belong to the whole device, not to one space.
function deviceMenu() {
  const b = backupState();
  sheet('This device',
    h('div.card', null,
      h('button.row', { onclick: () => go('backup') }, glyph('drawer'),
        h('span.text', null, h('div.title', null, 'Backup'),
          h('div.sub.wrap', null, overview.backup.words ? b.title : 'One file with everything on this device, in case it is lost.')),
        backupDue() && h('span.tag.soon', null, backupDue())),
      h('button.row', { onclick: () => { closeSheet(); openFile(); } }, glyph('receive'),
        h('span.text', null, h('div.title', null, 'Open a file'),
          h('div.sub.wrap', null, 'One that someone sent you, or a backup.'))),
      h('button.row', { onclick: bringIn }, glyph('plus'),
        h('span.text', null, h('div.title', null, 'Import'),
          h('div.sub.wrap', null, 'Passwords and more from 1Password, a browser, or another password app.'))),
      h('button.row', { onclick: takeOut }, glyph('send'),
        h('span.text', null, h('div.title', null, 'Export'),
          h('div.sub.wrap', null, 'A file another password app can read.'))),
      h('button.row', { onclick: () => go('move') }, glyph('device'),
        h('span.text', null, h('div.title', null, 'Move to a new device'),
          h('div.sub.wrap', null, overview.moved ? `Moved to ${overview.moved.device}. Not finished yet.`
            : overview.moving ? 'Not finished yet.'
            : 'A new phone or computer takes over from an old one, with everything on it.'))),
      !deviceLock && h('button.row', { onclick: changePassphrase }, glyph('login'),
        h('span.text', null, h('div.title', null, 'Change passphrase'),
          h('div.sub.wrap', null, 'The one you type to unlock Top Drawer on this device.'))),
      h('button.row', { onclick: lock }, glyph('lock'),
        h('span.text', null, h('div.title', null, 'Lock'))),
      h('button.row', { onclick: about }, glyph('note'),
        h('span.text', null, h('div.title', null, 'About Top Drawer')))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
  // On a wide window, show in the first column that this is what is open.
  layer.dataset.menu = 'device';
  setSolo();
  if (isWide()) drawSide(history.state || {});
}

// The few addresses the app knows. They are shown in full, so it is plain
// where a button leads; the app hands the address to the browser and
// connects to nothing itself.
const LINKS = {
  coffee: 'buymeacoffee.com/tinpotnick',
  guide: 'github.com/tinpotnick/topdrawer/blob/main/GUIDE.md',
  project: 'github.com/tinpotnick/topdrawer',
};
async function openLink(which) {
  try {
    if (tauri) await platform('open_link', { which });
    else window.open(`https://${LINKS[which]}`, '_blank', 'noopener');
  } catch (err) {
    toast(String(err));
  }
}

/// Who made this, where the guide is, and one way to say thanks. Nothing
/// anywhere else in the app asks for anything.
async function about() {
  let version = '';
  try { version = tauri ? (await platform('about')).version : ''; } catch { version = ''; }
  const link = (which, title) => h('button.row', { onclick: () => openLink(which) }, glyph(which === 'guide' ? 'note' : 'drawer'),
    h('span.text', null, h('div.title', null, title), h('div.sub.wrap', null, LINKS[which])));
  sheet('About Top Drawer',
    h('p.soft', null, version ? `Version ${version}. ` : '', 'Free, with nothing to pay and nothing to sign up for. Anyone may read how it is made.'),
    h('div.card', null,
      link('guide', 'The guide'),
      link('project', 'How it is made')),
    h('h3', null, 'Saying thanks'),
    h('p.soft', null, 'Top Drawer is made in spare time. If it is useful to your household, you can buy me a coffee. It opens in your browser at ', h('strong', null, LINKS.coffee), '.'),
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Close'),
      h('button.btn.primary', { type: 'button', onclick: () => openLink('coffee') }, 'Buy me a coffee')));
}

/// A new passphrase for this device. Everything stored here is locked
/// again under a new key at the same time.
function changePassphrase() {
  const secret = (label, autocomplete) => input(label, { type: 'password', autocomplete, required: true });
  const [currentField, current] = secret('The passphrase you use now', 'current-password');
  const [freshField, fresh] = secret('New passphrase', 'new-password');
  const [againField, again] = secret('New passphrase again', 'new-password');
  const errorLine = h('p.error');
  const form = h('form', null, currentField, freshField, againField, errorLine,
    h('p.soft.small', null, 'At least 8 characters. If you forget it, nobody can recover it and what is on this device is lost, so a backup is worth having first.'),
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.primary', { type: 'submit' }, 'Change it')));
  submit(form, errorLine, async () => {
    if (fresh.value !== again.value) throw 'The two new passphrases are not the same.';
    await call('change_passphrase', { current: current.value, new: fresh.value });
    closeSheet();
    toast('Passphrase changed');
  });
  sheet('Change passphrase', form);
}

function forgetSpace(space) {
  const message = space.devices > 1 && space.member
    ? `Everything in ${space.name} goes from this device. The other devices keep theirs, and still count this one as in the space until someone removes it under “People and devices”.`
    : space.member
      ? `${space.name} is on this device alone. Everything in it will be gone for good, unless you have a backup.`
      : `This device was removed from ${space.name}. Its old copy goes from this device.`;
  confirmSheet(`Take ${space.name} off this device?`, message, 'Take it off', async () => {
    await call('forget_space', { space: space.id });
    localStorage.removeItem('space');
    render();
  });
}

// ---- files between devices -------------------------------------------------

/// Draw the space's list again after something about it has changed,
/// without disturbing what is open beside it (a half-filled form, say).
async function refreshList() {
  overview = await call('overview', { today: today() });
  const state = history.state?.screen ? history.state : { screen: 'home' };
  if (isWide()) {
    drawSide(state);
    await showHome(state);
  } else if (state.screen === 'home') {
    await render();
  }
}

async function sendChanges(space) {
  try {
    const file = await call('send', { space: space.id });
    const said = await sendFile(`sync-${stamp()}.topdrawer`, file.data);
    // The strip that asked for this has done its job.
    await refreshList();
    if (said) {
      sheet('Now send the file',
        h('p', null, said),
        fileActions(),
        h('p.soft.small', null, copyFile
          ? `Copy the file, then paste it into a message to the others in ${space.name}, or into a shared folder. Only their devices can open it.`
          : `Send it to the others in ${space.name} any way you like: a message, an email, a shared folder. Only their devices can open it.`),
        h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
    }
  } catch (err) {
    toast(String(err));
  }
}

function whoFrom(by) {
  return by ? (by.you ? 'this device' : `${by.person} (${by.device})`) : 'someone';
}

/// Choose a file and open it.
async function openFile() {
  try {
    const data = await pickFile();
    if (data) await takeIn(data);
  } catch (err) {
    sheet('That file could not be opened', h('p', null, String(err)), h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
  }
}

/// A file the app was opened with, from a message or a file manager. It
/// waits until the store is unlocked.
let inboxDue = true;
// The platform hands a file over once. It is held here until it has been
// taken in or refused, so that a lock falling in between cannot lose it.
let heldFile = null;
const NOT_TAKEN = {
  unreadable: 'The phone would not let Top Drawer read that file. Save the file to this device first, then use “Open the file” here and choose it.',
  empty: 'That file has nothing in it. Ask for it to be sent again.',
  large: 'That file is too large for Top Drawer to open.',
};
async function checkInbox() {
  if (!tauri || !overview || unlocking || !inboxDue) return;
  inboxDue = false;
  try {
    if (!heldFile) {
      const taken = await platform('take_file');
      // Opened with the app, but the phone could not hand it over. Said
      // here, so that opening a file never ends with nothing on screen.
      if (taken.problem) throw NOT_TAKEN[taken.problem] || NOT_TAKEN.unreadable;
      heldFile = taken.data || null;
    }
    if (!heldFile) return;
    // Locked meanwhile: it waits for the unlock, which draws the screen
    // again and comes back here.
    if (!overview || unlocking) { inboxDue = true; return; }
    // Taking a file in redraws the screen. Something half typed comes first.
    if (unsaved()) {
      inboxDue = true;
      toast('The file will be opened when you have finished here.');
      return;
    }
    await takeIn(heldFile);
    heldFile = null;
  } catch (err) {
    if (String(err).includes('Top Drawer is locked')) { inboxDue = true; return; }
    heldFile = null;
    sheet('That file could not be opened', h('p', null, String(err)), h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
  }
}

/// Open a file from another device, or a backup, and say what it did.
async function takeIn(data, fromDownloads = null) {
  const got = await call('open_file', { data });
  if (got.kind === 'backup') {
    restoring = { data };
    return go('restore', {}, history.state?.screen === 'restore');
  }
  localStorage.setItem('space', got.space);
  history.replaceState({ screen: 'home' }, '');
  await render();
  if (got.kind === 'move') {
    const shared = got.spaces.filter((s) => s.shared);
    sheet('Everything is here',
      h('p', null, `This device has taken over from ${got.from.device}: ${got.spaces.map((s) => s.name).join(', ')}.`),
      got.already.length > 0 && h('p.small', null, `Already on this device, and left as it was: ${got.already.join(', ')}.`),
      shared.length > 0 && h('p', null, `One more step. The others in ${shared.map((s) => s.name).join(' and ')} do not know about this device yet. Send them a file from ${shared.length === 1 ? 'that space' : 'each of those spaces'}, and they will.`),
      h('p.soft.small', null, `Then, on ${got.from.device}, choose “Clear this device”.`),
      binButton(fromDownloads),
      shared.length === 1 && h('button.btn.primary.wide', { onclick: () => { closeSheet(); sendChanges(overview.spaces.find((s) => s.id === shared[0].id)); } }, icon('send', 18), 'Send a file now'),
      h(`button.btn.wide${shared.length === 1 ? '.quiet' : '.primary'}`, { onclick: closeSheet }, shared.length === 1 ? 'Later' : 'Done'));
    return;
  }
  if (got.kind === 'welcome') {
    const space = overview.spaces.find((s) => s.id === got.space);
    sheet(`You are in`,
      h('p', null, `This device now has the space ${got.from.person} shares. It is called “${got.name}” here; you can rename it.`),
      h('p.soft.small', null, `One more step: ${got.from.person} cannot read what you add until a file from this device reaches them.`),
      h('button.btn.primary.wide', { onclick: () => { closeSheet(); sendChanges(space); } }, icon('send', 18), 'Send a file back'),
      binButton(fromDownloads),
      h('button.btn.wide.quiet', { onclick: closeSheet }, 'Later'));
    return;
  }
  const lines = [
    got.changes > 0 ? `${count(got.changes, 'change')} from ${whoFrom(got.from)}.`
      : got.first ? `The first file from ${whoFrom(got.from)}. From now on this device can read what it sends.`
      : `Nothing new from ${whoFrom(got.from)}.`,
    ...got.removed.map((r) => (r.you ? 'This device has been removed from the space.' : `${r.person} (${r.device}) has been removed from the space.`)),
    got.waiting > 0 && `${count(got.waiting, 'change')} cannot be used until an earlier file arrives.`,
    got.files > 0 && `${count(got.files, 'attached file')} came with it.`,
    got.files_missing > 0 && `${count(got.files_missing, 'attached file')} ${got.files_missing === 1 ? 'is' : 'are'} still to come. Send a file back, and the next one from ${whoFrom(got.from)} will bring ${got.files_missing === 1 ? 'it' : 'them'}.`,
  ];
  const space = overview.spaces.find((s) => s.id === got.space);
  const reply = space && space.member && space.devices > 1 && (got.changes > 0 || got.files_missing > 0);
  // What it touched, by name. A long list is cut short.
  const SHOWN = 8;
  const touched = got.items || [];
  const WHAT = { added: 'New', changed: 'Changed', deleted: 'Deleted' };
  const list = touched.length > 0 && h('div.card.touched', null, touched.slice(0, SHOWN).map((it) => {
    const text = h('span.text', null, h('div.title', null, it.title), h('div.sub', null, WHAT[it.what]));
    return it.what === 'deleted' ? h('div.row', null, text)
      : h('button.row', { onclick: () => { closeSheet(); go('item', { space: got.space, item: it.id }); } }, text, h('span.chev', null, icon('next', 20)));
  }));
  sheet(`File opened: ${got.name}`, lines.filter(Boolean).map((l) => h('p', null, l)),
    list, touched.length > SHOWN && h('p.soft.small', null, `And ${touched.length - SHOWN} more.`),
    binButton(fromDownloads),
    h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'),
    reply && h('button.btn.wide.quiet', { onclick: () => { closeSheet(); sendChanges(space); } }, 'Send a file back, so they know it arrived'));
}

// ---- backup, and getting it back (SPEC.md §8) -------------------------------

// Held only while their screens are open, and never in the history.
let newWords = null;   // { words, qr } just made, not yet in use
let paper = null;      // { words, qr } for the emergency sheet
let restoring = null;  // { data, words, found }

function plainBar(title) {
  return h('header.bar.no-print', null,
    h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back')),
    title && h('span.title.grow', null, title));
}

function wordList(words) {
  return h('ol.words', null, words.split(' ').map((w) => h('li', null, w)));
}

function wordsEntry(action, work) {
  const [field, words] = input('Recovery words', { long: true, placeholder: 'five words, with spaces between', autocapitalize: 'off', autocomplete: 'off', spellcheck: false });
  const errorLine = h('p.error');
  const form = h('form', null, field, errorLine, h('button.btn.primary.wide', { type: 'submit' }, action));
  submit(form, errorLine, () => work(words.value));
  return form;
}

/// Whether the backup wants attention: something is on this device alone,
/// and there is no backup or it has fallen well behind. Gives a short label.
function backupDue() {
  const b = overview.backup;
  const atRisk = overview.spaces.some((s) => s.devices === 1 && s.items > 0);
  if (!atRisk) return null;
  if (!b.made) return 'Not set up';
  return b.behind >= 10 ? `${b.behind} behind` : null;
}

function backupState() {
  const b = overview.backup;
  if (!b.made) return { title: 'No backup yet', line: 'If this device is lost or broken, a backup is how you get everything back.' };
  const where = b.where ? ` · ${b.where}` : '';
  return {
    title: b.behind === 0 ? 'Backup is up to date' : `Backup is ${count(b.behind, 'change')} behind`,
    line: `Last made ${showDate(new Date(b.made).toISOString().slice(0, 10))}${where}`,
  };
}

async function showBackup() {
  const b = overview.backup;
  if (!b.words) {
    draw(plainBar(),
      h('h1', null, 'Backup'),
      h('p.lead', null, 'A backup is one file with everything on this device in it. Keep it anywhere: a memory stick, an email to yourself, a friend.'),
      h('div.flow', null,
        h('p', null, 'The file is locked with five words that Top Drawer picks for you. Nobody can open it without them, and neither can you. You write them down once and keep the paper somewhere safe.'),
        h('button.btn.primary.wide', { onclick: () => go('words') }, 'Get my recovery words'),
        h('button.btn.wide.quiet', { onclick: () => go('restore') }, 'I have a backup to bring back')));
    return;
  }

  const state = backupState();
  const shared = overview.spaces.filter((s) => s.member && s.devices > 1);
  const alone = overview.spaces.filter((s) => s.devices === 1);
  const kept = [];
  for (const s of shared) for (const k of await call('kept', { space: s.id })) kept.push({ ...k, holder: s });

  const keep = (holder) => confirmSheet(`Keep a copy with the others in ${holder.name}?`,
    `A locked copy of ${alone.map((s) => s.name).join(' and ')} goes to their devices with your next file. They can see that it is there and how big it is, but cannot open it. If this device is lost, ask one of them to hand it back.`,
    'Keep a copy', async () => { await call('keep', { space: holder.id }); toast('It goes with your next file'); render(); });
  keep.label = 'Keep a copy';

  const handBack = async (k) => {
    try {
      const file = await call('kept_file', { space: k.holder.id, of: k.of, by: k.by_id });
      const said = await sendFile(`backup-${stamp()}.topdrawer`, file.data);
      if (said) toast(said);
    } catch (err) { toast(String(err)); }
  };

  draw(plainBar(),
    h('h1', null, 'Backup'),
    h(`div.nudge${b.made && b.behind === 0 ? '' : '.warn'}`, null, glyph('drawer'),
      h('div.text', null, h('strong', null, state.title), h('span', null, state.line)),
      h('button.go', { onclick: makeBackup }, 'Make one')),
    h('section.section', null,
      h('h2', null, 'Your recovery words'),
      h('div.card', null,
        h('button.row', { onclick: () => go('paper') }, glyph('note'),
          h('span.text', null, h('div.title', null, 'Emergency sheet'),
            h('div.sub.wrap', null, 'One page to keep with the passports: the words, and where the backup is.'))),
        h('button.row', { onclick: checkWords }, glyph('lock'),
          h('span.text', null, h('div.title', null, 'Check my words'),
            h('div.sub.wrap', null, 'Type them in to make sure what you wrote down is right.'))),
        h('button.row', { onclick: () => confirmSheet('Get new words?',
          'For when the paper is lost. Backups you make from now on will need the new words. The ones you have already made still need the old words, so make a new backup straight after.',
          'Get new words', async () => { go('words'); }) }, glyph('other'),
          h('span.text', null, h('div.title', null, 'Get new words'),
            h('div.sub.wrap', null, 'If the paper with your words is lost.'))))),
    (kept.length > 0 || (shared.length > 0 && alone.length > 0)) && h('section.section', null,
      h('h2', null, 'Copies kept by other people'),
      h('div.card', null,
        kept.map((k) => h('div.row', null, glyph('people'),
          h('span.text', null,
            h('div.title', null, k.mine ? `${k.label}, kept in ${k.holder.name}` : `${k.by.person}’s ${k.label}`),
            h('div.sub.wrap', null, k.mine
              ? (k.waiting > 0 ? 'Not there yet. It goes with your next file.' : `On ${count(k.held, 'other device')}`) + (k.made ? ` · made ${showDate(new Date(k.made).toISOString().slice(0, 10))}` : '')
              : `Kept here for them. This device cannot open it.`)),
          k.mine
            ? h('button.link.danger', { onclick: () => confirmSheet('Take this copy back?', 'It is removed from the other devices as they hear of it.', 'Take back',
                async () => { await call('withdraw', { space: k.holder.id, of: k.of }); render(); }) }, 'Take back')
            : h('button.link', { onclick: () => handBack(k) }, 'Hand back'))),
        alone.length > 0 && shared.map((s) => h('button.row', { onclick: () => keep(s) }, glyph('plus'),
          h('span.text', null, h('div.title', null, `Keep a copy with the others in ${s.name}`),
            h('div.sub.wrap', null, `Of ${alone.map((a) => a.name).join(' and ')}, which ${alone.length === 1 ? 'is' : 'are'} on this device alone.`)))))),
    h('section.section', null,
      h('h2', null, 'Getting things back'),
      h('div.card', null,
        h('button.row', { onclick: () => go('restore') }, glyph('receive'),
          h('span.text', null, h('div.title', null, 'Bring back from a backup'),
            h('div.sub.wrap', null, 'You need the backup file and the words it was made with.'))))));
}

function makeBackup() {
  const [field, where] = input('Where will you keep it?', { value: overview.backup.where || '', placeholder: 'The blue memory stick' });
  const errorLine = h('p.error');
  const form = h('form', null,
    h('p.soft', null, 'So that you, or whoever needs it, can find it again. This is only a note for you.'),
    field, errorLine,
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.primary', { type: 'submit' }, 'Make the backup')));
  submit(form, errorLine, async () => {
    const kept = await keepFile(`topdrawer-backup-${stamp()}.topdrawer`, () => call('backup', { where: where.value }));
    if (!kept) return;
    await render();
    sheet('Backup made',
      h('p', null, kept.said || 'Choose where to send it.'),
      fileActions(),
      h('p.soft.small', null, 'It is safe to keep anywhere. It opens only with your recovery words. The date is in its name: once this one is safely stored, older backup files can be deleted.'),
      h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
  });
  sheet('Make a backup', form);
}

function checkWords() {
  sheet('Check my words', wordsEntry('Check', async (words) => {
    await call('words_check', { words });
    sheet('Those are right', h('p', null, 'What you typed matches this device’s recovery words.'),
      h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
  }), h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
}

/// New words: shown once, then typed back before they are put to use.
async function showWords() {
  const top = (step) => flowTop('Recovery words', step, ['Write these down', 'Type them back']);
  if (!history.state.typed) {
    newWords = newWords || await call('words_new');
    drawFlow(top(0),
      h('p', null, 'On paper, in this order. They are shown only this once, and Top Drawer does not keep them.'),
      wordList(newWords.words),
      h('p', null, 'Anyone with these words and your backup file can read everything, so keep the paper as carefully as a passport.'),
      h('button.btn.primary.wide', { onclick: () => go('words', { typed: true }) }, 'I have written them down'));
    return;
  }
  if (!newWords) return go('backup', {}, true);
  drawFlow(top(1),
    h('p', null, 'From your paper, to be sure it can be read. Capitals do not matter.'),
    wordsEntry('Continue', async (typed) => {
      const tidy = (w) => w.trim().toLowerCase().split(/\s+/).join(' ');
      if (tidy(typed) !== newWords.words) throw 'That is not what was shown. Go back and check your paper against the screen.';
      await call('words_set', { words: newWords.words });
      paper = newWords;
      newWords = null;
      history.go(-2);
      toast('Your words are set. Now make a backup.');
    }));
}

/// A page to print: the words, and where the backup is kept.
async function showPaper() {
  if (!paper) {
    drawFlow([plainBar(), h('h1', null, 'Emergency sheet')],
      h('p', null, 'Top Drawer does not keep your words, so type them in to put them on the sheet.'),
      wordsEntry('Show the sheet', async (words) => {
        const checked = await call('words_check', { words });
        paper = { words: words.trim().toLowerCase().split(/\s+/).join(' '), qr: checked.qr };
        render();
      }));
    return;
  }
  const b = overview.backup;
  const canPrint = !phoneReminders && typeof window.print === 'function';
  draw(plainBar(),
    h('article.paper', null,
      h('h1', null, 'Top Drawer emergency sheet'),
      h('p', null, `For ${overview.person}. Written ${showDate(today())}.`),
      h('h2', null, 'Recovery words'),
      wordList(paper.words),
      qrCode(paper.qr, 'The recovery words as a code'),
      h('h2', null, 'Where the backup file is'),
      h('p.fill', null, b.where || ''),
      h('h2', null, 'To get everything back'),
      h('ol.plain', null,
        h('li', null, 'Put Top Drawer on a phone or computer and set it up.'),
        h('li', null, 'Press ☰ at the top, then Backup, then “I have a backup to bring back”.'),
        h('li', null, 'Open the backup file and type the five words above.')),
      h('p.small', null, 'Anyone with this sheet and the backup file can read everything in it. Keep the two apart.')),
    h('div.flow.no-print', null,
      canPrint
        ? h('button.btn.primary.wide', { onclick: () => window.print() }, 'Print')
        : h('p', null, 'Copy this onto paper by hand. A phone cannot print it from here.'),
      h('button.btn.wide.quiet', { onclick: () => history.back() }, 'Done')));
}

async function showRestore() {
  const top = (step) => flowTop('Bring back from a backup', step, ['Open the backup file', 'Type the words', 'Choose what to bring back']);
  if (!restoring) {
    drawFlow(top(0),
      h('p', null, 'It is a file called something like topdrawer-backup-2026-12-11.topdrawer, wherever you kept it.'),
      h('button.btn.primary.wide', { onclick: openFile }, icon('receive', 18), 'Open the file'));
    return;
  }
  if (!restoring.found) {
    drawFlow(top(1),
      h('p', null, 'The five recovery words this backup was made with, from your paper or your emergency sheet. This takes a moment.'),
      wordsEntry('Continue', async (words) => {
        restoring.found = await call('restore_read', { data: restoring.data, words });
        restoring.words = words;
        render();
      }));
    return;
  }
  const boxes = restoring.found.map((s) => {
    const box = h('input', { type: 'checkbox', checked: !s.here });
    return [s, box];
  });
  const errorLine = h('p.error');
  const form = h('form', null,
    h('div.card', null, boxes.map(([s, box]) => h('label.row.pick', null, box,
      h('span.text', null, h('div.title', null, s.name || 'A space'),
        h('div.sub.wrap', null, [`Backed up ${showDate(new Date(s.made).toISOString().slice(0, 10))}`,
          s.here && 'Already on this device'].filter(Boolean).join(' · ')))))),
    errorLine,
    h('button.btn.primary.wide', { type: 'submit' }, 'Bring back'));
  submit(form, errorLine, async () => {
    const spaces = boxes.filter(([, box]) => box.checked).map(([s]) => s.id);
    const made = await call('restore', { data: restoring.data, words: restoring.words, spaces });
    restoring = null;
    localStorage.setItem('space', made[0]);
    history.replaceState({ screen: 'home' }, '');
    await render();
    sheet('Brought back',
      h('p', null, `${count(made.length, 'space')} from the backup ${made.length === 1 ? 'is' : 'are'} on this device.`),
      h('p.soft.small', null, 'Anything that was shared is now on this device alone. To share it again, choose ⋯ then “Add a person or device”. If the other person still has the space, join theirs instead: it is more up to date than any backup.'),
      h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
  });
  drawFlow(top(2),
    h('p', null, 'Each comes back as a space of its own, with everything that was in it.'),
    form);
}

// ---- in from other apps, and out again (SPEC.md §16) ------------------------

function closeButton(label = 'Close') {
  return h('button.btn.wide.quiet', { onclick: closeSheet }, label);
}

function skippedList(skipped) {
  if (skipped.length === 0) return null;
  return h('details.skipped', null,
    h('summary', null, `${count(skipped.length, 'thing')} cannot come across`),
    h('ul', null, skipped.map((s) => h('li', null, h('strong', null, s.title), ` ${s.why}`))));
}

function bringIn() {
  sheet('Import from another app',
    h('p', null, 'In the other app, look for “Export”. Top Drawer reads:'),
    h('ul.plain-list', null,
      h('li', null, h('strong', null, 'Credential Exchange'), ' files, the shared standard'),
      h('li', null, h('strong', null, '1Password'), ' files ending .1pux'),
      h('li', null, h('strong', null, 'CSV'), ' lists of passwords, which browsers and most password apps can save')),
    h('p.soft.small', null, 'These files are not locked: anyone who gets one can read every password in it. Delete it as soon as you have brought it in.'),
    h('button.btn.primary.wide', { onclick: async () => {
      try {
        const data = await pickFile();
        if (data) await bringInFile(data);
      } catch (err) {
        sheet('That file could not be read', h('p', null, String(err)), closeButton());
      }
    } }, icon('receive', 18), 'Choose the file'),
    closeButton('Cancel'));
}

async function bringInFile(data) {
  const found = await call('import_read', { data });
  const from = found.from && found.from !== found.format ? `${found.from} (${found.format})` : found.format;
  if (found.count === 0) {
    sheet('Nothing to import', h('p', null, `That ${from} file has nothing in it that Top Drawer can take.`), skippedList(found.skipped), closeButton());
    return;
  }
  const here = currentSpace();
  const where = h('select', { 'aria-label': 'Space' },
    overview.spaces.filter((s) => s.member).map((s) => h('option', { value: s.id, selected: s.id === here.id }, s.name)));
  const errorLine = h('p.error');
  const form = h('form', null,
    h('p', null, `From ${from}:`),
    h('ul.plain-list', null, found.kinds.map((k) => h('li', null, h('strong', null, String(k.count)), ` ${k.label.toLowerCase()}${k.count === 1 ? '' : 's'}`))),
    skippedList(found.skipped),
    h('label.field', null, h('span', null, 'Put them in'), where),
    h('p.soft.small', null, 'Everyone in that space will see them.'),
    errorLine,
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.primary', { type: 'submit' }, `Import ${found.count}`)));
  submit(form, errorLine, async () => {
    const done = await call('import', { space: where.value, data });
    localStorage.setItem('space', where.value);
    history.replaceState({ screen: 'home' }, '');
    await render();
    sheet('Imported',
      h('p', null, [`${count(done.added, 'thing')} added.`, done.already > 0 && ` ${done.already} ${done.already === 1 ? 'was' : 'were'} already here.`]),
      skippedList(done.skipped),
      h('div.nudge.warn', null, h('div.text', null, h('strong', null, 'Now delete the file'),
        h('span', null, 'It is not locked. Delete it from your downloads, and from anywhere you sent it.'))),
      h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
  });
  sheet('Import these?', form);
}

function takeOut() {
  const here = currentSpace();
  const what = h('select', { 'aria-label': 'What' },
    h('option', { value: here.id }, `Everything in ${here.name}`),
    overview.spaces.length > 1 && h('option', { value: '' }, 'Everything on this device'));
  const kind = h('select', { 'aria-label': 'Kind of file' },
    h('option', { value: 'cxf' }, 'Credential Exchange: everything, for another password app'),
    h('option', { value: 'csv' }, 'CSV: logins only, which almost any app can read'));
  const errorLine = h('p.error');
  const form = h('form', null,
    h('p', null, 'Makes a file another app can read, so nothing you keep here is ever stuck here.'),
    h('label.field', null, h('span', null, 'What'), what),
    h('label.field', null, h('span', null, 'Kind of file'), kind),
    h('div.nudge.warn', null, h('div.text', null, h('strong', null, 'The file is not locked'),
      h('span', null, 'Anyone who gets it can read every password in it. Import it into the other app, then delete it. For a spare copy, use Backup instead.'))),
    errorLine,
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.danger', { type: 'submit' }, 'Make the file')));
  submit(form, errorLine, async () => {
    const ending = kind.value === 'csv' ? 'csv' : 'cxf.json';
    const kept = await keepFile(`topdrawer-${stamp()}.${ending}`, () => call('export', { space: what.value, format: kind.value }), true);
    if (!kept) return;
    const { file, said } = kept;
    sheet('File made',
      h('p', null, said || 'Choose where to send it.'),
      fileActions(),
      h('p', null, [`It holds ${count(file.count, 'thing')}.`,
        file.left > 0 && ` ${count(file.left, 'thing')} that ${file.left === 1 ? 'is' : 'are'} not a login could not go in a CSV file; use Credential Exchange for those.`]),
      h('p.soft.small', null, phoneReminders
        ? 'Top Drawer removes its own copy after ten minutes, so send it on now. Delete it wherever you sent it once the other app has it.'
        : 'Delete it once the other app has it.'),
      h('button.btn.primary.wide', { onclick: closeSheet }, 'Done'));
  });
  sheet('Export', form);
}

// ---- people and devices ----------------------------------------------------

async function showMembers({ space }) {
  const m = await call('members', { space });
  const removeDevice = (person, d) => confirmSheet(`Remove ${person.name}’s ${d.device}?`,
    'It keeps everything it already has, so change any passwords it could see. It gets nothing new once the other devices have heard, which happens as you send them files.',
    'Remove', async () => { await call('remove_device', { space, replica: d.id }); toast('Removed'); render(); });

  draw(
    h('header.bar', null,
      h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back'))),
    h('h1', null, 'People and devices'),
    h('p.lead', null, `Everyone here sees everything in ${m.name}.`),
    // How the keys that open the files pass between these devices, and
    // how the files are signed (SPEC.md §7.9). Nothing is said for a space on this device only.
    m.both_locks !== null && h('p.soft.small.locks', null, m.both_locks
      ? 'Files between these devices are locked and signed in two separate ways. Both would have to be broken to read one or to fake one.'
      : 'Files between these devices are locked and signed in one way for now. A second is added by itself once every device here has an up-to-date Top Drawer and files have passed each way.'),
    m.people.map((p) => h('section.section', null,
      h('h2', null, p.you ? `${p.name} (you)` : p.name),
      h('div.card', null, p.devices.map((d) => h('div.row', null, glyph('device'),
        h('span.text', null, h('div.title', null, d.device),
          h('div.sub.wrap', null, d.you ? 'This device'
            : [d.heard ? `Last heard from ${ago(d.heard)}` : 'Nothing heard from it yet',
               d.to_send > 0 && `${count(d.to_send, 'change')} to send`,
               // Only once it has been heard from: before that nothing is known.
               d.older && d.heard && 'Has an older Top Drawer'].filter(Boolean).join(' · '))),
        !d.you && m.member && h('button.link.danger', { onclick: () => removeDevice(p, d) }, 'Remove')))))),
    m.removed.length > 0 && h('section.section', null,
      h('h2', null, 'Removed'),
      h('div.card', null, m.removed.map((r) => h('div.row', null, glyph('device'),
        h('span.text', null, h('div.title', null, `${r.person}’s ${r.device}`),
          h('div.sub.wrap', null, `Removed ${ago(r.at)} by ${byline(r.by)}`)))))),
    m.member && h('footer.dock', null, h('button.btn.primary', { onclick: () => go('admit', { space }) }, icon('plus', 20), 'Add a person or device')));
}

/// A place to give a code. The camera comes later; until then it is pasted.
/// Read a QR code with the camera, or out of a picture. Gives its text, or
/// null if the person gave up. Pictures are looked at and dropped.
function scanCode(title = 'Scan the code') {
  return new Promise((resolve) => {
    let stream = null;
    let done = false;
    let busy = false;
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    const read = async (source, w, ht) => {
      const scale = Math.min(1, 1280 / Math.max(w, ht));
      canvas.width = Math.max(1, Math.round(w * scale));
      canvas.height = Math.max(1, Math.round(ht * scale));
      ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
      const px = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      const luma = new Uint8Array(canvas.width * canvas.height);
      for (let i = 0; i < luma.length; i++) luma[i] = (px[4 * i] * 77 + px[4 * i + 1] * 150 + px[4 * i + 2] * 29) >> 8;
      return call('read_code', { width: canvas.width, height: canvas.height, data: toB64(luma) });
    };
    const video = h('video.scan', { autoplay: true, muted: true, playsInline: true });
    const status = h('p.soft.small', null, 'Starting the camera.');
    const finish = (text) => {
      if (done) return;
      done = true;
      clearInterval(timer);
      if (stream) stream.getTracks().forEach((t) => t.stop());
      if (box.isConnected) closeSheet();
      resolve(text);
    };
    const picture = () => {
      const picker = h('input', { type: 'file', accept: 'image/*' });
      picker.addEventListener('change', async () => {
        const file = picker.files[0];
        if (!file) return;
        try {
          const image = await createImageBitmap(file);
          const text = await read(image, image.width, image.height);
          if (text) finish(text);
          else status.textContent = 'No code was found in that picture. Try one that is sharper or closer.';
        } catch {
          status.textContent = 'That picture could not be read.';
        }
      });
      picker.click();
    };
    const box = sheet(title, video, status,
      h('button.btn.wide', { onclick: picture }, 'Use a picture of the code'),
      h('button.btn.wide.quiet', { onclick: () => finish(null) }, 'Cancel'));
    // Also stops the camera if the sheet is closed some other way.
    const timer = setInterval(async () => {
      if (!box.isConnected) return finish(null);
      if (busy || !stream || !video.videoWidth) return;
      busy = true;
      try {
        const text = await read(video, video.videoWidth, video.videoHeight);
        if (text) finish(text);
      } catch { /* try the next picture */ }
      busy = false;
    }, 300);
    const noCamera = () => {
      video.remove();
      status.textContent = 'The camera cannot be used here. Use a picture of the code, such as a screenshot.';
    };
    if (!navigator.mediaDevices?.getUserMedia) return noCamera();
    // A sharp picture: a code with many small squares is not read from a
    // coarse one. A camera that cannot give this gives what it can.
    navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment', width: { ideal: 1920 }, height: { ideal: 1080 } }, audio: false }).then((s) => {
      if (done) return s.getTracks().forEach((t) => t.stop());
      stream = s;
      video.srcObject = s;
      status.textContent = 'Fill the picture with the code.';
    }, noCamera);
  });
}

/// A place to give a code: scanned, or pasted.
function codeEntry(label, action, onCode) {
  const [field, code] = input(label, { long: true, placeholder: 'Or paste the code here', autocapitalize: 'off', spellcheck: false });
  code.classList.add('code');
  const errorLine = h('p.error');
  const scan = h('button.btn.wide', { type: 'button', onclick: async () => {
    const text = await scanCode();
    if (!text) return;
    code.value = text;
    form.requestSubmit(form.querySelector('button[type=submit]'));
  } }, 'Scan with the camera');
  const form = h('form', null, scan, field, errorLine, h('button.btn.primary.wide', { type: 'submit' }, action));
  submit(form, errorLine, () => onCode(code.value.trim()));
  return form;
}

function copyCode(code) {
  return h('button.link.center', { onclick: () => copy(code) }, 'Copy the code instead');
}

/// The top of a screen of steps: where you are, and what this step is.
function flowTop(title, step, labels) {
  const at = Math.min(step, labels.length - 1);
  return [
    h('header.bar', null,
      h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back')),
      h('span.title.grow', null, title),
      h('span.count', null, `Step ${at + 1} of ${labels.length}`)),
    h('ol.steps', { 'aria-hidden': 'true' }, labels.map((_, i) => h(`li${i < step ? '.done' : i === step ? '.now' : ''}`))),
    h('h1', null, labels[at])];
}

// Letting a device in: scan its code, say whose it is, show ours, send the file.
let admitting = null;

async function showAdmit({ space }) {
  if (admitting?.space !== space) admitting = { space };
  const a = admitting;
  const name = spaceName(space);
  const top = (step) => flowTop('Add a person or device', step, ['Scan their code', 'Whose is it?', 'Show your code', 'Send the file']);

  if (!a.invite) {
    drawFlow(top(0),
      h('p', null, `Be in the same room. On the device you are adding, open Top Drawer, choose “+ New space”, then “Join a space”. It shows a code.`),
      codeEntry('Their code', 'Continue', async (code) => {
        a.read = await call('admit_read', { space, code });
        a.invite = code;
        a.person = a.read.people.find((p) => p.name === a.read.person)?.id || '';
        render();
      }));
    return;
  }

  if (!a.done) {
    const choices = [{ id: '', label: `Someone new: ${a.read.person}` },
      ...a.read.people.map((p) => ({ id: p.id, label: p.you ? 'Another device of mine' : `Another device of ${p.name}’s` }))];
    const errorLine = h('p.error');
    const form = h('form', null,
      h('div.card', null, choices.map((c) => h('label.row', null,
        h('input', { type: 'radio', name: 'person', value: c.id, checked: c.id === a.person }),
        h('span.text', null, h('div.title', null, c.label))))),
      h('p.soft.small', null, `It will get everything in ${name}, and everything added later.`),
      errorLine,
      h('button.btn.primary.wide', { type: 'submit' }, 'Let it in'));
    submit(form, errorLine, async () => {
      const person = new FormData(form).get('person');
      a.done = await call('admit', { space, code: a.invite, person: person || null });
      render();
    });
    drawFlow(top(1),
      h('div.item-head', null, glyph('device'),
        h('div', null, h('h1', null, a.read.device), h('p.soft.small', null, `Says it belongs to ${a.read.person}`))),
      a.read.already && h('p.small', null, 'This device has been let in before. Carrying on makes a fresh file for it.'),
      form);
    return;
  }

  const to = `${a.done.to.person}’s ${a.done.to.device}`;
  const send = async () => {
    try {
      a.said = await sendFile(`welcome-${stamp()}.topdrawer`, a.done.welcome);
      a.sent = true;
      render();
    } catch (err) {
      toast(String(err));
    }
  };
  drawFlow(top(a.sent ? 4 : 2),
    h('p', null, `Scan this with ${to}.`),
    qrCode(a.done.qr, 'This device’s code'),
    copyCode(a.done.code),
    h('p', null, 'Then send it the file, any way you like. Only that device can open it.'),
    h(`button.btn.wide${a.sent ? '' : '.primary'}`, { onclick: send }, icon('send', 18), a.sent ? 'Send the file again' : 'Send the file'),
    a.sent && a.said && h('p.small', null, a.said),
    a.sent && a.said && fileActions(),
    a.sent && h('button.btn.primary.wide', { onclick: () => { admitting = null; history.back(); } }, 'Done'),
    h('p.soft.small', null, `When ${a.done.to.person} sends a file back, open it here. Until then you cannot read what that device adds.`));
}

// Joining: show our code, scan theirs, open the file they send.
async function showJoin() {
  const j = overview.joining || await call('join_start');
  const cancel = h('button.btn.wide.quiet', { onclick: () => confirmSheet('Stop joining?', 'The code shown here stops working. You can start again at any time.', 'Stop',
    async () => { await call('join_cancel'); history.back(); }) }, 'Stop joining');
  const top = (step) => flowTop('Join a space', step, ['Show your code', 'Scan their code', 'Open the file']);

  if (!j.from && !history.state.scan) {
    drawFlow(top(0),
      h('p', null, 'Be in the same room as someone who has the space. On their device they choose ⋯ then “Add a person or device”, and scan this.'),
      qrCode(j.qr, 'This device’s joining code'),
      copyCode(j.code),
      h('button.btn.primary.wide', { onclick: () => go('join', { scan: true }) }, 'They have scanned it'),
      cancel);
    return;
  }
  if (!j.from) {
    drawFlow(top(1),
      h('p', null, 'Their device now shows a code of its own. Scan it, so this device knows whose file to trust.'),
      codeEntry('Their code', 'Continue', async (code) => {
        await call('join_card', { code });
        history.replaceState({ screen: 'join' }, '');
        render();
      }),
      cancel);
    return;
  }
  drawFlow(top(2),
    h('div.item-head', null, glyph('device'),
      h('div', null, h('h1', null, `${j.from.person}’s ${j.from.device}`), h('p.soft.small', null, 'will send a file to this device'))),
    h('p', null, 'When it arrives, open it here. It works only on this device, and only once.'),
    h('button.btn.primary.wide', { onclick: openFile }, icon('receive', 18), 'Open the file'),
    h('button.btn.wide', { onclick: async () => { await call('join_start', { fresh: true }); render(); } }, 'Start again with a new code'),
    cancel);
}

// ---- moving to a new device (SPEC.md §7.8) ----------------------------------

// On the old device, while the steps are under way. The file is held only
// while this screen is open.
let movingOut = null;

async function showMove(state) {
  const bar = (title) => h('header.bar', null,
    h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back')),
    h('span.title.grow', null, title));

  // The new device: show our code, scan theirs, open the file.
  if (overview.moving) {
    const m = overview.moving;
    const top = (step) => flowTop('Move to this device', step, ['Show this code', 'Scan the old device’s code', 'Open the file']);
    const cancel = h('button.btn.wide.quiet', { onclick: () => confirmSheet('Stop the move?', 'The code shown here stops working. Nothing has changed on the old device. You can start again at any time.', 'Stop',
      async () => { await call('move_cancel'); go('home', {}, true); }) }, 'Stop the move');
    if (!m.scanned && !state.scan) {
      drawFlow(top(0),
        h('p', null, 'Have the old device beside you. On it, open Top Drawer, press ☰ (or “This device”), then “Move to a new device”, and choose “This is the old device”. Scan this with it.'),
        qrCode(m.qr, 'This device’s code'),
        copyCode(m.code),
        h('button.btn.primary.wide', { onclick: () => go('move', { scan: true }) }, 'The old device has scanned it'),
        cancel);
      return;
    }
    if (!m.scanned) {
      drawFlow(top(1),
        h('p', null, 'The old device now shows a code of its own. Scan it, so this device knows which file to trust.'),
        codeEntry('The old device’s code', 'Continue', async (code) => {
          await call('move_check', { code });
          history.replaceState({ screen: 'move' }, '');
          render();
        }),
        cancel);
      return;
    }
    drawFlow(top(2),
      h('p', null, 'The old device has made one file with everything in it. Send it to this device any way you like, then open it here. It works only on this device.'),
      h('button.btn.primary.wide', { onclick: openFile }, icon('receive', 18), 'Open the file'),
      h('button.btn.wide', { onclick: async () => { await call('move_start', { fresh: true }); history.replaceState({ screen: 'move' }, ''); render(); } }, 'Start again with a new code'),
      cancel);
    return;
  }

  // The old device: scan their code, check what goes, show ours and send.
  if (state.from) {
    if (!movingOut) movingOut = {};
    const m = movingOut;
    const top = (step) => flowTop('Move to a new device', step, ['Scan the new device’s code', 'Check what goes', 'Show this code', 'Send the file']);
    if (!m.read) {
      drawFlow(top(0),
        h('p', null, 'Have the new device beside you. On it, set up Top Drawer, press ☰ (or “This device”), then “Move to a new device”, and choose “This is the new device”. It shows a code.'),
        codeEntry('The new device’s code', 'Continue', async (code) => {
          m.read = await call('move_read', { code });
          m.invite = code;
          render();
        }));
      return;
    }
    if (!m.done) {
      const errorLine = h('p.error');
      const move = h('button.btn.primary.wide', { onclick: async () => {
        move.disabled = true;
        try { m.done = await call('move_make', { code: m.invite }); render(); } catch (err) { errorLine.textContent = String(err); move.disabled = false; }
      } }, `Move everything to ${m.read.device}`);
      drawFlow(top(1),
        h('div.item-head', null, glyph('device'),
          h('div', null, h('h1', null, m.read.device), h('p.soft.small', null, `Says it belongs to ${m.read.person}`))),
        h('p', null, 'It will get everything on this device:'),
        h('div.card', null, m.read.spaces.map((sp) => h('div.row', null, glyph('drawer'),
          h('span.text', null, h('div.title', null, sp.name),
            h('div.sub.wrap', null, sp.shared ? 'Shared. It takes this device’s place with the others.' : 'On this device alone.'))))),
        m.read.left.length > 0 && h('p.small', null, `Not moved, because this device was removed from ${m.read.left.length === 1 ? 'it' : 'them'}: ${m.read.left.join(', ')}.`),
        h('p.soft.small', null, 'Only do this for a device that is yours. Afterwards this device is to be cleared.'),
        errorLine, move);
      return;
    }
    const send = async () => {
      try {
        m.said = await sendFile(`move-${stamp()}.topdrawer`, m.done.data);
        m.sent = true;
        render();
      } catch (err) {
        toast(String(err));
      }
    };
    drawFlow(top(m.sent ? 4 : 2),
      h('p', null, `Scan this with ${m.done.to.device}.`),
      qrCode(m.done.qr, 'This device’s code'),
      copyCode(m.done.code),
      h('p', null, 'Then send it the file, any way you like. Only that device can open it.'),
      h(`button.btn.wide${m.sent ? '' : '.primary'}`, { onclick: send }, icon('send', 18), m.sent ? 'Send the file again' : 'Send the file'),
      m.sent && m.said && h('p.small', null, m.said),
      m.sent && m.said && fileActions(),
      m.sent && h('button.btn.primary.wide', { onclick: () => { movingOut = null; go('move', {}, true); } }, 'Done'),
      h('p.soft.small', null, `When ${m.done.to.device} shows everything, come back here and clear this device.`));
    return;
  }

  // The old device, once the file has been made.
  if (overview.moved) {
    const to = overview.moved.device;
    const clear = () => confirmSheet('Clear this device?',
      `Everything Top Drawer keeps on this device is removed for good. Only do this once ${to} shows everything.`,
      'Clear this device', async () => {
        if (phoneReminders) await platform('set_reminders', { items: '[]' }).catch(() => {});
        await call('erase');
        localStorage.clear();
        remindersSet = '';
        history.replaceState({ screen: 'home' }, '');
        setTimeout(start);
      });
    const undo = () => confirmSheet('The move did not happen?',
      `Only if ${to} did not get everything. The file made for it stops working, and this device carries on as before.`,
      'Carry on with this device', async () => { await call('move_undo'); toast('This device carries on as before.'); render(); });
    draw(bar('Move to a new device'),
      h('h1', null, `Moved to ${to}`),
      h('p.lead', null, `The file for ${to} was made ${ago(overview.moved.at)}.`),
      h('p', null, `Open the file on ${to}. When it shows everything, clear this device: it is no longer needed, and the others will stop accepting what it sends.`),
      h('div.flow', null,
        h('button.btn.danger.wide', { onclick: clear }, 'Clear this device'),
        h('button.btn.wide', { onclick: () => go('move', { from: true }, true) }, 'Make the file again'),
        h('button.btn.wide.quiet', { onclick: undo }, 'The move did not happen')));
    return;
  }

  // Which end of the move is this?
  const errorLine = h('p.error');
  draw(bar('Move to a new device'),
    h('h1', null, 'Move to a new device'),
    h('p.lead', null, 'A new phone or computer takes over from an old one: every space, and your place in the ones you share. You need both devices with you.'),
    h('div.card', null,
      h('button.row', { onclick: () => go('move', { from: true }, true) }, glyph('send'),
        h('span.text', null, h('div.title', null, 'This is the old device'),
          h('div.sub.wrap', null, 'What is here goes to the new one.'))),
      h('button.row', { onclick: async () => {
        try { await call('move_start'); go('move', {}, true); } catch (err) { errorLine.textContent = String(err); }
      } }, glyph('receive'),
        h('span.text', null, h('div.title', null, 'This is the new device'),
          h('div.sub.wrap', null, 'What is on the old one comes here.')))),
    errorLine,
    h('p.soft.small', null, 'If the old device is lost or broken, this cannot be used. Join your shared spaces again from someone who has them, and bring back anything that was yours alone from a backup.'));
}

function pickType(space) {
  const choose = (t) => {
    const due = t.closing ? overview.coming_up.filter((c) => c.space === space.id) : [];
    if (due.length === 0) return go('edit', { space: space.id, type: t.name });
    sheet('Is this replacing one of these?',
      h('p.soft.small', null, 'If so, it is renewed in place and last time’s details are kept with it.'),
      h('div.card', null,
        due.map((c) => h('button.row', { onclick: () => go('renew', { space: space.id, item: c.id, fresh: true }) }, glyph(c.type),
          h('span.text', null, h('div.title', null, c.title), h('div.sub', null, dueText(c.due))))),
        h('button.row', { onclick: () => go('edit', { space: space.id, type: t.name }) }, glyph('plus'),
          h('span.text', null, h('div.title', null, 'No, it is new')))),
      h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
  };
  sheet(`Add to ${space.name}`,
    h('div.card', null, overview.templates.map((t) => h('button.row', { onclick: () => choose(t) },
      glyph(t.name), h('span.text', null, h('div.title', null, t.label))))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
}

// ---- one item --------------------------------------------------------------

function typeLabel(type) {
  return overview.templates.find((t) => t.name === type)?.label || 'Item';
}

function spaceName(id) {
  return overview.spaces.find((s) => s.id === id)?.name || '';
}

/// A verification code: the six digits for now, and how long they last. The
/// setup key itself never comes to the screen.
function codeRow(space, id, f) {
  const value = h('div.value.otp', null, '··· ···');
  const left = h('span.otp-left');
  let now = null;
  const fetchCode = async () => {
    try {
      now = await call('code', { space, item: id });
      now.until = Date.now() + now.left * 1000;
    } catch {
      now = null;
      value.textContent = 'This key does not work';
      clearInterval(timer);
    }
  };
  const show = () => {
    if (!now) return;
    const secs = Math.max(0, Math.ceil((now.until - Date.now()) / 1000));
    value.textContent = now.code.replace(/(\d{3})(?=\d)/g, '$1 ');
    left.textContent = `${secs}s`;
    left.classList.toggle('low', secs <= 5);
  };
  let fetching = false;
  const timer = setInterval(async () => {
    if (!value.isConnected) return clearInterval(timer);
    if (now && Date.now() >= now.until && !fetching) {
      fetching = true;
      await fetchCode();
      fetching = false;
    }
    show();
  }, 500);
  fetchCode().then(show);
  return h('div.value-row', null,
    h('div.text', null, h('div.label', null, f.label), h('div.otp-line', null, value, left)),
    h('button.icon-btn', { 'aria-label': `Copy ${f.label}`, onclick: async () => {
      await fetchCode();
      if (now) copy(now.code, true);
    } }, icon('copy', 20)));
}

async function showItem({ space, item: id }) {
  const item = await call('item', { space, item: id, today: today() });

  // The first date that counts down is shown large, above the rest.
  const dated = item.fields.find((f) => f.days !== null && f.days !== undefined);
  const rows = item.fields.filter((f) => f.name !== 'title' && f.name !== 'remind').map((f) => {
    if (f.kind === 'code') return codeRow(space, id, f);
    const value = h(`div.value${f.kind === 'secret' ? '.secret' : ''}`, null,
      f.kind === 'secret' ? '••••••••••' : shownValue(item.type, f));
    const reveal = () => call('reveal', { space, item: id, field: f.name });
    let shown = false;
    const eye = f.kind === 'secret' && h('button.icon-btn', { 'aria-label': `Show ${f.label}`, onclick: async () => {
      shown = !shown;
      value.textContent = shown ? await reveal() : '••••••••••';
      eye.replaceChildren(icon(shown ? 'eyeOff' : 'eye', 20));
      eye.setAttribute('aria-label', `${shown ? 'Hide' : 'Show'} ${f.label}`);
    } }, icon('eye', 20));
    const meta = [];
    if (f.conflicts > 0) meta.push(h('span.tag.clash', null, 'Edited on two devices'));
    if (f.edits > 1 || f.conflicts > 0) {
      meta.push(h('button.link', { onclick: () => showHistory(space, id, f) },
        f.conflicts > 0 ? 'Compare' : `Changed ${showTime(f.changed.at)} by ${byline(f.changed.by)}`));
    }
    return h('div.value-row', null,
      h('div.text', null, h('div.label', null, f.label), value, meta.length > 0 && h('div.meta', null, meta)),
      eye,
      // Only in the app itself, which can ask the device's browser.
      tauri && f.site && h('button.icon-btn', { 'aria-label': `Open ${f.label} in your browser`, onclick: async () => {
        try { await platform('open_site', { space, item: id, field: f.name }); } catch (err) { toast(String(err)); }
      } }, icon('open', 20)),
      h('button.icon-btn', { 'aria-label': `Copy ${f.label}`, onclick: async () => {
        copy(f.kind === 'secret' ? await reveal() : f.value, f.kind === 'secret');
      } }, icon('copy', 20)));
  });

  const others = overview.spaces.filter((s) => s.id !== space);
  const at = { space, item: id };
  const remove = () => confirmSheet(`Delete “${item.title}”?`,
    'It goes from every device in this space the next time they sync.', 'Delete',
    async () => { await call('delete_item', at); toast('Deleted'); history.back(); });
  const close = (why) => async () => {
    await call('close_item', { ...at, today: today(), why });
    closeSheet();
    toast('Moved to Old');
    history.back();
  };
  const stop = () => confirmSheet(`No longer need “${item.title}”?`,
    'It stops reminding you and moves to Old, where you can find it again.', 'No longer needed', close('stopped'));
  const keep = item.closing === 'keep';

  // Cancelling a subscription: how, with the sign-in to hand, then say it is done.
  const cancel = () => {
    const how = item.fields.find((f) => f.name === 'cancel');
    sheet(`Cancel ${item.title}`,
      how ? h('p', null, how.value) : h('p.soft', null, 'Nothing is written here about how to cancel it. The provider’s website or app usually has it under the account.'),
      item.account && accountCard(space, item.account),
      h('button.btn.primary.wide', { onclick: close('stopped') }, icon('check', 20), 'I have cancelled it'),
      h('button.btn.wide.quiet', { onclick: closeSheet }, 'Not yet'));
  };

  // "I have already added the new one": pick it, and this one closes.
  const replaced = async () => {
    const list = await call('space', { space, today: today() });
    const rest = list.items.filter((it) => it.id !== id);
    sheet('Which one replaced it?',
      rest.length === 0 && h('p.soft', null, 'There is nothing else in this space yet.'),
      h('div.card', null, rest.map((it) => h('button.row', { onclick: close('replaced') }, glyph(it.type),
        h('span.text', null, h('div.title', null, it.title), it.summary && h('div.sub', null, it.summary))))),
      h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
  };

  const menu = () => sheet(item.title,
    h('div.card', null,
      !item.closed && dated && h('button.row', { onclick: () => go('renew', at) }, glyph(keep ? 'check' : 'subscription'),
        h('span.text', null, h('div.title', null, keep ? 'Keep, and ask again later' : item.closing === 'renew' ? 'Renew' : 'Done, set the next date'))),
      !item.closed && h('button.row', { onclick: keep ? cancel : stop }, glyph('undo'),
        h('span.text', null, h('div.title', null, keep ? 'Cancel it' : 'No longer needed'))),
      !item.closed && h('button.row', { onclick: async () => {
        await call('pin_item', { ...at, pinned: !item.pinned });
        closeSheet();
        toast(item.pinned ? 'Unpinned' : 'Pinned to the top');
        render();
      } }, glyph('pin'),
        h('span.text', null, h('div.title', null, item.pinned ? 'Unpin' : 'Pin to the top'),
          h('div.sub', null, item.pinned ? 'It goes back among the rest.' : 'It stays first in the list, on every device in this space.'))),
      others.length > 0 && h('button.row', { onclick: () => moveSheet(space, item, others) }, glyph('move'),
        h('span.text', null, h('div.title', null, 'Move to another space'))),
      h('button.row', { onclick: remove }, glyph('bin'),
        h('span.text', null, h('div.title', null, 'Delete')))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));

  // A date that has come due is not finished until someone says so.
  const asking = item.due && item.due.level !== 'none';
  const answer = asking && (keep
    ? h('div.answer', null,
        h('p', null, h('strong', null, 'Still want this?')),
        h('div.actions', null,
          h('button.btn', { onclick: cancel }, 'Cancel it'),
          h('button.btn.primary', { onclick: () => go('renew', at) }, 'Keep')))
    : h('div.answer', null,
        h('button.btn.primary.wide', { onclick: () => go('renew', at) }, icon('check', 20), item.closing === 'renew' ? 'Renewed' : 'Done'),
        item.closing === 'renew' && h('button.link.center', { onclick: replaced }, 'I have already added the new one'),
        h('button.link.center', { onclick: stop }, 'No longer needed')));

  const linkable = item.type === 'policy' || item.type === 'subscription';
  const account = linkable && !item.closed && h('section.section', null,
    h('h2', null, 'Online account'),
    item.account
      ? [accountCard(space, item.account),
         h('div.pair', null,
           h('button.link', { onclick: () => go('item', { space, item: item.account.id }) }, `Open ${item.account.title}`),
           h('button.link.plain', { onclick: async () => { await call('save_item', { ...at, remove: ['account'] }); render(); } }, 'Take it off this'))]
      : h('div.pair', null,
          h('button.link', { onclick: () => addAccount(space, item) }, 'Add sign-in details'),
          h('button.link', { onclick: () => pickAccount(space, item) }, 'Use one already here')));

  const files = filesSection(space, id, item);

  const previous = item.previous.length > 0 && h('section.section', null,
    h('h2', null, keep ? 'Before' : 'Previous years'),
    h('div.card', null, item.previous.map((term) => h('div.write', null,
      term.fields.map((f) => h('div.past', null, h('span', null, f.label), h('span', null, f.kind === 'date' ? showDate(f.value) : f.value)))))));

  const usedBy = item.used_by.length > 0 && h('section.section', null,
    h('h2', null, 'Used by'),
    h('div.card', null, item.used_by.map((u) => h('button.row', { onclick: () => go('item', { space, item: u.id }) }, glyph('policy'),
      h('span.text', null, h('div.title', null, u.title), u.closed && h('div.sub', null, 'In Old')),
      h('span.chev', null, icon('next', 20))))));

  draw(
    h('header.hero', null,
      h('div.bar', null,
        h('button.icon-btn', { 'aria-label': 'Back', onclick: () => history.back() }, icon('back')),
        h('div.grow'),
        h('button.icon-btn', { 'aria-label': `More for ${item.title}`, onclick: menu }, icon('more'))),
      h('div.hero-item', null, glyph(item.type),
        h('div.grow', null, h('h1', null, item.title), h('p', null, `${typeLabel(item.type)} in ${spaceName(space)}`)))),
    item.closed && h('div.nudge.warn', null,
      h('div.text', null, h('strong', null, item.closed.why === 'replaced' ? 'Replaced' : 'No longer needed'),
        h('span', null, `Closed ${showDate(item.closed.date)}. It no longer reminds anyone.`)),
      h('button.go.plain', { onclick: async () => { await call('reopen_item', at); toast('Back in use'); render(); } }, 'Reopen')),
    dated && !item.closed && h(`div.nudge.still${asking ? '.' + item.due.level : ''}`, null,
      h(`span.big${item.due ? '.' + item.due.level : ''}`, null, dueShort(dated.days)),
      h('div.text', null, h('strong', null, dated.label), h('span', null, showDate(dated.value)))),
    answer,
    rows.length > 0 ? h('div.vals', null, rows) : h('div.empty.section', null, 'Nothing else recorded.'),
    account,
    files,
    usedBy,
    previous,
    h('footer.dock', null, h('button.btn.primary', { onclick: () => go('edit', at) }, icon('edit', 20), 'Edit')));
}

// ---- files attached to an item (SPEC.md §19) --------------------------------

const MAX_FILE_BYTES = 10 * 1024 * 1024;
// A picture larger than this, in bytes or on its longer side, is made
// smaller before it is attached: a page stays readable and the files that
// pass between devices stay small.
const SHRINK_OVER_BYTES = 1024 * 1024;
const LONGEST_SIDE = 2400;
const PICTURE_QUALITY = 0.85;

function showSize(bytes) {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/// Draw a picture no larger than `LONGEST_SIDE` and give it back as a JPEG.
function drawSmaller(source, width, height) {
  const scale = Math.min(1, LONGEST_SIDE / Math.max(width, height));
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const ctx = canvas.getContext('2d');
  // A see-through picture would otherwise come out black.
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
  return new Promise((resolve) => canvas.toBlob(resolve, 'image/jpeg', PICTURE_QUALITY));
}

/// A chosen file, ready to attach: a large picture is made smaller first.
async function readyFile(file) {
  let name = file.name || 'file';
  let blob = file;
  let was = null;
  if (['image/jpeg', 'image/png', 'image/webp'].includes(file.type)) {
    try {
      const picture = await createImageBitmap(file);
      if (file.size > SHRINK_OVER_BYTES || Math.max(picture.width, picture.height) > LONGEST_SIDE) {
        const smaller = await drawSmaller(picture, picture.width, picture.height);
        if (smaller && smaller.size < file.size) {
          was = file.size;
          blob = smaller;
          name = `${name.replace(/\.[^.]*$/, '')}.jpg`;
        }
      }
      picture.close?.();
    } catch { /* not a picture the device can read: attached as it is */ }
  }
  if (blob.size > MAX_FILE_BYTES) throw `That file is ${showSize(blob.size)}. The most Top Drawer will attach is 10 MB.`;
  return { name, mime: blob.type || file.type || 'application/octet-stream', bytes: new Uint8Array(await blob.arrayBuffer()), was };
}

async function attachFile(space, item, file) {
  const ready = await readyFile(file);
  await call('attach', { space, item, name: ready.name, mime: ready.mime, data: toB64(ready.bytes) });
  toast(ready.was ? `Attached. The picture was made smaller: ${showSize(ready.was)} to ${showSize(ready.bytes.length)}.` : 'Attached');
  render();
}

/// A picture as a canvas of its own size.
function asCanvas(source, width, height) {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(source, 0, 0, width, height);
  return canvas;
}

function chooseFile(accept) {
  return new Promise((resolve) => {
    const picker = h('input', { type: 'file', accept });
    picker.addEventListener('change', () => resolve(picker.files[0] || null));
    picker.addEventListener('cancel', () => resolve(null));
    picker.click();
  });
}

/// The camera to take pictures with, once it has been worked out.
let bestCamera = null;

/// Open the back camera. A phone with several may hand over a wide or a
/// zoom lens that has no light; the main one has, and is the better lens
/// for a page, so the one with a light is looked for and remembered.
async function openCamera() {
  const open = (which) => navigator.mediaDevices.getUserMedia({ video: { ...which, width: { ideal: 3840 }, height: { ideal: 2160 } }, audio: false });
  const close = (s) => s.getTracks().forEach((t) => t.stop());
  const idOf = (s) => s.getVideoTracks()[0]?.getSettings?.().deviceId;
  const hasLight = async (s) => {
    // Some phones only say so a moment after the camera starts.
    for (let tries = 0; tries < 4; tries++) {
      if (s.getVideoTracks()[0]?.getCapabilities?.().torch) return true;
      await new Promise((r) => setTimeout(r, 150));
    }
    return false;
  };
  if (bestCamera) {
    try { return await open({ deviceId: { exact: bestCamera } }); } catch { bestCamera = null; }
  }
  let stream = await open({ facingMode: 'environment' });
  const first = idOf(stream);
  if (!(await hasLight(stream))) {
    let others = [];
    try {
      others = (await navigator.mediaDevices.enumerateDevices())
        .filter((d) => d.kind === 'videoinput' && /back|rear|environment/i.test(d.label) && d.deviceId !== first)
        .sort((a, b) => a.label.localeCompare(b.label));
    } catch { /* then the first one will do */ }
    if (others.length) {
      // Only one camera can be open at a time.
      close(stream);
      stream = null;
      for (const d of others) {
        try {
          const tried = await open({ deviceId: { exact: d.deviceId } });
          if (await hasLight(tried)) { stream = tried; break; }
          close(tried);
        } catch { /* try the next */ }
      }
      if (!stream) stream = first ? await open({ deviceId: { exact: first } }) : await open({ facingMode: 'environment' });
    }
  }
  bestCamera = idOf(stream) || null;
  return stream;
}

/// Take a picture with the camera, without it going to the phone's
/// gallery. Laid out as a camera is: what it sees fills the screen, with
/// one round button to take the picture, the light on one side and the
/// device's own pictures on the other. The page is looked for in what the
/// camera sees and outlined as it moves (SPEC.md §19.1). Gives the
/// picture as a canvas, as large as the camera made it, or null if the
/// person gave up.
function camera(title, hint) {
  return new Promise((resolve) => {
    let stream = null;
    let done = false;
    const video = h('video.live', { autoplay: true, muted: true, playsInline: true });
    const status = h('p.camera-status', { role: 'status' }, 'Starting the camera.');
    const outline = document.createElementNS(SVG, 'svg');
    outline.setAttribute('class', 'crop-outline');
    outline.setAttribute('viewBox', '0 0 100 100');
    outline.setAttribute('preserveAspectRatio', 'none');
    const shape = document.createElementNS(SVG, 'polygon');
    outline.append(shape);
    const view = h('div.camera-view', null, h('div.live-frame', null, video, outline));

    // Several times a second: where is the page now? It paces itself: a
    // slow device looks less often, so that looking never takes more than
    // about a fifth of its time.
    let missed = 0;
    let looking = null;
    const look = () => {
      if (done) return;
      const began = performance.now();
      lookOnce();
      looking = setTimeout(look, Math.max(200, (performance.now() - began) * 4));
    };
    const lookOnce = () => {
      if (!video.videoWidth) return;
      const page = findPage(video, video.videoWidth, video.videoHeight);
      if (page) {
        missed = 0;
        shape.setAttribute('points', page.map((c) => `${(c.x / video.videoWidth) * 100},${(c.y / video.videoHeight) * 100}`).join(' '));
        status.textContent = 'Page found';
      } else if (++missed > 3) {
        // A few misses in a row, so the line does not flicker.
        shape.removeAttribute('points');
        status.textContent = hint;
      }
    };
    looking = setTimeout(look, 200);
    const finish = (picture) => {
      if (done) return;
      done = true;
      clearInterval(watch);
      clearTimeout(looking);
      if (stream) stream.getTracks().forEach((t) => t.stop());
      if (box.isConnected) closeSheet();
      resolve(picture);
    };
    const snap = h('button.shutter', { type: 'button', disabled: true, 'aria-label': 'Take the picture', onclick: () => {
      if (!video.videoWidth) return;
      finish(asCanvas(video, video.videoWidth, video.videoHeight));
    } });
    const pick = async () => {
      const file = await chooseFile('image/*');
      if (!file) return;
      try {
        const picture = await createImageBitmap(file);
        finish(asCanvas(picture, picture.width, picture.height));
      } catch {
        status.textContent = 'That is not a picture this device can read.';
      }
    };
    const choose = h('button.camera-side', { type: 'button', 'aria-label': 'Use a picture from this device', onclick: pick }, icon('picture', 26), h('span', null, 'Pictures'));
    // The device's own light, where it lets the app switch it: steady, so
    // that glare on a shiny page is seen before the picture is taken.
    let lit = false;
    const light = h('button.camera-side', { type: 'button', 'aria-label': 'Turn the light on', onclick: async () => {
      const track = stream?.getVideoTracks()[0];
      if (!track) return;
      try {
        await track.applyConstraints({ advanced: [{ torch: !lit }] });
        lit = !lit;
        light.classList.toggle('on', lit);
        light.setAttribute('aria-label', lit ? 'Turn the light off' : 'Turn the light on');
      } catch {
        light.classList.add('none');
      }
    } }, icon('light', 26), h('span', null, 'Light'));
    // Kept in its place when there is no light, so the round button stays
    // in the middle.
    light.classList.add('none');
    const offerLight = () => {
      if (done || !stream) return;
      if (stream.getVideoTracks()[0]?.getCapabilities?.().torch) light.classList.remove('none');
    };
    const bar = h('div.camera-bar', null, light, snap, choose);
    const box = over(h('div.camera', { role: 'dialog', 'aria-modal': isWide() ? null : 'true', 'aria-label': title, tabIndex: -1 },
      h('div.camera-top', null,
        h('button.icon-btn', { type: 'button', 'aria-label': 'Close the camera', onclick: () => finish(null) }, icon('close')),
        h('h2', null, title)),
      view, status, bar));
    // Also stops the camera if this is closed some other way.
    const watch = setInterval(() => { if (!box.isConnected) finish(null); }, 300);
    const noCamera = () => {
      clearTimeout(looking);
      view.replaceChildren(h('p', null, 'The camera cannot be used here. A picture already on this device can be used instead.'));
      status.textContent = '';
      bar.replaceChildren(h('button.btn.primary.wide', { type: 'button', onclick: pick }, 'Use a picture from this device'));
    };
    if (!navigator.mediaDevices?.getUserMedia) return noCamera();
    openCamera().then((s) => {
      if (done) return s.getTracks().forEach((t) => t.stop());
      stream = s;
      video.srcObject = s;
      status.textContent = hint;
      snap.disabled = false;
      // Some phones only say they have a light once the camera is running.
      offerLight();
      setTimeout(offerLight, 800);
    }, noCamera);
  });
}

const LOOKS = [['clear', 'White paper, dark ink'], ['grey', 'Black and white'], ['colour', 'As it was taken']];
const CORNER_NAMES = ['Top left', 'Top right', 'Bottom right', 'Bottom left'];
const SVG = 'http://www.w3.org/2000/svg';

/// One picture, checked before it is attached. Where a page was found in
/// it, the person checks the corners and how it should look; where none
/// was, it starts as a plain photo: all of it, as it was taken. Gives
/// { page: canvas, plain, more } where `plain` says it was left a photo and
/// `more` that another follows; 'again' to take it again; or null.
function adjustPage(picture, number) {
  return new Promise((resolve) => {
    let done = false;
    let found = true;
    let corners = [];
    const finish = (result) => {
      if (done) return;
      done = true;
      clearInterval(watch);
      if (box.isConnected) closeSheet();
      resolve(result);
    };

    const shown = h('canvas.crop-picture');
    const outline = document.createElementNS(SVG, 'svg');
    outline.setAttribute('class', 'crop-outline');
    outline.setAttribute('viewBox', '0 0 100 100');
    outline.setAttribute('preserveAspectRatio', 'none');
    const shape = document.createElementNS(SVG, 'polygon');
    outline.append(shape);
    const handles = CORNER_NAMES.map((name, i) => {
      const handle = h('button.corner', { type: 'button', 'aria-label': `${name} corner` });
      const moveTo = (x, y) => {
        corners[i] = { x: Math.min(picture.width, Math.max(0, x)), y: Math.min(picture.height, Math.max(0, y)) };
        place();
      };
      handle.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        handle.setPointerCapture(e.pointerId);
        handle.focus();
      });
      handle.addEventListener('pointermove', (e) => {
        if (!handle.hasPointerCapture(e.pointerId)) return;
        const frame = shown.getBoundingClientRect();
        moveTo(((e.clientX - frame.left) / frame.width) * picture.width, ((e.clientY - frame.top) / frame.height) * picture.height);
      });
      handle.addEventListener('pointerup', () => preview());
      handle.addEventListener('keydown', (e) => {
        const step = Math.max(picture.width, picture.height) / (e.shiftKey ? 20 : 100);
        const by = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
        if (!by) return;
        e.preventDefault();
        moveTo(corners[i].x + by[0], corners[i].y + by[1]);
        preview();
      });
      return handle;
    });
    const frame = h('div.crop', null, shown, outline, handles);
    const note = h('p.soft.small');
    const result = h('canvas.crop-result', { 'aria-label': 'How the page will look' });
    let chosen = false;
    const look = h('select', { 'aria-label': 'How it should look', onchange: () => { chosen = true; preview(); } },
      LOOKS.map(([value, text]) => h('option', { value }, text)));

    function place() {
      shape.setAttribute('points', corners.map((c) => `${(c.x / picture.width) * 100},${(c.y / picture.height) * 100}`).join(' '));
      handles.forEach((handle, i) => {
        handle.style.left = `${(corners[i].x / picture.width) * 100}%`;
        handle.style.top = `${(corners[i].y / picture.height) * 100}%`;
      });
    }
    const make = (longest) => clean(straighten(picture, picture.width, picture.height, corners, longest), look.value);
    // What it will look like is worked out from a small copy, so that
    // moving a corner is answered at once on a slow device too.
    let copy = null;
    let shrunk = 1;
    function preview() {
      const small = clean(straighten(copy, copy.width, copy.height, corners.map((c) => ({ x: c.x * shrunk, y: c.y * shrunk })), 640), look.value);
      result.width = small.width;
      result.height = small.height;
      result.getContext('2d').drawImage(small, 0, 0);
    }
    const whole = () => [{ x: 0, y: 0 }, { x: picture.width, y: 0 }, { x: picture.width, y: picture.height }, { x: 0, y: picture.height }];
    function load() {
      shown.width = picture.width;
      shown.height = picture.height;
      shown.getContext('2d').drawImage(picture, 0, 0);
      shrunk = Math.min(1, 1000 / Math.max(picture.width, picture.height));
      copy = asCanvas(picture, Math.max(1, Math.round(picture.width * shrunk)), Math.max(1, Math.round(picture.height * shrunk)));
      const page = findPage(picture, picture.width, picture.height);
      found = !!page;
      corners = page || whole();
      // No page: a photo of something else, most likely, so it is left alone.
      if (!chosen) look.value = found ? 'clear' : 'colour';
      note.textContent = found
        ? 'A page was found. Check the four corners sit on its corners, and drag any that do not.'
        : 'No page was found, so this is the whole picture as it was taken. If it is a page, drag the four corners onto its corners.';
      place();
      preview();
    }

    // Making the page takes a moment on a slow device: say so first, and
    // let that be drawn before the work starts.
    const working = h('p.working', { role: 'status' });
    const use = async (more) => {
      if (working.textContent) return;
      working.textContent = 'Working on the picture.';
      for (const b of box.querySelectorAll('button, select')) b.disabled = true;
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
      const all = whole();
      const plain = look.value === 'colour' && corners.every((c, i) => c.x === all[i].x && c.y === all[i].y);
      if (!done) finish({ page: make(LONGEST_SIDE), plain, more });
    };

    const box = sheet(number > 1 ? `Picture ${number}` : 'Check the picture',
      frame, note,
      h('div.pair', null,
        h('button.link', { type: 'button', onclick: () => { picture = turn(picture, picture.width, picture.height); load(); } }, 'Turn it round'),
        // Someone who wants all of it is not scanning a page.
        h('button.link', { type: 'button', onclick: () => { corners = whole(); if (!chosen) look.value = 'colour'; place(); preview(); } }, 'Use the whole picture')),
      h('label.field', null, h('span', null, 'How it should look'), look),
      result,
      working,
      h('button.btn.primary.wide', { onclick: () => use(false) }, icon('check', 20), number > 1 ? `Attach ${number} pictures` : 'Attach this picture'),
      h('button.btn.wide', { onclick: () => use(true) }, 'Add another'),
      h('button.btn.wide.quiet', { onclick: () => finish('again') }, 'Take it again'),
      h('button.btn.wide.quiet', { onclick: () => finish(null) }, 'Cancel'));
    const watch = setInterval(() => { if (!box.isConnected) finish(null); }, 300);
    load();
  });
}

/// Use the camera: a page is scanned, anything else is a photo, one or
/// several (SPEC.md §19.1). Gives a JPEG file for each, or null if the
/// person gave up.
async function useCamera() {
  const pages = [];
  for (;;) {
    const picture = await camera(pages.length ? `Picture ${pages.length + 1}` : 'Take a picture',
      'A page on something darker is outlined');
    if (!picture) {
      // Giving up on a later one keeps those already done.
      if (pages.length) break;
      return null;
    }
    const got = await adjustPage(picture, pages.length + 1);
    if (got === 'again') continue;
    if (!got) {
      if (pages.length) break;
      return null;
    }
    pages.push(got);
    if (!got.more) break;
  }
  const at = stamp();
  const files = [];
  toast(pages.length > 1 ? `Attaching ${pages.length} pictures.` : 'Attaching the picture.');
  for (const [i, { page, plain }] of pages.entries()) {
    const blob = await new Promise((r) => page.toBlob(r, 'image/jpeg', PICTURE_QUALITY));
    if (!blob) throw 'The picture could not be made.';
    const name = `${plain ? 'photo' : 'scan'}-${at}${pages.length > 1 ? `-${i + 1}` : ''}.jpg`;
    files.push(new File([blob], name, { type: 'image/jpeg' }));
  }
  return files;
}

/// The ways to bring a file in. Each file that comes is given to `take`.
function fileWays(take) {
  const using = (get) => async () => {
    try {
      const got = await get();
      for (const file of [].concat(got || [])) await take(file);
    } catch (err) {
      sheet('That could not be attached', h('p', null, String(err)), h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
    }
  };
  return h('div.pair', null,
    h('button.link', { type: 'button', onclick: using(useCamera) }, 'Use the camera'),
    h('button.link', { type: 'button', onclick: using(() => chooseFile()) }, 'Attach a file'));
}

/// A picture, filling the screen. Two fingers make it larger or smaller,
/// one finger moves it about, and a double tap goes in and back out. The
/// page itself does not zoom (SPEC.md §13.8), so this is done here.
const MOST = 6;
function showPicture(name, src, send) {
  const img = h('img.attached', { src, alt: name, draggable: false });
  const frame = h('div.zoom', { tabIndex: 0, role: 'group', 'aria-label': `${name}. Plus and minus make it larger and smaller, the arrows move it.` }, img);
  const smaller = h('button.camera-side', { type: 'button', 'aria-label': 'Make the picture smaller', onclick: () => zoomAt(scale / 1.5, 0, 0) }, h('span.sign', { 'aria-hidden': 'true' }, '\u2212'), 'Smaller');
  const larger = h('button.camera-side', { type: 'button', 'aria-label': 'Make the picture larger', onclick: () => zoomAt(scale * 1.5, 0, 0) }, h('span.sign', { 'aria-hidden': 'true' }, '+'), 'Larger');
  let scale = 1;
  let x = 0;
  let y = 0;
  // The picture may be moved until its edge meets the edge of the frame,
  // and no further, so that it cannot be lost off the side.
  const place = () => {
    const reachX = Math.max(0, (img.offsetWidth * scale - frame.clientWidth) / 2);
    const reachY = Math.max(0, (img.offsetHeight * scale - frame.clientHeight) / 2);
    x = Math.min(reachX, Math.max(-reachX, x));
    y = Math.min(reachY, Math.max(-reachY, y));
    img.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    frame.dataset.scale = scale.toFixed(2);
    frame.classList.toggle('in', scale > 1);
    smaller.disabled = scale <= 1;
    larger.disabled = scale >= MOST;
  };
  // Change the size, keeping still the point under the fingers. The point
  // is measured from the middle of the frame.
  const zoomAt = (to, px, py) => {
    to = Math.min(MOST, Math.max(1, to));
    const k = to / scale;
    x = px - (px - x) * k;
    y = py - (py - y) * k;
    scale = to;
    place();
  };
  const fromMiddle = (e) => {
    const r = frame.getBoundingClientRect();
    return [e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2];
  };
  const fingers = new Map();
  const spread = () => {
    const [a, b] = [...fingers.values()];
    return { far: Math.hypot(a[0] - b[0], a[1] - b[1]), mx: (a[0] + b[0]) / 2, my: (a[1] + b[1]) / 2 };
  };
  frame.addEventListener('pointerdown', (e) => {
    frame.setPointerCapture(e.pointerId);
    fingers.set(e.pointerId, fromMiddle(e));
  });
  frame.addEventListener('pointermove', (e) => {
    if (!fingers.has(e.pointerId)) return;
    const before = fingers.size === 2 ? spread() : null;
    const [wasX, wasY] = fingers.get(e.pointerId);
    const now = fromMiddle(e);
    fingers.set(e.pointerId, now);
    if (before) {
      const after = spread();
      x += after.mx - before.mx;
      y += after.my - before.my;
      zoomAt(before.far > 0 ? scale * (after.far / before.far) : scale, after.mx, after.my);
    } else if (fingers.size === 1 && scale > 1) {
      x += now[0] - wasX;
      y += now[1] - wasY;
      place();
    }
  });
  const lift = (e) => fingers.delete(e.pointerId);
  frame.addEventListener('pointerup', lift);
  frame.addEventListener('pointercancel', lift);
  frame.addEventListener('dblclick', (e) => { const [px, py] = fromMiddle(e); zoomAt(scale > 1 ? 1 : 2.5, px, py); });
  frame.addEventListener('wheel', (e) => {
    e.preventDefault();
    const [px, py] = fromMiddle(e);
    zoomAt(scale * (e.deltaY < 0 ? 1.2 : 1 / 1.2), px, py);
  }, { passive: false });
  frame.addEventListener('keydown', (e) => {
    const step = 40;
    if (e.key === '+' || e.key === '=') zoomAt(scale * 1.5, 0, 0);
    else if (e.key === '-') zoomAt(scale / 1.5, 0, 0);
    else if (e.key === '0') zoomAt(1, 0, 0);
    else if (e.key === 'ArrowLeft') { x += step; place(); }
    else if (e.key === 'ArrowRight') { x -= step; place(); }
    else if (e.key === 'ArrowUp') { y += step; place(); }
    else if (e.key === 'ArrowDown') { y -= step; place(); }
    else return;
    e.preventDefault();
  });
  over(h('div.camera.picture', { role: 'dialog', 'aria-modal': isWide() ? null : 'true', 'aria-label': name, tabIndex: -1 },
    h('div.camera-top', null,
      h('button.icon-btn', { type: 'button', 'aria-label': 'Close the picture', onclick: closeSheet }, icon('close')),
      h('h2', null, name)),
    frame,
    h('div.picture-bar', null, smaller,
      h('button.btn', { type: 'button', onclick: send }, icon('send', 18), 'Save or send a copy'),
      larger)));
  place();
}

/// The warning that some device may refuse a file with something attached.
function olderCaution(space) {
  const older = overview.spaces.find((s) => s.id === space)?.older || [];
  return older.length > 0 && h('p.small.caution', null,
    `${older.join(' and ')} ${older.length === 1 ? 'is' : 'are'} not known to have a Top Drawer new enough for attached files. An older one will refuse the file you send it until it is updated. Nothing is lost: it goes in once that device has the new version.`);
}

function filesSection(space, id, item) {
  const at = { space, item: id };
  const open = async (f) => {
    try {
      if (!f.here) {
        sheet(f.name,
          h('p', null, 'This file has not arrived on this device yet.'),
          h('p.soft.small', null, 'It comes with a file from someone who has it. Send them a file first, so their device knows to include it, then open the one they send back.'),
          h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
        return;
      }
      if (f.picture) {
        const got = await call('attached', { ...at, file: f.id });
        // Shown here, and nowhere else: the picture is not written anywhere.
        const standard = got.data.replace(/-/g, '+').replace(/_/g, '/');
        showPicture(f.name, `data:${got.mime};base64,${standard}`, async () => {
          try { const said = await sendFile(got.name, got.data, true); if (said) toast(said); } catch (err) { toast(String(err)); }
        });
        return;
      }
      if (tauri) await platform('open_attached', { ...at, file: f.id });
      else {
        const got = await call('attached', { ...at, file: f.id });
        await sendFile(got.name, got.data, true);
      }
    } catch (err) {
      toast(String(err));
    }
  };
  const remove = (f) => confirmSheet(`Remove “${f.name}”?`,
    'It goes from this item on every device in this space the next time they sync.', 'Remove',
    async () => { await call('detach', { ...at, file: f.id }); toast('Removed'); render(); });

  return h('section.section.files', null,
    h('h2', null, 'Files'),
    !item.closed && olderCaution(space),
    item.files.length > 0 && h('div.card', null, item.files.map((f) => h('div.row', null, glyph(f.picture ? 'picture' : 'document'),
      h('span.text', null, h('div.title', null, f.name),
        h('div.sub.wrap', null, f.here ? showSize(f.size) : `${showSize(f.size)} · Not on this device yet`)),
      h('button.link', { 'aria-label': `Open ${f.name}`, onclick: () => open(f) }, 'Open'),
      !item.closed && h('button.link.danger', { 'aria-label': `Remove ${f.name}`, onclick: () => remove(f) }, 'Remove')))),
    !item.closed && fileWays((file) => attachFile(space, id, file)),
    item.files.some((f) => !f.picture) && h('p.soft.small', null,
      'Pictures are shown inside Top Drawer. Any other file is opened by another app, which is given an unlocked copy for ten minutes.'));
}

/// What a field holds, in words: a date in the local style, a choice by its label.
function shownValue(type, f) {
  if (f.kind === 'date') return showDate(f.value);
  const choices = overview.templates.find((t) => t.name === type)?.fields.find((x) => x.name === f.name)?.choices || [];
  return choices.find(([value]) => value === f.value)?.[1] || f.value;
}

/// A sign-in shown where it is used: the name and password, to copy.
function accountCard(space, account) {
  const reveal = () => call('reveal', { space, item: account.id, field: 'password' });
  const secret = h('div.value.secret', null, '••••••••••');
  let shown = false;
  const eye = h('button.icon-btn', { 'aria-label': 'Show password', onclick: async () => {
    shown = !shown;
    secret.textContent = shown ? await reveal() : '••••••••••';
    eye.replaceChildren(icon(shown ? 'eyeOff' : 'eye', 20));
    eye.setAttribute('aria-label', shown ? 'Hide password' : 'Show password');
  } }, icon('eye', 20));
  const line = (label, value, extra, onCopy) => h('div.value-row', null,
    h('div.text', null, h('div.label', null, label), value), extra,
    h('button.icon-btn', { 'aria-label': `Copy ${label.toLowerCase()}`, onclick: onCopy }, icon('copy', 20)));
  return h('div.vals.flat', null,
    account.url && line('Web address', h('div.value', null, account.url), null, () => copy(account.url)),
    account.username && line('Sign-in name', h('div.value', null, account.username), null, () => copy(account.username)),
    account.password && line('Password', secret, eye, async () => copy(await reveal(), true)),
    !account.url && !account.username && !account.password && h('p.soft.small', null, `${account.title} has no sign-in details yet.`));
}

/// Sign-in details typed on a policy become a login of their own, so they
/// outlive this year's policy and can serve more than one.
function addAccount(space, item) {
  const provider = item.fields.find((f) => f.name === 'provider')?.value;
  const [titleField, title] = input('Who it is with', { value: provider || item.title });
  const [urlField, url] = input('Web address', { type: 'url', autocapitalize: 'off', placeholder: 'Optional' });
  const [userField, user] = input('Sign-in name', { autocapitalize: 'off', autocomplete: 'off' });
  const [passField, pass] = input('Password', { type: 'password', autocomplete: 'off' });
  const errorLine = h('p.error');
  const form = h('form', null, titleField, urlField, userField, passField,
    h('p.soft.small', null, 'This is kept as a login of its own, so it is still here if you change provider and come back.'),
    errorLine,
    h('div.actions', null,
      h('button.btn', { type: 'button', onclick: closeSheet }, 'Cancel'),
      h('button.btn.primary', { type: 'submit' }, 'Save')));
  submit(form, errorLine, async () => {
    if (!user.value.trim() && !pass.value) throw 'Enter a sign-in name or a password.';
    const text = (name, control, kind = 'text') => ({ name, kind, value: control.value });
    const login = await call('save_item', { space, type: 'login',
      set: [text('title', title), text('url', url, 'url'), text('username', user), text('password', pass, 'secret')] });
    await call('save_item', { space, item: item.id, set: [{ name: 'account', kind: 'text', value: login }] });
    closeSheet();
    render();
  });
  sheet('Online account', form);
}

async function pickAccount(space, item) {
  const list = await call('space', { space, today: today() });
  const logins = list.items.filter((it) => it.type === 'login');
  sheet('Use which sign-in?',
    logins.length === 0 && h('p.soft', null, 'There are no logins in this space yet.'),
    h('div.card', null, logins.map((it) => h('button.row', { onclick: async () => {
      await call('save_item', { space, item: item.id, set: [{ name: 'account', kind: 'text', value: it.id }] });
      closeSheet();
      render();
    } }, glyph('login'), h('span.text', null, h('div.title', null, it.title), it.summary && h('div.sub', null, it.summary))))),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
}

// ---- renewing --------------------------------------------------------------

function addYears(iso, years) {
  const [y, m, d] = iso.split('-').map(Number);
  const date = new Date(y + years, m - 1, d);
  if (date.getMonth() !== m - 1) date.setDate(0); // 29 February
  const two = (n) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

/// The item stays; this year's details replace last year's, which are kept
/// with it (SPEC.md §14.1).
async function showRenew({ space, item: id }) {
  const item = await call('item', { space, item: id, today: today() });
  const template = overview.templates.find((t) => t.name === item.type);
  const keep = item.closing === 'keep';
  const dated = item.fields.find((f) => f.days !== null && f.days !== undefined);
  const had = (name) => item.fields.find((f) => f.name === name);

  // Keeping a subscription only moves the date; renewing offers the whole term.
  let rows = (template?.fields || []).filter((f) => f.term && (!keep || f.name === dated?.name));
  if (rows.length === 0 && dated) rows = [{ name: dated.name, label: dated.label, kind: 'date' }];
  const controls = rows.map((f) => {
    const old = had(f.name)?.value ?? '';
    // Dates move on a year; a start date picks up where the last term ended.
    const value = f.kind !== 'date' ? old
      : f.name === 'start' || f.name === 'issued' ? (dated?.value || old)
      : old ? addYears(old, 1) : '';
    const control = h('input', { type: f.kind === 'date' ? 'date' : 'text', value, 'aria-label': f.label });
    return { ...f, control, field: h('div.field', null, h('div.field-head', null, h('span', null, keep ? 'Ask again on' : f.label)), control) };
  });

  const errorLine = h('p.error');
  const form = h('form.edit', null, controls.map((c) => c.field), errorLine,
    h('footer.dock', null, h('button.btn.primary', { type: 'submit' }, icon('check', 20), keep ? 'Keep' : 'Save')));
  submit(form, errorLine, async () => {
    const set = controls.map((c) => ({ name: c.name, kind: c.kind, value: c.control.value }));
    const next = controls.find((c) => c.name === dated?.name);
    if (next && !next.control.value) throw 'Enter the next date, so it can remind you again.';
    await call('renew_item', { space, item: id, today: today(), set });
    toast(keep ? 'Kept' : 'Renewed');
    // From the question asked on adding there is no item screen to go back to.
    if (history.state.fresh) go('item', { space, item: id }, true);
    else history.back();
  });

  draw(
    h('header.bar', null, h('button.link', { onclick: () => history.back() }, 'Cancel')),
    h('h1', null, keep ? `Keep ${item.title}` : item.closing === 'renew' ? `Renew ${item.title}` : item.title),
    h('p.lead', null, keep ? 'It goes quiet until the date you choose.'
      : 'Change whatever is different this time. The details as they were are kept with it.'),
    form);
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
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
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
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
}

// ---- adding and editing ----------------------------------------------------

const KINDS = [['text', 'Text'], ['secret', 'Secret'], ['date', 'Date'], ['int', 'Whole number'], ['url', 'Web address']];
const INPUT_TYPE = { text: 'text', secret: 'password', code: 'text', date: 'date', int: 'text', url: 'url', money: 'text' };
// Kinds whose value the edit screen is never given.
const kept = (kind) => kind === 'secret' || kind === 'code';

/// Make a new password: random characters, or random words that are
/// easier to read out and type. `use` is given the one that is chosen.
function makePassword(use) {
  const saved = (() => { try { return JSON.parse(localStorage.getItem('make') || '{}'); } catch { return {}; } })();
  const pick = (label, options, now) => {
    const control = h('select', { 'aria-label': label }, options.map(([value, text]) => h('option', { value, selected: String(value) === String(now) }, text)));
    return [h('label.field', null, h('span', null, label), control), control];
  };
  const [kindField, kind] = pick('Kind', [['random', 'Letters, numbers and symbols'], ['words', 'Words, easier to type']], saved.kind || 'random');
  const [lengthField, length] = pick('How long', [[12, '12 characters'], [16, '16 characters'], [20, '20 characters'], [24, '24 characters'], [32, '32 characters']], saved.length || 20);
  const [wordsField, words] = pick('How many words', [[4, 'Four words'], [5, 'Five words'], [6, 'Six words']], saved.words || 4);
  const tick = (label, on) => {
    const box = h('input', { type: 'checkbox', checked: on });
    return [h('label.tick', null, box, h('span', null, label)), box];
  };
  const [symbolsField, symbols] = tick('Include symbols such as ! and ?', saved.symbols !== false);
  const [dressedField, dressed] = tick('Add a capital letter and a number, which many websites insist on', saved.dressed !== false);
  const shown = h('div.made', { 'aria-live': 'polite' });
  const errorLine = h('p.error');
  const again = async () => {
    const random = kind.value === 'random';
    lengthField.hidden = symbolsField.hidden = !random;
    wordsField.hidden = dressedField.hidden = random;
    const choice = { kind: kind.value, length: Number(length.value), words: Number(words.value), symbols: symbols.checked, dressed: dressed.checked };
    localStorage.setItem('make', JSON.stringify(choice));
    try {
      shown.textContent = await call('generate', choice);
      errorLine.textContent = '';
    } catch (err) {
      errorLine.textContent = String(err);
    }
  };
  for (const control of [kind, length, words, symbols, dressed]) control.addEventListener('change', again);
  sheet('Make a password',
    shown, kindField, lengthField, symbolsField, wordsField, dressedField, errorLine,
    h('div.actions', null,
      h('button.btn', { onclick: again }, 'Another'),
      h('button.btn.primary', { onclick: () => { if (shown.textContent) { use(shown.textContent); closeSheet(); } } }, 'Use this')),
    h('button.btn.wide.quiet', { onclick: closeSheet }, 'Cancel'));
  again();
}

async function showEdit({ space, item: id, type }) {
  const item = id ? await call('item', { space, item: id }) : { type, fields: [] };
  const template = overview.templates.find((t) => t.name === item.type);

  // The type's fields in order, then whatever else the item holds.
  const rows = (template?.fields || []).map((f) => ({ ...f, current: item.fields.find((x) => x.name === f.name) }));
  for (const f of item.fields) {
    if (!rows.some((r) => r.name === f.name)) rows.push({ name: f.name, label: f.label, kind: f.kind, long: f.long, current: f });
  }
  for (const row of rows) if (row.current) { row.kind = row.current.kind; row.long = row.long || row.current.long; }

  const inUse = categoriesOf((await call('space', { space, today: today() })).items).filter((c) => c.key !== '').map((c) => c.name);
  const fields = h('div', { style: 'display:contents' });
  const addRow = (row) => {
    const keptSecret = kept(row.kind) && row.current;
    if (row.choices?.length) {
      const now = row.current?.value ?? (row.name === 'remind' ? String(template.remind) : '');
      row.control = h('select', { 'aria-label': row.label },
        row.name !== 'remind' && h('option', { value: '' }, 'Not set'),
        row.choices.map(([value, text]) => h('option', { value, selected: value === String(now) }, text)));
      fields.append(h('div.field', null, h('div.field-head', null, h('span', null, row.label)), row.control));
      return;
    }
    row.control = h(row.long ? 'textarea' : 'input', {
      type: row.long ? null : INPUT_TYPE[row.kind],
      value: keptSecret ? '' : row.current?.value ?? '',
      placeholder: keptSecret ? 'Unchanged: type to replace it' : row.kind === 'code' ? 'Scan the code, or paste the setup key' : row.kind === 'money' ? 'Just the amount, such as 9.99' : null,
      inputMode: row.kind === 'int' ? 'numeric' : row.kind === 'money' ? 'decimal' : null,
      autocomplete: kept(row.kind) ? 'off' : null,
      autocapitalize: kept(row.kind) || row.kind === 'url' ? 'off' : null,
      'aria-label': row.label,
    });
    if (row.kind !== 'text') row.control.setAttribute('spellcheck', 'false');
    if (row.name === 'category') {
      // The categories already in use here are offered, so that the same
      // one is not spelt two ways.
      row.control.setAttribute('list', 'categories');
      row.control.placeholder = 'Such as Insurance, Car or Work';
      row.control.autocapitalize = 'sentences';
    }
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
    const make = row.kind === 'secret' && h('button.link.small', { type: 'button', onclick: () => makePassword((made) => {
      row.control.value = made;
      row.control.type = 'text';
      show.textContent = 'Hide';
    }) }, 'Make one');
    const scan = row.kind === 'code' && h('button.link.small', { type: 'button', onclick: async () => {
      const text = await scanCode('Scan the code the website shows');
      if (!text) return;
      if (!text.startsWith('otpauth://')) return toast('That code is not for verification codes.');
      row.control.value = text;
      toast('Scanned');
    } }, 'Scan');
    fields.append(h('div.field', null,
      h('div.field-head', null, h('span', null, row.label), make, show, scan),
      row.control,
      row.name === 'category' && h('datalist', { id: 'categories' }, inUse.map((name) => h('option', { value: name }))),
      row.kind === 'code' && h('p.hint', null, 'For sites that ask for a six-digit code as well as a password. When the site shows a square code to scan with an authenticator app, scan it here.')));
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

  // Files chosen here wait for Save: until then there may be no item to
  // attach them to.
  const waiting = [];
  const waitingList = h('div');
  const drawWaiting = () => waitingList.replaceChildren(...(waiting.length ? [h('div.card', null, waiting.map((f, i) =>
    h('div.row', null, glyph(f.mime.startsWith('image/') ? 'picture' : 'document'),
      h('span.text', null, h('div.title', null, f.name), h('div.sub.wrap', null, `${showSize(f.bytes.length)} · Attached when you save`)),
      h('button.link.danger', { type: 'button', 'aria-label': `Remove ${f.name}`, onclick: () => { waiting.splice(i, 1); drawWaiting(); } }, 'Remove'))))] : []));
  const already = item.files?.length || 0;
  const filesPart = h('section.section.files', null,
    h('h2', null, 'Files'),
    olderCaution(space),
    already > 0 && h('p.soft.small', null, `${count(already, 'file')} already attached. They are opened and removed from the item itself.`),
    waitingList,
    fileWays(async (file) => {
      if (already + waiting.length >= 20) throw 'An item can have 20 files at most.';
      waiting.push(await readyFile(file));
      drawWaiting();
    }));

  const errorLine = h('p.error');
  const form = h('form.edit', null, fields,
    h('button.link.add-field', { type: 'button', onclick: addField }, icon('plus', 20), 'Add a field'),
    filesPart,
    errorLine,
    h('footer.dock', null, h('button.btn.primary', { type: 'submit' }, icon('check', 20), 'Save')));
  submit(form, errorLine, async () => {
    const set = [];
    for (const row of rows) {
      const value = row.control.value;
      // An untouched secret is not sent, so it stays as it is.
      if (kept(row.kind) && row.current && value === '') continue;
      if (!row.current && value.trim() === '') continue;
      set.push({ name: row.name, kind: row.kind, value, long: row.long });
    }
    const saved = await call('save_item', { space, item: id, type: item.type, set });
    // The item is saved whatever becomes of its files; one that will not
    // attach is said so, and the rest still go on.
    const failed = [];
    for (const f of waiting) {
      try {
        await call('attach', { space, item: id || saved, name: f.name, mime: f.mime, data: toB64(f.bytes) });
      } catch (err) {
        failed.push(`${f.name}: ${err}`);
      }
    }
    toast('Saved');
    if (id) history.back();
    else go('item', { space, item: saved }, true);
    if (failed.length) sheet('Saved, but not everything was attached', failed.map((line) => h('p', null, line)), h('button.btn.wide.quiet', { onclick: closeSheet }, 'Close'));
  });

  draw(
    h('header.bar', null,
      h('button.link', { onclick: () => history.back() }, 'Cancel')),
    h('h1', null, id ? 'Edit' : `New ${typeLabel(item.type).toLowerCase()}`),
    form);
  if (!id) rows[0]?.control.focus();
}

// ---- go --------------------------------------------------------------------

(async () => {
  try {
    const has = tauri ? await platform('platform') : {};
    deviceLock = !!has.device_lock;
    phoneReminders = !!has.reminders;
    desktopNotices = !!has.notify;
    colourBars = !!has.bars;
    desktopFiles = !!has.files;
    copyFile = !!has.copy_file;
  } catch {
    deviceLock = false;
  }
  // A page that is starting has nobody known to be in front of it, even if
  // the app behind it was left unlocked.
  await call('lock');
  start();
  touched();
})();
