// The explainer video, drawn frame by frame on a 1080 x 1920 canvas.
// draw(t) paints the picture for second t and nothing else changes it, so any
// frame can be made on its own and several browsers can share the work.
// Times come from the voice: TL = [{id, at, dur, words: [[seconds, word]...]}].

const W = 1080, H = 1920;
let c, TL, SHOT;
const TAU = Math.PI * 2;
const INK = "#14213d", WAIT = "#9cc9f8", MOVE = "#2f7fe0", DONE = "#0e3d7e", HOT = "#ff7a2f", SUN = "#ffc83d", WHITE = "#ffffff";
const FONT = "'Segoe UI Black','Segoe UI',sans-serif", SOFT = "'Segoe UI Semibold','Segoe UI',sans-serif";

// ---- small tools
const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
const lerp = (a, b, k) => a + (b - a) * k;
const prog = (t, from, len) => clamp((t - from) / len);
const inOut = k => (k < 0.5 ? 4 * k * k * k : 1 - Math.pow(-2 * k + 2, 3) / 2);
const out = k => 1 - Math.pow(1 - k, 3);
const back = k => { const s = 1.70158; return k <= 0 ? 0 : 1 + (s + 1) * Math.pow(k - 1, 3) + s * Math.pow(k - 1, 2); };
const bounce = k => { const n = 7.5625, d = 2.75; if (k < 1 / d) return n * k * k; if (k < 2 / d) return n * (k -= 1.5 / d) * k + 0.75; if (k < 2.5 / d) return n * (k -= 2.25 / d) * k + 0.9375; return n * (k -= 2.625 / d) * k + 0.984375; };
const rnd = i => { const x = Math.sin(i * 127.1 + 311.7) * 43758.5453; return x - Math.floor(x); };
const mix = (a, b, k) => { const p = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16)); const x = p(a), y = p(b); return "#" + x.map((v, i) => Math.round(lerp(v, y[i], clamp(k))).toString(16).padStart(2, "0")).join(""); };
const shade = (h, k) => (k < 0 ? mix(h, "#000000", -k) : mix(h, "#ffffff", k));

function at(x, y, s, r, f) { c.save(); c.translate(x, y); if (r) c.rotate(r); if (s !== 1) c.scale(s, s); f(); c.restore(); }
function box(x, y, w, h, r, fill, stroke, lw = 8) { c.beginPath(); c.roundRect(x, y, w, h, r); if (fill) { c.fillStyle = fill; c.fill(); } if (stroke) { c.strokeStyle = stroke; c.lineWidth = lw; c.stroke(); } }
function disc(x, y, r, fill, stroke, lw = 8) { c.beginPath(); c.arc(x, y, Math.max(0, r), 0, TAU); if (fill) { c.fillStyle = fill; c.fill(); } if (stroke) { c.strokeStyle = stroke; c.lineWidth = lw; c.stroke(); } }
function poly(pts, fill) { c.beginPath(); pts.forEach((p, i) => (i ? c.lineTo(p[0], p[1]) : c.moveTo(p[0], p[1]))); c.closePath(); c.fillStyle = fill; c.fill(); }
function line(pts, col, lw, dash) { c.beginPath(); pts.forEach((p, i) => (i ? c.lineTo(p[0], p[1]) : c.moveTo(p[0], p[1]))); c.strokeStyle = col; c.lineWidth = lw; c.lineCap = c.lineJoin = "round"; c.setLineDash(dash || []); c.stroke(); c.setLineDash([]); }
function text(s, x, y, size, col, font = FONT, align = "center") { c.font = `${size}px ${font}`; c.textAlign = align; c.textBaseline = "middle"; c.fillStyle = col; c.fillText(s, x, y); }
function shadow(x, y, rx, ry, a = 0.16) { c.beginPath(); c.ellipse(x, y, Math.max(0, rx), Math.max(0, ry), 0, 0, TAU); c.fillStyle = `rgba(15,30,60,${a})`; c.fill(); }
function star(x, y, r, col, rot = 0) { const p = []; for (let i = 0; i < 10; i++) { const a = rot - Math.PI / 2 + (i * Math.PI) / 5, q = i % 2 ? r * 0.46 : r; p.push([x + Math.cos(a) * q, y + Math.sin(a) * q]); } poly(p, col); }

function sky(top, bottom, t, ground, clouds = true) {
  const g = c.createLinearGradient(0, 0, 0, H); g.addColorStop(0, top); g.addColorStop(1, bottom); c.fillStyle = g; c.fillRect(0, 0, W, H);
  c.globalAlpha = 0.5;
  if (clouds) for (let i = 0; i < 4; i++) { const x = ((rnd(i) * 1500 + t * (14 + i * 6)) % 1500) - 210, y = 170 + i * 120 + rnd(i + 9) * 60, s = 0.7 + rnd(i + 4) * 0.7; for (const [dx, dy, r] of [[0, 0, 46], [52, -20, 58], [112, 0, 48], [56, 14, 50]]) disc(x + dx * s, y + dy * s, r * s, WHITE); }
  c.globalAlpha = 1;
  if (ground) { c.beginPath(); c.ellipse(W / 2, 1780, 1150, 700, 0, 0, TAU); c.fillStyle = ground; c.fill(); }
}

// ---- the toy house: blocks in a corner view
const NX = 4, NY = 3, NZ = 4, U = 92;
const iso = (x, y, z) => [(x - y) * U * 0.87, (x + y) * U * 0.5 - z * U * 0.98];
function block(x, y, z, col, o = {}) {
  const p = (a, b, d) => iso(x + a, y + b, z + d);
  c.globalAlpha *= o.alpha ?? 1;
  const left = shade(col, -0.13), right = shade(col, -0.27), top = shade(col, 0.2);
  poly([p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], top);
  poly([p(0, 1, 1), p(1, 1, 1), p(1, 1, 0), p(0, 1, 0)], left);
  poly([p(1, 0, 1), p(1, 1, 1), p(1, 1, 0), p(1, 0, 0)], right);
  if (o.window !== false) {
    const glass = o.glass || "#eaf6ff";
    poly([p(0.26, 1, 0.76), p(0.74, 1, 0.76), p(0.74, 1, 0.28), p(0.26, 1, 0.28)], mix(glass, left, 0.12));
    poly([p(1, 0.26, 0.76), p(1, 0.74, 0.76), p(1, 0.74, 0.28), p(1, 0.26, 0.28)], mix(glass, right, 0.28));
  }
  for (const e of [[p(0, 1, 1), p(1, 1, 1), p(1, 0, 1)], [p(1, 1, 1), p(1, 1, 0)], [p(0, 1, 1), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1), p(0, 1, 1)]]) line(e, shade(col, 0.42), 3.5);
}
const SEEN = []; // only blocks that can be seen: the two outer walls and the top
for (let z = 0; z < NZ; z++) for (let y = 0; y < NY; y++) for (let x = 0; x < NX; x++) if (x === NX - 1 || y === NY - 1 || z === NZ - 1) SEEN.push([x, y, z]);
function house(look, x0 = W / 2 - 40, y0 = 960, s = 1, roof = 1, roofCol = "#ef5b5b") {
  at(x0, y0, s, 0, () => {
    const b = iso(NX / 2, NY / 2, 0); shadow(b[0], b[1] + 40, 400, 150, 0.13);
    SEEN.forEach(([x, y, z], i) => { const o = look(i, x, y, z); if (!o) return; c.save(); if (o.dy || o.dx) c.translate(o.dx || 0, o.dy || 0); block(x, y, z, o.col, o); c.restore(); });
    if (roof > 0) {
      c.save(); c.translate(0, -(1 - roof) * 900);
      const e = 0.28, z = NZ, r = NZ + 1.5, a = iso(-e, -e, z), b1 = iso(NX + e, -e, z), d = iso(NX + e, NY + e, z), f = iso(-e, NY + e, z), m1 = iso(0.7, NY / 2, r), m2 = iso(NX - 0.7, NY / 2, r);
      poly([a, b1, m2, m1], shade(roofCol, 0.15)); poly([a, f, m1], shade(roofCol, -0.05)); poly([f, d, m2, m1], roofCol); poly([d, b1, m2], shade(roofCol, -0.2));
      line([f, m1, m2, d], shade(roofCol, 0.35), 4); line([m2, b1], shade(roofCol, 0.35), 4);
      c.restore();
    }
  });
}
const TOYS = ["#ff6b6b", "#ffc83d", "#4ecb8f", "#4aa8ff", "#b57bff", "#ff9f45"];
// the order the house is built in: floor by floor, a little uneven
const ORDER = SEEN.map(([x, y, z], i) => z * 10 + rnd(i + 40) * 9);
const RANK = ORDER.map(v => ORDER.filter(o => o < v).length / (ORDER.length - 1));
const state = (i, k) => { const d = k * 1.3 - RANK[i]; return d > 0.26 ? 2 : d > 0 ? 1 : 0; };
const stateCol = s => [WAIT, MOVE, DONE][s];

// ---- Flo, the helper robot
function flo(x, y, s, t, o = {}) {
  const talk = o.talk ?? 0, look = o.look ?? 0, lift = o.lift ?? 0, bob = Math.sin(t * 3.1) * 7, blink = (t + 0.6) % 3.4 < 0.13 ? 0.1 : 1;
  shadow(x, y + 205 * s, 130 * s, 26 * s);
  at(x, y + bob * s, s, o.tilt || 0, () => {
    const arm = (sx, a) => { c.save(); c.translate(sx * 118, 40); c.rotate(sx * a); c.lineCap = "round"; line([[0, 0], [sx * 6, 78]], "#c9d8ea", 30); disc(sx * 7, 92, 25, HOT); c.restore(); };
    arm(-1, (o.left ?? 0.25) * -1 * -1);
    box(-76, 150, 56, 46, 16, "#38506f"); box(20, 150, 56, 46, 16, "#38506f");
    box(-112, 0, 224, 170, 58, WHITE, "#c9d8ea", 7);
    box(-62, 36, 124, 88, 22, "#dcebfb");
    [WAIT, MOVE, DONE].forEach((col, i) => box(-46 + i * 33, 104 - (22 + i * 16) - 4, 24, 22 + i * 16, 7, col));
    arm(1, lift ? -lift : 0.25);
    line([[0, -192], [0, -238]], "#c9d8ea", 11); disc(0, -250 + Math.sin(t * 6) * 3, 21, HOT);
    box(-142, -196, 284, 186, 74, WHITE, "#c9d8ea", 7);
    box(-110, -166, 220, 126, 50, "#16325c");
    for (const sx of [-1, 1]) { c.beginPath(); c.ellipse(sx * 46 + look * 14, -112, 19, 25 * blink, 0, 0, TAU); c.fillStyle = "#7fe3ff"; c.fill(); if (blink === 1) disc(sx * 46 + look * 14 + 6, -121, 6, WHITE); disc(sx * 88, -78, 12, "rgba(255,122,47,.55)"); }
    c.beginPath(); if (o.worry) { c.arc(look * 10, -58, 15, Math.PI * 1.1, Math.PI * 1.9); c.strokeStyle = "#7fe3ff"; c.lineWidth = 8; c.lineCap = "round"; c.stroke(); } else { c.ellipse(look * 10, -80, 20, 5 + talk * 15, 0, 0, Math.PI); c.fillStyle = "#7fe3ff"; c.fill(); }
  });
}
// how open the mouth is: it moves while a word is being said
function mouth(sc, lt) { const w = sc.words.filter(x => x[0] <= lt).pop(); if (!w || lt - w[0] > 0.45) return 0; return 0.35 + 0.65 * Math.abs(Math.sin(lt * 17)); }

function person(x, y, s, col, skin, hat, t, i) {
  const hop = Math.abs(Math.sin(t * 4 + i * 1.3)) * 14;
  shadow(x, y + 150 * s, 95 * s, 20 * s);
  at(x, y - hop * s, s, 0, () => {
    box(-78, 10, 156, 140, 60, col); disc(0, -50, 76, skin);
    c.beginPath(); c.arc(0, -66, 80, Math.PI, 0); c.closePath(); c.fillStyle = hat; c.fill(); box(-98, -76, 196, 20, 10, shade(hat, -0.12));
    disc(-25, -38, 9, INK); disc(25, -38, 9, INK); c.beginPath(); c.ellipse(0, -8, 11, 14, 0, 0, TAU); c.fillStyle = "#8a3b3b"; c.fill();
  });
}
function bubble(s, x, y, w, k, tail, col = WHITE, size = 54) {
  if (k <= 0) return;
  at(x, y, back(k), 0, () => { poly([[tail - 30, 50], [tail + 34, 50], [tail * 1.25, 130]], col); box(-w / 2, -72, w, 144, 60, col); text(s, 0, 3, size, INK); });
}
function paper(x, y, s, r, seed, hot) {
  at(x, y, s, r, () => {
    box(-120, -156, 252, 324, 14, "rgba(15,30,60,.12)"); box(-126, -162, 252, 324, 14, WHITE); box(-126, -162, 252, 50, [14, 14, 0, 0], "#b9d3ee");
    for (let i = 0; i < 7; i++) for (let j = 0; j < 3; j++) box(-106 + j * 74, -92 + i * 35, 30 + rnd(seed * 31 + i * 7 + j) * 30, 13, 6, hot === i ? HOT : "#cfd8e3");
  });
}
function truck(x, y, s, t, load) {
  at(x, y + Math.sin(t * 22) * 2.5, s, 0, () => {
    shadow(0, 128, 330, 26); box(-300, 40, 420, 34, 12, "#4a5d78"); if (load) load();
    box(120, -110, 180, 184, [40, 60, 20, 14], "#ffb347"); box(190, -80, 92, 82, [14, 40, 10, 10], "#dff2ff");
    for (const wx of [-205, 190]) { at(wx, 92, 1, t * 9, () => { disc(0, 0, 46, "#2b3950"); disc(0, 0, 20, "#dfe7f0"); line([[-14, 0], [14, 0]], "#8fa2b8", 7); }); }
  });
}
function chip(s, x, y, col, k, w = 330) { if (k <= 0) return; at(x, y, back(k), 0, () => { box(-w / 2, -46, w, 92, 46, WHITE); disc(-w / 2 + 48, 0, 27, col); text(s, 28, 2, 44, INK, SOFT); }); }
function confetti(t, n = 70) { if (t < 0) return; for (let i = 0; i < n; i++) { const x = rnd(i) * W + Math.sin(t * 2 + i) * 30, y = -60 + ((t * (330 + rnd(i + 5) * 320) + rnd(i + 2) * 700) % 2100) - 200; at(x, y, 1, t * 4 + i, () => box(-12, -7, 24, 14, 4, TOYS[i % 6])); } }

// ---- the scenes. s: the scene, t: seconds since it began; w(n): when its nth word is said
const SCENES = {
  hook(s, t) {
    sky("#8fd3ff", "#e8f8ff", t, "#a5e3a0");
    disc(910, 260, 95 + Math.sin(t * 2) * 5, SUN);
    house((i, x, y, z) => { const from = 0.15 + RANK[i] * 2.7, k = prog(t, from, 0.75); return k <= 0 ? null : { col: TOYS[(x * 3 + y * 5 + z * 2) % 6], dy: -(1 - bounce(k)) * 1150 }; }, W / 2 - 40, 930, 1.08, out(prog(t, 3.2, 0.55)));
  },
  trip(s, t) {
    sky("#ffe3b8", "#fff6e6", t, "#f6cf8d");
    const w = s.w, stops = [w(8), w(13), w(17), w(24)], cam = [0, 1, 2, 3].reduce((v, i) => (i ? v + inOut(prog(t, stops[i] - 0.95, 0.8)) : v), 0);
    const names = ["Made", "Painted", "On a truck", "In place"], X = i => (i - cam) * W + W / 2, red = "#ff6b6b", grey = "#c4ccd6";
    // a piece shown on its own, big
    const piece = (x, y, k, col) => at(x, y, k, 0, () => { c.translate(0, U * 0.5); block(-0.5, -0.5, 0, col); });
    if (Math.abs(X(0) - W / 2) < W) at(X(0), 1000, 1, 0, () => {
      box(-330, 170, 660, 60, 30, "#5b6f8d"); for (let i = 0; i < 6; i++) disc(-275 + i * 110, 200, 21, "#a9bbd2");
      const hit = t > stops[0] - 0.9 && t < stops[0] + 0.9 ? Math.abs(Math.sin((t - stops[0]) * 9)) : 0.9;
      piece(0, 95, 2.1 * back(prog(t, stops[0] - 0.7, 0.5)), grey);
      at(230, -150, 1, lerp(0.75, -0.35, 1 - hit), () => { box(-18, -20, 36, 260, 16, "#b9793f"); box(-90, -80, 180, 90, 20, "#7b8da6"); });
      if (hit < 0.25) for (let i = 0; i < 5; i++) star(-130 + i * 60, -130 - (i % 2) * 50, 24, SUN, t * 3);
    });
    if (Math.abs(X(1) - W / 2) < W) at(X(1), 1000, 1, 0, () => {
      const k = inOut(prog(t, stops[1] - 0.25, 1.0));
      box(-330, 170, 660, 60, 30, "#5b6f8d"); for (let i = 0; i < 6; i++) disc(-275 + i * 110, 200, 21, "#a9bbd2");
      piece(0, 95, 2.1, mix(grey, red, k));
      const px = lerp(-190, 190, 0.5 - 0.5 * Math.cos(clamp(k * 1.02) * Math.PI * 3));
      at(px, -120, 1, 0.12 * Math.sin(t * 9), () => { line([[0, -120], [0, -30]], "#8a97a8", 20); box(-26, -240, 52, 130, 22, "#ffb347"); box(-105, -40, 210, 76, 30, red); });
      for (let i = 0; i < 6; i++) { const q = (t * 1.4 + i / 6) % 1; if (k > 0 && k < 1) disc(px + (rnd(i) - 0.5) * 260, -20 + q * 200, 13 * (1 - q), red); }
    });
    if (Math.abs(X(2) - W / 2) < W * 1.4) {
      const go = inOut(prog(t, stops[2] + 0.35, 1.7)); at(X(2), 0, 1, 0, () => { c.beginPath(); c.rect(-W / 2, 1100, W, 200); c.clip(); box(-W / 2, 1150, W, 120, 0, "#8b97a8"); for (let i = -4; i < 6; i++) box(i * 220 - ((t * 420) % 220), 1204, 110, 14, 7, WHITE); });
      truck(X(2) - 60 + go * 130, 1040, 1.25, t, () => at(-90, 32, 1.5, 0, () => block(-0.5, -0.5, 0.45, red)));
      for (let i = 0; i < 4; i++) { const q = (t * 1.6 + i / 4) % 1; disc(X(2) - 470 - q * 120 + go * 130, 1130 - q * 50, 24 * (1 - q) + 6, "rgba(255,255,255,.8)"); }
    }
    if (Math.abs(X(3) - W / 2) < W) {
      const k = out(prog(t, stops[3] - 0.45, 0.6)), gap = SEEN.findIndex(b => b[0] === 1 && b[1] === NY - 1 && b[2] === 2);
      house((i, x, y, z) => (i === gap ? (k <= 0 ? null : { col: red, dx: -(1 - k) * 420, dy: (1 - k) * 210 }) : { col: ["#ffd97a", "#8fd9b2", "#8cc6ff"][(x + y + z) % 3] }), X(3) - 40, 930, 1);
      const pop = t - stops[3] - 0.1; if (pop > 0 && pop < 0.8) for (let i = 0; i < 8; i++) { const a = (i / 8) * TAU; star(X(3) - 215 + Math.cos(a) * pop * 330, 880 + Math.sin(a) * pop * 330, 30 * (1 - pop), SUN, t * 5); }
    }
    // where the trip has got to
    names.forEach((n, i) => { const on = prog(t, stops[i] - 0.1, 0.3), x = 165 + i * 250; if (i < 3) { line([[x + 48, 330], [x + 202, 330]], "#ead2a4", 14); line([[x + 48, 330], [x + 48 + 154 * prog(t, stops[i + 1] - 0.6, 0.5), 330]], HOT, 14); } disc(x, 330, 40 + 12 * Math.sin(on * Math.PI), mix("#ead2a4", HOT, on)); if (on > 0.5) line([[x - 16, 332], [x - 4, 345], [x + 18, 317]], WHITE, 9); else text(String(i + 1), x, 332, 40, WHITE); text(n, x, 420, 38, on > 0.5 ? INK : "#b99b66", SOFT); });
  },
  ask(s, t) {
    sky("#ffc9d6", "#fff0f3", t, "#f7a8bb");
    const w = s.w;
    for (let i = 0; i < 9; i++) { const k = prog(t, 0.3 + i * 0.28, 0.4); at(90 + rnd(i) * 900, 230 + rnd(i + 3) * 330, back(k) * (0.6 + rnd(i + 7) * 0.7), Math.sin(t * 2 + i) * 0.25, () => text("?", 0, 0, 150, "rgba(255,255,255,.75)")); }
    person(230, 1195, 1.25, "#4aa8ff", "#f6c79f", SUN, t, 0); person(840, 1195, 1.25, "#4ecb8f", "#a86b45", "#ff6b6b", t, 1); person(535, 1250, 1.35, "#b57bff", "#e6a77a", "#4aa8ff", t, 2);
    bubble("Where is the window?", 440, 560, 690, prog(t, w(5), 0.35), -160); bubble("Is the door late?", 660, 760, 560, prog(t, w(9), 0.35), 150); bubble("When will we be done?", 500, 960, 710, prog(t, w(13), 0.35), 40);
  },
  lists(s, t) {
    sky("#cfd8e6", "#f2f5f9", t, "#b7c3d3");
    for (let i = 0; i < 16; i++) { const k = out(prog(t, i * 0.17, 0.55)), r = (rnd(i + 2) - 0.5) * 0.7; if (k > 0) paper(150 + rnd(i) * 780, lerp(-350, 420 + rnd(i + 5) * 760, k), 0.95 + rnd(i + 8) * 0.35, r + (1 - k) * 1.5, i, i === 13 ? 4 : -1); }
    const mx = 540 + Math.sin(t * 1.5) * 260, my = 860 + Math.cos(t * 2.1) * 190, k = back(prog(t, 1.6, 0.4));
    at(mx, my, k, 0.1, () => { line([[88, 88], [205, 205]], "#7a4a2a", 48); disc(0, 0, 128, "rgba(214,238,255,.55)", "#38506f", 26); c.beginPath(); c.arc(-20, -20, 78, Math.PI, Math.PI * 1.5); c.strokeStyle = WHITE; c.lineWidth = 16; c.stroke(); });
    const z = prog(t, 3.4, 0.3); if (z > 0) for (let i = 0; i < 3; i++) { const q = ((t * 0.6 + i / 3) % 1); text("z", 800 + i * 40 + q * 60, 420 - q * 180, 80 + q * 60, `rgba(56,80,111,${(1 - q) * z})`); }
  },
  meet(s, t) {
    sky("#7cc4ff", "#dff3ff", t, "#8fdcb0");
    const w = s.w, up = back(prog(t, 0.35, 0.6)), eat = t > w(9) - 0.1;
    for (let i = 0; i < 14; i++) { const a = (i / 14) * TAU + t * 0.25; c.globalAlpha = 0.28 * up; poly([[540, 960], [540 + Math.cos(a) * 1500, 960 + Math.sin(a) * 1500], [540 + Math.cos(a + 0.22) * 1500, 960 + Math.sin(a + 0.22) * 1500]], WHITE); c.globalAlpha = 1; }
    const nk = prog(t, w(3) - 0.05, 0.35); if (nk > 0) at(540, 380, back(nk), 0, () => { text("stageflow", 0, 0, 170, DONE); });
    const n2 = prog(t, w(8) - 0.05, 0.3); if (n2 > 0) at(540, 530, back(n2), 0, () => { box(-190, -58, 380, 116, 58, HOT); text("call me Flo!", 0, 2, 56, WHITE); });
    flo(540, lerp(2100, 1040, up), 1.75, t, { talk: mouth(s, t), lift: eat ? 0.5 : 2.4 + Math.sin(t * 9) * 0.3 });
    if (eat) for (let i = 0; i < 16; i++) { const k = prog(t, w(9) - 0.1 + i * 0.13, 0.6); if (k > 0 && k < 1) { const side = i % 2 ? 1 : -1, q = inOut(k); paper(lerp(540 + side * 760, 540, q), lerp(700 + rnd(i) * 700, 1255, q) - Math.sin(k * Math.PI) * 200, lerp(1, 0.12, q), side * k * 3, i, -1); } }
  },
  colour(s, t) {
    sky("#d9ecff", "#f7fbff", t, "#bfe3c4");
    const w = s.w, on = [w(6), w(10), w(16)];
    house((i) => { const st = state(i, 0.62); const k = prog(t, on[st] + RANK[i] * 0.5, 0.3); return { col: mix("#d5dae1", stateCol(st), k), dy: -Math.sin(k * Math.PI) * 26, glass: "#f3f9ff" }; }, 500, 850, 1, 1, "#aeb9c8");
    chip("waiting", 215, 250, WAIT, prog(t, on[0], 0.3)); chip("on its way", 540, 340, MOVE, prog(t, on[1], 0.3), 370); chip("done!", 870, 250, DONE, prog(t, on[2], 0.3), 300);
    flo(885, 1230, 0.95, t, { talk: mouth(s, t), look: -1, left: 0.25, lift: 0.4 });
    const wand = t * 5; if (t > on[0]) for (let i = 0; i < 6; i++) star(720 - i * 45 + Math.sin(wand + i) * 20, 1130 - i * 52 + Math.cos(wand * 1.2 + i) * 22, 15 + 7 * Math.sin(wand + i * 2), SUN, t * 3);
  },
  time(s, t) {
    sky("#cbb8ff", "#f3eeff", t, "#a995ea");
    const w = s.w, b0 = w(6) - 0.2, p0 = w(12) + 0.35, end = s.dur - 0.5, k = t < p0 ? lerp(0.78, 0.12, inOut(prog(t, b0, 1.2))) : lerp(0.12, 1.02, inOut(prog(t, p0, end - p0)));
    house(i => ({ col: stateCol(state(i, k)), glass: "#f3f9ff" }), 500, 830, 1.04, 1, k > 0.98 ? "#ef5b5b" : "#b9aee0");
    const x0 = 200, x1 = 930, kx = lerp(x0, x1, clamp(k)), y = 1330, play = t > p0 - 0.3;
    box(70, y - 90, 940, 180, 60, WHITE); line([[x0, y], [x1, y]], "#ded5f7", 22); line([[x0, y], [kx, y]], MOVE, 22);
    at(135, y, 1 + 0.25 * Math.sin(prog(t, p0 - 0.35, 0.35) * Math.PI), 0, () => { disc(0, 0, 42, HOT); if (play && t < end) { box(-15, -18, 11, 36, 4, WHITE); box(5, -18, 11, 36, 4, WHITE); } else poly([[-12, -20], [-12, 20], [21, 0]], WHITE); });
    disc(kx, y, 36, WHITE, MOVE, 14);
    const days = Math.round((1 - clamp(k / 1.0)) * 40), label = days > 24 ? "last month" : days > 1 ? `${days} days ago` : "today";
    at(kx < 330 ? 330 : kx > 800 ? 800 : kx, y - 165, 1, 0, () => { box(-175, -48, 350, 96, 48, DONE); text(label, 0, 2, 48, WHITE); });
    if (t > b0 && t < b0 + 1.2) { at(540, 330, 1, -t * 7, () => { disc(0, 0, 92, WHITE, "#7d63d6", 16); line([[0, 0], [0, -56]], "#7d63d6", 12); line([[0, 0], [36, 14]], HOT, 12); }); } else at(540, 330, 1, 0, () => { disc(0, 0, 92, WHITE, "#7d63d6", 16); const a = t * 5; line([[0, 0], [Math.sin(a) * 56, -Math.cos(a) * 56]], "#7d63d6", 12); line([[0, 0], [Math.sin(a / 6) * 36, -Math.cos(a / 6) * 36]], HOT, 12); });
  },
  stuck(s, t) {
    sky("#ffd9b0", "#fff4e6", t, "#f3bb80");
    const w = s.w, bad = SEEN.findIndex(b => b[0] === 1 && b[1] === NY - 1 && b[2] === 2), hot = prog(t, 0.45, 0.4), fixed = prog(t, s.dur - 0.75, 0.4), pulse = 0.5 + 0.5 * Math.sin(t * 8);
    house((i, x, y, z) => (i === bad ? { col: mix(mix(MOVE, HOT, hot), DONE, fixed), dy: -Math.sin(t * 26) * 4 * hot * (1 - fixed) } : { col: mix(stateCol(state(i, 0.86)), "#e9dccb", hot * 0.55 * (1 - fixed)), glass: "#fff9f0" }), 500, 850, 1, 1, "#d9c3a6");
    const p = iso(1.5, NY, 2.5), px = 500 + p[0], py = 850 + p[1];
    if (hot > 0 && fixed < 1) { for (let r = 0; r < 2; r++) { const q = (t * 0.9 + r / 2) % 1; disc(px, py, 60 + q * 120, null, `rgba(255,122,47,${(1 - q) * hot * (1 - fixed)})`, 12); } }
    bubble("Stuck for 12 days!", 420, 330, 620, prog(t, w(6) - 0.2, 0.35) * (1 - fixed), -90, WHITE, 56);
    const pt = prog(t, w(9) - 0.2, 0.4); flo(880, 1220, 0.95, t, { talk: mouth(s, t), look: -1, worry: t < w(7), left: 0.25 + back(pt) * 1.9 });
    const run = inOut(prog(t, w(13) - 0.1, 1.1)); if (run > 0) { person(lerp(-150, 215, run), 1290, 1.05, "#4ecb8f", "#a86b45", SUN, t * (run < 1 ? 2.2 : 0.6), 0); at(lerp(-150, 215, run) + 118, 1385, 1, Math.sin(t * 12) * 0.08 * (1 - fixed), () => { box(-50, -30, 100, 66, 12, "#ef5b5b"); box(-24, -50, 48, 26, 10, null, "#8e2f2f", 9); }); }
    if (fixed > 0) for (let i = 0; i < 8; i++) { const a = (i / 8) * TAU; star(px + Math.cos(a) * fixed * 170, py + Math.sin(a) * fixed * 170, 30 * (1 - fixed * 0.5), SUN, t * 4); }
  },
  guess(s, t) {
    sky("#b8ecd2", "#effcf5", t, "#86d3ab");
    const w = s.w, k = inOut(prog(t, 0.3, 1.3)), g = inOut(prog(t, w(5) - 0.4, 1.2));
    box(110, 370, 860, 700, 50, WHITE); for (let i = 1; i < 5; i++) line([[190, 370 + i * 125], [900, 370 + i * 125]], "#e6efe9", 6);
    line([[190, 440], [190, 960], [900, 960]], "#9fb8ab", 12);
    const P = [[190, 950], [290, 905], [380, 830], [470, 775], [560, 690]], q = k * 4, pts = P.slice(0, Math.floor(q) + 1); if (q < 4) { const i = Math.floor(q), f = q - i; pts.push([lerp(P[i][0], P[i + 1][0], f), lerp(P[i][1], P[i + 1][1], f)]); }
    line(pts, MOVE, 22); const e = pts[pts.length - 1]; if (k < 1) disc(e[0], e[1], 26, MOVE);
    if (k >= 1) { disc(560, 690, 24, MOVE); line([[560, 690], [lerp(560, 850, g), lerp(690, 480, g)]], HOT, 18, [6, 34]); }
    const f = back(prog(t, w(5) + 0.7, 0.4)); if (f > 0) at(850, 480, f, 0, () => { line([[0, 0], [0, -150]], "#38506f", 13); poly([[4, -150], [120 + Math.sin(t * 8) * 8, -115], [4, -76]], HOT); disc(0, 0, 24, HOT); });
    const cal = back(prog(t, w(8) - 0.1, 0.4)); at(320, 1240, cal, -0.06, () => { box(-150, -130, 300, 290, 34, WHITE); box(-150, -130, 300, 84, [34, 34, 0, 0], "#ef5b5b"); text("about", 0, -86, 46, WHITE); text("7", 0, 26, 150, INK); text("March", 0, 122, 44, "#6b7b90", SOFT); });
    flo(780, 1235, 0.95, t, { talk: mouth(s, t), look: -0.8, lift: 1.5 });
  },
  any(s, t) {
    sky("#ffe08a", "#fff8dc", t, "#ffd05c");
    const w = s.w, when = [w(7), w(8), w(10)], X = [215, 540, 865];
    const art = [() => { box(-105, 10, 210, 90, 22, "#f7b7cf"); box(-78, -66, 156, 80, 20, "#fff2f7"); c.fillStyle = "#ff8fb4"; for (let i = 0; i < 5; i++) disc(-62 + i * 31, -58, 18, "#ff8fb4"); line([[0, -70], [0, -112]], "#4aa8ff", 12); c.beginPath(); c.ellipse(0, -130 + Math.sin(t * 12) * 2, 11, 19, 0, 0, TAU); c.fillStyle = HOT; c.fill(); },
      () => { for (const sx of [-1, 1]) { disc(sx * 56, -78, 32, "#a86b45"); disc(sx * 84, 40, 28, "#a86b45"); disc(sx * 46, 98, 32, "#a86b45"); } box(-72, 0, 144, 116, 56, "#a86b45"); disc(0, -36, 76, "#b97c54"); c.beginPath(); c.ellipse(0, -14, 34, 26, 0, 0, TAU); c.fillStyle = "#f0d2b6"; c.fill(); disc(-28, -52, 9, INK); disc(28, -52, 9, INK); disc(0, -24, 10, INK); },
      () => { box(-104, -76, 208, 176, 16, "#d79a5b"); box(-18, -76, 36, 176, 0, "#f1c78e"); box(-104, -76, 208, 44, [16, 16, 0, 0], "#c4874a"); box(-18, -76, 36, 44, 0, "#e0b276"); box(34, 40, 52, 38, 6, WHITE); }];
    X.forEach((x, i) => { const k = back(prog(t, when[i] - 0.05, 0.4)); if (k > 0) at(x, 520, k, Math.sin(t * 3 + i) * 0.06, () => { disc(0, 10, 160, WHITE); c.scale(1.02, 1.02); art[i](); }); });
    // the house again, stepping aside for the other things
    const go = prog(t, when[0] - 0.35, 0.4); if (go < 1) house((i, x, y, z) => ({ col: TOYS[(x * 3 + y * 5 + z * 2) % 6] }), W / 2 - 40, 930, 0.95 * (1 - inOut(go)) + 0.001, 1);
    // stairs: anything that moves step by step
    const st = prog(t, w(11) - 0.1, 0.5), cols = [WAIT, "#5ba2ec", MOVE, "#1c5cb0", DONE]; for (let i = 0; i < 5; i++) { const k = out(prog(t, w(11) - 0.1 + i * 0.12, 0.4)); if (k > 0) box(95 + i * 180, 1360 - (110 + i * 95) * k, 170, (110 + i * 95) * k, [22, 22, 0, 0], cols[i]); }
    if (st > 0) { const hop = clamp((t - w(14) + 0.35) / (s.dur - w(14) - 0.2)) * 4, i = Math.min(3, Math.floor(hop)), f = hop >= 4 ? 1 : hop - i, x = 180 + (i + inOut(f)) * 180, y = 1360 - lerp(110 + i * 95, 110 + (i + 1) * 95, inOut(f)) - Math.sin(f * Math.PI) * 90; at(x, y, 0.95 * back(st), 0, () => block(-0.5, -0.5, 0.5, HOT)); }
  },
  real(s, t) {
    sky("#22406e", "#0f2140", t, null, false); const k = out(prog(t, 0, 0.7)), y = lerp(1500, 860, k), z = 1 + t * 0.022;
    for (let i = 0; i < 30; i++) disc(rnd(i) * W, rnd(i + 50) * H, 2 + rnd(i + 9) * 4, `rgba(255,255,255,${0.25 + 0.3 * Math.sin(t * 3 + i)})`);
    at(540, y, z, 0, () => { box(-500, -262, 1000, 500, 26, "#0a1426", "#5b7396", 10); if (SHOT) { c.save(); c.beginPath(); c.roundRect(-484, -246, 968, 456, 8); c.clip(); c.drawImage(SHOT, -484, -246, 968, (968 * SHOT.height) / SHOT.width); c.restore(); } poly([[-560, 262], [560, 262], [500, 238], [-500, 238]], "#8ea4c2"); box(-560, 258, 1120, 22, 11, "#6c84a5"); });
    text("The real thing", 540, 420, 92, WHITE); text("(with made-up practice data)", 540, 510, 44, "#a9c1e4", SOFT);
    flo(870, lerp(1900, 1330, back(prog(t, 0.6, 0.5))), 0.7, t, { talk: mouth(s, t), look: -1, left: 1.9 });
  },
  end(s, t) {
    sky("#7cc4ff", "#e9f7ff", t, "#9fe0a8"); const w = s.w;
    house(i => ({ col: DONE, glass: "#ffe9a8" }), 510, 900, 0.86, 1); flo(860, 1240, 1.05, t, { talk: mouth(s, t), look: -0.3, lift: 2.4 + Math.sin(t * 9) * 0.35 });
    confetti(t - 0.2); const k = back(prog(t, w(8) - 0.1, 0.45));
    if (k > 0) at(540, 330, k, 0, () => { box(-460, -130, 920, 300, 70, "rgba(255,255,255,.94)"); text("stageflow", 0, -32, 150, DONE); text("See where everything is.", 0, 98, 56, HOT); });
    const f = prog(t, w(8) + 0.5, 0.5); c.globalAlpha = f; text("Built in Rust with AI-assisted coding", 540, 1800, 38, "#2c5a40", SOFT); c.globalAlpha = 1;
  },
};

// ---- captions: a few words at a time, the one being said in a bright pill
function captions(s, t) {
  const toks = s.caps; let g = s.groups.filter(g => toks[g[0]].at - 0.12 <= t).pop(); if (!g) return;
  const last = toks[g[g.length - 1]]; if (t > last.end + 0.7) return;
  const size = 66, pad = 18; c.font = `${size}px ${FONT}`; const ws = g.map(i => c.measureText(toks[i].word).width), space = 22, total = ws.reduce((a, b) => a + b, 0) + space * (g.length - 1), fit = Math.min(1, 960 / total);
  at(540, 1560, fit * lerp(0.85, 1, out(prog(t, toks[g[0]].at - 0.12, 0.15))), 0, () => {
    box(-total / 2 - 42, -66, total + 84, 132, 44, "rgba(20,33,61,.93)"); let x = -total / 2;
    g.forEach((i, k) => { const on = toks[i].at <= t && t < toks[i].end; if (on) box(x - pad + 4, -46, ws[k] + pad * 2 - 8, 92, 24, HOT); text(toks[i].word, x, 2, size, WHITE, FONT, "left"); x += ws[k] + space; });
  });
}

function setup(tl, shot) {
  const canvas = document.querySelector("canvas"); canvas.width = W; canvas.height = H; c = canvas.getContext("2d"); TL = tl;
  for (const s of TL) {
    s.w = n => (s.words[n] || s.words[s.words.length - 1])[0];
    // the written words with the spoken times; "stage flow" is said as two words and written as one
    const said = s.say.split(" "); s.caps = [];
    said.forEach((word, i) => { const a = s.words[Math.min(i, s.words.length - 1)][0], end = i + 1 < s.words.length ? s.words[i + 1][0] : a + 0.6; if (/^flow/i.test(word) && /^stage$/i.test(said[i - 1] || "")) { const p = s.caps[s.caps.length - 1]; p.word += word; p.end = end; } else s.caps.push({ word, at: a, end: Math.min(end, a + 0.9) }); });
    s.groups = [[]]; s.caps.forEach((w, i) => { const g = s.groups[s.groups.length - 1], len = g.reduce((n, k) => n + s.caps[k].word.length + 1, 0); if (g.length && (len + w.word.length > 23 || /[.!?]$/.test(s.caps[i - 1].word) || (/,$/.test(s.caps[i - 1].word) && g.length > 2))) s.groups.push([i]); else g.push(i); });
    // no word left alone on the screen: it takes one from the group before it
    s.groups.forEach((g, i) => { const b = s.groups[i - 1]; if (g.length === 1 && b && b.length > 3 && !/[.!?]$/.test(s.caps[g[0] - 1].word)) g.unshift(b.pop()); });
  }
  return new Promise(ok => { if (!shot) return ok(); SHOT = new Image(); SHOT.onload = ok; SHOT.src = shot; });
}
function draw(t) {
  let i = TL.findIndex(s => t < s.at + s.dur); if (i < 0) i = TL.length - 1; const s = TL[i], lt = t - s.at, k = prog(lt, 0, 0.5);
  c.setTransform(1, 0, 0, 1, 0, 0); c.globalAlpha = 1;
  if (i > 0 && k < 1) { const p = TL[i - 1]; c.save(); SCENES[p.id](p, p.dur + lt); c.restore(); c.save(); c.beginPath(); c.arc(W / 2, 900, inOut(k) * 1300, 0, TAU); c.clip(); SCENES[s.id](s, lt); c.restore(); }
  else { c.save(); SCENES[s.id](s, lt); c.restore(); }
  captions(s, lt);
}
