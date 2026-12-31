import { wave } from './wave.js';
const { core: { invoke }, event: { listen } } = window.__TAURI__;
const $ = s => document.querySelector(s), b = document.body, w = wave($('#w'), { bars: 23, width: 128, height: 30 });
let hide = 0;
const say = t => { if (t) $('#say span').textContent = t; $('#say').classList.toggle('on', !!t); };
// Tell the window which part of it is solid; clicks elsewhere go to the app underneath.
const rect = () => { const r = $('#pill').getBoundingClientRect(), p = 6; invoke('bar_rect', { rect: [r.x - p, r.y - p, r.width + 2 * p, r.height + 2 * p] }); };
new ResizeObserver(rect).observe($('#pill'));
function show(s) {
  clearTimeout(hide); b.dataset.s = s;
  w.set({ listening: 'listen', thinking: 'think', done: 'done' }[s] ?? 'rest');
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
listen('level', e => w.level(e.payload));
listen('hover', e => b.classList.toggle('hover', e.payload));
const answer = what => { invoke('control', { what }); show('idle'); say(''); };
$('#yes').onclick = () => answer('offerYes'); $('#no').onclick = () => answer('offerNo');
$('#go').onclick = () => invoke('control', { what: 'handsFree' });
$('#x').onclick = () => invoke('control', { what: 'cancel' });
$('#ok').onclick = () => invoke('control', { what: 'stop' });
const hint = async () => { const k = (await invoke('get_state')).settings.shortcuts.dictate; $('#hint').replaceChildren('Hold', ...k.split('+').map(x => Object.assign(document.createElement('kbd'), { textContent: x })), 'or click'); };
listen('changed', e => e.payload === 'settings' && hint());
hint(); rect();
