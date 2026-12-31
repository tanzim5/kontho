import { wave } from './wave.js';
import { dress, isColor, onDark, PILLS, THEMES } from './color.js';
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
const span = s => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
const debounce = (f, ms) => { let t; const d = (...a) => { clearTimeout(t); t = setTimeout(() => { t = 0; f(...a); }, ms); }; return d; };
let S, page = 'home', main;
const langName = c => S.langs.find(l => l.code === c)?.name ?? c;
const theme = () => dress(S.settings);
matchMedia('(prefers-color-scheme:dark)').onchange = () => S && theme();
const load = async () => { S = await invoke('get_state'); S.langs.sort((a, b) => a.name.localeCompare(b.name)); theme(); };
const save = async patch => { try { await call('save_settings', { settings: { ...S.settings, ...patch } }); } finally { await load(); } };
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
    let n = 0, day = '';
    const more = async reset => {
      if (reset) { n = 0; day = ''; }
      const rows = await call('history', { query: q.value, offset: n });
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
    root.append(h('form', { onsubmit: quiet(async e => { e.preventDefault(); await call('save_word', { id, phrase: a.value, replacement: b.value || null }); id = null; a.value = b.value = ''; a.focus(); draw(); }) }, h('div.row', {}, a, b, h('button.btn.pri', {}, 'Save'))), box);
    const draw = async () => { const l = await invoke('dictionary'); box.replaceChildren(...(l.length ? l.map(w => h('div.item', { style: 'grid-template-columns:1fr auto' }, h('div', {}, w.replacement ? [h('span.soft', {}, w.phrase, ' → '), w.replacement] : w.phrase, h('div.meta', {}, w.source === 'learned' ? 'Learned from your correction' : '', w.used ? `${w.source === 'learned' ? ' · ' : ''}used ${w.used}×` : '')), h('div.acts', {}, ib('star', w.starred ? 'Unstar' : 'Star', async () => { await call('star_word', { id: w.id, on: !w.starred }); draw(); }, w.starred), ib('edit', 'Edit', () => { id = w.id; a.value = w.phrase; b.value = w.replacement ?? ''; a.focus(); }), delb('dictionary', w.id, draw)))) : [h('div.empty', {}, h('b', {}, 'No words yet'), 'Start with your own name.')])); };
    root.refresh = w => w === 'dictionary' && draw(); await draw();
  },
  async snippets(root) {
    const a = h('input', { type: 'text', placeholder: 'When I say… e.g. my address', 'aria-label': 'Phrase' }), b = h('textarea', { placeholder: 'Type this…', 'aria-label': 'Text' }), box = h('div'); let id = null;
    root.append(h('h1', {}, 'Snippets'), h('p.lede', {}, 'Say a short phrase and Kontho types the long version.'), h('form', { onsubmit: quiet(async e => { e.preventDefault(); await call('save_snippet', { id, trigger: a.value, body: b.value }); id = null; a.value = b.value = ''; draw(); }) }, a, h('div', { style: 'height:8px' }), b, h('div.row', { style: 'margin-top:8px;justify-content:flex-end' }, h('button.btn.pri', {}, 'Save'))), box);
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
    const next = h('div'); root.append(next);
    const upcoming = async () => {
      if (!S.settings.calendars.length) return next.replaceChildren(h('p.soft.small', {}, 'Add your calendar in ', h('button.link', { onclick: () => go('settings', 'meetings') }, 'Settings'), ' to see what’s next and be asked when it starts.'));
      const { events, errors } = await invoke('upcoming'), l = events.filter(e => e.end > Date.now()).slice(0, 6);
      next.replaceChildren(h('h2', {}, 'Coming up'), ...errors.map(e => h('p.small.warn', {}, e)), ...(l.length ? l.map(e => h('div.item', { style: 'grid-template-columns:104px 1fr auto' }, h('time', {}, new Date(e.start).toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit' })), h('div', {}, e.title, e.place && h('div.meta', {}, e.place)), h('div.acts', {}, !live && btn('Record', () => start(e.title))))) : [h('p.soft', {}, 'Nothing in the next seven days.')]), h('h2', {}, 'Recorded'));
    };
    root.refresh = w => w === 'calendar' ? upcoming() : w === 'meetings' && main.current === root && go('meetings');
    await upcoming();
    const l = await invoke('meetings');
    root.append(...(l.length ? l.map(m => h('div.item', { style: 'grid-template-columns:1fr auto' }, h('div', { onclick: () => go('meetings', m.id), role: 'button', tabIndex: 0, onkeydown: e => e.key === 'Enter' && go('meetings', m.id) }, h('b', {}, m.title), h('div.meta', {}, new Date(m.started).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' }), m.ended ? ` · ${span((m.ended - m.started) / 1000)}` : ' · recording', ` · ${m.lines} lines`)), h('div.acts', {}, delb('meetings', m.id, () => go('meetings'))))) : [h('div.empty', {}, h('b', {}, 'No meetings yet'), 'Press Record when your next call starts.')]));
  },
  clipboard, focus, settings,
};
const stat = (v, l) => h('div.stat', {}, h('b', {}, String(v)), h('span', {}, l));
const delb = (table, id, then) => { const b = ib('del', 'Delete', () => sure(b, 'Delete?', quiet(async () => { await call('remove', { table, id }); then(); }))); return b; };
let sound;
function entry(r) {
  const txt = h('div.txt', {}, r.text || '(nothing)');
  const edit = () => { const t = h('textarea', { value: r.text, 'aria-label': 'Edit transcript' }); const done = async ok => { if (ok && t.value !== r.text) { const l = await call('edit_history', { id: r.id, text: t.value }); r.text = t.value; if (l.length) toast(`Added ${l.join(', ')} to your dictionary`); } txt.textContent = r.text; t.parentNode.replaceWith(txt); }; const f = h('div', {}, t, h('div.row', { style: 'margin-top:6px' }, btn('Save', () => done(true), '.pri'), btn('Cancel', () => done(false)))); txt.replaceWith(f); t.focus(); };
  const again = async () => { toast('Listening again…'); r.text = await call('retry_history', { id: r.id, lang: null }); txt.textContent = r.text; };
  const del = ib('del', 'Delete', () => sure(del, 'Delete?', quiet(() => call('delete_history', { id: r.id }))));
  return h('div.item', {}, h('time', {}, clock(r.ts)), h('div', {}, txt, h('div.meta', {}, [nice(r.app ?? ''), S.settings.languages.length > 1 && r.lang ? langName(r.lang) : '', r.kind === 'command' ? `Command: ${r.raw}` : ''].filter(Boolean).join(' · '))),
    h('div.acts', {}, ib('copy', 'Copy', async () => { await call('copy_text', { text: r.text }); toast('Copied'); }), r.audio && ib('play', 'Play recording', quiet(async () => { sound?.pause(); sound = new Audio(await call('history_audio', { id: r.id })); sound.play(); })), r.audio && r.kind !== 'command' && ib('redo', 'Transcribe again', quiet(again)), ib('edit', 'Edit', edit), del));
}
function editor(n, saved, gone) {
  let id = n?.id ?? null, pin = !!n?.pinned, busy = Promise.resolve();
  const t = h('textarea.paper', { value: n?.body ?? '', placeholder: 'Start typing, or hold the shortcut and talk…', 'aria-label': 'Note' });
  // One save at a time, so a new note cannot be created twice.
  const store = () => busy = busy.then(async () => { if (!id && !t.value.trim()) return; const x = id; id = await call('save_note', { id, body: t.value, pinned: pin }); if (x !== id) saved?.(id); }).catch(() => {});
  t.oninput = debounce(store, 350); t.onblur = store;
  if (!gone) return t;
  const ai = btn('Polish', quiet(async () => { ai.disabled = true; try { const r = await call('polish_text', { text: t.value }); t.value = r.text; await store(); if (r.rulesOnly) toast('Tidied with built-in rules. For real rewrites, add the AI writer in Settings.'); } finally { ai.disabled = false; } }));
  const d = ib('del', 'Delete note', () => sure(d, 'Delete?', quiet(async () => { if (id) await call('remove', { table: 'notes', id }); gone(); })));
  const p = ib('pin', 'Pin', () => { pin = !pin; p.classList.toggle('on', pin); store(); }, pin);
  return h('div', {}, h('div.row', { style: 'justify-content:flex-end' }, ai, ib('copy', 'Copy', async () => { await call('copy_text', { text: t.value }); toast('Copied'); }), p, d), t);
}
async function meeting(root, id) {
  let m = await call('meeting', { id }); const live = S.meeting?.id === id;
  const title = h('input.title', { type: 'text', value: m.title, 'aria-label': 'Title' }), notes = h('textarea', { value: m.notes, placeholder: 'Your own notes…', 'aria-label': 'Notes' }), sum = h('textarea', { value: m.summary, placeholder: 'Write a summary, or let Kontho do it', 'aria-label': 'Summary', style: 'min-height:190px', hidden: true });
  const read = h('div.md', { tabIndex: 0, role: 'button', title: 'Click to edit', onclick: () => { if (getSelection().toString()) return; read.hidden = true; sum.hidden = false; sum.focus(); }, onkeydown: e => e.key === 'Enter' && (e.preventDefault(), read.click()) }), showSum = () => { read.replaceChildren(...(sum.value.trim() ? markdown(sum.value) : [h('span.soft', {}, 'No summary yet. Click to write one, or press Summarise.')])); read.hidden = false; sum.hidden = true; };
  sum.onblur = showSum; showSum();
  const store = () => call('save_meeting', { id, title: title.value || 'Untitled', notes: notes.value, summary: sum.value }).catch(() => {}); const d = debounce(store, 400); title.oninput = notes.oninput = sum.oninput = d;
  const hw = h('div'); const w = wave(hw, { bars: 15, width: 84, height: 30 }); if (live) w.set('listen');
  const segs = h('div'), put = s => { segs.querySelector('.empty')?.remove(); const n = h('div.seg' + (s.speaker === 'You' ? '' : '.o'), { 'data-t': s.start, 'data-who': s.speaker }, h('b', live ? {} : { title: 'Click to name this speaker', role: 'button', tabIndex: 0, onclick: () => rename(n), onkeydown: e => e.key === 'Enter' && rename(n) }, h('span', {}, s.speaker), h('small', {}, span(s.start))), h('div', {}, s.text)); const after = [...segs.children].findLast(x => +x.dataset.t <= s.start); after ? after.after(n) : segs.prepend(n); };
  const md = () => `# ${title.value}\n\n${sum.value ? sum.value + '\n\n' : ''}${notes.value ? `## Notes\n\n${notes.value}\n\n` : ''}## Transcript\n\n` + [...segs.querySelectorAll('.seg')].map(s => `**${s.dataset.who}** (${s.querySelector('b small').textContent}): ${s.children[1].textContent}`).join('\n\n');
  /** Give a speaker a name, everywhere in this meeting. */
  const rename = n => {
    const from = n.dataset.who, i = h('input', { type: 'text', value: /^(Speaker \d+|Others|Room)$/.test(from) ? '' : from, placeholder: from, 'aria-label': `Name for ${from}` }), sp = n.querySelector('b span'); let over;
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
  root.append(h('h2', {}, 'Notes'), notes, !live ? h('div', {}, h('div.row', {}, h('h2.grow', {}, 'Summary'), go2, btn('Copy all', async () => { await call('copy_text', { text: md() }); toast('Copied as Markdown'); })), read, sum) : '', strip, h('h2', {}, 'Transcript'), segs);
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
function languagePicker(chosen, changed) {
  const here = l => S.installed.includes(packFor(l).id), extra = S.langs.filter(l => !here(l)), first = l => l.code === 'en' ? 0 : l.code === 'bn' ? 1 : 2;
  const q = h('input', { type: 'text', placeholder: `Search ${extra.length} more languages and variants`, 'aria-label': 'Search languages' }), ready = h('div.chips'), more = h('div.chips.scroll');
  const chip = l => h('button.chip', { type: 'button', 'aria-pressed': chosen.includes(l.code), onclick: () => { chosen.includes(l.code) ? chosen.splice(chosen.indexOf(l.code), 1) : chosen.push(l.code); draw(); changed?.(); } }, l.name, !here(l) && h('small', {}, bytes(packFor(l).size)));
  const draw = () => {
    const f = q.value.toLowerCase(), top = more.scrollTop, l = extra.filter(l => l.name.toLowerCase().includes(f) || l.code.toLowerCase() === f).sort((a, b) => chosen.includes(b.code) - chosen.includes(a.code));
    ready.replaceChildren(...S.langs.filter(here).sort((a, b) => first(a) - first(b)).map(chip));
    more.replaceChildren(...(l.length ? l.map(chip) : [h('span.soft', {}, 'No language by that name.')])); more.scrollTop = top;
  };
  q.oninput = draw; draw();
  return h('div', {}, h('p.soft.small', { style: 'margin-bottom:8px' }, 'On this computer'), ready, h('details.more', { open: extra.some(l => chosen.includes(l.code)) }, h('summary', {}, 'More languages, each an optional download'), h('div', { style: 'height:10px' }), q, h('div', { style: 'height:10px' }), more));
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
  let kind = 'all', group = '', n = 0;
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
    const l = await call('clips', { query: q.value, kind, group, offset: n }); if (reset) box.replaceChildren();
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
  const tick = () => { if (main.current !== root && main.contains(root)) return clearInterval(iv); left.textContent = S.focus ? `${span(Math.max(0, (S.focus - Date.now()) / 1000))} left` : 'On until you stop it'; }, iv = on ? setInterval(tick, 1000) : 0; if (on) tick();
  root.append(h('h1', {}, 'Focus'), h('p.lede', {}, `Kontho ${MAC ? 'hides' : 'minimises'} the apps and websites you choose while focus mode is on.`),
    h('div.hero', {}, h('div.grow', {}, on ? left : h('div.t', {}, 'Start focusing')), on ? btn('Stop', quiet(async () => { await call('set_focus', { minutes: null }); await load(); go('focus'); }), '.pri') : [btn('25 min', () => start(25), '.pri'), btn('50 min', () => start(50)), btn('Until I stop', () => start(0))]),
    h('h2', {}, 'Blocked apps'), h('p.soft.small', {}, MAC ? 'The name of the app, as Finder shows it.' : 'The program name, as Task Manager shows it.'), tags('focusApps', MAC ? 'e.g. discord' : 'e.g. discord.exe', exeName),
    h('h2', {}, 'Blocked websites'), h('p.soft.small', {}, 'A word from the page’s title. Kontho looks at the title of the open browser tab, so it ' + (MAC ? 'hides the whole browser.' : 'minimises the whole browser window.')), tags('focusSites', 'e.g. YouTube'));
  root.refresh = async w => { if (w === 'focus') { await load(); if (main.current === root) go('focus'); } };
}
/** A row of colours to choose from. `own`: also offer any colour at all. */
function swatches(label, list, now, set, own) {
  const el = h('div.swatches', { role: 'group', 'aria-label': label }), mark = v => [...el.children].forEach(x => x.setAttribute('aria-pressed', x.dataset.v === v));
  for (const [v, name, c] of list) el.append(h('button.swatch', { title: name, 'aria-label': name, style: `--c:${c}`, 'data-v': v, onclick: quiet(async () => { await set(v); mark(v); if (own) invoke('bar_demo'); }) }));
  if (own) { const i = h('input', { type: 'color', value: isColor(now) ? now : '#2f6bff', 'aria-label': 'Any colour' }), o = h('label.swatch.any', { title: 'Any colour' }, i); i.onchange = quiet(async () => { o.dataset.v = i.value; await set(i.value); mark(i.value); invoke('bar_demo'); }); if (now && !list.some(x => x[0] === now)) { o.dataset.v = now; o.style.setProperty('--c', now); } i.oninput = () => o.style.setProperty('--c', i.value); el.append(o); }
  mark(now); return el;
}
// Two looks for the voice bar, each shown alive with a pretend voice. Choosing one also lets the real bar play it once.
function looks() {
  const el = h('div.looks', { role: 'group', 'aria-label': 'Look of the voice bar' }), pills = [], light = h('span.pill.light', {}, h('i'), h('i'), h('i')), bars = h('span.pill'), w = wave(bars, { bars: 27, width: 138, height: 30, gap: 3.4 });
  for (const [k, t, d, pill] of [['wave', 'Wave', 'Thin bars that follow your voice', bars], ['glow', 'Glow', 'One calm colour. Soft light comes with your voice', light]])
    el.append(h('button.look', { 'aria-pressed': S.settings.barLook === k, onclick: quiet(async e => { const o = e.currentTarget; await save({ barLook: k }); for (const x of el.children) x.setAttribute('aria-pressed', x === o); invoke('bar_demo'); }) }, h('span.stage', {}, pill), h('b', {}, t), h('small', {}, d)));
  w.set('listen');
  const dye = () => { const c = isColor(S.settings.barColor) ? S.settings.barColor : (THEMES[S.settings.accent] ?? THEMES.ocean)[1]; el.style.setProperty('--pc', onDark(c)); el.style.setProperty('--c', c); };
  dye(); el.dye = dye;
  let i = 0, v = 0; const talk = setInterval(() => { if (i > 5 && !el.isConnected) { clearInterval(talk); w.set('rest'); return; } if (document.hidden) return; i++; const x = i * .04, l = x % 4.2 < 2.9 ? Math.max(0, Math.sin(x * 8.3)) * (.6 + .4 * Math.sin(x * 2.1)) : 0; w.level(l); v += (l - v) * (l > v ? .5 : .09); light.style.setProperty('--v', v.toFixed(3)); [...light.children].forEach((e, n) => e.style.setProperty('--s', (.55 + .45 * Math.sin(x * [1.7, 2.3, 1.3][n] + n * 2)).toFixed(3))); }, 40);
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
      root.append(h('h2', {}, 'Languages'), languagePicker(chosen, upd), h('div.row', { style: 'margin:12px 0' }, size, ap), dl.el, h('h2', {}, 'App'), pick('mic', 'Microphone', null, [['', MAC ? 'The one your Mac uses' : 'Windows default'], ...S.mics.map(m => [m, m])]), sw('showBar', 'Show the voice bar', 'The small pill you see while you speak'), pick('barPlace', 'Where it sits', null, [['bottom', 'Bottom'], ['left', 'Left side'], ['right', 'Right side']]), look, h('div.set', {}, h('div', {}, 'Colour of the voice bar'), swatches('Colour of the voice bar', PILLS.map(([v, n]) => [v, n, v || 'var(--accent)']), s.barColor, async v => { await save({ barColor: v }); look.dye(); }, true)), sw('openAtLogin', MAC ? 'Open at login' : 'Open when Windows starts'), pick('theme', 'Appearance', null, [['system', MAC ? 'Match the Mac' : 'Match Windows'], ['light', 'Light'], ['dark', 'Dark']]), h('div.set', {}, h('div', {}, 'Theme'), swatches('Theme', Object.entries(THEMES).map(([k, [n, c]]) => [k, n, c]), s.accent, async v => { await save({ accent: v }); look.dye(); }))); upd();
    },
    shortcuts() {
      root.append(h('p.soft.small', { style: 'margin-top:20px' }, 'Click one, then press the keys you want. Esc clears it.'), S.rival ? h('p', {}, `${S.rival} is running too and uses the same shortcuts. Quit one of the two, or both will type.`) : '');
      for (const [k, t, d] of [['dictate', 'Hold to dictate', 'Tap twice for hands-free'], ['handsFree', 'Hands-free', 'Press again to finish, Esc to cancel'], ['command', 'Command mode', 'Hold and say what to do with the selected text'], ['clipboard', 'Clipboard history'], ['pasteLast', 'Paste last transcript'], ['copyLast', 'Copy last transcript'], ['polish', 'Polish selected text'], ['scratchpad', 'Scratchpad'], ['meeting', 'Start or stop meeting notes']]) {
        const b = h('button.key', { onclick: async () => { b.classList.add('rec'); b.textContent = 'Press keys…'; await invoke('capture_shortcut', { on: true }); const un = await listen('captured', quiet(async e => { un(); b.classList.remove('rec'); try { await save({ shortcuts: { ...S.settings.shortcuts, [k]: e.payload } }); } finally { b.textContent = S.settings.shortcuts[k] || 'None'; } })); } }, s.shortcuts[k] || 'None');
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
      root.append(h('h2', {}, 'Polish'), h('div.set', {}, h('div.wide', {}, 'When polishing', pol, h('textarea', { value: s.polishCustom, placeholder: 'Anything else? e.g. “Use British spelling.”', 'aria-label': 'Extra polish instructions', onchange: quiet(e => save({ polishCustom: e.target.value })) }))), sw('autoPolish', 'Polish every dictation automatically', 'Changes your wording, and each dictation takes a little longer'));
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
      root.append(h('div.about', {}, h('img', { src: 'icon.svg', alt: '', width: 84, height: 84 }), h('div', {}, h('h2', {}, 'Kontho'), h('p.soft', {}, `Version ${S.version}. Speak, and it’s typed. All on your own ${MAC ? 'Mac' : 'PC'}.`), h('p', {}, 'Made by Tanzim · ', link('x', '@tanzim31 on X')))),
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
  page = p; document.querySelectorAll('nav button').forEach(b => b.dataset.p === p ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current'));
  const root = h('div'); main.current = root; main.scrollTop = 0;
  try { await pages[p](root, arg); } catch (e) { root.append(h('div.empty', {}, h('b', {}, 'This page didn’t load'), String(e))); console.error(e); }
  if (main.current === root) main.replaceChildren(root);
}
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
function welcome() {
  const chosen = [...S.settings.languages], hw = h('div.w'), w = wave(hw, { bars: 31, width: 220, height: 56, gap: 3.4 }), body = h('div'), el = h('div', { id: 'welcome' }, h('div', {}, hw, body)); w.set('listen');
  let beat = setInterval(() => w.level(.5 + Math.random() * .4), 160);
  const step2 = async () => { clearInterval(beat); const un = await listen('level', e => w.level(e.payload)); const t = h('textarea', { placeholder: 'Your words will land here', 'aria-label': 'Try it', style: 'min-height:120px;font-size:16px' }); body.replaceChildren(h('h1', {}, 'Try it'), h('p.lede', {}, 'Click in the box, hold ', ...keys(S.settings.shortcuts.dictate), ', say something, and let go.'), t, h('div.row', { style: 'margin-top:16px;justify-content:flex-end' }, btn('Done', () => { un(); el.remove(); go('home'); }, '.pri'))); t.focus(); };
  const step1 = () => {
    if (allowed(S.permissions) && (!MAC || S.permissions.globe)) return step2();
    const next = btn('Continue', step2, '.pri');
    body.replaceChildren(h('h1', {}, 'Your Mac asks first'), h('p.lede', {}, 'Kontho needs your permission for this. Press Allow, turn Kontho on in the window that opens, and come back.'), asks(p => { next.disabled = !allowed(p); }), h('div.row', { style: 'margin-top:18px;justify-content:flex-end' }, next));
  };
  const dl = downloader(p => w.level(.4 + .5 * Math.random())), go1 = btn('Continue', quiet(async () => { go1.disabled = true; try { await dl.run(chosen); await save({ languages: chosen, onboarded: true }); step1(); } finally { go1.disabled = false; } }), '.pri'), upd = () => { go1.disabled = !chosen.length; go1.textContent = toGet(chosen) ? `Download ${bytes(toGet(chosen))} and continue` : 'Continue'; };
  body.append(h('h1', {}, 'Speak. Kontho types.'), h('p.lede', {}, 'Which languages do you speak? English and Bengali come with Kontho. You can add others now or later.'), languagePicker(chosen, upd), h('div.row', { style: 'margin-top:18px' }, h('div.grow', {}, dl.el), go1));
  if (S.settings.onboarded && !S.missing.length) step1();
  return el;
}
if (location.hash === '#notepad') {
  await load(); document.body.className = 'pad';
  const n = (await invoke('notes'))[0]; document.body.append(titlebar(h('b', {}, 'Scratchpad')), editor(n), toastEl);
} else {
  await load(); main = h('main');
  const bw = h('img', { src: 'icon.svg', alt: '' });
  const b = (p, t) => h('button', { 'data-p': p, onclick: () => go(p) }, icon(p), t);
  const rec = () => { const n = document.querySelector('nav [data-p=meetings]'); n.querySelector('.dot')?.remove(); if (S.meeting) n.append(h('span.dot')); };
  document.body.append(titlebar(), h('nav', {}, h('div.brand', {}, bw, 'Kontho'), b('home', 'Home'), b('insights', 'Insights'), b('dictionary', 'Dictionary'), b('snippets', 'Snippets'), b('style', 'Style'), b('clipboard', 'Clipboard'), b('scratchpad', 'Scratchpad'), b('meetings', 'Meetings'), b('focus', 'Focus'), h('div.sp'), b('settings', 'Settings')), main, toastEl);
  listen('changed', async ({ payload: w }) => { if (w === 'settings' || w === 'meetings') { await load(); rec(); } main.current?.refresh?.(w); });
  listen('segment', e => main.current?.segment?.(e.payload));
  listen('summary', e => main.current?.summary?.(e.payload));
  await go('home'); rec();
  if (!S.settings.onboarded || S.missing.length || !allowed(S.permissions)) document.body.append(welcome());
}
