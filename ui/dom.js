// The few helpers every Kontho window shares: elements, line icons, names and times.
/** h('button.btn#id', {onclick}, ...children). Text is always set as text, never as HTML. */
export const h = (tag, props = {}, ...kids) => {
  const [t, ...c] = tag.split('.'), n = document.createElement(t || 'div');
  if (c.length) n.className = c.join(' ');
  for (const [k, v] of Object.entries(props ?? {})) if (v != null) k in n && !k.startsWith('aria') ? n[k] = v : n.setAttribute(k, v);
  n.append(...kids.flat().filter(x => x != null && x !== false)); return n;
};
export const P = { // icons, 18px stroke paths
  home: 'M3 8.2 9 3l6 5.2V15H11v-4H7v4H3z', chart: 'M3 15V9M7 15V4M11 15v-8M15 15v-4', book: 'M3 3.5h4.5C8.500 3.500 9 4 9 5v10c0-1-.5-1.500-1.500-1.500H3zM15 3.500h-4.500C9.500 3.500 9 4 9 5v10c0-1 .5-1.500 1.500-1.500H15z',
  bolt: 'M10 2 4 10h4l-1 6 6-8H9z', pen: 'm3 15 .8-3.200L12 3.500l2.500 2.500-8.300 8.300zM10.500 5l2.500 2.500', note: 'M4 3h10v8l-4 4H4zM10 15v-4h4', mic: 'M9 2.500a2 2 0 0 1 2 2v4a2 2 0 0 1-4 0v-4a2 2 0 0 1 2-2zM4.500 8.500a4.500 4.500 0 0 0 9 0M9 13v2.500',
  gear: 'M3 5h7M13 5h2M3 9h2M8 9h7M3 13h6M12 13h3M10 3.500v3M5 7.500v3M9 11.500v3', copy: 'M6 6h8v9H6zM4 12V3h8', play: 'M6 4l8 5-8 5z', redo: 'M14 5v3.500h-3.500M14 8.500A5.500 5.500 0 1 0 13 13', edit: 'm4 14 .7-2.700L12 4l2 2-7.300 7.300z', del: 'M4 5.500h10M7.500 5.500V4h3v1.500M5.500 5.500l.6 9h5.800l.6-9', star: 'm9 3 1.800 3.800 4.200.5-3.100 2.900.8 4.100L9 12.300l-3.700 2 .8-4.100L3 7.300l4.200-.5z', pin: 'M6.500 3h5l-.7 4.500L13 10H5l2.200-2.500zM9 10v5', plus: 'M9 4v10M4 9h10',
  clip: 'M6.5 3.5h5v2.500h-5zM6.500 4.500H4v11h10v-11h-2.500M6.500 9h5M6.500 12h3.500', search: 'M8 3a5 5 0 1 1 0 10A5 5 0 0 1 8 3zM12 12l3.500 3.500', dots: 'M4 9h.01M9 9h.01M14 9h.01', moon: 'M14.500 10.500A6 6 0 0 1 7.500 3.500a6 6 0 1 0 7 7z',
  min: 'M4 9h10', max: 'M5 5h8v8H5z', x: 'M5 5l8 8M13 5l-8 8' };
export const icon = n => { const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); for (const [k, v] of Object.entries({ viewBox: '0 0 18 18', width: 18, height: 18, fill: 'none', stroke: 'currentColor', 'stroke-width': 1.5, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': true })) s.setAttribute(k, v); const p = document.createElementNS(s.namespaceURI, 'path'); p.setAttribute('d', P[n]); s.append(p); return s; };
export const nice = exe => ({ 'code.exe': 'VS Code', 'whatsapp.exe': 'WhatsApp', 'snippingtool.exe': 'Snipping Tool', 'explorer.exe': 'File Explorer', 'whatsapp.root.exe': 'WhatsApp', 'powerpnt.exe': 'PowerPoint', 'keepass.exe': 'KeePass', 'keepassxc.exe': 'KeePassXC', 'msedge.exe': 'Edge', 'ms-teams.exe': 'Teams', 'winword.exe': 'Word', 'windowsterminal.exe': 'Terminal', '': 'Unknown' })[exe] ?? exe.replace(/\.exe$/, '').replace(/^./, c => c.toUpperCase());
export const ago = ms => { const s = (Date.now() - ms) / 1000, d = new Date(ms); return s < 60 ? 'now' : s < 3600 ? `${Math.floor(s / 60)} min` : s < 86400 ? `${Math.floor(s / 3600)} h` : s < 604800 ? d.toLocaleDateString([], { weekday: 'short' }) : d.toLocaleDateString([], { day: 'numeric', month: 'short' }); };
export const bytes = n => n < 1e3 ? `${n} B` : n < 1e6 ? `${Math.round(n / 1e3)} KB` : n < 1e9 ? `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB` : `${(n / 1e9).toFixed(1)} GB`;
