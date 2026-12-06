// H.264 screen-share publisher for the recorder end-to-end run (run.sh with
// PUB=chromium): headless Chromium with livekit-client publishes a canvas as
// an H.264 simulcast screen share (as the web client will), plus share
// audio from WebAudio.
//
// The picture and sound follow pub.py: a static blocky "desktop", a box
// moving 12 px a frame, a scrolling band, a continuous 440 Hz tone with
// noise, and every BEEP_EVERY s a 1 kHz beep. Instead of pub.py's white
// flash, every frame carries its draw index n as a binary strip (CODE_BITS
// blocks of CODE_BLOCK px, top left; bit 0 first): frames are drawn on a
// fixed 30 fps schedule, so a frame's n gives its draw time, and the beep
// is drawn-at n = k * BEEP_EVERY * 30. That keeps A/V measurable when the
// encoder drops frames, and a full-frame flash would make the encoder send
// keyframes by itself (scene cuts), hiding the recorder's keyframe cadence.
// Scenario (seconds from publishing):
//   GAP_AT, GAP_SECONDS: the top simulcast layer is turned off, so the SFU
//     moves the recorder to a lower layer (the recorder must leave it out);
//   RESIZE_AT, RESIZE_W x RESIZE_H: the shared "window" changes size and
//     shape (new parameter sets: the recorder starts a chunk).
// Writes the track sids to $PUB_JSON and logs the scenario's times.
import http from 'node:http';
import fs from 'node:fs';
import crypto from 'node:crypto';
import { chromium } from 'playwright';

const env = (k, d) => process.env[k] ?? d;
const LK = env('LK_URL', 'ws://127.0.0.1:7880');
const KEY = env('LK_KEY', 'devkey'), SECRET = env('LK_SECRET', 'secret-that-is-at-least-32-characters-long');
const ROOM = env('ROOM', 'e2e'), IDENTITY = env('IDENTITY', 'pub');
const W = +env('W', 2560), H = +env('H', 1440), FPS = 30;
const cfg = {
  W, H, FPS,
  beepEvery: +env('BEEP_EVERY', 5), codeBits: 14, codeBlock: 48,
  gapAt: +env('GAP_AT', 0), gapSeconds: +env('GAP_SECONDS', 10),
  resizeAt: +env('RESIZE_AT', 0), resizeW: +env('RESIZE_W', 2240), resizeH: +env('RESIZE_H', 1400),
  bitrate: +env('BITRATE', 6_000_000),
};

const b64u = (b) => Buffer.from(b).toString('base64url');
function token(identity) {
  const now = Math.floor(Date.now() / 1000);
  const h = b64u(JSON.stringify({ alg: 'HS256', typ: 'JWT' }));
  const p = b64u(JSON.stringify({ iss: KEY, sub: identity, nbf: now - 10, exp: now + 6 * 3600,
    video: { room: ROOM, roomJoin: true, canPublish: true, canSubscribe: true } }));
  return `${h}.${p}.${crypto.createHmac('sha256', SECRET).update(`${h}.${p}`).digest('base64url')}`;
}

const umd = fs.readFileSync(new URL('./node_modules/livekit-client/dist/livekit-client.umd.js', `file://${process.cwd()}/`));
const port = +env('PAGE_PORT', 18081);
const server = http.createServer((req, res) => {
  if (req.url.startsWith('/lk.js')) { res.writeHead(200, { 'content-type': 'text/javascript' }); return res.end(umd); }
  res.writeHead(200, { 'content-type': 'text/html' }); res.end('<!doctype html><body style="margin:0"></body>');
}).listen(port, '127.0.0.1');

const log = (...a) => console.log(new Date().toISOString(), ...a);
const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const page = await browser.newPage();
page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') log(`[page] ${m.text()}`.slice(0, 300)); });
await page.goto(`http://127.0.0.1:${port}/`);
await page.addScriptTag({ url: '/lk.js' });

const info = await page.evaluate(async ({ url, tok, cfg }) => {
  const { Room, LocalVideoTrack, LocalAudioTrack, Track } = LivekitClient;
  const c = document.createElement('canvas'); c.width = cfg.W; c.height = cfg.H; document.body.appendChild(c);
  const g = c.getContext('2d');
  // The "desktop": 8 px blocks, dark or light, drawn once per size (the
  // resized one ahead of time: painting it takes long enough to stall the
  // frame schedule)
  const paintDesk = (w, h) => {
    const desk = document.createElement('canvas');
    desk.width = w; desk.height = h;
    const d = desk.getContext('2d'); let seed = 1;
    const rnd = () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff);
    for (let y = 0; y < h; y += 8) for (let x = 0; x < w; x += 8) {
      d.fillStyle = rnd() < 0.5 ? 'rgb(28,28,28)' : 'rgb(170,170,170)'; d.fillRect(x, y, 8, 8);
    }
    return desk;
  };
  let desk = paintDesk(cfg.W, cfg.H);
  const resized = cfg.resizeAt > 0 ? paintDesk(cfg.resizeW, cfg.resizeH) : null;

  // Audio: tone + noise, and a beep at each flash
  const ac = new AudioContext({ sampleRate: 48000 });
  await ac.resume();
  const dest = ac.createMediaStreamDestination();
  const tone = ac.createOscillator(); tone.frequency.value = 440;
  const toneGain = ac.createGain(); toneGain.gain.value = 900 / 32768;
  tone.connect(toneGain).connect(dest); tone.start();
  const nb = ac.createBuffer(1, 48000 * 37, 48000); const nd = nb.getChannelData(0);
  for (let i = 0; i < nd.length; i++) nd[i] = (Math.random() * 2 - 1) * 1000 / 32768;
  const noise = ac.createBufferSource(); noise.buffer = nb; noise.loop = true; noise.connect(dest); noise.start();
  const beep = () => {
    const o = ac.createOscillator(); o.frequency.value = 1000;
    const gg = ac.createGain(); gg.gain.value = 12000 / 32768;
    o.connect(gg).connect(dest); o.start(); o.stop(ac.currentTime + 0.1);
  };

  let n = 0;
  const period = Math.round(cfg.beepEvery * cfg.FPS);
  let pending = null; // a resize, applied when the next frame is drawn
  const draw = () => {
    if (pending) {
      // Resizing clears the canvas: draw in the same task, so no blank
      // frame is captured
      [desk, c.width, c.height] = pending;
      pending = null;
    }
    const w = c.width;
    if (n % period === 0) beep();
    g.drawImage(desk, 0, 0);
    const x = (n * 12) % (w - 600);
    g.fillStyle = 'rgb(214,214,214)'; g.fillRect(x, 400, 600, 400);
    const off = (n * 8) % w; // scrolling band
    g.drawImage(desk, 0, 1000, w, 200, off, 1000, w, 200);
    g.drawImage(desk, 0, 1000, w, 200, off - w, 1000, w, 200);
    for (let b = 0; b < cfg.codeBits; b++) { // the draw index
      g.fillStyle = (n >> b) & 1 ? '#ffffff' : '#000000';
      g.fillRect(b * cfg.codeBlock, 0, cfg.codeBlock, cfg.codeBlock);
    }
    n++;
  };
  // Frames on a fixed schedule (setInterval drifts)
  const t0 = performance.now();
  const tick = () => {
    const due = Math.floor((performance.now() - t0) * cfg.FPS / 1000);
    if (due >= n) draw();
    setTimeout(tick, 4);
  };
  draw(); tick();

  const ms = c.captureStream(cfg.FPS); const mt = ms.getVideoTracks()[0]; mt.contentHint = 'detail';
  const video = new LocalVideoTrack(mt, undefined, false);
  const audio = new LocalAudioTrack(dest.stream.getAudioTracks()[0], undefined, false);
  const r = new Room({ dynacast: false });
  await r.connect(url, tok);
  const lw = (d) => Math.floor(cfg.W / d / 2) * 2, lh = (d) => Math.floor(cfg.H / d / 2) * 2;
  const vp = await r.localParticipant.publishTrack(video, {
    source: Track.Source.ScreenShare, videoCodec: 'h264', simulcast: true,
    screenShareEncoding: { maxBitrate: cfg.bitrate, maxFramerate: cfg.FPS, priority: 'high' },
    screenShareSimulcastLayers: [
      { width: lw(4), height: lh(4), encoding: { maxBitrate: 1_100_000, maxFramerate: 15 } },
      { width: lw(2), height: lh(2), encoding: { maxBitrate: 2_900_000, maxFramerate: 30 } }],
    degradationPreference: 'maintain-resolution',
  });
  const ap = await r.localParticipant.publishTrack(audio, { source: Track.Source.ScreenShareAudio, dtx: false, red: true });

  window.__setTop = async (active) => {
    const s = video.sender; const p = s.getParameters();
    const top = p.encodings.reduce((a, e) => ((e.scaleResolutionDownBy ?? 1) < (a.scaleResolutionDownBy ?? 1) ? e : a));
    top.active = active; await s.setParameters(p);
    return p.encodings.map((e) => `${e.rid}:${e.active}:${e.scaleResolutionDownBy}`).join(' ');
  };
  window.__resize = (w, h) => { pending = [resized, w, h]; };
  window.__stats = async () => {
    const st = await video.sender.getStats(); const out = [];
    st.forEach((s) => { if (s.type === 'outbound-rtp') out.push(`${s.rid}:${s.frameWidth}x${s.frameHeight}@${s.framesPerSecond} key=${s.keyFramesEncoded} impl=${s.encoderImplementation} lim=${s.qualityLimitationReason}`); });
    return out.join(' | ');
  };
  return { video: vp.trackSid, audio: ap.trackSid, mime: vp.mimeType };
}, { url: LK, tok: token(IDENTITY), cfg });

const started = Date.now();
fs.writeFileSync(env('PUB_JSON', '/out/pub.json'), JSON.stringify({ video: info.video, audio: info.audio, w: W, h: H,
  codec: 'h264', bitrate: cfg.bitrate, scenario: cfg, mime: info.mime }));
log('published', JSON.stringify(info));

const at = (s, fn) => s > 0 && setTimeout(fn, s * 1000);
at(cfg.gapAt, async () => log('gap start', await page.evaluate(() => window.__setTop(false))));
at(cfg.gapAt + cfg.gapSeconds, async () => log('gap end', await page.evaluate(() => window.__setTop(true))));
at(cfg.resizeAt, async () => { await page.evaluate(([w, h]) => window.__resize(w, h), [cfg.resizeW, cfg.resizeH]); log('resized', cfg.resizeW, cfg.resizeH); });
setInterval(async () => log('stats', ((Date.now() - started) / 1000).toFixed(0), await page.evaluate(() => window.__stats())), 10_000);
