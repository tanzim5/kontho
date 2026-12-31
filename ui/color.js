// Colours are worked out in OKLCH, so that every hue comes out equally bright and equally strong.
const lin = v => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
const srgb = v => v <= .0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - .055;
/** [lightness, strength, hue] to [r, g, b] in 0..1. Strength gives way until the screen can show the colour. */
export function rgb([L, C, h]) {
  for (let c = C; ; c -= .004) {
    const a = c * Math.cos(h * Math.PI / 180), b = c * Math.sin(h * Math.PI / 180), l = (L + .3963377774 * a + .2158037573 * b) ** 3, m = (L - .1055613458 * a - .0638541728 * b) ** 3, s = (L - .0894841775 * a - 1.291485548 * b) ** 3;
    const o = [4.0767416621 * l - 3.3077115913 * m + .2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - .3413193965 * s, -.0041960863 * l - .7034186147 * m + 1.707614701 * s];
    if (c <= 0 || o.every(v => v > -.002 && v < 1.002)) return o.map(v => srgb(Math.min(1, Math.max(0, v))));
  }
}
/** "#rrggbb" to [lightness, strength, hue] */
export function lch(hex) {
  const [r, g, b] = [1, 3, 5].map(i => lin(parseInt(hex.slice(i, i + 2), 16))), l = Math.cbrt(.4122214708 * r + .5363325363 * g + .0514459945 * b), m = Math.cbrt(.2119034982 * r + .6806995451 * g + .1073969566 * b), s = Math.cbrt(.0883024619 * r + .2817188376 * g + .6299787005 * b);
  const A = 1.9779984951 * l - 2.428592205 * m + .4505937099 * s, B = .0259040371 * l + .7827717662 * m - .808675766 * s;
  return [.2104542553 * l + .793617785 * m - .0040720468 * s, Math.hypot(A, B), (Math.atan2(B, A) * 180 / Math.PI + 360) % 360];
}
export const isColor = x => /^#[0-9a-f]{6}$/i.test(x ?? '');
const near = (a, b) => ((b - a + 540) % 360) - 180;
/** Five steps from the dark glass to the hottest light. The bright end leans to yellow or cyan, whichever is closer, as real light does. */
export function ramp(hex) {
  const [, c, h] = lch(hex), k = Math.min(1, c / .14), to = Math.abs(near(h, 95)) < Math.abs(near(h, 205)) ? near(h, 95) : near(h, 205), lean = Math.sign(to) * Math.min(42, Math.abs(to) * .5);
  return [[.24, .018 * k, h], [.41, .115 * k, h - lean * .15], [.62 + .16 * k * Math.max(0, 1 - Math.abs(near(h, 95)) / 60), .21 * k, h], [.84, .13 * k, h + lean * .6], [.985, .035 * k, h + lean]].map(rgb);
}
/** The same colour, light enough to read on the dark bar */
export const onDark = hex => { const [, c, h] = lch(hex); return `rgb(${rgb([.8, Math.min(c, .13), h]).map(v => Math.round(v * 255)).join(' ')})`; };
/** Themes of the app: name and main colour. The rest of each palette is in base.css. */
export const THEMES = { ocean: ['Ocean', '#2f6bff'], forest: ['Forest', '#1f9d63'], plum: ['Plum', '#8b5cf6'], rose: ['Rose', '#e8467c'], paper: ['Paper', '#c4593a'], graphite: ['Graphite', '#8a8f98'] };
export const PILLS = [['', 'Same as the look'], ['#19c8a6', 'Mint'], ['#8b5cf6', 'Violet'], ['#ff4f86', 'Rose'], ['#ff7a2f', 'Ember'], ['#f2b705', 'Gold'], ['#c9ced8', 'Silver']];
/** Puts the chosen theme on a window */
export function dress(s) {
  const t = s.theme, d = document.documentElement.dataset;
  d.theme = t === 'system' ? (matchMedia('(prefers-color-scheme:dark)').matches ? 'dark' : 'light') : t; d.accent = THEMES[s.accent] ? s.accent : 'ocean';
}
