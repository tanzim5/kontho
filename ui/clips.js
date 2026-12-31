// Clipboard history popup: opens at the mouse, type to search, Enter pastes. Everything can be done from the keyboard.
import { h, icon, nice, ago, bytes } from './dom.js';
const { core: { invoke }, event: { listen } } = window.__TAURI__;
const KINDS = [['all', 'All'], ['text', 'Text'], ['link', 'Links'], ['image', 'Pictures'], ['files', 'Files'], ['pinned', 'Pinned']];
let S, kind = 'all', group = '', rows = [], at = 0, picked = [], full = false, run = 0;
const find = h('input', { type: 'text', placeholder: 'Search what you copied', 'aria-label': 'Search clipboard history', spellcheck: false, role: 'combobox', 'aria-controls': 'list', 'aria-expanded': 'true' });
const tabs = h('div.tabs', { role: 'tablist' }), list = h('div', { id: 'list', role: 'listbox', 'aria-multiselectable': 'true' }), foot = h('footer');
document.body.append(h('div.find', {}, icon('search'), find), tabs, list, foot);
const theme = () => { const t = S.settings.theme; document.documentElement.dataset.theme = t === 'system' ? (matchMedia('(prefers-color-scheme:dark)').matches ? 'dark' : 'light') : t; };
const hint = msg => foot.replaceChildren(...(msg ? [h('span.msg', {}, msg)] : picked.length > 1 ? [h('span', {}, h('kbd', {}, 'Enter'), `Paste ${picked.length} together`), h('span', {}, h('kbd', {}, 'Esc'), 'Undo selection')] : [h('span', {}, h('kbd', {}, 'Enter'), 'Paste'), h('span', {}, h('kbd', {}, 'Shift Enter'), 'Plain'), h('span', {}, h('kbd', {}, 'Ctrl 1–9'), 'Quick'), h('span', {}, h('kbd', {}, 'Tab'), 'Actions')]));
const go = async (c, a) => { try { return await invoke(c, a); } catch (e) { hint(String(e)); throw e; } };

async function drawTabs() {
  const { groups } = await invoke('clip_stats');
  const tab = (t, on, f) => h('button', { role: 'tab', 'aria-selected': on, tabIndex: -1, onclick: () => { f(); drawTabs(); load(); find.focus(); } }, t);
  tabs.replaceChildren(...KINDS.map(([k, t]) => tab(t, kind === k && !group, () => { kind = k; group = ''; })), ...groups.map(g => tab(g.name, group === g.name, () => { group = g.name; kind = 'all'; })));
}
async function load(more) {
  const mine = ++run, off = more ? rows.length : 0, got = await go('clips', { query: find.value, kind, group, offset: off });
  if (mine !== run) return; // a newer search has started
  rows = more ? rows.concat(got) : got; full = got.length < 60;
  if (!more) { at = 0; picked = []; list.replaceChildren(); list.scrollTop = 0; }
  if (!rows.length) list.append(h('div.none', {}, h('b', {}, find.value ? 'Nothing found' : S.settings.clipOn ? 'Nothing copied yet' : 'Clipboard history is off'), find.value ? 'Try fewer letters.' : S.settings.clipOn ? 'Copy something and it appears here.' : 'Turn it on in Kontho’s settings.'));
  got.forEach((r, i) => list.append(row(r, off + i, i)));
  select(at, false);
}
function row(r, n, i) {
  const t = h('div.t');
  if (r.kind === 'image') { const g = h('img', { alt: r.name || 'Copied picture' }); invoke('clip_image', { id: r.id, full: false }).then(u => g.src = u, () => {}); t.append(g); }
  else if (r.kind === 'files') t.textContent = r.text.split('\n').map(f => f.split('\\').pop()).join('\n');
  else { if (r.kind === 'colour') t.append(h('span.sw', { style: `background:${r.text.trim()}` })); t.append(r.text.trim()); }
  const el = h('div.clip', { role: 'option', style: `--i:${Math.min(i, 12)}`, onclick: e => { if (e.ctrlKey) return pick(n); select(n); paste(''); }, oncontextmenu: e => { e.preventDefault(); select(n); menu(); }, onmousemove: () => at !== n && !document.querySelector('#menu') && select(n, false) },
    h('span.n', {}, n < 9 ? n + 1 : ''), h('div', {}, r.name && h('b', {}, r.name), t, h('small', {}, r.pinned && icon('pin'), [r.app && nice(r.app), ago(r.ts), r.kind === 'image' ? `${r.w} × ${r.h}` : r.length > 200 ? `${new Intl.NumberFormat().format(r.length)} characters` : '', r.grp].filter(Boolean).join(' · '))),
    h('button.more', { tabIndex: -1, 'aria-label': 'Actions', onclick: e => { e.stopPropagation(); select(n); menu(); } }, icon('dots')));
  return el;
}
function select(n, scroll = true) {
  if (!rows.length) return hint();
  at = Math.max(0, Math.min(rows.length - 1, n));
  [...list.children].forEach((c, i) => { c.setAttribute('aria-selected', i === at); c.classList.toggle('picked', picked.includes(rows[i]?.id)); });
  if (scroll) list.children[at]?.scrollIntoView({ block: 'nearest' });
  if (at > rows.length - 12 && !full) { full = true; load(true); }
  hint();
}
const pick = n => { const id = rows[n].id; if (!picked.length && n !== at) picked.push(rows[at].id); picked.includes(id) ? picked.splice(picked.indexOf(id), 1) : picked.push(id); select(n); };
const paste = (how, n = at) => { if (!rows[n]) return; const ids = picked.length > 1 ? picked : [rows[n].id]; go('clip_paste', { ids, how, into: true }).catch(() => {}); };
const shut = () => { document.querySelector('#menu')?.remove(); find.focus(); };
function menu() {
  shut(); const r = rows[at]; if (!r) return;
  const text = !['image', 'files'].includes(r.kind), el = list.children[at].getBoundingClientRect();
  const b = (t, f, k) => h('button', { onclick: async () => { shut(); await f(); } }, t, k && h('span', {}, k)), p = (t, how) => b(t, () => paste(how));
  const ask = h('input', { type: 'text', placeholder: S.llm.ready ? 'Rewrite, e.g. in Bengali' : 'e.g. bullet points', 'aria-label': 'Rewrite with your words', onkeydown: async e => { if (e.key !== 'Enter' || !ask.value.trim()) return; e.stopPropagation(); const instruction = ask.value; shut(); hint('Rewriting…'); document.body.classList.add('busy'); try { await go('clip_rewrite', { id: r.id, instruction }); } catch {} finally { document.body.classList.remove('busy'); } } });
  const name = () => { const i = h('input', { type: 'text', value: r.name, placeholder: 'Name', 'aria-label': 'Name' }), g = h('input', { type: 'text', value: r.grp, placeholder: 'Group, e.g. Work', 'aria-label': 'Group' }), keep = async e => { if (e.key === 'Enter') { e.stopPropagation(); await go('clip_organise', { id: r.id, name: i.value, group: g.value }); shut(); drawTabs(); load(); } }; i.onkeydown = g.onkeydown = keep; const m = h('div', { id: 'menu' }, i, g, h('button', { onclick: () => keep({ key: 'Enter', stopPropagation() {} }) }, 'Save')); place(m); i.focus(); };
  const place = m => { document.body.append(m); m.style.right = '14px'; m.style.top = Math.max(10, Math.min(innerHeight - m.offsetHeight - 10, el.top + 8)) + 'px'; };
  const m = h('div', { id: 'menu', role: 'menu' }, text && ask, text && [p('Paste as plain text', 'plain'), p('UPPER CASE', 'upper'), p('lower case', 'lower'), p('Title Case', 'title'), p('On one line', 'oneLine'), p('Trim spaces and blank lines', 'trim'), h('hr')],
    b(r.pinned ? 'Unpin' : 'Pin to top', async () => { await go('clip_pin', { id: r.id, on: !r.pinned }); load(); }, 'Ctrl P'), b('Name or group…', name), b('Copy without pasting', async () => { await go('clip_paste', { ids: [r.id], how: '', into: false }); invoke('clips_hide'); }, 'Ctrl C'), b('Delete', del, 'Del'));
  place(m); (text ? ask : m.querySelector('button')).focus();
}
const del = async () => { const ids = picked.length > 1 ? [...picked] : rows[at] ? [rows[at].id] : [], n = at; for (const id of ids) await go('clip_delete', { id }); await load(); select(n); };
find.oninput = () => load();
addEventListener('keydown', e => {
  const m = document.querySelector('#menu'), c = e.ctrlKey && !e.altKey;
  if (m) {
    const f = [...m.querySelectorAll('input,button')], i = f.indexOf(document.activeElement);
    if (e.key === 'Escape') shut(); else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') f[(i + (e.key === 'ArrowDown' ? 1 : f.length - 1)) % f.length].focus(); else return;
    return e.preventDefault();
  }
  const did = () => e.preventDefault();
  if (e.key === 'ArrowDown') { did(); if (e.shiftKey) pick(Math.min(rows.length - 1, at + 1)); else select(at + 1); }
  else if (e.key === 'ArrowUp') { did(); if (e.shiftKey) pick(Math.max(0, at - 1)); else select(at - 1); }
  else if (e.key === 'PageDown') { did(); select(at + 7); } else if (e.key === 'PageUp') { did(); select(at - 7); }
  else if (e.key === 'Enter') { did(); paste(e.shiftKey ? 'plain' : ''); }
  else if (e.key === 'Escape') { did(); if (picked.length) { picked = []; select(at); } else if (find.value) { find.value = ''; load(); } else invoke('clips_hide'); }
  else if (e.key === 'Tab') { did(); menu(); }
  else if (e.key === 'Delete' && !(find.value && find.selectionStart < find.value.length)) { did(); del(); }
  else if (c && e.key >= '1' && e.key <= '9') { did(); picked = []; paste('', +e.key - 1); }
  else if (c && e.key === 'p') { did(); const r = rows[at]; if (r) go('clip_pin', { id: r.id, on: !r.pinned }).then(() => load()); }
  else if (c && e.key === 'c' && find.selectionStart === find.selectionEnd) { did(); if (rows[at]) go('clip_paste', { ids: [rows[at].id], how: '', into: false }).then(() => invoke('clips_hide')); }
  else if (c && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) { did(); const t = [...tabs.children], i = t.findIndex(x => x.ariaSelected === 'true'); t[(i + (e.key === 'ArrowRight' ? 1 : t.length - 1)) % t.length].click(); }
  else if (document.activeElement !== find) find.focus();
});
const open = async () => { S = await invoke('get_state'); theme(); document.querySelector('#menu')?.remove(); find.value = ''; kind = 'all'; group = ''; await Promise.all([drawTabs(), load()]); find.focus(); };
listen('open', open);
listen('changed', e => { if (e.payload === 'clips' && !document.hasFocus()) load(); if (e.payload === 'settings') invoke('get_state').then(s => { S = s; theme(); }); });
await open();
