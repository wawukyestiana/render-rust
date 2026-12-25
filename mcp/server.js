// MCP server for render-rust: an AI writes a scene, looks at test images, then renders an MP4.
// No dependencies. Speaks JSON-RPC, one message per line, over stdin/stdout (MCP stdio transport).
'use strict';
const fs = require('fs'), path = require('path'), os = require('os'), { spawn } = require('child_process');

const env = (v) => (v && !v.includes('${') ? v : ''); // empty bundle settings arrive as "${...}"
const ROOT = path.resolve(env(process.env.RENDER_RUST_DIR) || path.join(__dirname, '..'));
const EXE = path.join(ROOT, process.platform === 'win32' ? 'render-rust.exe' : 'render-rust');
const OUT = path.join(ROOT, 'projects');
// extra folder with your own GLB files, plus the folders that ship with render-rust
// (set RENDER_RUST_ASSETS, or write the folder path into assets-folder.txt next to the executable)
const NOTE = path.join(ROOT, 'assets-folder.txt');
const USER = env(process.env.RENDER_RUST_ASSETS) || env(process.env.RENDER_RUST_ASET) || (fs.existsSync(NOTE) ? fs.readFileSync(NOTE, 'utf8').trim() : '');
const FOLDERS = [...(USER ? [path.resolve(USER)] : []), path.join(ROOT, 'assets'), path.join(ROOT, 'examples')];

class Bad extends Error {}
const text = (t) => ({ content: [{ type: 'text', text: t }] });

// ---------------------------------------------------------------- assets

function glbHeader(f) {
  const h = fs.openSync(f, 'r');
  try {
    const a = Buffer.alloc(20);
    fs.readSync(h, a, 0, 20, 0);
    if (a.toString('latin1', 0, 4) !== 'glTF') throw new Bad('not a GLB');
    const b = Buffer.alloc(a.readUInt32LE(12));
    fs.readSync(h, b, 0, b.length, 20);
    return JSON.parse(b.toString('utf8'));
  } finally {
    fs.closeSync(h);
  }
}
function walk(dir, depth = 0, out = []) {
  if (depth > 6 || out.length > 1500) return out;
  let d = [];
  try { d = fs.readdirSync(dir, { withFileTypes: true }); } catch { return out; }
  for (const e of d) {
    const p = path.join(dir, e.name);
    if (e.isDirectory() && !e.name.startsWith('.') && e.name !== 'node_modules') walk(p, depth + 1, out);
    else if (/\.glb$/i.test(e.name)) out.push(p);
  }
  return out;
}
const allGlb = () => FOLDERS.flatMap((f) => walk(f).map((p) => [p, path.relative(f, p).replace(/\\/g, '/')]));

// twins are shortened: "Bolt* x12"
function parts(j) {
  if ((j.skins || []).length) return [];
  const m = new Map();
  for (const n of (j.nodes || []).filter((x) => x.mesh !== undefined && x.name)) {
    const d = n.name.replace(/[\d._ -]+$/, '') || n.name;
    m.set(d, [...(m.get(d) || []), n.name]);
  }
  return [...m].slice(0, 40).map(([d, v]) => (v.length > 1 ? `${d}* x${v.length}` : v[0]));
}
function listAssets({ search = '', cari = '' } = {}) {
  const words = String(search || cari).toLowerCase().split(/\s+/).filter(Boolean);
  const found = allGlb().filter(([, n]) => words.every((k) => n.toLowerCase().includes(k)));
  if (!found.length) throw new Bad(`No matching GLB in ${FOLDERS.join(', ')}`);
  const line = (label, v) => (v.length ? `\n    ${label}: ${v.join(', ')}` : '');
  const rows = found.slice(0, 60).map(([p, name]) => {
    try {
      const j = glbHeader(p);
      const faces = (j.meshes || []).map((x) => (x.extras && x.extras.targetNames) || []).find((x) => x.length) || [];
      const pt = parts(j);
      const mats = (j.skins || []).length ? [] : (j.materials || []).map((x) => x.name).filter(Boolean).slice(0, 20);
      return `- ${name}${(j.skins || []).length ? ' [rigged]' : ''}` + line('animations', (j.animations || []).map((a) => a.name)) +
        line('expressions', faces) + line('parts', pt.length > 1 ? pt : []) + line('materials', mats);
    } catch (e) { return `- ${name} (unreadable: ${e.message})`; }
  });
  return text(`${found.length} GLB files${found.length > 60 ? ' (first 60; narrow it down with "search")' : ''}\n${rows.join('\n')}`);
}
// a bare file name is enough; it is looked up in the asset folders
function findFile(b) {
  for (const p of [path.resolve(OUT, b), ...FOLDERS.map((f) => path.resolve(f, b))]) if (fs.existsSync(p)) return p.replace(/\\/g, '/');
  const n = path.basename(b).toLowerCase();
  const c = allGlb().filter(([p]) => path.basename(p).toLowerCase() === n);
  if (c.length === 1) return c[0][0].replace(/\\/g, '/');
  if (c.length > 1) throw new Bad(`"${b}" exists ${c.length} times, include its folder:\n${c.map(([, r]) => r).join('\n')}`);
  throw new Bad(`File "${b}" not found. Use list_assets to see what is available.`);
}

// ---------------------------------------------------------------- scenes

function safeName(n) {
  const s = String(n || '').trim().replace(/[^\p{L}\p{N}_-]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 60);
  if (!s) throw new Bad('"name" is required, for example "motor-breakdown".');
  return s;
}
const resolveKeys = (o, keys) => { for (const k of keys) if (typeof o[k] === 'string' && o[k]) o[k] = findFile(o[k]); };
function save(name, scene) {
  const f = path.join(OUT, name + '.json');
  if (scene === undefined) {
    if (!fs.existsSync(f)) throw new Bad(`Scene "${name}" has not been saved yet. Send its "scene".`);
    return f;
  }
  if (typeof scene === 'string') { try { scene = JSON.parse(scene); } catch (e) { throw new Bad('"scene" is not valid JSON: ' + e.message); } }
  const objects = scene && (scene.objects || scene.benda); // Indonesian field names are accepted everywhere
  if (!Array.isArray(objects) || !objects.length) throw new Bad('"scene.objects" must hold at least one object.');
  const a = structuredClone(scene);
  for (const b of a.objects || a.benda) {
    if (!b || typeof (b.file || b.berkas) !== 'string') throw new Bad('Every object needs a "file".');
    resolveKeys(b, ['file', 'berkas', 'animation_from', 'gerak_dari']);
    for (const v of [b.animation, b.gerak, b.upper_animation, b.gerak_atas]) if (Array.isArray(v)) for (const h of v) if (h) resolveKeys(h, ['from', 'dari']);
  }
  if (a.hdri) a.hdri = path.resolve(OUT, a.hdri).replace(/\\/g, '/');
  const c = a.captions || a.takarir;
  if (c) for (const k of ['file', 'berkas', 'font', 'huruf']) if (typeof c[k] === 'string') c[k] = path.resolve(OUT, c[k]).replace(/\\/g, '/');
  fs.mkdirSync(OUT, { recursive: true });
  fs.writeFileSync(f, JSON.stringify(a, null, 2));
  return f;
}
function size(u, fallback) {
  const m = /^(\d{2,4})x(\d{2,4})$/.exec(u || fallback);
  if (!m || m[1] % 2 || m[2] % 2) throw new Bad('"size" must look like 1920x1080, even numbers only.');
  return [m[1], m[2]];
}

// ---------------------------------------------------------------- running the renderer

const jobs = new Map(); // name -> job
function start(args) {
  if (!fs.existsSync(EXE)) throw new Bad(`${EXE} does not exist. Check the render-rust folder in the MCP settings.`);
  const k = { log: '', code: null, t0: Date.now() };
  const p = spawn(EXE, args, { cwd: ROOT, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  for (const s of [p.stdout, p.stderr]) s.on('data', (d) => { k.log = (k.log + d.toString('utf8')).slice(-20000); });
  k.done = new Promise((r) => {
    p.on('error', (e) => { k.log += '\n' + e.message; k.code = -1; r(); });
    p.on('close', (c) => { k.code = c ?? -1; k.seconds = (Date.now() - k.t0) / 1000; r(); });
  });
  k.process = p;
  return k;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failure = (k) => {
  const b = k.log.split(/\r?\n/).filter(Boolean), i = b.findIndex((x) => /ERROR|panicked/.test(x));
  return 'Render failed:\n' + (i >= 0 ? b.slice(i) : b.slice(-12)).join('\n');
};
const extra = (quality) => (quality ? ['--quality', quality] : []);

// what the built-in layout check printed, so that an AI without vision can act on it too
const checked = (k) => {
  const b = k.log.split(/\r?\n/), i = b.findIndex((x) => x.startsWith('check:'));
  if (i < 0) return '';
  let j = i + 1;
  while (/^  (PROBLEM|NOTE|\.\.\.)/.test(b[j] || '')) j++;
  return b.slice(i, j).join('\n');
};
async function checkScene({ name, scene, size: u, post = false }) {
  const f = save(safeName(name), scene), [w, h] = size(u, '1920x1080');
  const k = start([f, 'check', '--size', `${w}x${h}`, ...(post ? ['--post'] : [])]);
  await k.done;
  if (k.code !== 0) throw new Bad(failure(k));
  return text(checked(k));
}
async function previewSheet({ name, scene, size: u, count = 12, seconds, quality, post = false }) {
  name = safeName(name);
  const f = save(name, scene), [w, h] = size(u, '1920x1080'), out = path.join(OUT, `${name}_sheet.png`);
  const args = [f, 'sheet', out, String(Math.min(Math.max(Math.round(count) || 12, 1), 40)), '--size', `${w}x${h}`, ...extra(quality)];
  if (Array.isArray(seconds) && seconds.length) args.push('--times', seconds.slice(0, 40).join(','));
  if (post) args.push('--post');
  const k = start(args);
  await k.done;
  if (k.code !== 0) throw new Bad(failure(k));
  return { content: [{ type: 'text', text: `${out}\n${checked(k)}` }, { type: 'image', data: fs.readFileSync(out).toString('base64'), mimeType: 'image/png' }] };
}
async function preview({ name, scene, seconds = 0, size: u, quality }) {
  name = safeName(name);
  const f = save(name, scene), [w, h] = size(u, '640x360');
  if (w * h > 1280 * 720) throw new Bad('Test images are limited to 1280x720.');
  const times = (Array.isArray(seconds) ? seconds : [seconds]).slice(0, 4).map(Number);
  if (times.some((t) => !(t >= 0))) throw new Bad('"seconds" must be 0 or more.');
  const fps = JSON.parse(fs.readFileSync(f, 'utf8')).fps || 24, content = [];
  for (const t of times) {
    const out = path.join(OUT, `${name}_test_${String(t).replace('.', '-')}.png`);
    const k = start([f, 'frame', String(Math.round(t * fps)), out, w, h, ...extra(quality)]);
    await k.done;
    if (k.code !== 0) throw new Bad(failure(k));
    content.push({ type: 'text', text: `second ${t}: ${out}\n${checked(k)}` }, { type: 'image', data: fs.readFileSync(out).toString('base64'), mimeType: 'image/png' });
  }
  return { content };
}
function report(name, k) {
  if (k.code === null) {
    const m = k.log.match(/\d+\/\d+ frames, [\d.]+ fps/g);
    return text(`"${name}" is still rendering (${Math.round((Date.now() - k.t0) / 1000)} s so far${m ? ', ' + m.at(-1) : ''}). Check again with render_status.`);
  }
  if (k.code !== 0) throw new Bad(failure(k));
  const v = k.log.match(/video: .*/);
  return text(`Video ready: ${k.out}\n${(fs.statSync(k.out).size / 1e6).toFixed(1)} MB in ${k.seconds.toFixed(1)} s. ${v ? v[0].trim() : ''}\n${checked(k)}`);
}
async function renderVideo({ name, scene, size: u, audio, loudness, post = false, encoder, quality }) {
  name = safeName(name);
  const busy = [...jobs].find(([, k]) => k.code === null);
  if (busy) throw new Bad(`"${busy[0]}" is still rendering. Wait for it (render_status) before starting another.`);
  const f = save(name, scene), [w, h] = size(u, '1920x1080');
  let out = path.join(OUT, name + '.mp4');
  for (let i = 2; fs.existsSync(out); i++) out = path.join(OUT, `${name}_v${String(i).padStart(2, '0')}.mp4`); // never overwrite
  const args = [f, 'video', out, '--size', `${w}x${h}`, ...extra(quality)];
  if (audio) {
    const a = path.resolve(OUT, audio);
    if (!fs.existsSync(a)) throw new Bad(`Audio not found: ${a}`);
    args.push('--audio', a);
    if (loudness != null) args.push('--loudness', String(loudness));
  }
  if (post) args.push('--post');
  if (encoder) args.push('--encoder', encoder);
  const k = start(args);
  k.out = out;
  jobs.set(name, k);
  await Promise.race([k.done, sleep(40000)]); // long renders continue in the background
  return report(name, k);
}
async function renderStatus({ name } = {}) {
  const n = name ? safeName(name) : [...jobs.keys()].at(-1);
  const k = jobs.get(n);
  if (!k) throw new Bad('Nothing has been rendered in this session yet.');
  if (k.code === null) await Promise.race([k.done, sleep(30000)]);
  return report(n, k);
}

// ---------------------------------------------------------------- schema

const num = (description) => ({ type: 'number', ...(description ? { description } : {}) });
const str = (description, values) => ({ type: 'string', ...(values ? { enum: values } : {}), ...(description ? { description } : {}) });
const vec = (n, description) => ({ type: 'array', items: { type: 'number' }, minItems: n, maxItems: n, ...(description ? { description } : {}) });
const keys = (n, description) => ({ type: 'array', items: vec(n), description });
const list = (description) => ({ type: 'array', items: { type: 'string' }, description });
const obj = (properties, required, description) => ({ type: 'object', properties, ...(required ? { required } : {}), ...(description ? { description } : {}) });
const attach = (description) => obj({
  to: str('object name'), bone: str('for example RightHand, Head; empty = the object itself'), pos: vec(3), rotate: vec(3, 'degrees x, y, z'), start: num(), end: num(),
}, ['to'], description);
const steps = (description) => ({
  description,
  anyOf: [{ type: 'string' }, { type: 'array', items: obj({ t: num(), animation: str(), from: str('GLB that holds this animation, if different from animation_from'), speed: num(), offset: num(), once: { type: 'boolean', description: 'play once and hold the last pose: sitting down, standing up, falling, picking up' } }, ['t', 'animation']) }],
});
const SCENE = obj({
  fps: num('default 24'), duration: num('seconds'),
  sky: str('studio and studio-bright switch on realistic materials, a glossy floor and studio lights; use them for machine and product breakdowns', ['day', 'evening', 'night', 'studio', 'studio-bright']),
  style: str('realistic works with any sky; studio is always realistic', ['toon', 'realistic']),
  objects: {
    type: 'array',
    items: obj({
      file: str('GLB; a bare file name from list_assets is enough'), name: str('used by other objects, the camera, lights and labels'),
      pos: vec(3), rotate: num('degrees; 0 faces the viewer, 90 faces right'), scale: num(),
      animation: steps('animation name, or steps [{"t":0,"animation":"Idle"},{"t":2,"animation":"Wave"}] that blend smoothly'),
      upper_animation: steps('only from the waist up, for example waving while walking; "animation": "" releases it'),
      idle_animation: str('used automatically when stopping on a path'), animation_from: str('another GLB to borrow animations from (same Mixamo bone names)'),
      speed: num('leave empty while walking: steps then match the walking speed'), offset: num(), transition: num('blend time in seconds, default 0.3'), walk_speed: num('units per second in the facing direction'),
      path: { type: 'array', items: { type: 'array', items: { type: 'number' } }, description: '[[seconds, x, z], ...] or [seconds, x, z, y]; repeat a point to stop. Walking is about 0.6 to 0.9 units per second' },
      facing: keys(2, '[[seconds, degrees], ...] while not walking'), look_at: { type: 'array', items: { type: 'array' }, description: '[[seconds, "object name" | "camera" | ""], ...]' }, head_turn: keys(3, '[[seconds, right-left, up-down], ...] degrees'),
      attach: attach('hold this object in a hand, or seat a rider on a vehicle'), visible: vec(2, '[appear, disappear] seconds'), blink: { type: 'boolean', description: 'automatic, default true' },
      face: { type: 'array', items: { type: 'array' }, description: '[[seconds, {"expression": 0..1}], ...]; each key replaces the previous one' },
      glow: { type: 'object', additionalProperties: { type: 'number' }, description: 'materials that emit light: {"Lamp": 2}' },
      opacity: keys(2, '[[seconds, 1 solid .. 0 gone], ...] for the whole object'),
      explode: obj({ keys: keys(2, '[[seconds, 0 assembled .. 1 exploded], ...]'), direction: str('outward = away from the centre; x|y|z = lined up on that axis without overlap (y: upwards from the floor)', ['outward', 'x', 'y', 'z']), distance: num('default 1'), stagger: num('seconds; parts move one after another'), groups: { type: 'array', items: list('part names, a trailing * matches many'), description: 'parts that move together; their order becomes the line-up order' }, fixed: list('parts that stay in place') }, ['keys'], 'exploded view'),
      parts: { type: 'object', description: 'control single parts by name ("Bolt*" matches many)', additionalProperties: obj({ move: keys(4, '[[seconds, x, y, z], ...]'), rotate: keys(4, '[[seconds, x, y, z degrees], ...]'), spin: vec(3, 'turns per second'), pivot: str('spin around the centre of this part'), opacity: keys(2, '[[seconds, 1..0], ...]'), glow: keys(2, '[[seconds, strength], ...] highlight'), glow_color: str(), visible: vec(2) }) },
    }, ['file']),
  },
  camera: { type: 'array', description: 'camera keys, smooth in between; two keys with the same t make a hard cut', items: obj({ t: num(), from: vec(3), to: vec(3), fov: num(), follow: str('object name; from and to become relative to it'), blur: num('background blur: 0 sharp, 2 medium, 4 strong; focus sits at the distance of "to"'), closeup: { type: 'boolean', description: 'the subject is cut off on purpose here; the layout check stays quiet about it' } }, ['t', 'from', 'to']) },
  lights: { type: 'array', description: 'extra lights (at most 14 at once). In a studio they replace the default lights', items: obj({ pos: vec(3), color: str('"#ffd9a0"'), intensity: num('0.5 small, 5 yard light'), to: vec(3, 'makes it a spotlight aimed here'), angle: num(), shadow: { type: 'boolean', description: 'spotlights only, default true, at most 4' }, softness: num('size of the light source'), attach: attach('carry the light'), dim: keys(2, '[[seconds, 0..1], ...]') }, ['pos']) },
  captions: obj({ file: str('path to a JSON file with word times: Whisper output, {"segments"|"beats": [{"words": [{"word", "start", "end"}]}]}, or a plain list'), words: { type: 'array', items: { type: 'array' }, description: 'instead of file: [["HELLO", start, end], ...] in seconds' }, y: num('vertical centre in pixels of a 1080x1920 frame, default 1275'), size: num('default 100'), color: str('default "#ffffff"'), highlight: str('colour of the word being spoken, default "#facc15"'), max_words: num('per group, default 4'), uppercase: { type: 'boolean', description: 'default true' }, offset: num('shift all words, seconds'), font: str('path to a TTF or OTF file') }, undefined, 'spoken captions, word by word, with the current word highlighted; always shown'),
  labels: { type: 'array', description: 'captions with leader lines that follow a part', items: obj({ part: str('part name ("Rotor", "Bolt*"), object name, or "object/part"'), text: str(), sub: str(), start: num(), end: num(), offset: vec(2, 'text position from its anchor as a fraction of the shorter image side; negative x = left, negative y = up') }, ['part', 'text']) },
  section: obj({ direction: vec(3), point: vec(3), objects: list('what to cut; empty = everything'), except: list('parts left whole'), color: str(), keys: keys(2, '[[seconds, plane shift], ...]') }, ['direction'], 'cutaway: everything on that side of the plane is removed'),
  particles: { type: 'array', items: obj({ type: str('', ['sparks', 'smoke', 'dust', 'rain', 'snow', 'leaves']), pos: vec(3), attach: attach('follow an object'), start: num(), end: num(), rate: num(), direction: vec(3), speed: num(), spread: num(), life: num(), size: num(), color: str(), area: vec(3, 'box for rain, snow, leaves') }, ['type']) },
  materials: { type: 'object', description: 'change materials by name: {"Paint*": {"color": "#c01818", "clearcoat": 1}}', additionalProperties: obj({ color: str(), roughness: num(), metallic: num(), clearcoat: num(), transmission: num(), emission: num() }) },
  floor: { description: 'true, false, or {"y", "color", "roughness", "gloss"}; on by default in a studio' }, background: str('"#101215"'), exposure: num('default 1'),
  hdri: str('path to a 360 .hdr photo used as lighting'), hdri_rotate: num(), hdri_strength: num(), motion_blur: num('0 off, 0.5 film camera; default 0.5 when realistic'),
  text: { type: 'object', description: '{"captions": [["01", "Title", start, end]], "fade": true}: chapter titles, shown when post=true. For spoken words use the top-level "captions"' },
}, ['objects'], 'Axes: x right, y up, z towards the viewer. Leave this out if a scene with this name was already saved and did not change.');

const NAME = str('short scene name, also used for the file names');
const QUALITY = str('default medium; high for final breakdowns (about 3 times slower or more)', ['fast', 'medium', 'high']);
const TOOLS = {
  list_assets: [listAssets, 'List GLB models with their animations, expressions, parts and materials. Call this before writing a scene.', { search: str('words in the file name or folder') }, [], true],
  preview: [preview, 'Save the scene, then render 1 to 4 small test images and look at them. For a whole video use preview_sheet.', { name: NAME, scene: SCENE, seconds: { description: 'one time or up to 4 times', anyOf: [{ type: 'number' }, { type: 'array', items: { type: 'number' }, maxItems: 4 }] }, size: str('default 640x360, at most 1280x720; use 540x960 for vertical videos'), quality: QUALITY }, ['name'], false],
  check_scene: [checkScene, 'Save the scene and check the whole video for layout problems without rendering: overlapping or unreadable text, labels that point at hidden or off-screen parts, heads and subjects that are cut off. Takes about a second and answers in plain text. Fix every PROBLEM, or have a reason for it.', { name: NAME, scene: SCENE, size: str('the size of the final video, default 1920x1080'), post: { type: 'boolean', description: 'also check chapter titles' } }, ['name'], false],
  preview_sheet: [previewSheet, 'Save the scene, then show many moments of the video in one picture, each with its time. The best way to look at the whole video before render_video.', { name: NAME, scene: SCENE, size: str('the size of the final video, default 1920x1080'), count: num('number of moments, default 12, at most 40'), seconds: { type: 'array', items: { type: 'number' }, description: 'exact moments instead of evenly spread ones' }, quality: QUALITY, post: { type: 'boolean', description: 'with bloom and chapter titles' } }, ['name'], false],
  render_video: [renderVideo, 'Render the scene to MP4 on the GPU. Never overwrites an older video. Renders longer than 40 seconds continue in the background; check them with render_status.', { name: NAME, scene: SCENE, size: str('default 1920x1080; 1080x1920 for TikTok, Reels and Shorts; 480x270 or 270x480 for a quick draft to judge the motion'), audio: str('path to a sound file'), loudness: num('bring the audio to this level in LUFS, for example -14 for TikTok and YouTube'), quality: QUALITY, post: { type: 'boolean', description: 'bloom, vignette, captions, fade' }, encoder: str('leave this out: the video chip is chosen automatically. x264 runs on the CPU', ['x264', 'amf', 'nvenc', 'qsv']) }, ['name'], false],
  render_status: [renderStatus, 'Check a render that is running or just finished.', { name: NAME }, [], true],
};
// names used before 0.5.0 still work
const id = (f, m) => (a) => f(Object.fromEntries(Object.entries(a).map(([k, v]) => [m[k] || k, v])));
const OLD = { nama: 'name', adegan: 'scene', detik: 'seconds', ukuran: 'size', mutu: 'quality', cari: 'search' };
const LEGACY = { daftar_aset: id(listAssets, OLD), cek_gambar: id(preview, OLD), render_video: id(renderVideo, OLD), status_render: id(renderStatus, OLD) };

const HELP = 'render-rust turns GLB files into MP4 much faster than Blender Eevee: 3D cartoons, and realistic machine or product breakdowns (sky "studio", then explode, labels, section, parts). Workflow: list_assets, write a scene, check_scene and fix its PROBLEMs, look at preview_sheet, render a small draft to judge the motion, then render_video at full size once.';

async function handle(m) {
  switch (m.method) {
    case 'initialize':
      return { protocolVersion: (m.params && m.params.protocolVersion) || '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'render-rust', version: '0.7.0' }, instructions: HELP };
    case 'ping':
      return {};
    case 'tools/list':
      return { tools: Object.entries(TOOLS).map(([name, [, description, properties, required, readOnlyHint]]) => ({ name, description, inputSchema: { type: 'object', properties, required }, annotations: { title: name, readOnlyHint, destructiveHint: false, openWorldHint: false } })) };
    case 'tools/call': {
      const n = m.params && m.params.name;
      const f = LEGACY[n] || (TOOLS[n] && TOOLS[n][0]);
      if (!f) throw Object.assign(new Error('Unknown tool'), { code: -32602 });
      try { return await f(m.params.arguments || {}); } catch (e) { return { ...text(e instanceof Bad ? e.message : `Error: ${e.stack}`), isError: true }; }
    }
  }
  throw Object.assign(new Error('Unknown method: ' + m.method), { code: -32601 });
}
const send = (o) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...o }) + '\n');
let rest = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (d) => {
  rest += d;
  for (let i; (i = rest.indexOf('\n')) >= 0; ) {
    const b = rest.slice(0, i).trim();
    rest = rest.slice(i + 1);
    if (!b) continue;
    let m;
    try { m = JSON.parse(b); } catch { send({ id: null, error: { code: -32700, message: 'Invalid JSON' } }); continue; }
    if (m.id === undefined || !m.method) continue; // notification
    handle(m).then((result) => send({ id: m.id, result }), (e) => send({ id: m.id, error: { code: e.code || -32603, message: e.message } }));
  }
});
process.stdin.on('end', () => { for (const k of jobs.values()) if (k.code === null) k.process.kill(); process.exit(0); });
