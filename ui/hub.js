import { pretend, wave } from './wave.js';
import { PILLS, FLOWS, THEMES, colors, dress, isColor, onDark, ramp, surprise } from './color.js';
import { h, icon, nice, ago, bytes, MAC, CMD } from './dom.js';
const { core: { invoke }, event: { listen }, window: { getCurrentWindow } } = window.__TAURI__;
const win = getCurrentWindow();
const ib = (n, label, onclick, on) => h('button.ic' + (on ? '.on' : ''), { title: label, 'aria-label': label, onclick }, icon(n));
const btn = (t, onclick, cls = '') => h('button.btn' + cls, { onclick }, t);
const toastEl = h('div', { id: 'toast', role: 'status' }); let tt;
const toast = t => { toastEl.textContent = t; toastEl.classList.add('on'); clearTimeout(tt); tt = setTimeout(() => toastEl.classList.remove('on'), 3400); };
const call = async (c, a) => { try { return await invoke(c, a); } catch (e) { toast(String(e)); throw e; } };
const quiet = f => (...a) => f(...a)?.catch?.(() => {});
const nf = new Intl.NumberFormat(), keys = s => s.split('+').map(k => h('kbd', {}, k));
const clock = ms => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
const span = s => s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s % 3600 / 60)).padStart(2, '0')}:${String(Math.floor(s % 60)).padStart(2, '0')}` : `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
const debounce = (f, ms) => { let t; const d = (...a) => { clearTimeout(t); t = setTimeout(() => { t = 0; f(...a); }, ms); }; return d; };
let S, page = 'home', main;
const langName = c => S.langs.find(l => l.code === c)?.name ?? c;
const theme = () => dress(S.settings);
matchMedia('(prefers-color-scheme:dark)').onchange = () => S && theme();
const waiting = []; // changes that are on their way to the program
const load = async () => { S = await invoke('get_state'); Object.assign(S.settings, ...waiting); S.langs.sort((a, b) => a.name.localeCompare(b.name)); theme(); };
/** One change after the other, each on top of what the program has by then: two quick clicks never undo each other. */
let saving = Promise.resolve();
const save = patch => {
  waiting.push(patch); Object.assign(S.settings, patch);
  const p = saving.then(async () => { try { await call('save_settings', { settings: { ...(await invoke('get_state')).settings, ...patch } }); } finally { waiting.splice(waiting.indexOf(patch), 1); await load(); } });
  saving = p.catch(() => {}); return p;
};
/** Headings, lists and bold, as elements. Never HTML from the text itself. */
const markdown = t => {
  const bold = x => x.split(/\*\*(.+?)\*\*/).map((p, i) => i % 2 ? h('b', {}, p) : p), out = []; let ul;
  for (const l of t.split('\n')) { const m = /^\s*(?:[-*•]|\d+\.)\s+(.*)/.exec(l); if (m) { if (!ul) out.push(ul = h('ul')); ul.append(h('li', {}, bold(m[1]))); continue; } if (!l.trim()) continue; ul = null; const g = /^#+\s*(.*)/.exec(l); out.push(g ? h('h3', {}, g[1]) : h('p', {}, bold(l))); }
  return out;
};
/** Two-step delete instead of a dialog. */
const sure = (b, label, f) => { if (b.dataset.s) return f(); b.dataset.s = 1; const old = [...b.childNodes]; b.classList.add('bad'); b.replaceChildren(label); if (b.classList.contains('ic')) b.style.width = 'auto'; setTimeout(() => { if (b.isConnected) { delete b.dataset.s; b.replaceChildren(...old); b.style.width = ''; b.classList.remove('bad'); } }, 2600); };
const titlebar = extra => h('div', { id: 'top', 'data-tauri-drag-region': '' }, extra, ib2('min', 'Minimise', () => win.minimize()), !extra && ib2('max', 'Maximise', () => win.toggleMaximize()), ib2('x', 'Close', () => win.close(), 'close'));
const ib2 = (n, l, f, c) => h('button' + (c ? '.' + c : ''), { 'aria-label': l, onclick: f }, icon(n));

const pages = {
  async home(root) {
    const [ins] = await Promise.all([invoke('insights')]), t = ins.total, q = h('input', { type: 'text', placeholder: 'Search what you’ve said', 'aria-label': 'Search transcripts' }), box = h('div');
    const hr = new Date().getHours();
    root.append(h('h1', {}, hr < 5 ? 'Still up?' : hr < 12 ? 'Good morning' : hr < 18 ? 'Good afternoon' : 'Good evening'));
    const hw = h('div'); wave(hw, { bars: 15, width: 84, height: 38 }).set('mark');
    root.append(h('div.hero', {}, hw, h('div.grow', {}, h('div.t', {}, 'Hold ', ...keys(S.settings.shortcuts.dictate), ' and speak'), h('p', {}, 'Let go, and your words are typed wherever your cursor is. Nothing leaves this computer.'))));
    if (t.count) root.append(h('div.stats', {}, stat(nf.format(t.words), 'words dictated'), stat(t.seconds > 5 ? Math.round(t.words / t.seconds * 60) : '–', 'words per minute'), stat(ins.streak, ins.streak === 1 ? 'day in a row' : 'days in a row')));
    root.append(q, box);
    let n = 0, day = '', run = 0;
    const more = async reset => {
      if (reset) { n = 0; day = ''; }
      const mine = ++run, rows = await call('history', { query: q.value, offset: n });
      if (mine !== run) return; // a newer search has started
      if (reset) box.replaceChildren();
      if (!rows.length && !n) return box.append(h('div.empty', {}, h('b', {}, q.value ? 'No matches' : 'Your words will show up here'), q.value ? 'Try another word.' : S.settings.retention === 'never' ? 'Kontho is set not to keep transcripts.' : 'Click into any text box, then hold the shortcut and talk.'));
      for (const r of rows) { const d = new Date(r.ts).toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' }); if (d !== day) box.append(h('div.day', {}, d === new Date().toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' }) ? 'Today' : d)); day = d; box.append(entry(r)); }
      n += rows.length;
      if (rows.length === 60) { const b = btn('Show more', () => { b.remove(); more(); }); box.append(b); }
    };
    q.oninput = debounce(() => more(true), 160);
    root.refresh = w => w === 'history' && !root.querySelector('textarea') && more(true);
    await more(true);
  },
  async insights(root) {
    const d = await invoke('insights'), t = d.total;
    root.append(h('h1', {}, 'Insights'), h('p.lede', {}, 'Counted on this computer, from your own dictation.'));
    if (!t.count) return root.append(h('div.empty', {}, h('b', {}, 'Nothing to count yet'), 'Dictate something and come back.'));
    const saved = Math.max(0, t.words / 40 - t.seconds / 60);
    root.append(h('div.stats', {}, stat(nf.format(t.words), 'words'), stat(t.seconds > 5 ? Math.round(t.words / t.seconds * 60) : '–', 'words per minute'), stat(saved < 90 ? `${Math.round(saved)} min` : `${(saved / 60).toFixed(1)} h`, 'saved vs typing at 40 wpm'), stat(d.streak, 'day streak'), stat(nf.format(t.fixes), 'automatic fixes')));
    root.append(h('h2', {}, 'Words per day, last 30 days'), columns(d.days));
    const rows = (title, list, name) => { if (!list.length) return; const m = Math.max(...list.map(x => x.words), 1); root.append(h('h2', {}, title), h('div.bars', {}, ...list.flatMap(x => [h('span', {}, name(x)), h('i', { style: `width:${x.words / m * 100}%` }), h('span.soft', {}, nf.format(x.words))]))); };
    rows('Where you dictate', d.apps, x => nice(x.app)); rows('Languages', d.langs.filter(x => x.lang), x => langName(x.lang));
  },
  async dictionary(root) {
    const a = h('input', { type: 'text', placeholder: 'Word or name, e.g. Kontho', 'aria-label': 'Word' }), b = h('input', { type: 'text', placeholder: 'Replace with (optional)', 'aria-label': 'Replacement' }), box = h('div');
    root.append(h('h1', {}, 'Dictionary'), h('p.lede', {}, 'Names and jargon Kontho should get right. It listens for these words, and always spells them your way. Fix a name in your history and it’s learned here.'));
    let id = null;
    root.append(h('form', { onsubmit: quiet(async e => { e.preventDefault(); await call('save_word', { id, phrase: a.value, replacement: b.value || null }); id = null; a.value = b.value = ''; a.focus(); draw(); }) }, h('div.row', {}, a, b, h('button.btn.pri', {}, 'Save'))), many('One on each line:\nKontho\nconfo = Kontho', (phrase, to) => call('save_word', { id: null, phrase, replacement: to || null }), () => draw()), box);
    const draw = async () => { const l = await invoke('dictionary'); box.replaceChildren(...(l.length ? l.map(w => h('div.item', { style: 'grid-template-columns:1fr auto' }, h('div', {}, w.replacement ? [h('span.soft', {}, w.phrase, ' → '), w.replacement] : w.phrase, h('div.meta', {}, w.source === 'learned' ? 'Learned from your correction' : '', w.used ? `${w.source === 'learned' ? ' · ' : ''}used ${w.used}×` : '')), h('div.acts', {}, ib('star', w.starred ? 'Unstar' : 'Star', async () => { await call('star_word', { id: w.id, on: !w.starred }); draw(); }, w.starred), ib('edit', 'Edit', () => { id = w.id; a.value = w.phrase; b.value = w.replacement ?? ''; a.focus(); }), delb('dictionary', w.id, draw)))) : [h('div.empty', {}, h('b', {}, 'No words yet'), 'Start with your own name.')])); };
    root.refresh = w => w === 'dictionary' && draw(); await draw();
  },
  async snippets(root) {
    const a = h('input', { type: 'text', placeholder: 'When I say… e.g. my address', 'aria-label': 'Phrase' }), b = h('textarea', { placeholder: 'Type this…', 'aria-label': 'Text' }), box = h('div'); let id = null;
    root.append(h('h1', {}, 'Snippets'), h('p.lede', {}, 'Say a short phrase and Kontho types the long version.'), h('form', { onsubmit: quiet(async e => { e.preventDefault(); await call('save_snippet', { id, trigger: a.value, body: b.value }); id = null; a.value = b.value = ''; draw(); }) }, a, h('div', { style: 'height:8px' }), b, h('div.row', { style: 'margin-top:8px;justify-content:flex-end' }, h('button.btn.pri', {}, 'Save'))), many('One on each line:\nmy address = 12 Lake Road, Dhaka', (trigger, body) => { if (!body) throw 'no text'; return call('save_snippet', { id: null, trigger, body }); }, () => draw()), box);
    const draw = async () => { const l = await invoke('snippets'); box.replaceChildren(...(l.length ? l.map(w => h('div.item', { style: 'grid-template-columns:1fr auto' }, h('div', {}, h('b', {}, `“${w.trigger}”`), h('div.txt.soft', {}, w.body)), h('div.acts', {}, ib('edit', 'Edit', () => { id = w.id; a.value = w.trigger; b.value = w.body; a.focus(); }), delb('snippets', w.id, draw)))) : [h('div.empty', {}, h('b', {}, 'No snippets yet'), 'Good first ones: your address, a meeting link, a sign-off.')])); }; await draw();
  },
  async style(root) {
    root.append(h('h1', {}, 'Style'), h('p.lede', {}, 'How finished text looks, depending on the app you’re in.'));
    const O = [['formal', 'Formal', 'Free at noon? Let me know.'], ['casual', 'Casual', 'Free at noon? Let me know'], ['veryCasual', 'Very casual', 'free at noon? let me know'], ['excited', 'Excited', 'Free at noon? Let me know!']];
    for (const [k, t, d] of [['personal', 'Personal messages', MAC ? 'Messages, WhatsApp, Telegram, Discord' : 'WhatsApp, Telegram, Discord, Messenger'], ['work', 'Work messages', 'Slack, Teams, Notion, Word'], ['email', 'Email', MAC ? 'Mail, Gmail, Outlook' : 'Outlook, Gmail, Thunderbird'], ['other', 'Everything else', 'All other apps']]) {
      const o = h('div.opts', {}, ...O.map(([v, n, ex]) => h('button.opt', { 'aria-pressed': S.settings.styles[k] === v, onclick: quiet(async () => { await save({ styles: { ...S.settings.styles, [k]: v } }); o.querySelectorAll('button').forEach((x, i) => x.setAttribute('aria-pressed', O[i][0] === v)); }) }, h('b', {}, n), h('span', {}, ex))));
      root.append(h('h2', {}, t), h('span.soft.small', {}, d), o);
    }
    root.append(h('h2', {}, 'App categories'), h('p.soft.small', {}, 'Tell Kontho what kind of app something is, by its name.'));
    const box = h('div'), name = h('input', { type: 'text', placeholder: MAC ? 'e.g. slack' : 'app.exe', 'aria-label': 'Program name' }), sel = h('select', { style: 'width:auto', 'aria-label': 'Category' }, ...['personal', 'work', 'email', 'other'].map(x => h('option', {}, x)));
    const draw = () => box.replaceChildren(h('div.chips', { style: 'margin:10px 0' }, ...Object.entries(S.settings.appCategories).map(([a, c]) => h('button.chip', { title: 'Remove', onclick: quiet(async () => { const m = { ...S.settings.appCategories }; delete m[a]; await save({ appCategories: m }); draw(); }) }, nice(a), h('small', {}, c), h('span', {}, '×')))));
    root.append(box, h('div.row', {}, name, sel, btn('Add', quiet(async () => { if (!name.value.trim()) return; await save({ appCategories: { ...S.settings.appCategories, [MAC ? exeName(name.value) : name.value.trim().toLowerCase()]: sel.value } }); name.value = ''; draw(); })))); draw();
  },
  async scratchpad(root) {
    root.append(h('div.row', {}, h('h1.grow', {}, 'Scratchpad'), h('span.soft.small', {}, ...keys(S.settings.shortcuts.scratchpad || '–'))), h('p.lede', {}, 'A place to think out loud. Click in and dictate.'));
    const list = h('div.list'), pane = h('div'); root.append(h('div.split', {}, list, pane)); let cur;
    const draw = async () => { const l = await invoke('notes'); list.replaceChildren(btn('New note', () => open(null)), ...l.map(n => h('button', { 'aria-current': n.id === cur ? 'true' : null, onclick: () => open(n) }, (n.pinned ? '★ ' : '') + (n.body.trim().split('\n')[0] || 'Empty note'), h('small', {}, new Date(n.modified).toLocaleDateString())))); return l; };
    const open = n => { cur = n?.id ?? null; pane.replaceChildren(editor(n, id => { cur = id; draw(); }, async () => { const l = await draw(); open(l[0]); })); draw(); };
    open((await draw())[0]);
    root.refresh = w => w === 'notes' && draw();
  },
  async meetings(root, id) {
    if (id) return meeting(root, id);
    const live = S.meeting;
    root.append(h('h1', {}, 'Meetings'), h('p.lede', {}, 'Records your microphone and what your computer plays, and writes it down live. No bot joins the call. Let people know you’re taking notes.'));
    const lang = h('select', { style: 'width:auto', 'aria-label': 'Meeting language' }, ...S.settings.languages.map(l => h('option', { value: l }, langName(l))));
    const where = h('select', { style: 'width:auto', 'aria-label': 'Kind of meeting' }, h('option', { value: '' }, 'Online call'), h('option', { value: '1' }, 'In this room'));
    const start = quiet(async title => { const i = await call('start_meeting', { title, lang: lang.value, room: !!where.value }); await load(); go('meetings', i); });
    root.append(h('div.hero', {}, h('div.grow', {}, h('div.t', {}, live ? 'Recording now' : 'Start meeting notes')), live ? btn('Open', () => go('meetings', live.id), '.pri') : [where, lang, btn('Record', () => start(null), '.pri')]));
    root.append(recording(root));
    const next = h('div'); root.append(next);
    const upcoming = async () => {
      if (!S.settings.calendars.length) return next.replaceChildren(h('p.soft.small', {}, 'Add your calendar in ', h('button.link', { onclick: () => go('settings', 'meetings') }, 'Settings'), ' to see what’s next and be asked when it starts.'));
      const { events, errors } = await invoke('upcoming'), l = events.filter(e => e.end > Date.now()).slice(0, 6);
      next.replaceChildren(h('h2', {}, 'Coming up'), ...errors.map(e => h('p.small.warn', {}, e)), ...(l.length ? l.map(e => h('div.item', { style: 'grid-template-columns:104px 1fr auto' }, h('time', {}, new Date(e.start).toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit' })), h('div', {}, e.title, e.place && h('div.meta', {}, e.place)), h('div.acts', {}, !live && btn('Record', () => start(e.title))))) : [h('p.soft', {}, 'Nothing in the next seven days.')]), h('h2', {}, 'Recorded'));
    };
    root.refresh = w => w === 'calendar' ? upcoming() : w === 'meetings' && main.current === root && go('meetings');
    await upcoming();
    const l = await invoke('meetings');
    if (l.length) {
      const q = h('input', { type: 'search', placeholder: S.llm.ready ? 'Search every meeting, or ask a question and press Enter' : 'Search every meeting', 'aria-label': 'Search meetings' }), out = h('div.found');
      const find = debounce(async () => { const w = q.value.trim(); if (w.length < 2) return out.replaceChildren(); const r = await call('search_meetings', { query: w }); if (q.value.trim() !== w) return; out.replaceChildren(...(r.length ? r.map(x => h('button.hit', { onclick: () => go('meetings', x.id) }, h('small', {}, [x.title, new Date(x.started).toLocaleDateString([], { day: 'numeric', month: 'short' }), x.speaker && `${x.speaker}, ${span(x.start)}`].filter(Boolean).join(' · ')), h('span', {}, around(x.text, w)))) : [h('p.soft.small', {}, S.llm.ready ? 'No line has exactly these words. Press Enter to ask it as a question.' : 'No meeting has these words.')])); }, 180);
      const askIt = quiet(async () => { const w = q.value.trim(); if (!w || !S.llm.ready) return; out.replaceChildren(h('p.soft', {}, 'Reading your meetings…')); const a = await call('ask_meetings', { question: w }).catch(e => { out.replaceChildren(); throw e; }); out.replaceChildren(h('div.md.answer', {}, ...markdown(a))); });
      q.oninput = find; q.onkeydown = e => { if (e.key === 'Enter') askIt(); }; next.after(h('div', { style: 'margin:6px 0 10px' }, q, out));
    }
    root.append(...(l.length ? l.map(m => h('div.item', { style: 'grid-template-columns:1fr auto' }, h('div', { onclick: () => go('meetings', m.id), role: 'button', tabIndex: 0, onkeydown: e => e.key === 'Enter' && go('meetings', m.id) }, h('b', {}, m.title), h('div.meta', {}, new Date(m.started).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' }), m.ended ? ` · ${span((m.ended - m.started) / 1000)}` : ' · recording', ` · ${m.lines} lines`)), h('div.acts', {}, delb('meetings', m.id, () => go('meetings'))))) : [h('div.empty', {}, h('b', {}, 'No meetings yet'), 'Press Record when your next call starts.')]));
  },
  clipboard, focus, settings,
};
/** The part of a text around the words that were looked for. */
const around = (t, w) => { const i = t.toLowerCase().indexOf(w.toLowerCase()); return i < 0 ? t.slice(0, 160) : [i > 70 ? '…' : '', t.slice(Math.max(0, i - 70), i), h('mark', {}, t.slice(i, i + w.length)), t.slice(i + w.length, i + w.length + 100), t.length > i + w.length + 100 ? '…' : '']; };
const stat = (v, l) => h('div.stat', {}, h('b', {}, String(v)), h('span', {}, l));
/** A video or sound file that is there already: choose or drop it, say who speaks, and get the transcript. */
function recording(root) {
  const el = h('div.file'), dl = downloader(), put = (...k) => el.replaceChildren(...k.filter(Boolean));
  const ask = () => put(h('div.grow', {}, h('b', {}, 'Have a recording already?'), h('small', {}, 'Drop a video or sound file here. Kontho writes down who said what, on this computer.')), btn('Choose a file', quiet(async () => { const p = await call('choose_recording'); if (p) await look(p); })));
  const look = async path => {
    if (S.import) return toast('Another recording is still being written down.');
    const f = await call('look_at_recording', { path }), L = S.settings.languages;
    const lang = h('select', { 'aria-label': 'Language spoken' }, ...L.map(l => h('option', { value: l }, l === 'bn' ? 'Bengali, with English in between' : langName(l))));
    const n = h('select', { 'aria-label': 'How many people speak' }, h('option', { value: '' }, 'Not sure'), ...Array.from({ length: 10 }, (_, i) => h('option', { value: i + 1 }, String(i + 1))));
    const voice = !S.speakerModel && h('input', { type: 'checkbox', checked: true });
    const ok = btn('Write it down', quiet(async () => {
      ok.disabled = true;
      try { if (voice?.checked) { await dl.get('speaker_download', {}, 'the voice model', 'speakers'); await load(); } await call('import_recording', { path, lang: lang.value, people: +n.value || null }); await load(); if (main.current === root) busy(); } finally { ok.disabled = false; }
    }), '.pri');
    put(h('div.grow', {}, h('b', {}, f.name), h('small', {}, f.seconds ? span(f.seconds) : '')), h('label', {}, 'Language', lang), h('label', {}, 'People', n), btn('Cancel', ask), ok, voice && h('label.wide', {}, voice, 'Tell the speakers apart (a 29 MB download, only this once)'), dl.el);
  };
  const busy = () => {
    const bar = h('i'), t = h('small'), said = h('p.soft'), t0 = Date.now(); let a0;
    put(h('div.grow', {}, h('b', {}, `Writing down ${S.import.name}`), t), btn('Stop', () => call('stop_import')), h('div.wide', {}, h('div.prog', {}, bar), said));
    el.step = p => { a0 ??= p.at; const done = p.of ? Math.min(1, p.at / p.of) : 0, left = (Date.now() - t0) / 1000 * (p.of - p.at) / (p.at - a0); bar.style.width = done * 100 + '%'; t.textContent = !p.of ? 'Opening…' : done > .995 ? 'Sorting out who is who…' : `${span(p.at)} of ${span(p.of)}` + (p.at - a0 > 30 && left > 1 ? `, about ${left < 90 ? `${Math.ceil(left / 5) * 5} seconds` : `${Math.round(left / 60)} minutes`} left` : ''); said.textContent = p.text; };
    el.step(S.import);
  };
  root.drop = quiet(async e => { el.classList.toggle('over', e.type !== 'tauri://drag-drop' && e.type !== 'tauri://drag-leave'); if (e.type === 'tauri://drag-drop' && e.payload.paths?.length) await look(e.payload.paths[0]); });
  root.import = p => { if (!p.over) return S.import && el.step?.(p); if (p.id) go('meetings', p.id); else ask(); };
  S.import ? busy() : ask();
  return el;
}
const delb = (table, id, then) => { const b = ib('del', 'Delete', () => sure(b, 'Delete?', quiet(async () => { await call('remove', { table, id }); then(); }))); return b; };
let sound;
function entry(r) {
  const txt = h('div.txt', {}, r.text || '(nothing)');
  const edit = () => { const t = h('textarea', { value: r.text, 'aria-label': 'Edit transcript' }); const done = async ok => { if (ok && t.value !== r.text) { const l = await call('edit_history', { id: r.id, text: t.value }); r.text = t.value; if (l.length) toast(`Added ${l.join(', ')} to your dictionary`); } txt.textContent = r.text; t.parentNode.replaceWith(txt); }; const f = h('div', {}, t, h('div.row', { style: 'margin-top:6px' }, btn('Save', () => done(true), '.pri'), btn('Cancel', () => done(false)))); txt.replaceWith(f); t.focus(); };
  const again = async () => { toast('Listening again…'); r.text = await call('retry_history', { id: r.id, lang: null }); txt.textContent = r.text; };
  const del = ib('del', 'Delete', () => sure(del, 'Delete?', quiet(() => call('delete_history', { id: r.id }))));
  return h('div.item', {}, h('time', {}, clock(r.ts)), h('div', {}, txt, h('div.meta', {}, [nice(r.app ?? ''), S.settings.languages.length > 1 && r.lang ? langName(r.lang) : '', r.kind === 'command' ? `Command: ${r.raw}` : ''].filter(Boolean).join(' · '))),
    h('div.acts', {}, ib('copy', 'Copy', async () => { await call('copy_text', { text: txt.isConnected && r.text ? txt.textContent : r.text }); toast('Copied'); }), r.audio && ib('play', 'Play recording', quiet(async () => { sound?.pause(); sound = new Audio(await call('history_audio', { id: r.id })); sound.play(); })), r.audio && r.kind !== 'command' && ib('redo', 'Transcribe again', quiet(again)), r.kind !== 'command' && r.raw && r.raw !== r.text && ib('undo', 'Show exactly what was said', e => { const b = e.currentTarget, on = b.classList.toggle('on'); txt.textContent = on ? r.raw : r.text; b.title = on ? 'Show the cleaned-up text' : 'Show exactly what was said'; b.setAttribute('aria-label', b.title); }), ib('edit', 'Edit', edit), del));
}
/** Many lines at once, as "wrong = right" or just "word". */
const many = (hint, one, done) => { const t = h('textarea', { placeholder: hint, 'aria-label': 'One on each line' }), b = btn('Add all', quiet(async () => { let n = 0; const bad = []; b.disabled = true; try { for (const l of t.value.split(/\r?\n/)) { if (!l.trim()) continue; const m = l.match(/^(.*?)\s*(?:=|→|\t|->)\s*(.*)$/); try { await one((m ? m[1] : l).trim(), m ? m[2].trim() : ''); n++; } catch { bad.push(l); } } } finally { b.disabled = false; } t.value = bad.join('\n'); toast(`Added ${n}${bad.length ? `. ${bad.length} could not be added and stay in the box.` : ''}`); done(); }), '.pri'); return h('details.more', { style: 'margin-top:10px' }, h('summary', {}, 'Add many at once'), t, h('div.row', { style: 'margin-top:8px;justify-content:flex-end' }, b)); };
function editor(n, saved, gone) {
  let id = n?.id ?? null, pin = !!n?.pinned, busy = Promise.resolve();
  const t = h('textarea.paper', { value: n?.body ?? '', placeholder: 'Start typing, or hold the shortcut and talk…', 'aria-label': 'Note' });
  // One save at a time, so a new note cannot be created twice.
  const store = () => busy = busy.then(async () => { if (!id && !t.value.trim()) return; const x = id; id = await call('save_note', { id, body: t.value, pinned: pin }); if (x !== id) saved?.(id); }).catch(() => {});
  t.oninput = debounce(store, 350); t.onblur = store;
  if (!gone) return t;
  const ai = btn('Polish', quiet(async () => { ai.disabled = true; try { const r = await call('polish_text', { text: t.value }); t.value = r.text; await store(); if (r.rulesOnly) toast('Tidied with built-in rules. For real rewrites, add the AI writer in Settings.'); } finally { ai.disabled = false; } }));
  const re = S.llm.ready && S.settings.rewrites.length > 0 && h('select', { style: 'width:auto', 'aria-label': 'Rewrite', onchange: quiet(async e => { const r = e.target.value; e.target.selectedIndex = 0; re.disabled = true; try { t.value = await call('rewrite_text', { id: r, text: t.value }); await store(); } finally { re.disabled = false; } }) }, h('option', { value: '' }, 'Rewrite as…'), ...S.settings.rewrites.map(r => h('option', { value: r.id }, r.name)));
  const d = ib('del', 'Delete note', () => sure(d, 'Delete?', quiet(async () => { if (id) await call('remove', { table: 'notes', id }); gone(); })));
  const p = ib('pin', 'Pin', () => { pin = !pin; p.classList.toggle('on', pin); store(); }, pin);
  return h('div', {}, h('div.row', { style: 'justify-content:flex-end' }, re, ai, ib('copy', 'Copy', async () => { await call('copy_text', { text: t.value }); toast('Copied'); }), p, d), t);
}
async function meeting(root, id) {
  let m = await call('meeting', { id }); const live = S.meeting?.id === id;
  const title = h('input.title', { type: 'text', value: m.title, 'aria-label': 'Title' }), notes = h('textarea', { value: m.notes, placeholder: 'Your own notes…', 'aria-label': 'Notes' }), sum = h('textarea', { value: m.summary, placeholder: 'Write a summary, or let Kontho do it', 'aria-label': 'Summary', style: 'min-height:190px', hidden: true });
  const read = h('div.md', { tabIndex: 0, role: 'button', title: 'Click to edit', onclick: () => { if (getSelection().toString()) return; read.hidden = true; sum.hidden = false; sum.focus(); }, onkeydown: e => e.key === 'Enter' && (e.preventDefault(), read.click()) }), showSum = () => { read.replaceChildren(...(sum.value.trim() ? markdown(sum.value) : [h('span.soft', {}, 'No summary yet. Click to write one, or press Summarise.')])); read.hidden = false; sum.hidden = true; };
  sum.onblur = showSum; showSum();
  const store = () => call('save_meeting', { id, title: title.value || 'Untitled', notes: notes.value, summary: sum.value }).catch(() => {}); const d = debounce(store, 400); title.oninput = notes.oninput = sum.oninput = d;
  const hw = h('div'); const w = wave(hw, { bars: 15, width: 84, height: 30, travel: S.settings.barTravel }); if (live) w.set('listen');
  const segs = h('div'), put = s => { segs.querySelector('.empty')?.remove(); const n = h('div.seg' + (s.speaker === 'You' ? '' : '.o'), { 'data-t': s.start, 'data-who': s.speaker }, h('b', live ? {} : { title: 'Click to name this speaker', role: 'button', tabIndex: 0, onclick: () => rename(n), onkeydown: e => e.key === 'Enter' && rename(n) }, h('span', {}, s.speaker), h('small', {}, span(s.start))), h('div', {}, s.text)); const after = [...segs.children].findLast(x => +x.dataset.t <= s.start); after ? after.after(n) : segs.prepend(n); };
  const md = () => `# ${title.value}\n\n${sum.value ? sum.value + '\n\n' : ''}${notes.value ? `## Notes\n\n${notes.value}\n\n` : ''}## Transcript\n\n` + [...segs.querySelectorAll('.seg')].map(s => `**${s.dataset.who}** (${s.querySelector('b small').textContent}): ${s.children[1].textContent}`).join('\n\n');
  const plain = () => `${title.value}\n${new Date(m.started).toLocaleString([], { dateStyle: 'long', timeStyle: 'short' })}\n\n` + (sum.value ? `${sum.value}\n\n` : '') + (notes.value ? `Notes\n${notes.value}\n\n` : '') + [...segs.querySelectorAll('.seg')].map(s => `${s.dataset.who} (${s.querySelector('b small').textContent})\n${s.children[1].textContent}`).join('\n\n') + '\n';
  /** Give a speaker a name, everywhere in this meeting. */
  const rename = n => {
    const from = n.dataset.who, i = h('input', { type: 'text', value: /^(Speaker( \d+)?|Others|Room)$/.test(from) ? '' : from, placeholder: from, 'aria-label': `Name for ${from}` }), sp = n.querySelector('b span'); let over;
    const done = async ok => { if (over) return; over = true; const to = i.value.trim(); i.replaceWith(sp); if (!ok || !to || to === from) return; await call('rename_speaker', { id, from, to }); segs.querySelectorAll('.seg').forEach(x => { if (x.dataset.who === from) { x.dataset.who = to; x.querySelector('b span').textContent = to; } }); };
    i.onclick = e => e.stopPropagation(); i.onkeydown = e => { e.stopPropagation(); if (e.key === 'Enter') quiet(done)(true); if (e.key === 'Escape') done(false); }; i.onblur = () => quiet(done)(true); sp.replaceWith(i); i.focus();
  };
  const strip = h('div.slides'), shots = async () => {
    const l = await invoke('slide_list', { id }); if (!l.length) return strip.replaceChildren();
    strip.replaceChildren(...await Promise.all(l.map(async n => { const src = await invoke('slide', { id, name: n }), g = h('img', { src, alt: `Screen at ${span(+n)}` }); return h('button', { title: 'Enlarge', onclick: () => { const v = h('div', { onclick: () => v.remove(), tabIndex: 0, onkeydown: e => e.key === 'Escape' && v.remove() }, h('img', { src, alt: g.alt }), h('div.row', { onclick: e => e.stopPropagation() }, btn('Close', () => v.remove()), btn('Delete picture', quiet(async () => { await call('delete_slide', { id, name: n }); v.remove(); shots(); }), '.bad'))); v.id = 'view'; document.body.append(v); v.focus(); } }, g, h('small', {}, span(+n))); })));
  };
  const go2 = btn('Summarise', quiet(async () => { go2.disabled = true; go2.textContent = 'Summarising…'; try { await store(); sum.value = await call('summarise_meeting', { id }); showSum(); } finally { go2.disabled = false; go2.textContent = 'Summarise'; } }));
  root.append(btn('← Meetings', () => go('meetings')), h('div', { style: 'height:16px' }), title, h('p.soft', {}, new Date(m.started).toLocaleString([], { dateStyle: 'long', timeStyle: 'short' })));
  if (live) { const t = h('div.t.grow'), tick = () => { if (main.current !== root) return clearInterval(iv); t.textContent = `Recording ${span((Date.now() - S.meeting.started) / 1000)}`; }, iv = setInterval(tick, 1000); root.append(h('div.hero', {}, hw, t, btn('Stop', quiet(async () => { await call('stop_meeting'); await load(); go('meetings', id); }), '.pri'))); tick(); }
  root.append(h('h2', {}, 'Notes'), notes, !live ? h('div', {}, h('div.row', {}, h('h2.grow', {}, 'Summary'), go2, btn('Copy all', async () => { await call('copy_text', { text: md() }); toast('Copied as Markdown'); }), btn('Save as file', quiet(async () => toast(`Saved to ${await call('save_transcript', { name: title.value, text: plain() })}`)))), read, sum) : '', strip, h('h2', {}, 'Transcript'), segs);
  root.refresh = w => w === `slides:${id}` && shots(); shots();
  root.summary = p => { if (p.meeting !== id) return; if (p.text) { sum.value = p.text; showSum(); if (p.title) title.value = p.title; go2.textContent = 'Summarise'; } else go2.textContent = p.of > 1 ? `Reading part ${p.step} of ${p.of}…` : 'Summarising…'; };
  m.segments.length ? m.segments.forEach(put) : segs.append(h('div.empty', {}, live ? 'Listening. Sentences appear when someone pauses.' : 'Nobody was heard in this recording.'));
  root.segment = s => { if (s.meeting === id) { const end = main.scrollHeight - main.scrollTop - main.clientHeight < 90; put(s); w.level(.25); if (end) main.scrollTo({ top: 1e9, behavior: 'smooth' }); } };
}
function columns(days) {
  const by = Object.fromEntries(days.map(d => [d.day, d.words])), L = Array.from({ length: 30 }, (_, i) => { const d = new Date(); d.setHours(12); d.setDate(d.getDate() - 29 + i); return { d, n: by[`${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`] ?? 0 }; });
  const max = Math.max(...L.map(x => x.n), 1), W = 780, H = 150, s = W / 30, f = d => d.toLocaleDateString([], { day: 'numeric', month: 'short' }), NS = 'http://www.w3.org/2000/svg';
  const e = (t, a, ...k) => { const n = document.createElementNS(NS, t); for (const x in a) n.setAttribute(x, a[x]); n.append(...k); return n; }, tip = h('div', { id: 'tip' }), box = h('div.chart');
  const svg = e('svg', { viewBox: `0 -16 ${W} ${H + 38}`, role: 'img', 'aria-label': `Words per day for 30 days, most ${max}` }, e('line', { x1: 0, x2: W, y1: H, y2: H, stroke: 'var(--line)' }));
  L.forEach((x, i) => {
    const y = x.n ? Math.max(4, x.n / max * H) : 0, w = Math.min(16, s - 2), l = i * s + (s - w) / 2, r = Math.min(4, y);
    const g = e('g', { tabindex: x.n ? 0 : -1 }, e('rect', { class: 'h', x: i * s, y: -16, width: s, height: H + 16 }));
    if (y) g.append(e('path', { class: 'm', fill: 'var(--accent)', d: `M${l} ${H}v${-(y - r)}q0 ${-r} ${r} ${-r}h${w - 2 * r}q${r} 0 ${r} ${r}v${y - r}z` }));
    if (x.n === max && x.n) g.append(e('text', { x: i * s + s / 2, y: H - y - 6, 'text-anchor': 'middle' }, nf.format(max)));
    g.onmouseenter = g.onfocus = () => { tip.textContent = `${f(x.d)}: ${nf.format(x.n)} words`; const k = box.clientWidth / W; tip.style.left = Math.min(box.clientWidth - 70, Math.max(70, (i + .5) * s * k)) + 'px'; tip.style.top = (H - y + 8) * k - 4 + 'px'; tip.style.opacity = 1; };
    g.onmouseleave = g.onblur = () => tip.style.opacity = 0; svg.append(g);
    if (i % 7 === 1) svg.append(e('text', { x: i * s + s / 2, y: H + 17, 'text-anchor': 'middle' }, f(x.d)));
  });
  box.append(svg, tip, h('details', {}, h('summary', {}, 'Show as table'), h('table', {}, ...L.filter(x => x.n).map(x => h('tr', {}, h('th', {}, f(x.d)), h('td', {}, nf.format(x.n)))))));
  return box;
}
/** What speakers call their language themselves: "हिन्दी". Nothing if the browser doesn't know. */
const ownName = l => { const c = { yue: 'yue', sr_latn: 'sr-Latn', 'no-Bokmål': 'nb', 'no-Nynorsk': 'nn' }[l.code] ?? (/^zh/.test(l.code) ? l.code : l.code.split(/[-_]/)[0]); try { const n = new Intl.DisplayNames([c], { type: 'language', languageDisplay: 'standard' }).of(c), v = n === c ? '' : n.charAt(0).toLocaleUpperCase(c) + n.slice(1); return v === l.name ? '' : v; } catch { return ''; } };
// Asked for most often. The languages this PC is set to go first.
const WANTED = ['hi', 'ur', 'ar', 'es', 'fr', 'de', 'pt', 'zh-Hans', 'ja', 'ru', 'ko', 'tr', 'id', 'ta'];
/** Cards to choose languages from. `open`: show the downloads right away, as on the welcome page. */
function languagePicker(chosen, changed, open) {
  const here = l => S.installed.includes(packFor(l).id), first = l => l.code === 'en' ? 0 : l.code === 'bn' ? 1 : 2, get = S.langs.filter(l => !here(l));
  const pc = navigator.languages.map(x => x.split('-')[0]), rank = l => { const p = pc.indexOf(l.code.split('-')[0]), w = WANTED.indexOf(l.code); return p >= 0 && !/^ar-|Deva|Hira|Kana/.test(l.code) ? p : w >= 0 ? 50 + w : 999; };
  const top = get.filter(l => rank(l) < 999).sort((a, b) => rank(a) - rank(b)).slice(0, 10);
  const card = l => { const own = ownName(l), on = chosen.includes(l.code); return h('button.lang', { type: 'button', 'aria-pressed': on, onclick: () => { on ? chosen.splice(chosen.indexOf(l.code), 1) : chosen.push(l.code); draw(); changed?.(); } }, h('b', {}, own || l.name), h('small', {}, [own && (/[(（]/.test(own) ? l.name.split(' (')[0] : l.name), here(l) ? !open && !own && 'Ready' : bytes(packFor(l).size)].filter(Boolean).join(' · ') || 'Ready')); };
  const ready = h('div.langs'), more = h('div.langs.scroll'), q = h('input', { type: 'search', placeholder: `Search all ${S.langs.length} languages and variants`, 'aria-label': 'Search languages' });
  const draw = () => {
    const f = q.value.trim().toLowerCase(), y = more.scrollTop, hit = l => l.name.toLowerCase().includes(f) || l.code.toLowerCase() === f || ownName(l).toLowerCase().includes(f);
    const l = f ? S.langs.filter(hit) : [...get.filter(l => chosen.includes(l.code) && !top.includes(l)), ...top];
    ready.replaceChildren(...S.langs.filter(here).sort((a, b) => first(a) - first(b)).map(card));
    more.replaceChildren(...(l.length ? l.map(card) : [h('span.soft', {}, 'No language by that name.')])); more.scrollTop = y;
  };
  q.oninput = draw; draw();
  const rest = [q, more];
  return h('div.picker', {}, h('h3', {}, 'Ready to use'), ready, open ? [h('h3', {}, 'Download more'), ...rest] : h('details.more', { open: get.some(l => chosen.includes(l.code)) }, h('summary', {}, 'Download more languages'), ...rest));
}
/** The speech model a language uses: one that is here already, else the one to download. */
const packFor = l => { const p = l.packs.map(id => S.packs.find(p => p.id === id)); return p.find(p => S.installed.includes(p.id)) ?? p[0]; };
/** Bytes still to download for these languages. Several can share one model. */
const toGet = codes => [...new Set(codes.map(c => packFor(S.langs.find(l => l.code === c))))].filter(p => !S.installed.includes(p.id)).reduce((n, p) => n + p.size, 0);
function downloader(onstep) { const bar = h('i'), t = h('p.soft.small', { style: 'margin-top:6px' }), el = h('div', { hidden: true }, h('div.prog', {}, bar), t);
  /** `ids`: which downloads to follow; without it, those of the speech models. */
  const run = async (cmd, args, what, id) => { el.hidden = false; bar.style.width = 0; t.textContent = 'Starting download…'; const un = await listen('download', ({ payload: p }) => { if (id ? p.id !== id : EXTRA(p.id)) return; bar.style.width = p.done / p.total * 100 + '%'; t.textContent = p.done >= p.total ? 'Checking the download…' : `Downloading ${what}: ${bytes(p.done)} of ${bytes(p.total)}`; onstep?.(p); }); try { return await call(cmd, args); } finally { un(); el.hidden = true; } };
  return { el, get: run, run: async langs => { if (toGet(langs) || S.missing.length) { await run('download_models', { langs }, 'speech models'); await load(); } } }; }
const EXTRA = id => id === 'speakers' || S.llm.models.some(m => m.id === id);
async function clipboard(root) {
  let kind = 'all', group = '', n = 0, run = 0;
  const q = h('input', { type: 'text', placeholder: 'Search everything you copied', 'aria-label': 'Search clipboard history' }), tabs = h('div.chips', { style: 'margin:12px 0 4px' }), box = h('div'), about = h('span.soft.small.grow');
  const wipe = btn('Clear history', () => sure(wipe, 'Clear all but pinned and grouped?', quiet(async () => { const n = await call('clip_clear', { all: false }); toast(`Deleted ${n} clip${n === 1 ? '' : 's'}`); })));
  root.append(h('div.row', {}, h('h1.grow', {}, 'Clipboard'), h('span.soft.small', {}, ...keys(S.settings.shortcuts.clipboard || '–'))), h('p.lede', {}, 'Everything you copy, kept on this computer. Press the shortcut in any app to search it and paste.'));
  if (!S.settings.clipOn) root.append(h('div.hero', {}, h('div.grow', {}, h('div.t', {}, 'Clipboard history is off')), btn('Turn on', quiet(async () => { await save({ clipOn: true }); go('clipboard'); }), '.pri')));
  root.append(q, tabs, box, h('div.row', { style: 'margin-top:18px' }, about, btn('Settings', () => go('settings', 'clipboard')), wipe));
  const head = async () => {
    const st = await invoke('clip_stats'); about.textContent = `${nf.format(st.count)} clips, ${bytes(st.size)}`;
    const t = (l, on, f) => h('button.chip', { 'aria-pressed': on, onclick: () => { f(); head(); draw(true); } }, l);
    tabs.replaceChildren(...[['all', 'All'], ['text', 'Text'], ['link', 'Links'], ['image', 'Pictures'], ['files', 'Files'], ['colour', 'Colours'], ['pinned', 'Pinned']].map(([k, l]) => t(l, kind === k && !group, () => { kind = k; group = ''; })), ...st.groups.map(g => t([g.name, h('small', {}, g.count)], group === g.name, () => { group = g.name; kind = 'all'; })));
  };
  const draw = async reset => {
    if (reset) n = 0;
    const mine = ++run, l = await call('clips', { query: q.value, kind, group, offset: n }); if (mine !== run) return; if (reset) box.replaceChildren();
    if (!l.length && !n) return box.append(h('div.empty', {}, h('b', {}, q.value ? 'Nothing found' : 'Nothing here yet'), q.value ? 'Try fewer letters.' : 'Copy something in any app.'));
    n += l.length; box.append(...l.map(one)); if (l.length === 60) { const b = btn('Show more', () => { b.remove(); draw(); }); box.append(b); }
  };
  const one = c => {
    const t = h('div.txt.clipped', {}, c.kind === 'image' ? '' : c.text), text = !['image', 'files'].includes(c.kind);
    if (c.kind === 'image') { const g = h('img', { alt: c.name || 'Copied picture' }); invoke('clip_image', { id: c.id, full: false }).then(u => g.src = u, () => {}); t.append(g); }
    if (c.kind === 'colour') t.prepend(h('i.sample', { style: `background:${c.text.trim()}` }));
    const edit = async () => {
      const body = text && h('textarea', { value: await call('clip_text', { id: c.id }), 'aria-label': 'Text' }), name = h('input', { type: 'text', value: c.name, placeholder: 'Name', 'aria-label': 'Name' }), grp = h('input', { type: 'text', value: c.grp, placeholder: 'Group, e.g. Work', 'aria-label': 'Group' }), was = body?.value;
      const f = h('div', {}, body, h('div.row', { style: 'margin:6px 0' }, name, grp), h('div.row', {}, btn('Save', quiet(async () => { await call('clip_organise', { id: c.id, name: name.value, group: grp.value }); if (text && body.value !== was) await call('clip_edit', { id: c.id, text: body.value }); f.remove(); head(); draw(true); }), '.pri'), btn('Cancel', () => f.replaceWith(t)))); t.replaceWith(f); (body || name).focus();
    };
    const del = ib('del', 'Delete', quiet(() => call('clip_delete', { id: c.id })));
    return h('div.item', { style: 'grid-template-columns:62px 1fr auto' }, h('time', {}, ago(c.ts)), h('div', {}, c.name && h('b', {}, c.name), t, h('div.meta', {}, [c.app && nice(c.app), c.kind === 'image' ? `${c.w} × ${c.h}` : '', c.grp, c.uses ? `pasted ${c.uses}×` : ''].filter(Boolean).join(' · '))),
      h('div.acts', {}, ib('copy', 'Copy', async () => { await call('clip_paste', { ids: [c.id], how: '', into: false }); toast('Copied'); }), ib('pin', c.pinned ? 'Unpin' : 'Pin', quiet(() => call('clip_pin', { id: c.id, on: !c.pinned })), c.pinned), ib('edit', 'Edit, name or group', quiet(edit)), del));
  };
  q.oninput = debounce(() => draw(true), 120);
  root.refresh = w => { if (w === 'clips' && !box.querySelector('textarea,input')) { head(); draw(true); } };
  await Promise.all([head(), draw(true)]);
}
/** Chips that can be removed, and a box to add more. */
function tags(k, placeholder, tidy = x => x.trim()) {
  const box = h('div.chips'), i = h('input', { type: 'text', placeholder, 'aria-label': placeholder });
  const draw = () => box.replaceChildren(...S.settings[k].map(v => h('button.chip', { type: 'button', title: 'Remove', onclick: quiet(async () => { await save({ [k]: S.settings[k].filter(x => x !== v) }); draw(); }) }, k === 'focusSites' ? v : nice(v), h('span', {}, '×')))); draw();
  return h('form', { style: 'margin-top:8px', onsubmit: quiet(async e => { e.preventDefault(); const v = tidy(i.value); if (!v) return; if (!S.settings[k].includes(v)) await save({ [k]: [...S.settings[k], v] }); i.value = ''; draw(); }) }, box, h('div.row', { style: 'margin-top:9px' }, i, h('button.btn', {}, 'Add')));
}
const exeName = x => { x = x.trim().toLowerCase(); return MAC ? x.replace(/\.app$/, '') : x && !x.endsWith('.exe') ? x + '.exe' : x; };
async function focus(root) {
  const on = S.focus != null, left = h('div.t'), start = m => quiet(async () => { if (!S.settings.focusApps.length && !S.settings.focusSites.length) return toast('Add an app or website to block first.'); await call('set_focus', { minutes: m }); await load(); go('focus'); })();
  const tick = () => { if (main.current !== root) return clearInterval(iv); left.textContent = S.focus ? `${span(Math.max(0, (S.focus - Date.now()) / 1000))} left` : 'On until you stop it'; }, iv = on ? setInterval(tick, 1000) : 0; if (on) tick();
  root.append(h('h1', {}, 'Focus'), h('p.lede', {}, `Kontho ${MAC ? 'hides' : 'minimises'} the apps and websites you choose while focus mode is on.`),
    h('div.hero', {}, h('div.grow', {}, on ? left : h('div.t', {}, 'Start focusing')), on ? btn('Stop', quiet(async () => { await call('set_focus', { minutes: null }); await load(); go('focus'); }), '.pri') : [btn('25 min', () => start(25), '.pri'), btn('50 min', () => start(50)), btn('Until I stop', () => start(0))]),
    h('h2', {}, 'Blocked apps'), h('p.soft.small', {}, MAC ? 'The name of the app, as Finder shows it.' : 'The program name, as Task Manager shows it.'), tags('focusApps', MAC ? 'e.g. discord' : 'e.g. discord.exe', exeName),
    h('h2', {}, 'Blocked websites'), h('p.soft.small', {}, 'A word from the page’s title. Kontho looks at the title of the open browser tab, so it ' + (MAC ? 'hides the whole browser.' : 'minimises the whole browser window.')), tags('focusSites', 'e.g. YouTube'));
  root.refresh = async w => { if (w === 'focus') { await load(); if (main.current === root) go('focus'); } };
}
/** A row of colours to choose from. `el.mark(v)` shows which one is on. */
function swatches(label, list, now, set, cls = '') {
  const el = h('div.swatches', { role: 'group', 'aria-label': label });
  for (const [v, name, c] of list) el.append(h('button.swatch' + cls, { title: name, 'aria-label': name, style: `--c:${c}`, 'data-v': v, onclick: quiet(() => set(v)) }));
  el.mark = v => [...el.children].forEach(x => x.setAttribute('aria-pressed', x.dataset.v === v)); el.mark(now); return el;
}
/** The colour of the voice bar: one colour, a ready-made gradient, or one of your own. */
function barColors(look) {
  const now = () => S.settings.barColor ?? '', flow = v => `linear-gradient(90deg in oklab,${v})`;
  const set = async v => { await save({ barColor: v }); look.dye(); draw(); invoke('bar_demo'); };
  const plain = swatches('Colour of the voice bar', PILLS.map(([v, n]) => [v, n, v || 'var(--accent)']), now(), set), ready = swatches('Gradient of the voice bar', FLOWS.map(([v, n]) => [v, n, flow(v)]), now(), set, '.flow');
  const any = h('input', { type: 'color', 'aria-label': 'Any colour' }), anyBox = h('label.swatch.any', { title: 'Any colour' }, any); plain.append(anyBox);
  any.oninput = () => anyBox.style.setProperty('--c', any.value); any.onchange = quiet(() => set(any.value));
  const mine = h('div.row.mine'), draw = () => {
    const v = now(), c = colors(S.settings), own = c.length > 1 ? c : FLOWS[0][0].split(','), put = i => e => { const n = [...own]; n[i] = e.target.value; return set(n.join()); };
    if (isColor(v)) any.value = v; const other = isColor(v) && !PILLS.some(p => p[0] === v); anyBox.dataset.v = other ? v : '-'; other ? anyBox.style.setProperty('--c', v) : anyBox.style.removeProperty('--c');
    plain.mark(v); ready.mark(v);
    mine.replaceChildren(...own.map((x, i) => h('label.swatch.any', { title: `Colour ${i + 1}`, style: `--c:${x}` }, h('input', { type: 'color', value: x, 'aria-label': `Gradient colour ${i + 1}`, onchange: quiet(put(i)) }))),
      own.length < 3 ? btn('Add a third', quiet(() => set([...own, FLOWS[4][0].split(',')[0]].join()))) : btn('Use two', quiet(() => set(own.slice(0, 2).join()))), btn('Surprise me', quiet(() => set(surprise()))));
  };
  draw();
  return [h('div.set', {}, h('div', {}, 'Colour of the voice bar'), plain), h('div.set', {}, h('div', {}, 'Gradient', h('small', {}, 'Colours that flow as you speak')), ready), h('div.set', {}, h('div', {}, 'Your own gradient', h('small', {}, 'Click a colour to change it')), mine)];
}
const themes = look => { const el = swatches('Theme', Object.entries(THEMES).map(([k, [n, c]]) => [k, n, c]), S.settings.accent, async v => { await save({ accent: v }); el.mark(v); look.dye(); }); return el; };
// Two looks for the voice bar, each shown alive with a pretend voice. Choosing one also lets the real bar play it once.
function looks() {
  const el = h('div.looks', { role: 'group', 'aria-label': 'Look of the voice bar' }), pills = [], light = h('span.pill.light', {}, h('i'), h('i'), h('i')), bars = h('span.pill'), w = wave(bars, { bars: 27, width: 105, height: 28, gap: 2.3 });
  for (const [k, t, d, pill] of [['wave', 'Wave', 'A calm line that rises as you speak', bars], ['glow', 'Glow', 'Calm at rest. Soft light comes with your voice', light]])
    el.append(h('button.look', { 'aria-pressed': S.settings.barLook === k, onclick: quiet(async e => { const o = e.currentTarget; await save({ barLook: k }); for (const x of el.children) x.setAttribute('aria-pressed', x === o); invoke('bar_demo'); }) }, h('span.stage', {}, pill), h('b', {}, t), h('small', {}, d)));
  w.set('listen');
  const dye = () => {
    const c = colors(S.settings), many = c.length > 1, r = many && ramp(c), mid = c[c.length >> 1], put = (k, v) => v ? el.style.setProperty(k, v) : el.style.removeProperty(k);
    put('--pc', many ? r[r.length >> 1] : onDark(mid)); put('--c', mid); w.paint(r || null); w.travel(S.settings.barTravel);
    put('--g', many && `linear-gradient(90deg in oklab,${c.map(x => `color-mix(in oklch,${x},#0b0d14 62%)`)})`); [0, 1, 2].forEach(i => put('--p' + i, many && r[Math.round((.2 + .3 * i) * (r.length - 1))]));
  };
  dye(); el.dye = dye;
  let i = 0, v = 0; const talk = setInterval(() => { if (i > 5 && !el.isConnected) { clearInterval(talk); w.set('rest'); return; } if (document.hidden) return; i++; const x = i * .04, l = pretend(x); w.level(l); v += (l - v) * (l > v ? .5 : .09); light.style.setProperty('--v', v.toFixed(3)); [...light.children].forEach((e, n) => e.style.setProperty('--s', (.55 + .45 * Math.sin(x * [1.7, 2.3, 1.3][n] + n * 2)).toFixed(3))); }, 40);
  return el;
}
const SECTIONS = [['general', 'General'], ['shortcuts', 'Shortcuts'], ['dictation', 'Dictation'], ['model', 'AI writer'], ['clipboard', 'Clipboard'], ['meetings', 'Meetings'], ['data', 'Privacy and data'], ['about', 'About']];
// The same words as PRIVACY.md. A test keeps the two alike.
const POLICY = [
  ['The short version', 'Kontho runs on your computer. What you say, type and copy is never sent to me or to anyone else. There is no account, no server, no advertising, no analytics and no tracking.'],
  ['What stays on your computer', 'Kontho keeps your transcripts (with the name of the app you were in), dictionary, snippets, notes, clipboard history and meeting notes in one folder on this computer, so that you can find them again. You choose for how long, and you can delete them, in Settings.', 'Sound recordings and copied pictures are not kept unless you turn that on. Passwords that a password manager marks as private are never kept.', 'A small log file notes what started, stopped or failed. It never contains your words, and it goes nowhere by itself.'],
  ['When Kontho uses the internet', 'Only when you ask it to: when you download an extra language, the AI writer or the speaker model (from Hugging Face), or when you add the web address of a calendar, which is then read again from time to time. As with any download, that site sees your internet address. Your words are never part of it.', 'Kontho does not look for updates by itself. The links on this page open in your browser.'],
  ['Microphone, keyboard and screen', 'The microphone is on only while you dictate or record a meeting. Kontho watches the keyboard only for its own shortcuts, and does not record what you type. To fit your words into a sentence, it looks at the text around the cursor and forgets it right away. If you then correct a name, Kontho adds that name to your dictionary; you can turn this off.', 'To offer meeting notes, it checks which app is using the microphone. In Focus, it reads the title of the window in front. Pictures of shared slides are taken only if you turn that on.', 'Meeting notes record other people too. Please tell them.'],
  ['Removing everything', 'Delete transcripts in Settings, or uninstall Kontho and choose to delete its data. On a Mac, delete the app and then the folder that Settings shows.'],
  ['Changes and questions', 'If this policy changes, the new version comes with the app and is on GitHub, where every change can be seen. Questions: @tanzim31 on X.'],
];
async function settings(root, sec = 'general') {
  const s = S.settings, sw = (k, t, d) => h('label.set', {}, h('div', {}, t, d && h('small', {}, d)), h('input.sw', { type: 'checkbox', role: 'switch', checked: s[k], onchange: quiet(async e => { try { await save({ [k]: e.target.checked }); } catch { e.target.checked = !e.target.checked; } }) }));
  const pick = (k, t, d, o, num) => h('label.set', {}, h('div', {}, t, d && h('small', {}, d)), h('select', { onchange: quiet(e => save({ [k]: num ? +e.target.value : e.target.value || null })) }, ...o.map(([v, n]) => h('option', { value: v, selected: (s[k] ?? '') === v }, n))));
  root.append(h('h1', {}, 'Settings'), h('div.tabs', { role: 'tablist' }, ...SECTIONS.map(([k, t]) => h('button', { role: 'tab', 'aria-selected': k === sec, onclick: () => go('settings', k) }, t))));
  await ({
    general() {
      const look = looks();
      const chosen = [...s.languages], dl = downloader(), size = h('span.soft.small.grow'), ap = btn('Save languages', quiet(async () => { ap.disabled = true; try { await dl.run(chosen); await save({ languages: chosen }); toast('Languages saved'); if (main.current === root) go('settings', 'general'); } finally { ap.disabled = !chosen.length; upd(); } }), '.pri');
      const upd = () => { ap.disabled = !chosen.length; ap.textContent = toGet(chosen) ? `Download ${bytes(toGet(chosen))} and save` : 'Save languages'; size.textContent = !chosen.length ? 'Choose at least one.' : chosen.length > 1 ? 'Kontho detects which of these you’re speaking. Fewer means fewer mix-ups.' : 'One language is fastest and most accurate.'; };
      const travel = sw('barTravel', 'Let the wave travel', 'It wanders off to the left as you speak, instead of rising and falling in place. For the Wave look.'), tv = travel.querySelector('input'), flip = tv.onchange;
      tv.onchange = quiet(async e => { await flip(e); look.dye(); if (S.settings.barLook === 'wave') invoke('bar_demo'); });
      root.append(h('h2', {}, 'Languages'), languagePicker(chosen, upd), h('div.row', { style: 'margin:12px 0' }, size, ap), dl.el, h('button.link.small', { onclick: () => document.body.append(welcome()) }, 'Show the welcome page again'), h('h2', {}, 'App'), pick('mic', 'Microphone', null, [['', MAC ? 'The one your Mac uses' : 'Windows default'], ...S.mics.map(m => [m, m])]), sw('showBar', 'Show the voice bar', S.snoozed ? 'Hidden for an hour. Turn this off and on to have it back now.' : 'Drag it wherever you like. Right-click it to hide it for an hour'), pick('barPlace', 'Where it sits', null, [['bottom', 'Bottom, in the middle'], ['left', 'Left side'], ['right', 'Right side'], ...(s.barPlace.startsWith('at:') ? [[s.barPlace, 'Where you dropped it']] : [])]), sw('barQuiet', 'Hide it in full screen', 'Out of the way while a film, a game or a presentation fills the screen. It still shows while you speak.'), look, travel, ...barColors(look), sw('openAtLogin', MAC ? 'Open at login' : 'Open when Windows starts'), pick('theme', 'Appearance', null, [['system', MAC ? 'Match the Mac' : 'Match Windows'], ['light', 'Light'], ['dark', 'Dark']]), h('div.set', {}, h('div', {}, 'Theme'), themes(look))); upd();
    },
    shortcuts() {
      root.append(h('p.soft.small', { style: 'margin-top:20px' }, 'Click one, then press the keys you want. Esc clears it.'), S.rival ? h('p', {}, `${S.rival} is running too and uses the same shortcuts. Quit one of the two, or both will type.`) : '');
      for (const [k, t, d] of [['dictate', 'Hold to dictate', 'Tap twice for hands-free'], ['handsFree', 'Hands-free', 'Press again to finish, Esc to cancel'], ['command', 'Command mode', 'Hold and say what to do with the selected text'], ['clipboard', 'Clipboard history'], ['pasteLast', 'Paste last transcript'], ['copyLast', 'Copy last transcript'], ['polish', 'Polish selected text'], ['scratchpad', 'Scratchpad'], ['meeting', 'Start or stop meeting notes']]) {
        const b = keyButton(() => S.settings.shortcuts[k], v => save({ shortcuts: { ...S.settings.shortcuts, [k]: v } }));
        root.append(h('div.set', {}, h('div', {}, t, d && h('small', {}, d)), b));
      }
      if (MAC && !(allowed(S.permissions) && S.permissions.globe)) root.append(h('h2', {}, 'What your Mac still asks'), asks());
      root.append(pick('mouseButton', 'Mouse button to dictate', 'Hold this button instead of the keys', [['none', 'None'], ['middle', 'Middle button'], ['back', 'Back button'], ['forward', 'Forward button']]));
    },
    dictation() {
      root.append(h('h2', {}, 'Writing'), pick('cleanup', 'Clean-up', 'All but “Off” also handle “scratch that”, “new line” and spoken lists. Smart works on English.', [['none', 'Off: exactly as heard'], ['light', 'Light: um, uh, repeated words'], ['medium', 'Smart: also takes out rambling'], ['high', S.llm.ready ? 'Best: the AI writer rewrites it' : 'Best: needs the AI writer']]),
        sw('contextAware', 'Fit text to what’s around the cursor', 'Continues a sentence in lower case and adds missing spaces. The text is only looked at, never stored.'), sw('tagFiles', 'Recognise file names in code editors', 'Say “at app dot rs” in VS Code or Cursor to write @app.rs'),
        pick('after', 'When you finish speaking', 'Kept on the clipboard, you can paste the words again with ' + CMD + '+V.', [['type', 'Type it where the cursor is'], ['both', 'Type it, and keep it on the clipboard'], ['copy', 'Only copy it, I’ll paste it myself']]), sw('pressEnter', 'Say “press enter” to send', 'Ends your dictation with the Enter key'), sw('trailingSpace', 'Add a space after each dictation'),
        h('h2', {}, 'Email signature'), sw('signEmails', 'Sign new emails', 'Added when you dictate a message of 12 words or more into an empty email'), h('textarea', { value: s.emailSignature, placeholder: 'Best regards,\nYour name', 'aria-label': 'Email signature', style: 'margin-top:12px', onchange: quiet(e => save({ emailSignature: e.target.value })) }),
        h('h2', {}, 'Learning'), sw('autoLearn', 'Learn names I correct', 'When you fix a name in your history, it’s added to the dictionary'), sw('learnEverywhere', 'Also learn from other apps', 'Watches the text you just dictated for 30 seconds, in the app you dictated into'),
        h('h2', {}, 'While you speak'), sw('livePreview', 'Show words as they’re heard'), sw('muteAudio', 'Mute other sound'), sw('sounds', 'Start and stop sounds'));
    },
    model() {
      root.append(h('p.soft', { style: 'margin-top:20px' }, 'Optional. Dictation, clipboard and meeting transcripts work without it. The AI writer adds meeting summaries, rewriting of selected text and the best clean-up. It downloads once from huggingface.co, then runs only on this computer. You need one of the two, not both.'));
      for (const m of S.llm.models) {
        const has = S.llm.installed.includes(m.id), use = s.llmModel === m.id, dl = downloader();
        const get = btn('Download', quiet(async () => { get.replaceWith(stop); try { await dl.get('llm_download', { id: m.id }, m.name, m.id); await load(); toast(`${m.name} is ready`); if (main.current === root) go('settings', 'model'); } finally { if (stop.isConnected) stop.replaceWith(get); } }), '.pri'), stop = btn('Pause', () => invoke('llm_pause'));
        const rm = btn('Remove', () => sure(rm, 'Remove?', quiet(async () => { await call('llm_remove', { id: m.id }); await load(); go('settings', 'model'); })));
        root.append(h('div.set', {}, h('div', {}, h('b', {}, m.name), use && has ? h('span.badge', {}, 'In use') : '', h('small', {}, `${m.about} ${bytes(m.size)} download.`)), has ? h('div.row', {}, !use && btn('Use', quiet(async () => { await save({ llmModel: m.id }); go('settings', 'model'); }), '.pri'), rm) : get, h('div.wide', {}, dl.el)));
      }
      const res = h('span.soft.small.grow'), t = btn('Try it', quiet(async () => { t.disabled = true; res.textContent = 'Starting…'; try { res.textContent = await call('llm_try'); } catch (e) { res.textContent = ''; throw e; } finally { t.disabled = false; } }));
      if (S.llm.ready) root.append(h('div.row', { style: 'margin:14px 0' }, res, t));
      root.append(pick('llmDevice', 'Run on', `Automatic uses the graphics ${MAC ? 'chip' : 'card'} if it has room, else the processor`, [['auto', 'Automatic'], ['gpu', MAC ? 'Graphics chip' : 'Graphics card'], ['cpu', 'Processor']]));
      const pol = h('div.chips', { style: 'margin:12px 0' }, ...Object.keys(s.polish).map(k => { const c = h('button.chip', { 'aria-pressed': s.polish[k], onclick: quiet(async () => { await save({ polish: { ...S.settings.polish, [k]: !S.settings.polish[k] } }); c.setAttribute('aria-pressed', S.settings.polish[k]); }) }, k); return c; }));
      root.append(...rewrites(), h('h2', {}, 'Polish'), h('div.set', {}, h('div.wide', {}, 'When polishing', pol, h('textarea', { value: s.polishCustom, placeholder: 'Anything else? e.g. “Use British spelling.”', 'aria-label': 'Extra polish instructions', onchange: quiet(e => save({ polishCustom: e.target.value })) }))), sw('autoPolish', 'Polish every dictation automatically', 'Changes your wording, and each dictation takes a little longer'));
    },
    clipboard() {
      root.append(h('h2', {}, 'Clipboard history'), sw('clipOn', 'Keep what I copy', 'Passwords that a password manager marks as private are never kept'), sw('clipImages', 'Keep pictures too'),
        pick('clipLimit', 'Keep at most', 'Pinned and grouped clips always stay', [[200, '200 clips'], [500, '500 clips'], [2000, '2,000 clips'], [10000, '10,000 clips'], [0, 'No limit']], true), pick('clipDays', 'Delete after', null, [[1, '1 day'], [7, '7 days'], [30, '30 days'], [60, '60 days'], [365, '1 year'], [0, 'Never']], true),
        h('h2', {}, 'Never keep from'), h('p.soft.small', {}, 'Anything copied while one of these apps is in front is ignored.'), tags('clipIgnore', MAC ? 'e.g. keepassxc' : 'e.g. keepass.exe', exeName));
      const all = btn('Delete all clips', () => sure(all, 'Delete pinned ones too, for good?', quiet(async () => { const n = await call('clip_clear', { all: true }); toast(`Deleted ${n} clip${n === 1 ? '' : 's'}`); }))); root.append(h('div.set', { style: 'margin-top:20px' }, h('div', {}, 'Empty the history', h('small', {}, 'Includes pinned and grouped clips')), all));
    },
    meetings() {
      const dl = downloader(), tell = sw('tellSpeakers', 'Tell speakers apart', `Labels each voice, which you can then name. ${S.speakerModel ? '' : 'Needs a 29 MB download.'}`), box = tell.querySelector('input'), on = box.onchange;
      box.onchange = quiet(async e => { if (box.checked && !S.speakerModel) { try { await dl.get('speaker_download', {}, 'the voice model', 'speakers'); } catch (x) { box.checked = false; throw x; } } await on(e); });
      root.append(h('h2', {}, 'Notes'), sw('callPrompt', 'Offer to take notes', 'Asks when a calendar event starts, or when a calling app uses your microphone'), tell, dl.el, sw('autoSummary', 'Summarise when a meeting ends', S.llm.ready ? 'Also gives it a title' : 'Needs the AI writer'), sw('slides', 'Save pictures of shared slides', 'Photographs the window in front whenever it changes, during a meeting. Off unless you want it.'));
      if (MAC) root.querySelector('.set:last-child .sw').addEventListener('change', e => { if (e.target.checked && !S.permissions.screen) call('permit', { what: 'screen' }); });
      const src = h('input', { type: 'text', placeholder: 'Calendar address (ends in .ics) or a file path', 'aria-label': 'Calendar address' }), list = h('div');
      const draw = () => list.replaceChildren(...S.settings.calendars.map(c => { const b = btn('Remove', quiet(async () => { await save({ calendars: S.settings.calendars.filter(x => x !== c) }); draw(); })); let n = c; try { n = c.includes('://') ? new URL(c).host : c.split(/[\\/]/).pop(); } catch {} return h('div.set', {}, h('div', {}, n), b); })); draw();
      root.append(h('h2', {}, 'Calendars'), h('p.soft.small', {}, 'In Google Calendar: Settings, your calendar, “Secret address in iCal format”. In Outlook: Settings, Calendar, Shared calendars, Publish, ICS link. Kontho only reads it.'), list, h('form', { style: 'margin-top:12px', onsubmit: quiet(async e => { e.preventDefault(); const v = src.value.trim(); if (!v) return; const b = e.target.querySelector('button'); b.disabled = true; try { await call('check_calendar', { source: v }); await save({ calendars: [...new Set([...S.settings.calendars, v])] }); src.value = ''; draw(); toast('Calendar added'); } finally { b.disabled = false; } }) }, h('div.row', {}, src, h('button.btn.pri', {}, 'Add'))));
    },
    about() {
      const link = (what, t) => h('button.link', { onclick: quiet(() => call('open_link', { what })) }, t);
      root.append(h('div.about', {}, h('img', { src: 'icon.svg', alt: '', width: 84, height: 84 }), h('div', {}, h('h2', {}, ...NAME()), h('p.soft', {}, `Version ${S.version}. Speak, and it’s typed. All on your own ${MAC ? 'Mac' : 'PC'}.`), h('p', {}, 'Made by Tanzim · ', link('x', '@tanzim31 on X')))),
        h('div.row', { style: 'gap:18px;flex-wrap:wrap;margin:2px 0 8px' }, link('releases', 'New versions'), link('code', 'Source code'), link('issues', 'Report a problem'), link('license', 'Licence (Apache 2.0)'), link('notices', 'Open-source credits')),
        h('h2', {}, 'Privacy policy'), h('div.policy', {}, ...POLICY.flatMap(([t, ...p]) => [h('h3', {}, t), ...p.map(x => h('p', {}, x))])));
    },
    data() {
      const wipe = btn('Delete all transcripts', () => sure(wipe, 'Delete everything, for good?', quiet(async () => { const n = await call('clear_history'); toast(`Deleted ${n} transcript${n === 1 ? '' : 's'}`); })));
      const file = h('input', { type: 'file', accept: '.json', hidden: true, onchange: quiet(async () => { const f = file.files[0]; if (!f) return; let data; try { data = JSON.parse(await f.text()); } catch { return toast('That file isn’t a Kontho backup.'); } finally { file.value = ''; } const n = await call('import_data', { data }); toast(`Added ${n} item${n === 1 ? '' : 's'}`); }) });
      root.append(h('h2', {}, 'Privacy'), pick('retention', 'Keep transcripts', 'Shortening this deletes older transcripts right away', [['forever', 'Until I delete them'], ['30d', '30 days'], ['7d', '7 days'], ['24h', '24 hours'], ['never', 'Don’t keep them']]), sw('saveAudio', 'Keep recordings', 'Lets you play back or transcribe again'), h('div.set', {}, h('div', {}, 'Your data', h('small', { style: 'user-select:text' }, S.dataDir)), wipe),
        h('h2', {}, 'Backup'), h('div.set', {}, h('div', {}, 'Dictionary, snippets and notes', h('small', {}, 'Saved as one file in Downloads. Restoring adds to what you have and deletes nothing.')), h('div.row', {}, file, btn('Restore', () => file.click()), btn('Back up', quiet(async () => toast(`Saved to ${await call('export_data')}`)), '.pri'))));
      const mods = S.packs.filter(p => S.installed.includes(p.id));
      root.append(h('h2', {}, 'Speech models'), ...mods.map(p => { const b = S.included.includes(p.id) ? h('span.soft.small', {}, 'Comes with Kontho') : btn('Remove', () => sure(b, 'Remove?', quiet(async () => { await call('remove_model', { id: p.id }); await load(); go('settings', 'data'); }))); return h('div.set', {}, h('div', {}, p.langs.map(langName).join(', '), h('small', {}, bytes(p.size))), b); }), h('p.soft.small', { style: 'margin-top:26px' }, `Kontho ${S.version}. Built with TinyASR, llama.cpp and other open-source work; see NOTICE.md.`));
    },
  }[sec])();
}
async function go(p, arg) {
  if (document.querySelector('.key.rec')) invoke('capture_shortcut', { on: false }); // nobody is waiting for the keys any more
  page = p; document.querySelectorAll('nav button').forEach(b => b.dataset.p === p ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current'));
  const root = h('div'); main.current = root; main.scrollTop = 0;
  try { await pages[p](root, arg); } catch (e) { root.append(h('div.empty', {}, h('b', {}, 'This page didn’t load'), String(e))); console.error(e); }
  if (main.current === root) main.replaceChildren(root);
}
/** Click it, press the keys, done. */
const keyButton = (now, set) => { const b = h('button.key', { type: 'button', onclick: async () => { if (b.classList.contains('rec')) return; b.classList.add('rec'); b.textContent = 'Press keys…'; await invoke('capture_shortcut', { on: true }); const un = await listen('captured', quiet(async e => { un(); b.classList.remove('rec'); if (!b.isConnected) return; try { await set(e.payload); } finally { b.textContent = now() || 'None'; } })); } }, now() || 'None'); return b; };
/** The user's own instructions for selected text, each with a shortcut. */
function rewrites() {
  const box = h('div'), list = () => S.settings.rewrites, put = l => save({ rewrites: l });
  const draw = open => box.replaceChildren(...list().map(r => {
    const at = () => list().find(x => x.id === r.id) ?? r, change = p => put(list().map(x => x.id === r.id ? { ...x, ...p } : x));
    const name = h('input', { type: 'text', value: r.name, 'aria-label': 'Name', onchange: quiet(async () => { await change({ name: name.value.trim() || 'Untitled' }); title.textContent = at().name; }) }), text = h('textarea', { value: r.prompt, placeholder: 'What should happen to the text? e.g. “Make this a friendly reply that says yes.”', 'aria-label': 'Instruction', onchange: quiet(() => change({ prompt: text.value })) }), title = h('b', {}, r.name);
    const rm = btn('Remove', () => sure(rm, 'Remove?', quiet(async () => { await put(list().filter(x => x.id !== r.id)); draw(); })));
    return h('details.rewrite', { open: open === r.id }, h('summary', {}, title, h('span.grow'), h('span', { onclick: e => e.preventDefault() }, keyButton(() => at().keys, v => change({ keys: v })))), name, text, h('div.row', { style: 'justify-content:flex-end;margin-top:8px' }, rm));
  }), h('div.row', { style: 'margin-top:12px' }, list().length < 12 && btn('Add your own', quiet(async () => { const id = crypto.randomUUID(); await put([...list(), { id, name: 'New rewrite', prompt: '', keys: '' }]); draw(id); box.querySelector('details[open] input')?.select(); }))));
  draw(); return [h('h2', {}, 'Your own rewrites'), h('p.soft.small', {}, 'Select text in any app and press the shortcut. The AI writer follows your instruction and puts the result in its place.'), box];
}
const NAME = () => ['Kontho ', h('span.bn', { lang: 'bn' }, '(কণ্ঠ)')];
/** A Mac asks its user before an app may listen, or type into other apps. Every line knows when the answer has come. */
const ASKS = [['microphone', 'Microphone', 'To hear you while you dictate', p => p.microphone === 'yes'], ['accessibility', 'Accessibility', 'To notice your shortcut, and to type where your cursor is', p => p.accessibility], ['keys', 'Input Monitoring', 'Your Mac wants this too before the shortcut works', p => !p.refused, true],
  ['globe', 'The Fn key', 'It has another job on this Mac. In Keyboard settings, set “Press 🌐 key to” to “Do Nothing”', p => p.globe || !Object.values(S.settings.shortcuts).some(k => k.startsWith('Fn')), true]];
const allowed = p => !MAC || p.microphone === 'yes' && p.accessibility && !p.refused;
function asks(changed) {
  const el = h('div'), draw = p => { el.replaceChildren(...ASKS.filter(a => !a[4] || !a[3](p)).map(([k, t, d, ok]) => h('div.set', {}, h('div', {}, t, ok(p) && h('span.badge', {}, 'Allowed'), h('small', {}, d)), ok(p) ? '' : btn(k === 'globe' ? 'Open' : 'Allow', quiet(() => call('permit', { what: k })), k === 'globe' ? '' : '.pri')))); changed?.(p); };
  let was = ''; draw(S.permissions);
  const iv = setInterval(async () => { if (was && !el.isConnected) return clearInterval(iv); const p = await invoke('permissions'), now = JSON.stringify(p); S.permissions = p; if (now !== was) draw(p); was = now; }, 900);
  return el;
}
/** The first minutes: which languages to have, how it should look, then a try. */
function welcome() {
  const hw = h('div.w'), w = wave(hw, { bars: 31, width: 150, height: 40, gap: 2.6 }), body = h('div'), foot = h('div.foot'), el = h('div', { id: 'welcome' }, h('div', {}, h('header', {}, h('img', { src: 'icon.svg', alt: '' }), h('b', {}, ...NAME()), hw), body, foot));
  const chosen = [...S.settings.languages], dots = n => h('div.dots', { role: 'img', 'aria-label': `Step ${n} of ${MAC ? 4 : 3}` }, ...(MAC ? [1, 2, 3, 4] : [1, 2, 3]).map(i => h('i' + (i === n ? '.on' : '')))), tint = () => { const c = colors(S.settings); w.paint(c.length > 1 ? ramp(c) : null); };
  let un = () => {}, beat = 0; const talk = () => { clearInterval(beat); beat = setInterval(() => w.level(pretend(performance.now() / 1000)), 40); }, show = (kids, feet) => { un(); un = () => {}; body.replaceChildren(...kids); foot.replaceChildren(...feet); body.classList.remove('step'); void body.offsetWidth; body.classList.add('step'); el.scrollTop = 0; };
  const languages = () => {
    talk(); const dl = downloader(), sum = h('span.soft.small'), next = btn('Continue', quiet(async () => { next.disabled = true; body.inert = true; sum.hidden = true; try { await dl.run(chosen); await save({ languages: [...chosen] }); looksGood(); } finally { body.inert = false; sum.hidden = false; upd(); } }), '.pri');
    const upd = () => { const n = toGet(chosen); next.disabled = !chosen.length; next.textContent = n ? `Download ${bytes(n)}` : 'Continue'; sum.textContent = !chosen.length ? 'Choose at least one language.' : `${chosen.length} chosen, ${n ? `${bytes(n)} to download, once` : 'nothing to download'}`; };
    show([h('h1', {}, 'Which languages do you speak?'), h('p.lede', {}, 'English and Bengali are already here. Add any other you speak. Fewer languages are faster and take less memory.'), languagePicker(chosen, upd, true)], [dots(1), h('div.grow', {}, sum, dl.el), next]); upd();
  };
  const looksGood = () => {
    talk(); const look = looks(), dye = look.dye; look.dye = () => { dye(); tint(); }; tint();
    show([h('h1', {}, 'Make it yours'), h('p.lede', {}, 'This is the bar you see while you speak. Pick a look and watch it at the edge of your screen.'), look, ...barColors(look), h('div.set', {}, h('div', {}, 'Theme of the app'), themes(look)),
      h('label.set', {}, h('div', {}, MAC ? 'Open at login' : 'Open when Windows starts'), h('input.sw', { type: 'checkbox', role: 'switch', checked: S.settings.openAtLogin, onchange: quiet(async e => { try { await save({ openAtLogin: e.target.checked }); } catch { e.target.checked = !e.target.checked; } }) }))],
    [dots(2), h('span.soft.small.grow', {}, 'You can change all of this later in Settings.'), btn('Back', languages), btn('Continue', quiet(MAC ? async () => permission() : tryIt), '.pri')]);
  };
  const permission = () => {
    const next = btn('Continue', quiet(tryIt), '.pri');
    show([h('h1', {}, 'Your Mac asks first'), h('p.lede', {}, 'Kontho needs your permission for this. Press Allow, turn Kontho on in the window that opens, and come back.'), asks(p => { next.disabled = !allowed(p); })], [dots(3), h('span.grow'), btn('Back', looksGood), next]);
  };
  const tryIt = async () => {
    clearInterval(beat); await save({ onboarded: true }); const t = h('textarea', { placeholder: 'Your words will land here', 'aria-label': 'Try it' });
    show([h('h1', {}, 'Now say something'), h('p.lede', {}, 'Click in the box, hold ', ...keys(S.settings.shortcuts.dictate), ', speak, and let go. It works the same in every other app.'), t,
      h('div.tips', {}, ...[[S.settings.shortcuts.handsFree, 'Keep talking without holding a key'], [S.settings.shortcuts.clipboard, 'Everything you copied'], [S.settings.shortcuts.command, 'Hold it, then say what to do with selected text']].filter(x => x[0]).map(([k, d]) => h('div', {}, h('p', {}, ...keys(k)), h('small', {}, d))))],
    [dots(MAC ? 4 : 3), h('span.grow'), btn('Back', MAC ? permission : looksGood), btn('Start using Kontho', () => { un(); clearInterval(beat); w.set('rest'); el.remove(); go('home'); }, '.pri')]);
    un = await listen('level', e => w.level(e.payload)); t.focus();
  };
  w.set('listen'); if (S.settings.onboarded && !S.missing.length && !allowed(S.permissions)) permission(); else languages(); return el;
}
if (location.hash === '#notepad') {
  await load(); document.body.className = 'pad';
  const n = (await invoke('notes'))[0]; document.body.append(titlebar(h('b', {}, 'Scratchpad')), editor(n), toastEl);
} else {
  await load(); main = h('main');
  const bw = h('img', { src: 'icon.svg', alt: '' });
  const b = (p, t) => h('button', { 'data-p': p, onclick: () => go(p) }, icon(p), t);
  const rec = () => { const n = document.querySelector('nav [data-p=meetings]'); n.querySelector('.dot')?.remove(); if (S.meeting) n.append(h('span.dot')); };
  document.body.append(titlebar(), h('nav', {}, h('div.brand', {}, bw, h('span', {}, ...NAME())), b('home', 'Home'), b('insights', 'Insights'), b('dictionary', 'Dictionary'), b('snippets', 'Snippets'), b('style', 'Style'), b('clipboard', 'Clipboard'), b('scratchpad', 'Scratchpad'), b('meetings', 'Meetings'), b('focus', 'Focus'), h('div.sp'), b('settings', 'Settings')), main, toastEl);
  listen('changed', async ({ payload: w }) => { if (w === 'settings' || w === 'meetings') { await load(); rec(); } main.current?.refresh?.(w); });
  for (const w of ['enter', 'leave', 'drop']) listen(`tauri://drag-${w}`, quiet(async e => { if (w === 'drop' && e.payload.paths?.length && !main.current?.drop) await go('meetings'); main.current?.drop?.({ type: e.event, payload: e.payload }); }));
  listen('import', async ({ payload: p }) => { S.import = p.over ? null : p; if (p.error) toast(p.error); if (main.current?.import) main.current.import(p); else if (p.id) toast('Your recording is written down. It’s under Meetings.'); });
  listen('segment', e => main.current?.segment?.(e.payload));
  listen('summary', e => main.current?.summary?.(e.payload));
  await go('home'); rec();
  if (!S.settings.onboarded || S.missing.length || !allowed(S.permissions)) document.body.append(welcome());
}
