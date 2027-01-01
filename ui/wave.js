// The Kontho voice mark: a row of SVG bars on springs. Every state (rest, listening, thinking, done) is the same bars
// moving to new targets, so states flow into each other. Drawn entirely in code; stops the clock when nothing moves.
const NS = 'http://www.w3.org/2000/svg';
/** A made-up voice, `t` seconds in: syllables of their own strength, and words with pauses between them. */
const SAID = [5, 9, 4, 0, 7, 10, 6, 3, 0, 0, 8, 5, 7, 3, 0, 6, 9, 4, 0, 0];
export const pretend = t => SAID[(t * 5 | 0) % SAID.length] / 10 * Math.sin(t * 5 % 1 * Math.PI);
export function wave(host, { bars = 27, width = 150, height = 34, gap = 2.6, travel = false } = {}) {
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
  svg.setAttribute('width', width); svg.setAttribute('height', height); svg.setAttribute('aria-hidden', 'true');
  const w = (width - gap * (bars - 1)) / bars, mid = (bars - 1) / 2;
  const els = Array.from({ length: bars }, (_, i) => {
    const r = document.createElementNS(NS, 'rect');
    r.setAttribute('width', w); r.setAttribute('rx', w / 2); r.setAttribute('x', i * (w + gap)); r.setAttribute('fill', 'currentColor');
    svg.append(r); return r;
  });
  const tick = document.createElementNS(NS, 'path');
  const cx = width / 2, cy = height / 2;
  tick.setAttribute('d', `M${cx - 7} ${cy + .5}l4.8 4.8L${cx + 7.5} ${cy - 5.5}`);
  for (const [k, v] of Object.entries({ fill: 'none', stroke: 'currentColor', 'stroke-width': 2.4, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', pathLength: 1, 'stroke-dasharray': 1, 'stroke-dashoffset': 1 })) tick.setAttribute(k, v);
  tick.style.transition = 'stroke-dashoffset .32s cubic-bezier(.3,.8,.3,1)';
  svg.append(tick); host.append(svg);

  const x = new Float32Array(bars).fill(w), v = new Float32Array(bars), hist = new Float32Array(bars), BEAT = .072;
  let state = 'rest', level = 0, smooth = 0, last = 0, acc = 0, raf = 0, dye = null, flow = 0, seen = false;
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  function frame(t) {
    if (svg.isConnected) seen = true; else if (seen) { raf = 0; return; } // its page is gone: nothing may keep running for it
    const dt = Math.min(.034, (t - last) / 1000 || .016); last = t;
    smooth += (level - smooth) * (level > smooth ? .55 : .14); level *= .9;
    // A line of dots. In place, loudness runs from the middle to both ends; travelling, what is being said grows at the right end, keeps its height and wanders to the left.
    if (state === 'listen' && !travel) { acc += dt; while (acc >= .03) { acc -= .03; hist.copyWithin(1, 0); hist[0] = smooth; } }
    else if (state === 'listen') { acc += dt; while (acc >= BEAT) { acc -= BEAT; for (const a of [hist, x, v]) a.copyWithin(0, 1); hist[bars - 1] = v[bars - 1] = 0; x[bars - 1] = 0; } hist[bars - 1] += (smooth - hist[bars - 1]) * .4; }
    const slip = still.matches || !travel ? 0 : acc / BEAT;
    let busy = 0;
    if (dye) { if (state === 'listen' && !still.matches) flow = (flow + dt * .16) % 2; color(); }
    for (let i = 0; i < bars; i++) {
      const d = Math.abs(i - mid), env = Math.cos(d / (mid + 1) * Math.PI / 2);
      let h = w;
      if (state === 'listen' && !travel) { const p = d / 1.6, k = p | 0; h = w + (Math.max(0, hist[k] + ((hist[k + 1] ?? 0) - hist[k]) * (p - k) - .06) / .94) ** 1.3 * height * .6 * (.62 + .38 * Math.sin(i * 2.4 + (still.matches ? 0 : t / 385))) * (.3 + .7 * env); }
      else if (state === 'listen') h = w + (Math.max(0, hist[i] - .06) / .94) ** 1.6 * height * .58;
      else if (state === 'think') h = w + Math.max(0, Math.sin(t / 217 - i * .34)) ** 3 * height * .22;
      else if (state === 'mark') h = w + height * .82 * env ** 1.5 * (.42 + .58 * Math.abs(Math.sin(i * 1.9 + .6)));
      else if (state === 'done') h = 0;
      if (still.matches && state === 'think') h = w * 2;
      const a = (Math.min(h, height) - x[i]) * 300 - v[i] * 34; // spring
      v[i] += a * dt; x[i] = Math.max(0, x[i] + v[i] * dt);
      busy += Math.abs(v[i]) + Math.abs(h - x[i]);
      const end = state === 'listen' && travel ? Math.max(0, Math.min(1, (bars - i - 1 + slip) / 1.5, (i + 1 - slip) / 4)) : 1, tall = x[i] * end;
      els[i].setAttribute('height', tall.toFixed(2)); els[i].setAttribute('y', ((height - tall) / 2).toFixed(2));
      els[i].setAttribute('x', (i * (w + gap) - (state === 'listen' ? slip : 0) * (w + gap)).toFixed(2));
    }
    raf = state === 'listen' || state === 'think' || busy > .4 ? requestAnimationFrame(frame) : 0;
  }
  const color = () => els.forEach((e, i) => { const m = (i / (bars - 1) + flow) % 2; e.setAttribute('fill', dye ? dye[Math.round((m > 1 ? 2 - m : m) * (dye.length - 1))] : 'currentColor'); });
  const kick = () => { if (!raf) { last = performance.now(); raf = requestAnimationFrame(frame); } };
  kick();
  return {
    svg,
    /** A list of colours to flow along the bars; null: the colour of the text */
    paint(list) { dye = list; color(); },
    /** Wander to the left, or rise and fall in place? */
    travel(on) { if (travel !== !!on) { travel = !!on; hist.fill(0); acc = 0; } },
    /** how loud, 0..1 */
    level(r) { level = Math.max(level, Math.min(1, r)); },
    set(s) { state = s; if (s !== 'listen') hist.fill(0); tick.setAttribute('stroke-dashoffset', s === 'done' ? 0 : 1); kick(); },
  };
}
