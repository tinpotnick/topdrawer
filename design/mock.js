// Mock-ups of three looks for Top Drawer. Made-up data, no app code.
'use strict';

const I = (d, fill) =>
  `<svg viewBox="0 0 24 24" width="24" height="24" fill="${fill ? 'currentColor' : 'none'}" stroke="${fill ? 'none' : 'currentColor'}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${d}</svg>`;
const ICON = {
  search: I('<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>'),
  plus: I('<path d="M12 5v14M5 12h14"/>'),
  back: I('<path d="M15 5l-7 7 7 7"/>'),
  arrow: I('<path d="M19 12H5m6-6-6 6 6 6"/>'),
  next: I('<path d="M9 5l7 7-7 7"/>'),
  down: I('<path d="M6 9l6 6 6-6"/>'),
  more: I('<circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/>', true),
  moreV: I('<circle cx="12" cy="5" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="12" cy="19" r="1.6"/>', true),
  copy: I('<rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M5.5 15H5a1.5 1.5 0 0 1-1.5-1.5V5A1.5 1.5 0 0 1 5 3.5h8.5A1.5 1.5 0 0 1 15 5v.5"/>'),
  eye: I('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z"/><circle cx="12" cy="12" r="2.8"/>'),
  eyeOff: I('<path d="M4 4l16 16M9.9 5.8A8.6 8.6 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a16 16 0 0 1-2.9 3.6M6.3 7.6A15.600 15.600 0 0 0 2.5 12S6 18.500 12 18.500a8.700 8.700 0 0 0 3.900-.9"/>'),
  people: I('<circle cx="9" cy="8.500" r="3.200"/><path d="M3 19c.5-3.200 3-5 6-5s5.500 1.800 6 5"/><circle cx="17" cy="9.500" r="2.500"/><path d="M17.500 14.200c2 .3 3.200 1.800 3.500 4"/>'),
  person: I('<circle cx="12" cy="8.500" r="3.500"/><path d="M5 20c.6-3.600 3.500-5.500 7-5.500s6.400 1.900 7 5.500"/>'),
  send: I('<path d="M12 15V4m0 0L7.500 8.500M12 4l4.500 4.500"/><path d="M4.500 14v4A1.500 1.500 0 0 0 6 19.500h12a1.500 1.500 0 0 0 1.500-1.500v-4"/>'),
  open: I('<path d="M12 4v11m0 0 4.500-4.500M12 15l-4.500-4.500"/><path d="M4.500 14v4A1.500 1.500 0 0 0 6 19.500h12a1.500 1.500 0 0 0 1.500-1.500v-4"/>'),
  edit: I('<path d="M4 20l1-4.500L15.500 5a2.100 2.100 0 0 1 3 0l.5.500a2.100 2.100 0 0 1 0 3L8.500 19Z"/><path d="M13.500 7l3.500 3.500"/>'),
  close: I('<path d="M6 6l12 12M18 6 6 18"/>'),
  check: I('<path d="M5 12.500l4.500 4.500L19 7.500"/>'),
  policy: I('<path d="M12 3.500 5 6v5.500c0 4.200 2.800 7.300 7 9 4.200-1.700 7-4.800 7-9V6Z"/><path d="m9 12 2.200 2.200L15.200 10"/>'),
  login: I('<circle cx="8" cy="14" r="4"/><path d="m11 11 8.500-8.500M16 6l2.500 2.500M13.500 8.500 15.500 10.500"/>'),
  id: I('<rect x="3" y="5" width="18" height="14" rx="2.500"/><circle cx="8.500" cy="11" r="2"/><path d="M5.800 16c.4-1.600 1.500-2.300 2.700-2.300s2.300.7 2.700 2.300M14 10h4M14 13.500h3"/>'),
  note: I('<path d="M6.500 3.500h8L19 8v11a1.500 1.500 0 0 1-1.500 1.500h-11A1.500 1.500 0 0 1 5 19V5a1.500 1.500 0 0 1 1.500-1.500Z"/><path d="M14 3.500V8.500h5M8.500 13h7M8.500 16.500h5"/>'),
  phone: I('<rect x="7" y="3" width="10" height="18" rx="2.500"/><path d="M11 17.500h2"/>'),
  rename: I('<path d="M4 7V5.500h11V7M9.500 5.500v13M7.500 18.500h4M17 10v9M15 10h4M15 19h4"/>'),
};

const SPACES = [
  { id: 'home', name: 'Home', hue: 'clay', people: ['You', 'Bobbette'], devices: 3, toSend: 2 },
  { id: 'mine', name: 'Mine', hue: 'plum', people: ['You'], devices: 1, toSend: 0 },
  { id: 'mum', name: 'Mum’s things', hue: 'moss', people: ['You', 'Bobbette', 'Ada'], devices: 4, toSend: 0 },
];

const ITEMS = [
  { id: 'tv', space: 'home', type: 'policy', kind: 'Policy', name: 'TV licence', sub: 'Renews 20 Dec', due: 'in 9 days', level: 'soon',
    fields: [['Licence number', '4471 209 318'], ['Renews', '20 December 2026'], ['Cost', '£174.50 a year']] },
  { id: 'car', space: 'home', type: 'policy', kind: 'Policy', name: 'Car insurance', sub: 'Kestrel Motor', due: 'in 23 days', level: 'soon',
    fields: [['Provider', 'Kestrel Motor'], ['Policy number', 'KM-4471-2093'], ['Renews', '3 January 2027'], ['Claims line', '0330 555 0142'],
      ['Sign-in name', 'bob@example.com'], ['Password', 'copper-lantern-47-field', 'secret'], ['Notes', 'Bobbette is the named driver. No-claims proof is in the red folder.']],
    changed: 'Changed by Bobbette, 2 December' },
  { id: 'boiler', space: 'home', type: 'note', kind: 'Note', name: 'Boiler service', sub: 'Every October',
    fields: [['Engineer', 'Wren Heating, 020 7946 0155'], ['Last done', '14 October 2026'], ['Notes', 'Filling loop is under the sink, left side.']] },
  { id: 'broadband', space: 'home', type: 'login', kind: 'Login', name: 'Broadband', sub: 'Fennel Fibre',
    fields: [['Provider', 'Fennel Fibre'], ['Account number', '80-221-774'], ['Sign-in name', 'bob@example.com'], ['Password', 'quiet-harbour-19-slate', 'secret']] },
  { id: 'council', space: 'home', type: 'login', kind: 'Login', name: 'Council tax', sub: 'Account 5520 1187',
    fields: [['Account number', '5520 1187'], ['Sign-in name', 'bob@example.com'], ['Password', 'amber-orchard-63-tide', 'secret']] },
  { id: 'energy', space: 'home', type: 'login', kind: 'Login', name: 'Energy', sub: 'Northlight Energy',
    fields: [['Provider', 'Northlight Energy'], ['Account number', 'NL 4409 2217'], ['Sign-in name', 'bobbette@example.com'], ['Password', 'velvet-anchor-82-moss', 'secret']] },
  { id: 'house', space: 'home', type: 'policy', kind: 'Policy', name: 'Home insurance', sub: 'Harbour Home · renews 14 Jun',
    fields: [['Provider', 'Harbour Home'], ['Policy number', 'HH-90-55172'], ['Renews', '14 June 2027']] },
  { id: 'passport', space: 'home', type: 'id', kind: 'Identity document', name: 'Passport, Bobbette', sub: 'Expires 8 Mar 2027', due: 'in 3 months', level: 'later',
    fields: [['Number', '533 201 884'], ['Expires', '8 March 2027'], ['Kept', 'Top drawer of the desk']] },
  { id: 'wifi', space: 'home', type: 'note', kind: 'Note', name: 'Wi-fi', sub: 'Network and password',
    fields: [['Network', 'Fennel-2G-88'], ['Password', 'paper-violet-31-stone', 'secret']] },
  { id: 'bank', space: 'mine', type: 'login', kind: 'Login', name: 'Bank', sub: 'Marlow & Finch',
    fields: [['Sign-in name', '4409 2281'], ['Password', 'silver-meadow-58-coal', 'secret']] },
  { id: 'gym', space: 'mine', type: 'policy', kind: 'Policy', name: 'Gym membership', sub: 'Renews 2 Feb', due: 'in 7 weeks', level: 'later',
    fields: [['Member number', '20-7715'], ['Renews', '2 February 2027']] },
  { id: 'driving', space: 'mine', type: 'id', kind: 'Identity document', name: 'Driving licence', sub: 'Expires 2031',
    fields: [['Number', 'BOBXX 705126 B99XX'], ['Expires', '11 May 2031']] },
  { id: 'care', space: 'mum', type: 'note', kind: 'Note', name: 'Carer rota', sub: 'Who comes when',
    fields: [['Weekdays', 'Mornings, 8 to 10'], ['Agency', 'Linden Care, 020 7946 0199']] },
  { id: 'mumgp', space: 'mum', type: 'note', kind: 'Note', name: 'GP surgery', sub: 'Elm Row Practice',
    fields: [['Phone', '020 7946 0120'], ['Doctor', 'Dr Okafor']] },
];

const NEW_TYPES = [['policy', 'Policy', 'Insurance, a licence, anything that renews'], ['login', 'Login', 'A name and password'],
  ['id', 'Identity document', 'Passport, driving licence'], ['note', 'Note', 'Anything else']];

// A QR-like pattern, drawn to look right. It does not decode to anything.
function fakeQr() {
  const n = 57; let seed = 7;
  const rnd = () => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff;
  const finder = (x, y, ox, oy) => { const a = x - ox, b = y - oy; if (a < -1 || b < -1 || a > 7 || b > 7) return null;
    if (a < 0 || b < 0 || a > 6 || b > 6) return 0; return (a === 0 || a === 6 || b === 0 || b === 6 || (a > 1 && a < 5 && b > 1 && b < 5)) ? 1 : 0; };
  let d = '';
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
    let v = finder(x, y, 0, 0); if (v === null) v = finder(x, y, n - 7, 0); if (v === null) v = finder(x, y, 0, n - 7);
    if (v === null) v = rnd() < 0.48 ? 1 : 0;
    if (v) d += `M${x + 4} ${y + 4}h1v1h-1z`;
  }
  return `<svg viewBox="0 0 ${n + 8} ${n + 8}" shape-rendering="crispEdges" role="img" aria-label="A code for the other device to scan"><path d="${d}"/></svg>`;
}
const QR = fakeQr();

const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const initials = n => n === 'You' ? 'B' : n.slice(0, 1);
const peopleLine = s => s.people.length === 1 ? 'Only on your devices'
  : 'You and ' + s.people.slice(1).join(' and ');

class Phone {
  constructor(el) {
    this.el = el; this.dir = el.dataset.dir;
    this.s = { screen: 'list', space: 'home', item: 'car', sheet: null, shown: {}, query: '' };
    el.innerHTML = '<div class="view"></div><div class="layer" hidden></div><div class="toast" role="status"></div>';
    this.view = el.querySelector('.view'); this.layer = el.querySelector('.layer'); this.toastEl = el.querySelector('.toast');
    el.addEventListener('click', e => { const t = e.target.closest('[data-act]'); if (t) this.act(t.dataset.act, t); });
    el.addEventListener('input', e => { if (e.target.matches('[data-search]')) { this.s.query = e.target.value; this.fillRows(); } });
    el.addEventListener('keydown', e => { if (e.key === 'Escape' && this.s.sheet) this.act('close'); });
    this.draw('none');
  }

  get space() { return SPACES.find(s => s.id === this.s.space); }
  get item() { return ITEMS.find(i => i.id === this.s.item); }

  go(screen, how) { this.s.screen = screen; this.s.sheet = null; this.draw(how || 'fwd'); }

  act(a, t) {
    const [verb, arg] = a.split(':');
    const s = this.s;
    if (verb === 'open') { s.item = arg; s.shown = {}; this.go('item'); }
    else if (verb === 'back') this.go(arg || 'list', 'back');
    else if (verb === 'edit') this.go('edit', 'up');
    else if (verb === 'save') { this.go('item', 'back'); this.toast('Saved'); }
    else if (verb === 'space') { s.space = arg; s.query = ''; s.sheet = null; this.draw('fade'); }
    else if (verb === 'sheet') { s.sheet = arg; this.drawSheet(true); }
    else if (verb === 'close') { s.sheet = null; this.drawSheet(); }
    else if (verb === 'pair') this.go('pair', 'up');
    else if (verb === 'copy') this.toast(arg ? `${arg} copied` : 'Copied');
    else if (verb === 'show') { s.shown[arg] = !s.shown[arg]; this.draw('none'); }
    else if (verb === 'say') { s.sheet = null; this.drawSheet(); this.toast(arg); }
  }

  toast(msg) {
    const t = this.toastEl; t.textContent = msg; t.classList.add('on');
    clearTimeout(this.tt); this.tt = setTimeout(() => t.classList.remove('on'), 1600);
  }

  draw(how) {
    const html = this["scr_" + this.s.screen]();
    this.el.dataset.hue = this.space.hue;
    this.el.dataset.screen = this.s.screen;
    this.view.innerHTML = `<div class="screen ${this.s.screen} in-${how}">${html}</div>`;
    if (this.s.screen === 'list') this.fillRows();
    this.drawSheet();
  }

  drawSheet(opening) {
    const name = this.s.sheet;
    if (!name) { this.layer.hidden = true; this.layer.innerHTML = ''; return; }
    this.layer.hidden = false;
    this.layer.innerHTML = `<button class="scrim" data-act="close" aria-label="Close"></button>
      <div class="sheet ${opening ? 'rise' : ''}" role="dialog" aria-modal="true" tabindex="-1"><div class="grab"></div>${this['sheet_' + name]()}</div>`;
    this.layer.querySelector('.sheet').focus({ preventScroll: true });
  }

  // ---------- pieces shared by the three looks ----------

  avatars(sp) { return `<span class="avatars">${sp.people.map((p, i) => `<span class="avatar n${i}">${esc(initials(p))}</span>`).join('')}</span>`; }

  dueTag(it) { return it.due ? `<span class="due ${it.level}">${esc(it.due)}</span>` : ''; }

  row(it) {
    const glyph = this.dir === 'a' ? '' : `<span class="glyph">${ICON[it.type]}</span>`;
    const tail = this.dir === 'b' ? `${this.dueTag(it)}<span class="chev">${ICON.next}</span>` : this.dueTag(it);
    return `<button class="row" data-act="open:${it.id}">${glyph}<span class="text"><span class="name">${esc(it.name)}</span><span class="sub">${esc(it.sub)}</span></span>${tail}</button>`;
  }

  fillRows() {
    const box = this.view.querySelector('[data-rows]'); if (!box) return;
    const q = this.s.query.trim().toLowerCase();
    const all = ITEMS.filter(i => i.space === this.s.space);
    const hit = all.filter(i => !q || (i.name + ' ' + i.sub + ' ' + i.kind).toLowerCase().includes(q));
    if (!hit.length) { box.innerHTML = `<p class="none">Nothing matches “${esc(this.s.query)}”.</p>`; return; }
    const due = q ? [] : hit.filter(i => i.level === 'soon');
    const rest = q ? hit : hit.filter(i => i.level !== 'soon');
    let out = '';
    if (due.length) {
      if (this.dir === 'b') {
        out += `<h3>Coming up</h3><div class="cards">${due.map(i => `<button class="card" data-act="open:${i.id}"><span class="big">${esc(i.due.replace('in ', ''))}</span><span class="name">${esc(i.name)}</span><span class="sub">${esc(i.sub)}</span></button>`).join('')}</div>`;
      } else out += `<h3>Due soon</h3><div class="rows">${due.map(i => this.row(i)).join('')}</div>`;
    }
    out += `<h3>${q ? 'Found' : due.length ? 'Everything else' : 'Everything'}</h3><div class="rows">${rest.map(i => this.row(i)).join('')}</div>`;
    box.innerHTML = out;
  }

  // ---------- list ----------

  scr_list() {
    const sp = this.space, d = this.dir;
    const send = sp.toSend ? `${sp.toSend} changes to send` : '';
    if (d === 'a') return `
      <header class="top">
        <button class="switch" data-act="sheet:spaces"><span>${esc(sp.name)}</span>${ICON.down}</button>
        <button class="ib" data-act="sheet:menu" aria-label="More for this space">${ICON.more}</button>
      </header>
      <p class="under">${esc(peopleLine(sp))}${send ? ` · <button class="inline" data-act="say:Sync file ready to share">${send}</button>` : ''}</p>
      <label class="find">${ICON.search}<input data-search type="search" placeholder="Search" value="${esc(this.s.query)}"></label>
      <div data-rows></div>
      <footer class="dock">
        ${sp.people.length > 1 ? `<button class="pill tonal" data-act="sheet:sync">${ICON.send}<span>Sync</span>${sp.toSend ? `<b>${sp.toSend}</b>` : ''}</button>` : '<span></span>'}
        <button class="pill main" data-act="sheet:new">${ICON.plus}<span>New item</span></button>
      </footer>`;
    if (d === 'b') return `
      <header class="hero">
        <div class="tabs">${SPACES.map(x => `<button class="tab" aria-pressed="${x.id === sp.id}" data-act="space:${x.id}">${esc(x.name)}</button>`).join('')}<button class="tab add" data-act="say:New space" aria-label="New space">${ICON.plus}</button></div>
        <div class="heroline">
          <div><h1>${esc(sp.name)}</h1><p>${this.avatars(sp)}<span>${esc(peopleLine(sp))}</span></p></div>
          <button class="ib" data-act="sheet:menu" aria-label="More for this space">${ICON.more}</button>
        </div>
      </header>
      <label class="find">${ICON.search}<input data-search type="search" placeholder="Search ${esc(sp.name)}" value="${esc(this.s.query)}"></label>
      ${sp.toSend ? `<button class="nudge" data-act="sheet:sync"><span class="glyph">${ICON.send}</span><span class="text"><b>${send}</b><span>Not yet seen by Bobbette</span></span><span class="go">Send</span></button>` : ''}
      <div data-rows></div>
      <button class="fab" data-act="sheet:new" aria-label="New item">${ICON.plus}</button>`;
    return `
      <label class="find">${ICON.search}<input data-search type="search" placeholder="Search ${esc(sp.name)}" value="${esc(this.s.query)}"><button class="avatar n0" data-act="sheet:menu" aria-label="People and devices">B</button></label>
      <div class="chips">${SPACES.map(x => `<button class="chip" aria-pressed="${x.id === sp.id}" data-act="space:${x.id}">${x.id === sp.id ? ICON.check : ''}${esc(x.name)}</button>`).join('')}<button class="chip" data-act="say:New space">${ICON.plus}New</button></div>
      <div class="spacebar"><span>${esc(peopleLine(sp))} · ${sp.devices} ${sp.devices === 1 ? 'device' : 'devices'}</span><button class="ib" data-act="sheet:menu" aria-label="More for this space">${ICON.moreV}</button></div>
      ${sp.people.length > 1 ? `<div class="assist"><button class="chip" data-act="say:Sync file ready to share">${ICON.send}${sp.toSend ? `Send ${sp.toSend} changes` : 'Send changes'}</button><button class="chip" data-act="say:Choose a file to open">${ICON.open}Open a file</button></div>` : ''}
      <div data-rows></div>
      <button class="fab" data-act="sheet:new">${ICON.plus}<span>New item</span></button>`;
  }

  // ---------- one item ----------

  values(it) {
    return it.fields.map(([label, value, kind], n) => {
      const secret = kind === 'secret', shown = this.s.shown[n];
      const text = secret && !shown ? '••••••••••••' : esc(value);
      const cls = `value${secret ? ' secret' : ''}`;
      const eye = secret ? `<button class="ib" data-act="show:${n}" aria-label="${shown ? 'Hide' : 'Show'} ${esc(label)}">${shown ? ICON.eyeOff : ICON.eye}</button>` : '';
      if (this.dir === 'a') return `<div class="val"><button class="tap" data-act="copy:${esc(label)}"><span class="label">${esc(label)}</span><span class="${cls}">${text}</span></button>${eye}<button class="ib faint" data-act="copy:${esc(label)}" aria-label="Copy ${esc(label)}">${ICON.copy}</button></div>`;
      return `<div class="val"><div class="tap"><span class="label">${esc(label)}</span><span class="${cls}">${text}</span></div>${eye}<button class="ib" data-act="copy:${esc(label)}" aria-label="Copy ${esc(label)}">${ICON.copy}</button></div>`;
    }).join('');
  }

  scr_item() {
    const it = this.item, sp = SPACES.find(s => s.id === it.space), d = this.dir;
    const changed = it.changed ? `<p class="changed">${esc(it.changed)}</p>` : '';
    if (d === 'a') return `
      <header class="top"><button class="ib" data-act="back" aria-label="Back">${ICON.back}</button><span class="grow"></span><button class="ib" data-act="sheet:itemmenu" aria-label="More">${ICON.more}</button></header>
      <h1>${esc(it.name)}</h1>
      <p class="under">${esc(it.kind)} · ${esc(sp.name)}${it.due ? ` · <span class="due ${it.level}">renews ${esc(it.due)}</span>` : ''}</p>
      <div class="vals">${this.values(it)}</div>${changed}
      <footer class="dock"><span></span><button class="pill main" data-act="edit">${ICON.edit}<span>Edit</span></button></footer>`;
    if (d === 'b') return `
      <header class="hero small">
        <div class="heroline"><button class="ib" data-act="back" aria-label="Back">${ICON.back}</button><span class="grow"></span><button class="ib" data-act="sheet:itemmenu" aria-label="More">${ICON.more}</button></div>
        <div class="heroitem"><span class="glyph">${ICON[it.type]}</span><div><h1>${esc(it.name)}</h1><p>${esc(it.kind)} in ${esc(sp.name)}</p></div></div>
      </header>
      ${it.due ? `<div class="nudge still"><span class="big">${esc(it.due.replace('in ', ''))}</span><span class="text"><b>Until it renews</b><span>${esc(it.fields.find(f => /Renews|Expires/.test(f[0]))?.[1] || '')}</span></span></div>` : ''}
      <div class="vals">${this.values(it)}</div>${changed}
      <footer class="dock"><button class="pill main wide" data-act="edit">${ICON.edit}<span>Edit</span></button></footer>`;
    return `
      <header class="appbar"><button class="ib" data-act="back" aria-label="Back">${ICON.arrow}</button><span class="grow"></span><button class="ib" data-act="copy:Everything" aria-label="Copy">${ICON.copy}</button><button class="ib" data-act="sheet:itemmenu" aria-label="More">${ICON.moreV}</button></header>
      <div class="headline"><h1>${esc(it.name)}</h1><p>${esc(it.kind)} · ${esc(sp.name)}${it.due ? ` · <span class="due ${it.level}">${esc(it.due)}</span>` : ''}</p></div>
      <div class="vals">${this.values(it)}</div>${changed}
      <button class="fab" data-act="edit">${ICON.edit}<span>Edit</span></button>`;
  }

  // ---------- editing ----------

  scr_edit() {
    const it = this.item, d = this.dir;
    const fields = [['Name', it.name], ...it.fields].map(([label, value, kind]) => {
      const long = label === 'Notes';
      const input = long ? `<textarea rows="3">${esc(value)}</textarea>` : `<input type="text" value="${esc(value)}"${kind === 'secret' ? ' class="secret"' : ''}>`;
      return `<label class="field"><span>${esc(label)}</span>${input}</label>`;
    }).join('');
    const add = `<button class="addfield" data-act="say:Add a detail">${ICON.plus}<span>Add a detail</span></button>`;
    if (d === 'c') return `
      <header class="appbar"><button class="ib" data-act="back:item" aria-label="Close">${ICON.close}</button><span class="title">Edit item</span><button class="textbtn" data-act="save">Save</button></header>
      <form class="fields" onsubmit="return false">${fields}${add}</form>`;
    return `
      <header class="top"><button class="textbtn" data-act="back:item">Cancel</button><span class="grow"></span></header>
      <h1>${d === 'a' ? 'Edit' : 'Edit ' + esc(it.name.toLowerCase())}</h1>
      <form class="fields" onsubmit="return false">${fields}${add}</form>
      <footer class="dock">${d === 'a' ? '<span></span>' : ''}<button class="pill main${d === 'b' ? ' wide' : ''}" data-act="save">${ICON.check}<span>Save</span></button></footer>`;
  }

  // ---------- a pairing step ----------

  scr_pair() {
    const d = this.dir;
    const steps = ['Scan theirs', 'Whose is it?', 'Show yours', 'Send the file'];
    const bar = `<ol class="steps" aria-label="Step 3 of 4">${steps.map((s, i) => `<li class="${i < 2 ? 'done' : i === 2 ? 'now' : ''}"><span>${s}</span></li>`).join('')}</ol>`;
    const body = `
      <p class="lead">Ask Bobbette to point her camera at this. It tells her phone that this one is really yours.</p>
      <div class="qr">${QR}</div>
      <button class="textbtn center" data-act="copy:Code">Copy the code instead</button>`;
    if (d === 'c') return `
      <header class="appbar"><button class="ib" data-act="back" aria-label="Back">${ICON.arrow}</button><span class="title">Add a person or device</span></header>
      ${bar}<h1>Show Bobbette your code</h1>${body}
      <footer class="dock"><button class="textbtn" data-act="back">Cancel</button><button class="pill main" data-act="say:Welcome file ready to share">Next</button></footer>`;
    return `
      <header class="top"><button class="ib" data-act="back" aria-label="Back">${ICON.back}</button><span class="grow"></span><span class="count">Step 3 of 4</span></header>
      ${bar}<h1>Show Bobbette your code</h1>${body}
      <footer class="dock">${d === 'a' ? '<span></span>' : ''}<button class="pill main${d === 'b' ? ' wide' : ''}" data-act="say:Welcome file ready to share"><span>She has scanned it</span>${ICON.next}</button></footer>`;
  }

  // ---------- sheets ----------

  opt(icon, title, sub, act, cls) {
    return `<button class="opt ${cls || ''}" data-act="${act}"><span class="glyph">${ICON[icon]}</span><span class="text"><span class="name">${esc(title)}</span>${sub ? `<span class="sub">${esc(sub)}</span>` : ''}</span></button>`;
  }

  sheet_menu() {
    const sp = this.space;
    return `<h2>${esc(sp.name)}</h2><p class="sheetsub">${esc(peopleLine(sp))} · ${sp.devices} ${sp.devices === 1 ? 'device' : 'devices'}</p>
      <div class="opts">${this.opt('person', 'Add a person or device', 'They will see everything in this space', 'pair')}
      ${this.opt('people', 'People and devices', 'Who is in, and what each has seen', 'say:People and devices')}
      ${this.opt('rename', 'Rename', '', 'say:Rename')}</div>`;
  }

  sheet_new() {
    return `<h2>New item</h2><p class="sheetsub">In ${esc(this.space.name)}</p>
      <div class="opts">${NEW_TYPES.map(([t, n, s]) => this.opt(t, n, s, 'say:New ' + n.toLowerCase())).join('')}</div>`;
  }

  sheet_sync() {
    const sp = this.space;
    return `<h2>Sync ${esc(sp.name)}</h2><p class="sheetsub">${sp.toSend ? `${sp.toSend} changes Bobbette has not seen` : 'Everyone is up to date, as far as this device knows'}</p>
      <div class="opts">${this.opt('send', 'Send changes', 'Makes a file to share any way you like', 'say:Sync file ready to share')}
      ${this.opt('open', 'Open a file', 'One that somebody sent you', 'say:Choose a file to open')}</div>`;
  }

  sheet_spaces() {
    return `<h2>Spaces</h2><div class="opts">${SPACES.map(x => `<button class="opt${x.id === this.s.space ? ' on' : ''}" data-act="space:${x.id}"><span class="text"><span class="name">${esc(x.name)}</span><span class="sub">${esc(peopleLine(x))}</span></span>${x.id === this.s.space ? ICON.check : ''}</button>`).join('')}
      ${this.opt('plus', 'New space', '', 'say:New space')}</div>`;
  }

  sheet_itemmenu() {
    return `<h2>${esc(this.item.name)}</h2><div class="opts">${this.opt('next', 'Move to another space', '', 'say:Move')}
      ${this.opt('note', 'History', 'Who changed what', 'say:History')}
      ${this.opt('close', 'Delete', '', 'say:Deleted', 'danger')}</div>`;
  }
}

const phones = [...document.querySelectorAll('.phone')].map(el => new Phone(el));

document.getElementById('jump').addEventListener('click', e => {
  const to = e.target.dataset.jump; if (!to) return;
  for (const p of phones) {
    p.s.space = 'home'; p.s.item = 'car'; p.s.query = '';
    if (to === 'sheet') { p.go('list', 'none'); p.act('sheet:menu'); } else p.go(to, 'fade');
  }
});

const themeBox = document.getElementById('theme');
function setTheme(t) {
  document.documentElement.dataset.theme = t;
  for (const b of themeBox.children) b.setAttribute('aria-pressed', b.dataset.theme === t);
}
themeBox.addEventListener('click', e => { if (e.target.dataset.theme) setTheme(e.target.dataset.theme); });
const want = new URLSearchParams(location.search);
if (want.has('still')) document.documentElement.classList.add('still');
setTheme(want.get('theme') || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'));
if (want.get('screen')) document.querySelector(`[data-jump="${want.get('screen')}"]`)?.click();

