// Makes the explainer video on this computer only: headless Chrome draws the frames,
// this script writes the music and sounds, ffmpeg puts them together.
//   node video/make.mjs                 the whole video -> video/stageflow-explained.mp4
//   node video/make.mjs --voice heera   with another voice (video/voice.ps1 -Voice Heera first)
//   node video/make.mjs --look 3,12.5   single pictures  -> video/build/look-*.jpg
// Needs video/voice.ps1 to have been run (the spoken lines).
import { spawn, execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdtempSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url)), build = join(here, "build"), FPS = 30, RATE = 48000;
const chrome = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const voiceName = process.argv.includes("--voice") ? process.argv[process.argv.indexOf("--voice") + 1].toLowerCase() : "zira", spoken = join(build, voiceName);
const look = process.argv.includes("--look") ? process.argv[process.argv.indexOf("--look") + 1].split(",").map(Number) : null;

// ---- the voice sets the times
const words = JSON.parse(readFileSync(join(spoken, "words.json"), "utf8").replace(/^\uFEFF/, ""));
const pcm = f => new Int16Array(new Uint8Array(execFileSync("ffmpeg", ["-v", "error", "-i", f, "-ac", "1", "-ar", String(RATE), "-f", "s16le", "-"], { maxBuffer: 1 << 28 })).buffer);
let at = 0;
const TL = JSON.parse(readFileSync(join(here, "script.json"), "utf8")).map((l, i, all) => {
  const voice = pcm(join(spoken, l.id + ".wav"));
  let end = voice.length; while (end > 0 && Math.abs(voice[end - 1]) < 220) end--; // the silence after the last word
  const lead = 0.25, dur = lead + end / RATE + (i === all.length - 1 ? 2.2 : l.id === "real" ? 1.9 : 0.4);
  const s = { id: l.id, say: l.say, at, dur, lead, voice: voice.subarray(0, end), words: words[l.id].map(([t, w]) => [t + lead, w]) };
  at += dur; return s;
});
const total = at, frames = Math.round(total * FPS);
console.log(`${total.toFixed(1)} s, ${frames} frames: ` + TL.map(s => `${s.id} ${s.at.toFixed(1)}`).join(", "));

// ---- music and sounds, made from sine waves and noise
function sound() {
  const n = Math.ceil(total * RATE), mus = new Float32Array(n), fx = new Float32Array(n), vox = new Float32Array(n);
  const note = (buf, t, f, len, g, kind) => { const a = Math.floor(t * RATE), m = Math.floor(len * RATE); for (let i = 0; i < m && a + i < n; i++) { if (a + i < 0) continue; const x = i / RATE, env = Math.min(1, x * 220) * Math.exp(-x * (kind === "bass" ? 3 : 6)); buf[a + i] += g * env * (kind === "bass" ? Math.sin(6.2832 * f * x) : Math.sin(6.2832 * f * x) + 0.35 * Math.sin(6.2832 * f * 4 * x) * Math.exp(-x * 14)); } };
  const hz = m => 440 * 2 ** ((m - 69) / 12), beat = 60 / 104, chords = [[60, 64, 67], [67, 71, 74], [57, 60, 64], [65, 69, 72]], pat = [0, 1, 2, 1, 0, 2, 1, 2], tune = [76, 0, 79, 76, 0, 74, 72, 0, 74, 0, 76, 74, 0, 71, 67, 0];
  for (let b = 0; b * beat < total - 1.2; b++) { const ch = chords[Math.floor(b / 4) % 4]; if (b % 2 === 0) note(mus, b * beat, hz(ch[0] - 24), 0.9, 0.5, "bass"); for (let h = 0; h < 2; h++) note(mus, (b + h / 2) * beat, hz(ch[pat[(b * 2 + h) % 8]] + 12), 0.6, 0.22); const m = tune[(b * 2) % 16]; if (m && Math.floor(b / 16) % 2) note(mus, b * beat, hz(m), 0.7, 0.2); const a = Math.floor((b + 0.5) * beat * RATE); for (let i = 0; i < 2200 && a + i < n; i++) mus[a + i] += (Math.random() - 0.5) * 0.09 * Math.exp(-i / 420); }
  [72, 76, 79, 84].forEach((m, i) => note(mus, total - 1.3 + i * 0.12, hz(m), 1.1, 0.3));
  const pop = (t, f = 420, g = 0.35) => { const a = Math.floor(t * RATE); let ph = 0; for (let i = 0; i < 5200 && a + i < n; i++) { const x = i / 5200; ph += (6.2832 * f * (1 + x * 1.3)) / RATE; fx[a + i] += g * Math.sin(ph) * Math.exp(-x * 6) * Math.min(1, i / 60); } };
  const whoosh = (t, g = 0.22) => { const a = Math.floor(t * RATE), m = Math.floor(0.45 * RATE); let y = 0; for (let i = 0; i < m && a + i < n; i++) { const x = i / m, k = 0.02 + 0.16 * Math.sin(x * Math.PI); y += k * (Math.random() * 2 - 1 - y); if (a + i >= 0) fx[a + i] += g * 2.4 * y * Math.sin(x * Math.PI); } };
  const ding = (t, g = 0.22) => { [1318.5, 1975.5].forEach((f, i) => note(fx, t + i * 0.09, f, 0.9, g)); };
  const S = Object.fromEntries(TL.map(s => [s.id, s])), W = (id, k) => S[id].at + S[id].words[k][0];
  TL.slice(1).forEach(s => whoosh(s.at - 0.05));
  for (let i = 0; i < 11; i++) pop(0.55 + i * 0.27, 300 + (i % 4) * 60, 0.22);
  [8, 13, 17].forEach(k => pop(W("trip", k), 520)); ding(W("trip", 24));
  [5, 9, 13].forEach((k, i) => pop(W("ask", k), 440 + i * 90)); for (let i = 0; i < 7; i++) whoosh(S.lists.at + 0.2 + i * 0.34, 0.09);
  ding(W("meet", 3)); pop(W("meet", 8), 600); for (let i = 0; i < 9; i++) pop(W("meet", 9) + 0.45 + i * 0.22, 700 + (i % 3) * 90, 0.12);
  [6, 10, 16].forEach((k, i) => pop(W("colour", k), 480 + i * 130)); pop(W("time", 12) + 0.1, 640); ding(S.time.at + S.time.dur - 0.7, 0.16);
  [0.45, 0.75].forEach(d => note(fx, S.stuck.at + d, 233, 0.35, 0.4)); ding(S.stuck.at + S.stuck.dur - 0.7); ding(W("guess", 5) + 0.7, 0.18); pop(W("guess", 8));
  [7, 8, 10].forEach((k, i) => pop(W("any", k), 480 + i * 110)); ding(W("end", 8), 0.26);
  // the voice on top; the music steps back while it speaks
  for (const s of TL) { const a = Math.floor((s.at + s.lead) * RATE); s.voice.forEach((v, i) => { if (a + i < n) vox[a + i] = v / 32768; }); }
  const o = Buffer.alloc(n * 2); let env = 0;
  for (let i = 0; i < n; i++) { const v = Math.abs(vox[i]); env = v > env ? env + (v - env) * 0.004 : env * 0.99994; const duck = 0.3 - 0.17 * Math.min(1, env * 9), fade = Math.min(1, (n - i) / (RATE * 0.8)); o.writeInt16LE(Math.round(32767 * Math.tanh(vox[i] * 1.25 + mus[i] * duck * fade + fx[i] * 0.5)), i * 2); }
  writeFileSync(join(build, "sound.raw"), o);
}

// ---- Chrome, driven over its own debugging connection
const profile = mkdtempSync(join(tmpdir(), "sf-video-"));
const br = spawn(chrome, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-extensions", "--disable-background-networking", "--force-color-profile=srgb", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const url = await new Promise((ok, no) => { let b = ""; br.stderr.on("data", d => { b += d; const m = b.match(/ws:\/\/\S+/); if (m) ok(m[0]); }); setTimeout(() => no(new Error("Chrome did not start")), 20000).unref(); });
const ws = new WebSocket(url); await new Promise(ok => (ws.onopen = ok));
let id = 0; const wait = new Map();
ws.onmessage = e => { const m = JSON.parse(e.data), p = wait.get(m.id); if (p) { wait.delete(m.id); m.error ? p[1](new Error(m.error.message)) : p[0](m.result); } };
const send = (method, params = {}, sessionId) => new Promise((ok, no) => { wait.set(++id, [ok, no]); ws.send(JSON.stringify({ id, method, params, sessionId })); });
const shotFile = join(build, "shot.jpg"), shot = existsSync(shotFile) ? "data:image/jpeg;base64," + readFileSync(shotFile).toString("base64") : null;
const slim = TL.map(({ voice, ...s }) => s), code = readFileSync(join(here, "scenes.js"), "utf8");
async function page() {
  const { targetId } = await send("Target.createTarget", { url: "about:blank" }), { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const run = async e => { const r = await send("Runtime.evaluate", { expression: e, awaitPromise: true, returnByValue: true }, sessionId); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text); return r.result.value; };
  await run(`document.body.innerHTML = "<canvas></canvas>"; 1`); await run(code + "; 1"); await run(`setup(${JSON.stringify(slim)}, ${JSON.stringify(shot)}).then(() => 1)`);
  return async t => Buffer.from((await run(`draw(${t}); document.querySelector("canvas").toDataURL("image/jpeg", 0.94).slice(23)`)), "base64");
}
try {
  if (look) {
    const p = await page(); for (const t of look) writeFileSync(join(build, `look-${t}.jpg`), await p(t));
  } else {
    sound(); const N = 8, t0 = Date.now(); let made = 0;
    const parts = await Promise.all([...Array(N).keys()].map(async k => {
      const from = Math.floor((frames * k) / N), to = Math.floor((frames * (k + 1)) / N), file = join(build, `part${k}.mp4`), p = await page();
      const ff = spawn("ffmpeg", ["-v", "error", "-y", "-f", "image2pipe", "-c:v", "mjpeg", "-framerate", String(FPS), "-i", "-", "-c:v", "libx264", "-preset", "fast", "-threads", "2", "-crf", "18", "-pix_fmt", "yuv420p", "-color_range", "tv", "-vf", "scale=in_range=full:out_range=tv", file], { stdio: ["pipe", "inherit", "inherit"] });
      const ended = new Promise((ok, no) => ff.on("close", c => (c ? no(new Error("ffmpeg " + c)) : ok())));
      for (let i = from; i < to; i++) { if (!ff.stdin.write(await p(i / FPS))) await new Promise(ok => ff.stdin.once("drain", ok)); made++; }
      ff.stdin.end(); await ended; return file;
    }));
    writeFileSync(join(build, "parts.txt"), parts.map(p => `file '${p.replaceAll("\\", "/")}'`).join("\n"));
    execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", join(build, "parts.txt"), "-f", "s16le", "-ar", String(RATE), "-ac", "1", "-i", join(build, "sound.raw"), "-c:v", "copy", "-af", "loudnorm=I=-15:TP=-1.5:LRA=9", "-ar", "48000", "-ac", "2", "-c:a", "aac", "-b:a", "160k", "-shortest", "-movflags", "+faststart", join(here, voiceName === "zira" ? "stageflow-explained.mp4" : `stageflow-explained-${voiceName}.mp4`)]);
    console.log(`${made} frames in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
  }
} finally {
  await send("Browser.close").catch(() => {}); await new Promise(ok => setTimeout(ok, 700));
  try { rmSync(profile, { recursive: true, force: true }); } catch {} // this run's own empty browser profile
}
process.exit(0);
