// The "Glow" look of the voice bar: liquid light inside the pill. Calm while it waits; when someone speaks it turns white
// and swells with the voice. One small WebGL shader, no images, any colour. The clock stops when nothing moves.
import { ramp } from './color.js';
const VERT = 'attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}';
const FRAG = `precision highp float;
uniform vec2 res;uniform vec4 pill;uniform vec4 swell[4];uniform vec3 pal[5];uniform float t,voice,think,on,dye;
float gs(float x){return exp(-x*x);}
float hash(vec2 p){p=fract(p*vec2(123.34,456.21));p+=dot(p,p+45.32);return fract(p.x*p.y);}
// Noise without corners: the light bends, it never breaks
float ns(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*f*(f*(f*6.-15.)+10.);return mix(mix(hash(i),hash(i+vec2(1.,0.)),f.x),mix(hash(i+vec2(0.,1.)),hash(i+1.),f.x),f.y)*2.-1.;}
vec3 h(float r,float g,float b){return vec3(r,g,b)/255.;}
// Colours by distance from the lower rim, in pill heights
vec3 calm(float d){vec3 c=mix(h(155.,254.,254.),h(111.,206.,254.),smoothstep(0.,.055,d));c=mix(c,h(70.,150.,253.),smoothstep(.04,.13,d));c=mix(c,h(46.,120.,222.),smoothstep(.1,.22,d));c=mix(c,h(32.,70.,128.),smoothstep(.17,.4,d));return mix(c,h(28.,32.,44.),smoothstep(.3,.72,d));}
vec3 loud(float d){vec3 c=mix(h(222.,255.,254.),h(180.,222.,254.),smoothstep(0.,.07,d));c=mix(c,h(122.,170.,251.),smoothstep(.04,.15,d));c=mix(c,h(46.,118.,239.),smoothstep(.11,.25,d));c=mix(c,h(28.,72.,148.),smoothstep(.19,.46,d));return mix(c,h(35.,40.,49.),smoothstep(.32,.8,d));}
// The same light in another colour: brightness stays, the hue comes from the palette
vec3 tone(vec3 c){float l=dot(c,vec3(.2126,.7152,.0722));vec3 r=mix(pal[0]*(.55+.45*smoothstep(0.,.13,l)),pal[1],smoothstep(.17,.3,l));r=mix(r,pal[2],smoothstep(.24,.47,l));r=mix(r,pal[3],smoothstep(.44,.77,l));return mix(r,pal[4],smoothstep(.72,.97,l));}
void main(){
 vec2 p=gl_FragCoord.xy-pill.xy;float R=pill.w,H=2.*R;
 float d=length(vec2(max(abs(p.x)-(pill.z-R),0.),p.y))-R;                       // <0 inside
 if(d>H*.66){gl_FragColor=vec4(0.);return;}
 float in_=smoothstep(.75,-.75,d),v=(p.y+R)/H,a0=p.x/pill.z;
 // everything below looks through moving water
 vec2 w=vec2(ns(vec2(a0*1.7+t*.21,v*1.1-t*.17)),ns(vec2(a0*2.1-t*.19,v*1.3+t*.23+7.)));
 float a=a0+.07*w.x,u=v+.045*w.y*smoothstep(0.,.25,v);
 float rim=.5-length(vec2(max(abs(p.x)-(pill.z-R),0.),min(p.y,0.)))/H;rim+=.5*pow(max(v-.12,0.),1.4); // the light comes from below
 // a bright spot wanders along the bottom; when thinking it runs from side to side
 float spot=mix(.34*sin(t*.55)+.16*sin(t*.23+1.),.8*sin(t*3.),think);
 float D=rim-.05*gs((a-spot)/.42)*(1.-voice)-.12*think*gs((a-spot)/.32);
 D+=.026*w.y+.016*ns(vec2(a0*3.3-t*.5,t*.13));
 vec3 q=calm(max(D+(1.-on)*.5,0.));
 // silk: folds of deeper blue near the ends, each with a lit edge above it
 float fy=.19+.06*ns(vec2(a*1.6+t*.33,3.))+.025*sin(a*5.7-t*.5),side=smoothstep(.1,.95,abs(a+.25*sin(t*.31)))*on*(1.-think*.6);
 q=mix(q,h(20.,80.,196.),.8*side*gs((u-fy)/.065));q+=h(24.,92.,150.)*.5*side*gs((u-fy-.115)/.065);
 q=mix(q,h(36.,74.,160.),.4*on*gs((a+.1-.3*sin(t*.4))/.5)*gs((u-.42)/.32));   // haze in the middle
 vec3 c=mix(q,loud(max(rim+.03*w.y,0.)),voice);
 // what the voice pushes up: a soft body, and behind it a slower, paler one that arrives late and stays longer
 float s=0.,cl=0.,late=0.;for(int i=0;i<4;i++){float x=a-swell[i].x,g=gs(x/swell[i].z);s+=swell[i].y*g;late+=swell[i].w*gs(x/(swell[i].z*1.2));cl+=swell[i].w*gs(x/(swell[i].z*1.15));}
 float ripple=.018*ns(vec2(a0*4.+t*.9,t*.8))*voice,top=.1+.62*(1.-exp(-s/.5))+ripple,back=.1+.8*(1.-exp(-late/.5))-ripple;
 float soft=mix(.06,.15,smoothstep(.35,-.6,a))+.22*smoothstep(.3,.75,cl);
 float veil=smoothstep(back+.16+soft*.6,back-.16,u)*smoothstep(.03,.3,late);
 float fog=smoothstep(.05,.42,cl)*gs(max(u-top+.04,0.)/(.18+.5*cl));
 vec3 f=mix(h(62.,100.,176.),h(150.,190.,240.),smoothstep(.45,-.04,u-top)*smoothstep(.1,.6,cl));
 c=mix(c,h(78.,132.,238.),.5*veil*max(voice,.3));c=mix(c,f,.88*fog*max(voice,.35));
 float body=smoothstep(top+soft*.75,top-soft,u)*smoothstep(.03,.22,s);
 vec3 b=mix(h(214.,255.,254.),h(190.,226.,255.),smoothstep(.02,.12,v));b=mix(b,h(152.,190.,241.),smoothstep(.08,.3,v));b=mix(h(48.,104.,250.),b,smoothstep(.15,.6,voice));
 b=mix(b,h(186.,186.,255.),.55*smoothstep(-.3,-.95,a)*smoothstep(.0,.12,v));c=mix(c,h(176.,180.,255.),.4*voice*smoothstep(-.6,-.95,a)*smoothstep(.3,.05,v)); // a touch of lavender on the left
 c=mix(c,b,.95*body);
 c+=h(120.,130.,150.)*(.06+.1*voice)*exp(-(1.-v)/.05)+h(16.,18.,20.)*voice*smoothstep(.55,1.,v);        // glass
 c=mix(c,tone(c),dye);
 // the glow around it, and a trace of shadow so that it also stands out on white
 float o=max(d,0.)/H,low=.55+.45*smoothstep(1.3,-.3,v);
 float halo=on*low*(mix(.20,.34,voice)*exp(-o/.1)+mix(.07,.2,voice)*exp(-o/.22))*smoothstep(.62,.2,o);
 vec3 hc=mix(mix(h(40.,110.,240.),h(176.,200.,250.),voice),mix(pal[2],pal[3],voice),dye);
 float sh=.2*exp(-o/.14)*smoothstep(.6,.2,o),oa=halo+sh*(1.-halo);
 c+=(hash(gl_FragCoord.xy+fract(t))-.5)/200.; // no bands
 gl_FragColor=mix(vec4(hc*halo,oa),vec4(c,1.),in_);
}`;
const COMMAND = ['#8b5cf6', '#19c8a6'], ERROR = '#ff3b30';

/** `box()` returns the pill as {x, y, w, h} in css pixels inside `canvas`. Returns null where there is no graphics chip to draw it. */
export function light(canvas, box, { slow = false } = {}) {
  const g = canvas.getContext('webgl', { alpha: true, premultipliedAlpha: true, antialias: false, powerPreference: 'low-power', failIfMajorPerformanceCaveat: !slow });
  if (!g) return null;
  let U;
  const build = () => {
    const pr = g.createProgram();
    for (const [k, s] of [[g.VERTEX_SHADER, VERT], [g.FRAGMENT_SHADER, FRAG]]) { const x = g.createShader(k); g.shaderSource(x, s); g.compileShader(x); if (!g.getShaderParameter(x, g.COMPILE_STATUS) && !g.isContextLost()) throw Error(g.getShaderInfoLog(x)); g.attachShader(pr, x); }
    g.linkProgram(pr); g.useProgram(pr); g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer()); g.bufferData(g.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), g.STATIC_DRAW);
    const p = g.getAttribLocation(pr, 'p'); g.enableVertexAttribArray(p); g.vertexAttribPointer(p, 2, g.FLOAT, false, 0, 0);
    U = Object.fromEntries(['res', 'pill', 'swell', 'pal', 't', 'voice', 'think', 'on', 'dye'].map(n => [n, g.getUniformLocation(pr, n)]));
  };
  build();
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  // four swells, each on its own spring, at places that drift; `z` follows `y` late
  const B = [[-.42, .36, 1.7], [-.08, .4, 2.3], [.24, .36, 1.3], [.5, .28, 2.9]].map(([x, w, r]) => ({ x, w, r, y: 0, v: 0, z: 0, q: 0 })), pack = new Float32Array(16);
  let state = 'rest', mood = '', own = '', level = 0, loud = 0, t = 3, last = 0, raf = 0, awake = 0, old = '', bounce = 0, bv = 0;
  const m = { voice: 0, think: 0, on: .85, dye: 0 }, P = new Float32Array(15);
  let goal = null;
  const paint = () => {
    const c = mood === 'red' ? ERROR : mood === 'command' ? COMMAND[own === COMMAND[0] ? 1 : 0] : own;
    goal = c ? ramp(c).flat() : null; if (goal && m.dye < .02) P.set(goal);
  };
  const ease = (k, to, s, dt) => { m[k] += (to - m[k]) * (1 - Math.exp(-dt / s)); return Math.abs(to - m[k]); };
  function frame(now) {
    const dt = Math.min(.05, (now - last) / 1000 || .016); last = now;
    const live = state === 'listen' || state === 'think';
    if (!still.matches) t += dt * (1 + loud * 1.1);
    loud += (level - loud) * (1 - Math.exp(-dt / (level > loud ? .05 : .18))); level *= Math.exp(-dt / .09);
    const talk = state === 'listen' ? Math.min(1, Math.max(0, (loud - .16) * 3)) : 0;
    let busy = ease('voice', talk, talk > m.voice ? .13 : state === 'listen' ? .8 : .22, dt) + ease('think', +(state === 'think'), .28, dt) + ease('on', live ? 1 : state === 'done' ? .9 : .85, .1, dt) + ease('dye', +!!goal, .16, dt);
    if (goal) for (let i = 0; i < 15; i++) { const e = goal[i] - P[i]; P[i] += e * (1 - Math.exp(-dt / .14)); busy += Math.abs(e); }
    for (let left = dt; left > 0; left -= .008) { // small steps: the springs feel the same at every refresh rate
      const s = Math.min(left, .008);
      for (let i = 0; i < 4; i++) {
        const b = B[i], lean = .5 + .5 * Math.sin(t * b.r + i * 2.1), to = Math.max(0, loud - .1) * (.2 + .78 * lean * lean) * (state === 'listen');
        b.v += ((to - b.y) * (to > b.y ? 210 : live ? 58 : 150) - b.v * (to > b.y ? 19 : live ? 10.5 : 22)) * s; b.y += b.v * s; if (b.y < 0) { b.y = 0; b.v *= -.25; }
        b.q += ((b.y - b.z) * (live ? 46 : 150) - b.q * (live ? 9 : 22)) * s; b.z = Math.max(0, b.z + b.q * s);
      }
      bv += ((state === 'listen' ? loud * .055 : 0) - bounce) * 260 * s - bv * 15 * s; bounce += bv * s;
    }
    B.forEach((b, i) => { busy += Math.abs(b.v) * .2 + (b.y + b.z) * .1; pack.set([b.x + .15 * Math.sin(t * .8 * b.r + i), b.y, b.w, b.z], i * 4); });
    busy += Math.abs(bv) * .3;
    const r = box(), k = devicePixelRatio, W = Math.round(canvas.clientWidth * k), H = Math.round(canvas.clientHeight * k), size = [r.x, r.y, r.w, r.h].map(n => n.toFixed(1)).join();
    if (canvas.width !== W || canvas.height !== H) { canvas.width = W; canvas.height = H; }
    if (size !== old) { old = size; awake = now + 120; } // the pill is still changing shape
    const grow = still.matches ? 0 : bounce;
    g.viewport(0, 0, W, H);
    g.uniform2f(U.res, W, H); g.uniform4f(U.pill, (r.x + r.w / 2) * k, H - (r.y + r.h / 2) * k, r.w / 2 * k * (1 + grow * .35), r.h / 2 * k * (1 + grow));
    g.uniform4fv(U.swell, pack); g.uniform3fv(U.pal, P); g.uniform1f(U.t, t % 3600); for (const n in m) g.uniform1f(U[n], m[n]);
    g.drawArrays(g.TRIANGLES, 0, 3);
    raf = (live && !(still.matches && busy < .01)) || busy > .02 || now < awake ? requestAnimationFrame(frame) : 0;
  }
  const kick = () => { awake = Math.max(awake, performance.now() + 120); if (!raf) { last = performance.now(); raf = requestAnimationFrame(frame); } };
  canvas.addEventListener('webglcontextlost', e => { e.preventDefault(); cancelAnimationFrame(raf); raf = 0; });
  canvas.addEventListener('webglcontextrestored', () => { build(); kick(); });
  kick();
  return {
    kick, get running() { return !!raf; },
    /** rms 0..1 from the microphone, on the same scale as the waves */
    level(r) { level = Math.max(level, Math.min(1, Math.max(0, (20 * Math.log10(r + 1e-6) + 52) / 38))); if (state === 'listen') kick(); },
    set(s, c = '') { state = s; mood = c; paint(); kick(); },
    /** "#rrggbb", or '' for its own blue */
    color(c) { own = c; paint(); kick(); },
    stop() { cancelAnimationFrame(raf); raf = 0; g.getExtension('WEBGL_lose_context')?.loseContext(); },
  };
}
