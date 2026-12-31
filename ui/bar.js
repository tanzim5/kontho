import { wave } from './wave.js';
import { light } from './light.js';
import { isColor, onDark, THEMES } from './color.js';
const { core: { invoke }, event: { listen } } = window.__TAURI__;
const $ = s => document.querySelector(s), b = document.body, w = wave($('#w'), { bars: 23, width: 128, height: 30 });
let hide = 0, l = null;
// The other look: liquid light. Made when it is first chosen, so it costs nothing until then.
const look = s => {
  const on = s.barLook === 'glow', own = isColor(s.barColor) ? s.barColor : '';
  document.documentElement.style.setProperty('--pc', onDark(own || (THEMES[s.accent] ?? THEMES.ocean)[1]));
  b.classList.toggle('left', s.barPlace === 'left'); b.classList.toggle('right', s.barPlace === 'right');
  if (on && !l) { try { l = light($('#light'), () => { const r = $('#pill').getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; }); } catch (e) { console.error(e); } }
  b.classList.toggle('glow', on && !!l); if (on) l?.color(own); glow(); rect();
};
const glow = () => { if (b.classList.contains('glow')) l.set({ listening: 'listen', thinking: 'think', done: 'done' }[b.dataset.s] ?? 'rest', b.dataset.s === 'error' ? 'red' : b.dataset.m === 'command' && ['listening', 'thinking'].includes(b.dataset.s) ? 'command' : ''); };
const say = t => { if (t) $('#say span').textContent = t; $('#say').classList.toggle('on', !!t); };
// Tell the window which part of it is solid; clicks elsewhere go to the app underneath.
const rect = () => { const r = $('#pill').getBoundingClientRect(), p = 6; invoke('bar_rect', { rect: [r.x - p, r.y - p, r.width + 2 * p, r.height + 2 * p] }); };
new ResizeObserver(() => { rect(); if (b.classList.contains('glow')) l.kick(); }).observe($('#pill'));
function show(s) {
  clearTimeout(hide); b.dataset.s = s;
  w.set({ listening: 'listen', thinking: 'think', done: 'done' }[s] ?? 'rest'); glow();
  if (s === 'idle') invoke('bar_idle');
}
listen('bar', ({ payload: p }) => {
  if (p.state === 'meeting') return b.classList.toggle('meeting', p.on);
  if (p.state === 'partial') { if (b.dataset.s === 'listening') say(p.text); return; }
  if (p.state === 'listening') { b.dataset.m = p.mode; if (b.dataset.s !== 'listening') say(p.mode === 'command' ? 'Say what to do with the selected text' : ''); show('listening'); return; }
  // A question must not interrupt someone who is speaking.
  if (p.state === 'ask') { if (['listening', 'thinking'].includes(b.dataset.s)) return; $('#yes').textContent = p.yes; show('ask'); say(p.text); hide = setTimeout(() => answer('offerNo'), 25000); return; }
  show(p.state); say(p.text ?? '');
  if (p.state === 'done' || p.state === 'error') hide = setTimeout(() => { show('idle'); say(''); }, p.text ? Math.max(3200, 1000 + p.text.length * 45) : 750);
});
listen('level', e => { w.level(e.payload); if (b.classList.contains('glow')) l.level(e.payload); });
listen('hover', e => b.classList.toggle('hover', e.payload));
const answer = what => { invoke('control', { what }); show('idle'); say(''); };
$('#yes').onclick = () => answer('offerYes'); $('#no').onclick = () => answer('offerNo');
$('#go').onclick = () => invoke('control', { what: 'handsFree' });
$('#x').onclick = () => invoke('control', { what: 'cancel' });
$('#ok').onclick = () => invoke('control', { what: 'stop' });
const hint = async () => { const s = (await invoke('get_state')).settings, k = s.shortcuts.dictate; look(s); $('#hint').replaceChildren('Hold', ...k.split('+').map(x => Object.assign(document.createElement('kbd'), { textContent: x })), 'or click'); };
listen('changed', e => e.payload === 'settings' && hint());
hint(); rect();
