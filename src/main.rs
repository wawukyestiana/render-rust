// render-rust: membaca format data proyek render-mobil (geo.bin + f_*.f32/u8 + meta.json)
// yang dihasilkan skrip/export.html dari scene Three.js, lalu me-render frame dengan
// wgpu (Vulkan, offscreen, tanpa window). Bukan port dari Blender -- shader PBR sendiri.
//
// Pakai: lihat PAKAI di bawah, atau README.md.

mod caption;
mod check;
mod glb;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3, Vec4};
use serde::Deserialize;

// ---------------------------------------------------------------- data CPU

#[derive(Deserialize, Debug)]
struct Meta {
    fps: f32,
    frames: usize,
    geos: Vec<GeoDesc>,
    mats: Vec<MatDesc>,
    texs: Vec<TexDesc>,
    objs: Vec<ObjDesc>,
    lights: Vec<LightDesc>,
    #[serde(default)]
    inst: Vec<InstDesc>,
    #[serde(default)]
    mist: usize,
}

#[derive(Deserialize, Debug)]
struct GeoDesc {
    pos: (u64, u64),
    nor: Option<(u64, u64)>,
    uv: Option<(u64, u64)>,
    col: Option<(u64, u64)>,
    idx: (u64, u64),
}

fn dflt1() -> f32 {
    1.0
}
fn dflt_opacity() -> f32 {
    1.0
}

#[derive(Clone, Deserialize, Debug)]
struct MatDesc {
    #[serde(rename = "type")]
    typ: String,
    color: [f32; 3],
    #[serde(default)]
    rough: f32,
    #[serde(default)]
    metal: f32,
    #[serde(default)]
    cc: f32,
    #[serde(default)]
    ccr: f32,
    #[serde(default)]
    emis: [f32; 3],
    #[serde(default = "dflt_opacity")]
    opacity: f32,
    #[serde(default)]
    transparent: bool,
    #[serde(default)]
    vcol: bool,
    #[serde(default)]
    fog: bool,
    #[serde(default = "dflt1")]
    envi: f32,
    #[serde(default)]
    role: String,
    #[serde(default = "neg1")]
    map: i32,
    // hanya dari GLB: normal map, roughness/metal map, alpha mask
    #[serde(default = "neg1")]
    nmap: i32,
    #[serde(default = "neg1")]
    mrmap: i32,
    #[serde(default)]
    potong: bool,
    // hanya gaya nyata: kaca (0..1), indeks bias, tekstur cahaya
    #[serde(default)]
    kaca: f32,
    #[serde(default = "ior")]
    ior: f32,
    #[serde(default = "neg1")]
    emap: i32,
}
fn ior() -> f32 {
    1.5
}
impl MatDesc {
    fn kosong() -> MatDesc {
        serde_json::from_str(r#"{"type":"MeshStandardMaterial","color":[1,1,1]}"#).unwrap()
    }
}
fn neg1() -> i32 {
    -1
}

#[derive(Deserialize, Debug)]
struct TexDesc {
    repeat: [f32; 2],
}

#[derive(Deserialize, Debug)]
struct ObjDesc {
    geo: usize,
    mat: usize,
    #[allow(dead_code)]
    cast: bool,
    scene: String,
}

#[derive(Deserialize, Debug)]
struct LightDesc {
    #[serde(rename = "type")]
    typ: String,
    color: [f32; 3],
    #[serde(default)]
    angle: f32,
    #[serde(default)]
    pen: f32,
    shadow: bool,
    scene: String,
    #[serde(default)]
    lunak: f32, // jari-jari sumber cahaya; > 0 = bayangan sendiri yang makin jauh makin kabur
}

#[derive(Deserialize, Debug, Clone)]
struct InstDesc {
    geo: usize,
    mat: usize,
    list: Vec<[f32; 5]>,
}

fn read_f32(path: &Path) -> Vec<f32> {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}
// file opsional: tidak semua adegan punya percikan, kabut, atau fokus kamera
fn read_f32_opt(path: &Path) -> Vec<f32> {
    if path.exists() { read_f32(path) } else { Vec::new() }
}
fn read_u32(path: &Path) -> Vec<u32> {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    b.chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

// teks.json: caption + fade + flash untuk --post.
// Dicari di <data_dir>/teks.json, lalu assets/teks-<nama folder data>.json di sebelah exe / folder kerja.
#[derive(Deserialize, Debug, Default)]
struct Teks {
    #[serde(default)]
    #[serde(alias = "captions")]
    label: Vec<(String, String, f32, f32)>, // nomor, judul, mulai, selesai (detik)
    #[serde(default)]
    fade: bool, // gelap->terang 0,5 s di awal dan terang->gelap 1 s di akhir
    #[serde(default)]
    flash: Option<f32>, // detik potongan yang diberi kilat
}
impl Teks {
    fn load(dir: &Path) -> Teks {
        let mut cari = vec![dir.join("teks.json")];
        if let Some(nama) = dir.canonicalize().ok().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())) {
            let f = format!("assets/teks-{nama}.json");
            if let Ok(exe) = std::env::current_exe() {
                cari.extend(exe.ancestors().skip(1).take(3).map(|p| p.join(&f)));
            }
            cari.push(PathBuf::from(f));
        }
        match cari.iter().find(|p| p.exists()) {
            Some(p) => serde_json::from_str(&std::fs::read_to_string(p).expect("read teks.json"))
                .unwrap_or_else(|e| panic!("invalid {}: {e}", p.display())),
            None => Teks::default(),
        }
    }
}

struct Scene {
    dir: PathBuf,
    meta: Meta,
    geo_bin: Vec<u8>,
    f_mat4: Vec<f32>,    // N * no * 12
    f_vis: Vec<u8>,      // N * no
    f_material: Vec<f32>,// N * nm * 5
    f_light: Vec<f32>,   // N * nl * 7
    f_cam: Vec<f32>,     // N * 16
    f_spk: Vec<f32>,
    f_spkn: Vec<u32>,
    f_mist: Vec<f32>,
    f_focus: Vec<f32>, // jarak fokus kamera per frame; kosong/0 = tanpa DOF
    teks: Teks,
    // objek jalan yang digeser per-frame (mirip render_eevee.py): obj -> periode geser
    roads: HashMap<usize, f32>,
    kartun: Option<glb::Kartun>, // adegan dari file GLB
}

impl Scene {
    fn load(dir: &Path) -> Scene {
        if dir.is_file() {
            return glb::muat(dir);
        }
        let meta: Meta = serde_json::from_str(
            &std::fs::read_to_string(dir.join("meta.json")).expect("read meta.json"),
        )
        .expect("parse meta.json");
        let g = |n: &str| dir.join(n);
        let mut roads = HashMap::new();
        for (i, o) in meta.objs.iter().enumerate() {
            if o.scene == "O" {
                let mp = meta.mats[o.mat].map;
                if mp >= 0 {
                    let r = meta.texs[mp as usize].repeat[0];
                    if r == 75.0 {
                        roads.insert(i, 8.0);
                    } else if r == 18.75 {
                        roads.insert(i, 64.0);
                    }
                }
            }
        }
        Scene {
            dir: dir.to_path_buf(),
            f_mat4: read_f32(&g("f_mat4.f32")),
            f_vis: std::fs::read(g("f_vis.u8")).expect("read f_vis.u8"),
            f_material: read_f32(&g("f_material.f32")),
            f_light: read_f32(&g("f_light.f32")),
            f_cam: read_f32(&g("f_cam.f32")),
            f_spk: read_f32_opt(&g("f_spk.f32")),
            f_spkn: if g("f_spkn.u32").exists() { read_u32(&g("f_spkn.u32")) } else { Vec::new() },
            f_mist: read_f32_opt(&g("f_mist.f32")),
            f_focus: read_f32_opt(&g("f_focus.f32")),
            teks: Teks::load(dir),
            geo_bin: std::fs::read(g("geo.bin")).expect("read geo.bin"),
            meta,
            roads,
            kartun: None,
        }
    }

    fn geo_slice_f32(&self, off: u64, count: u64, _width: usize) -> Vec<f32> {
        // count di meta.json = jumlah elemen float total (bukan jumlah vertex)
        let start = off as usize;
        let n = count as usize;
        let bytes = &self.geo_bin[start..start + n * 4];
        bytes
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }
    fn geo_slice_u32(&self, off: u64, count: u64) -> Vec<u32> {
        let start = off as usize;
        let bytes = &self.geo_bin[start..start + count as usize * 4];
        bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    // (posisi, normal, uv, warna, indeks) mentah satu geo
    fn raw_geo(&self, gi: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>, Vec<u32>) {
        let g = &self.meta.geos[gi];
        let pos = self.geo_slice_f32(g.pos.0, g.pos.1, 3);
        let nor = match g.nor {
            Some((o, c)) => self.geo_slice_f32(o, c, 3),
            None => {
                let mut v = vec![0.0f32; pos.len()];
                for i in (0..pos.len()).step_by(3) {
                    v[i + 1] = 1.0;
                }
                v
            }
        };
        let uv = match g.uv {
            Some((o, c)) => self.geo_slice_f32(o, c, 2),
            None => vec![0.0f32; (g.pos.1 / 3 * 2) as usize],
        };
        let col = match g.col {
            Some((o, c)) => self.geo_slice_f32(o, c, 3),
            None => vec![1.0f32; pos.len()],
        };
        let idx = self.geo_slice_u32(g.idx.0, g.idx.1);
        (pos, nor, uv, col, idx)
    }

    // titik dunia ke piksel layar pada frame f
    fn ke_layar(&self, f: usize, p: Vec3, w: u32, h: u32) -> Option<(f32, f32)> {
        let kam = self.mat4_at(&self.f_cam, f * 16);
        let q = perspective_wgpu(self.f_cam[f * 16 + 12].to_radians(), w as f32 / h as f32, 0.01, 900.0) * kam.inverse() * p.extend(1.0);
        (q.w > 0.0).then(|| ((q.x / q.w * 0.5 + 0.5) * w as f32, (0.5 - q.y / q.w * 0.5) * h as f32))
    }

    fn mat4_at(&self, data: &[f32], base: usize) -> Mat4 {
        // 12 float baris-mayor 3x4 (dari matrixWorld.elements Three.js)
        let m = &data[base..base + 12];
        Mat4::from_cols(
            Vec4::new(m[0], m[4], m[8], 0.0),
            Vec4::new(m[1], m[5], m[9], 0.0),
            Vec4::new(m[2], m[6], m[10], 0.0),
            Vec4::new(m[3], m[7], m[11], 1.0),
        )
    }
}

// ---------------------------------------------------------------- GPU types

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
    nor: [f32; 3],
    uv: [f32; 2],
    col: [f32; 3],
    tan: [f32; 4], // arah U tekstur + tanda, untuk normal map (hanya adegan GLB)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SparkVertex {
    pos: [f32; 3],
    col: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MistVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    alpha: f32,
    _pad: f32,
}

// kotak spark sama seperti di render_eevee.py (sudut ±0.5, 12 segitiga)
const BOX_CORNERS: [[f32; 3]; 8] = [
    [-0.5, -0.5, -0.5],
    [-0.5, -0.5, 0.5],
    [-0.5, 0.5, -0.5],
    [-0.5, 0.5, 0.5],
    [0.5, -0.5, -0.5],
    [0.5, -0.5, 0.5],
    [0.5, 0.5, -0.5],
    [0.5, 0.5, 0.5],
];
const BOX_TRIS: [usize; 36] = [
    0, 1, 3, 0, 3, 2, 4, 6, 7, 4, 7, 5, 0, 4, 5, 0, 5, 1, 2, 3, 7, 2, 7, 6, 0, 2, 6, 0, 6, 4, 1, 5, 7, 1, 7, 3,
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjU {
    model: [f32; 16],
    normal_mat: [f32; 16],
    base: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4], // rough, metal, cc, ccr
    misc: [f32; 4],   // unlit, use_tex, vcol, role (0 normal 1 paint 2 lens 3 cs)
    tex_fog: [f32; 4],// repeat_u, repeat_v, fog_on, envi
    fog_color: [f32; 4], // rgb, start
    fog_range: [f32; 4], // x=end
    pad: [f32; 4],
}

const MAX_LIGHTS: usize = 16;
const MAX_BAYANG: usize = 4; // lampu sorot tambahan yang berbayang
const BAYANG_SIZE: u32 = 2048;
const GLOBAL_FLOATS: usize = 60 + MAX_LIGHTS * 16 + MAX_BAYANG * 20 + 16;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlobalU {
    data: [f32; GLOBAL_FLOATS],
}
impl GlobalU {
    fn set4(&mut self, off: usize, v: Vec4) {
        self.data[off..off + 4].copy_from_slice(&v.to_array());
    }
    fn set_mat(&mut self, off: usize, m: Mat4) {
        self.data[off..off + 16].copy_from_slice(&m.to_cols_array());
    }
}
// offset float di GlobalU (harus sama dengan urutan field di WGSL)
const G_VP: usize = 0;
const G_CAMPOS: usize = 16;
const G_RIGHT: usize = 20;
const G_UP: usize = 24;
const G_FWD: usize = 28;
const G_EXPO: usize = 32; // exposure, env_intensity, sweep, road
const G_BG: usize = 36;
const G_SHADOW_VP: usize = 40;
const G_SHADOW_P: usize = 56; // enabled, bias, pass pantulan, radius PCF (texel)
const G_LCOL: usize = 60;
const G_LPOS: usize = G_LCOL + MAX_LIGHTS * 4;
const G_LDIR: usize = G_LPOS + MAX_LIGHTS * 4;
const G_LMISC: usize = G_LDIR + MAX_LIGHTS * 4; // cos dalam, bayangan (0 tidak, 1 utama, 2.. tambahan), faktor specular, tipe
const G_SVP2: usize = G_LMISC + MAX_LIGHTS * 4;
const G_SP2: usize = G_SVP2 + MAX_BAYANG * 16; // bias, lebar sumber (uv), near, far
const G_ATUR: usize = G_SP2 + MAX_BAYANG * 4; // gaya nyata, kuat pantulan layar, kuat cahaya pantul, tinggi lantai
const G_POTONG: usize = G_ATUR + 4; // bidang potong (normal, jarak)
const G_LAYAR: usize = G_POTONG + 8;
const G_WPOTONG: usize = G_POTONG + 4; // warna penampang, ukuran adegan

// uniform post-processing (bloom/vignette/DOF/fade/flash) — layout float:
// 0..4 texel (1/src_w, 1/src_h, blur_radius, threshold)
// 4..8 params (kuat blur kamera, vignette_on, bloom_on, 0)
// 8..12 dof (focus_m, focal_mm, height_px, dof_on)
// 12..16 fade_flash (fade, flash, near, far)
// 16..20 misc (coc_max_px, aspect, 0, 0)
const POST_FLOATS: usize = 64;
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostU {
    data: [f32; POST_FLOATS],
}
impl PostU {
    fn set4(&mut self, off: usize, v: [f32; 4]) {
        self.data[off..off + 4].copy_from_slice(&v);
    }
}
const P_TEXEL: usize = 0;
const P_PARAMS: usize = 4;
const P_DOF: usize = 8;
const P_FADE: usize = 12;
const P_MISC: usize = 16;

const MIRROR_MIPS: u32 = 6;
const COLOR_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MIRROR_FMT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
// frame yang boleh antre di GPU sekaligus; CPU tidak perlu menunggu frame selesai satu per satu
const IN_FLIGHT: usize = 3;

const FOG_A: ([f32; 3], f32, f32) = ([0.01138792, 0.01301422, 0.01657428], 11.0, 34.0);
const FOG_O: ([f32; 3], f32, f32) = ([0.47832417, 0.13260485, 0.05316047], 70.0, 460.0);

const SHADOW_SIZE: u32 = 2048;
const SHADOW_KARTUN: u32 = 4096;
const SAMPLES: u32 = 4;

// ---------------------------------------------------------------- WGSL

const GLOBAL_WGSL: &str = r#"
struct Global {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_fwd: vec4<f32>,
    exposure_env: vec4<f32>,
    bg_color: vec4<f32>,
    shadow_vp: mat4x4<f32>,
    shadow_params: vec4<f32>,
    light_color: array<vec4<f32>, 16>,
    light_pos: array<vec4<f32>, 16>,
    light_dir: array<vec4<f32>, 16>,
    light_misc: array<vec4<f32>, 16>,
    shadow_vp2: array<mat4x4<f32>, 4>,
    shadow_p2: array<vec4<f32>, 4>,
    atur: vec4<f32>,
    potong: vec4<f32>,
    warna_potong: vec4<f32>,
    potong2: vec4<f32>, // ukuran gambar (piksel)
}
struct ObjUniform {
    model: mat4x4<f32>,
    normal_mat: mat4x4<f32>,
    base: vec4<f32>,
    emissive: vec4<f32>,
    params: vec4<f32>,
    misc: vec4<f32>,
    tex_fog: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    pad: vec4<f32>,
}
@group(0) @binding(0) var<uniform> g: Global;

// ACES (fit Stephen Hill) -- sama dengan ACESFilmic three.js dan dekat dengan view "ACES 1.3" Blender
fn aces(x: vec3<f32>) -> vec3<f32> {
    let v = mat3x3<f32>(0.59719, 0.07600, 0.02840, 0.35458, 0.90834, 0.13383, 0.04823, 0.01566, 0.83777) * x;
    let k = (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.4329510) + 0.238081);
    let o = mat3x3<f32>(1.60475, -0.10208, -0.00327, -0.53108, 1.10813, -0.07276, -0.07367, -0.00605, 1.07602) * k;
    return clamp(o, vec3<f32>(0.0), vec3<f32>(1.0));
}
fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return mix(c * 12.92, hi, vec3<f32>(step(0.0031308, c.x), step(0.0031308, c.y), step(0.0031308, c.z)));
}
fn finalize(c: vec3<f32>) -> vec3<f32> {
    if g.bg_color.w > 0.5 { return to_srgb(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))); } // kartun: warna apa adanya
    return to_srgb(aces(max(c, vec3<f32>(0.0)) * g.exposure_env.x));
}
"#;

const POSE_WGSL: &str = r#"
override NYATA: bool = false;
// obj.normal_mat[3] = (kaca, indeks bias, kena bidang potong, -)
@group(1) @binding(0) var<uniform> obj: ObjUniform;
fn terpotong(w: vec3<f32>) -> bool { return obj.normal_mat[3].z > 0.5 && dot(w, g.potong.xyz) > g.potong.w; }
// tulang dan ekspresi (adegan GLB). obj.pad = (joint_base + 1 atau 0, vert_base, morph_base, n_morph),
// obj.fog_range.yz = (bobot_base, jumlah vertex)
struct SkinV { j: vec4<u32>, w: vec4<f32> }
@group(6) @binding(0) var<storage, read> a_joint: array<mat4x4<f32>>;
@group(6) @binding(1) var<storage, read> a_skin: array<SkinV>;
@group(6) @binding(2) var<storage, read> a_morph: array<vec4<f32>>;
@group(6) @binding(3) var<storage, read> a_bobot: array<f32>;
fn pose_pos(p: vec3<f32>, vi: u32) -> vec3<f32> {
    var q = p;
    let nm = u32(obj.pad.w);
    for (var i = 0u; i < nm; i++) {
        let w = a_bobot[u32(obj.fog_range.y) + i];
        if abs(w) > 0.0005 { q += a_morph[u32(obj.pad.z) + i * u32(obj.fog_range.z) + vi].xyz * w; }
    }
    return q;
}
fn pose_mat(vi: u32) -> mat4x4<f32> {
    let s = a_skin[u32(obj.pad.y) + vi];
    let b = u32(obj.pad.x) - 1u;
    return a_joint[b + s.j.x] * s.w.x + a_joint[b + s.j.y] * s.w.y + a_joint[b + s.j.z] * s.w.z + a_joint[b + s.j.w] * s.w.w;
}
"#;

const MAIN_WGSL: &str = concat!(
    r#"
"#,
    r#"
struct VSIn {
    @location(0) pos: vec3<f32>,
    @location(1) nor: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) col: vec3<f32>,
    @location(4) tan: vec4<f32>,
}
struct VSOut {
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) col: vec3<f32>,
    @location(4) local: vec3<f32>,
    @location(5) view_depth: f32,
    @location(6) tan: vec4<f32>,
}
@group(2) @binding(0) var map_tex: texture_2d<f32>;
@group(2) @binding(1) var map_sam: sampler;
@group(2) @binding(2) var normal_tex: texture_2d<f32>;
@group(2) @binding(3) var mr_tex: texture_2d<f32>;
@group(3) @binding(0) var shadow_tex: texture_depth_2d;
@group(3) @binding(1) var shadow_sam: sampler_comparison;
@group(3) @binding(2) var shadow_tex2: texture_depth_2d_array;
@group(2) @binding(4) var emis_tex: texture_2d<f32>;
@group(4) @binding(0) var env_tex: texture_2d<f32>;
@group(4) @binding(1) var env_vis_tex: texture_2d<f32>;
@group(4) @binding(2) var env_sam: sampler;
@group(4) @binding(3) var irr_tex: texture_2d<f32>;
@group(5) @binding(0) var mirror_tex: texture_2d<f32>;
@group(5) @binding(1) var mirror_sam: sampler;
@group(5) @binding(2) var pra_tex: texture_2d<f32>; // adegan buram setengah resolusi: rgb linear, a = jarak
@group(5) @binding(3) var gi_tex: texture_2d<f32>;

@vertex
fn vs_main(in: VSIn, @builtin(vertex_index) vi: u32) -> VSOut {
    var o: VSOut;
    var model = obj.model;
    var nmat = obj.normal_mat;
    if obj.pad.x > 0.5 { model = pose_mat(vi); nmat = model; }
    let w = model * vec4<f32>(pose_pos(in.pos, vi), 1.0);
    o.world = w.xyz;
    var clipw = w;
    if g.shadow_params.z > 0.5 && g.shadow_params.z < 1.5 { clipw.y = 2.0 * g.atur.w - clipw.y; }
    o.clip = g.view_proj * clipw;
    o.normal = (nmat * vec4<f32>(in.nor, 0.0)).xyz;
    o.tan = vec4<f32>((model * vec4<f32>(in.tan.xyz, 0.0)).xyz, in.tan.w);
    o.uv = in.uv;
    o.col = in.col;
    o.local = in.pos;
    o.view_depth = dot(w.xyz - g.cam_pos.xyz, g.cam_fwd.xyz);
    return o;
}

fn equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let l = asin(clamp(d.y, -1.0, 1.0));
    let f = atan2(-d.z, -d.x);
    return vec2<f32>(f / 6.2831853 + 0.5, l / 3.1415927 + 0.5);
}
fn sample_irradiance(n: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(irr_tex, env_sam, equirect_uv(n), 0.0).rgb;
}
fn sample_env_spec(d: vec3<f32>, rough: f32) -> vec3<f32> {
    // probe Eevee cukup kabur bahkan untuk krom; 4 sampel setengah texel menghaluskan kotak-kotak mipmap
    let dims = vec2<f32>(textureDimensions(env_tex));
    let lod = clamp(log2(dims.x / 512.0) + 2.5 + 4.0 * rough, 0.0, 7.0);
    let o = 0.5 * exp2(lod) / dims;
    let uv = equirect_uv(d);
    if g.bg_color.w > 0.5 { return textureSampleLevel(env_tex, env_sam, uv, lod).rgb; } // langit kartun sudah halus
    return 0.25 * (textureSampleLevel(env_tex, env_sam, uv + o, lod).rgb
        + textureSampleLevel(env_tex, env_sam, uv - o, lod).rgb
        + textureSampleLevel(env_tex, env_sam, uv + vec2<f32>(o.x, -o.y), lod).rgb
        + textureSampleLevel(env_tex, env_sam, uv + vec2<f32>(-o.x, o.y), lod).rgb);
}
fn dist_ggx(ndh: f32, rough: f32) -> f32 {
    let a = rough * rough;
    let a2 = a * a;
    let den = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / (3.1415927 * den * den);
}
fn geo_smith(ndv: f32, ndl: f32, rough: f32) -> f32 {
    let r = rough + 1.0;
    let k = r * r / 8.0;
    let gv = ndv / (ndv * (1.0 - k) + k);
    let gl = ndl / (ndl * (1.0 - k) + k);
    return gv * gl;
}
fn fresnel(cos_t: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_t, 0.0, 1.0);
    let m5 = m * m * m * m * m;
    return f0 + (vec3<f32>(1.0) - f0) * m5;
}
// bagian BRDF dari split-sum IBL (Karis): faktor (skala, bias) untuk F0
fn env_brdf(ndv: f32, rough: f32) -> vec2<f32> {
    let q = rough * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(q.x * q.x, exp2(-9.28 * ndv)) * q.x + q.y;
    return vec2<f32>(-1.04, 1.04) * a + q.zw;
}
fn vogel(i: i32, n: f32) -> vec2<f32> {
    let a = f32(i) * 2.3999632;
    return vec2<f32>(cos(a), sin(a)) * sqrt((f32(i) + 0.5) / n);
}
// pantulan planar lantai: mirror_tex.rgb = radiance linear, .a = tinggi objek di atas lantai.
// makin tinggi objeknya makin kabur, sehingga pantulan tajam di titik sentuh.
fn sample_mirror(world: vec3<f32>, view_depth: f32, rough: f32) -> vec3<f32> {
    let rc = g.view_proj * vec4<f32>(world.x, 2.0 * g.atur.w - world.y, world.z, 1.0);
    let uv = clamp(vec2<f32>(rc.x / rc.w * 0.5 + 0.5, 0.5 - rc.y / rc.w * 0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    let dims = vec2<f32>(textureDimensions(mirror_tex));
    let asp = vec2<f32>(dims.y / dims.x, 1.0);
    let px_per_m = 0.5 / (g.cam_up.w * max(view_depth, 0.1)); // tinggi layar per meter
    var hgt = 0.0;
    for (var i = 0; i < 4; i++) {
        hgt += textureSampleLevel(mirror_tex, mirror_sam, uv + vogel(i, 4.0) * 0.008 * asp, 3.0).a;
    }
    let rad = clamp(hgt / 4.0 * rough * 1.6 * px_per_m, 0.0004, 0.05);
    // pantulan di bidang miring memanjang ke arah vertikal layar
    let ell = vec2<f32>(0.6, 1.8) * rad * asp;
    let lod = max(log2(rad * dims.y * 0.8), 0.0);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 24; i++) {
        c += textureSampleLevel(mirror_tex, mirror_sam, uv + vogel(i, 24.0) * ell, lod).rgb;
    }
    return c / 24.0;
}
// penumbra melebar menjauhi benda (PCSS); dipakai gaya nyata
fn bayang_lunak(world: vec3<f32>, n: vec3<f32>, i: i32) -> f32 {
    let p2 = g.shadow_p2[i];
    let clip0 = g.shadow_vp2[i] * vec4<f32>(world, 1.0);
    if clip0.w <= 0.0 { return 1.0; }
    let clip = g.shadow_vp2[i] * vec4<f32>(world + n * p2.x * clip0.w, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 { return 1.0; }
    let dims = vec2<f32>(textureDimensions(shadow_tex2));
    let near = p2.z;
    let far = p2.w;
    var dekat = 0.0;
    var nb = 0.0;
    for (var k = 0; k < 10; k++) {
        let q = clamp(uv + vogel(k, 10.0) * p2.y / clip.w * 1.5, vec2<f32>(0.0), vec2<f32>(0.9999));
        let z = textureLoad(shadow_tex2, vec2<i32>(q * dims), i, 0);
        let l = near * far / (far - z * (far - near));
        if l < clip.w * 0.995 { dekat += l; nb += 1.0; }
    }
    if nb < 0.5 { return 1.0; }
    let l = dekat / nb;
    let rad = clamp(p2.y / clip.w * (clip.w - l) / l, 1.2 / dims.x, 0.06);
    var sum = 0.0;
    for (var k = 0; k < 24; k++) {
        sum += textureSampleCompareLevel(shadow_tex2, shadow_sam, uv + vogel(k, 24.0) * rad, i, ndc.z - 0.00002);
    }
    return sum / 24.0;
}
// pantulan antar-benda: ikuti sinar pantul di gambar pendahuluan. a = keyakinan
fn pantul_layar(p: vec3<f32>, n: vec3<f32>, r: vec3<f32>, view_depth: f32, rough: f32) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(pra_tex));
    let skala = g.warna_potong.w;
    var t0 = 0.0;
    var t = max(0.004 * view_depth, 0.002 * skala);
    let asal = p + n * 0.0015 * view_depth;
    for (var k = 0; k < 28; k++) {
        let c = g.view_proj * vec4<f32>(asal + r * t, 1.0);
        if c.w <= 0.0 { break; }
        let uv = vec2<f32>(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5);
        if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) { break; }
        let d = textureLoad(pra_tex, vec2<i32>(uv * dims), 0).a;
        if c.w > d && c.w - d < (t - t0) * 1.6 + 0.01 * skala {
            var a = t0;
            var b = t;
            var h = uv;
            for (var j = 0; j < 5; j++) {
                let m = 0.5 * (a + b);
                let q = g.view_proj * vec4<f32>(asal + r * m, 1.0);
                h = vec2<f32>(q.x / q.w * 0.5 + 0.5, 0.5 - q.y / q.w * 0.5);
                if q.w > textureLoad(pra_tex, vec2<i32>(h * dims), 0).a { b = m; } else { a = m; }
            }
            let tepi = min(min(h.x, 1.0 - h.x), min(h.y, 1.0 - h.y));
            let lebar = rough * rough * b / max(view_depth, 0.01) / (2.0 * g.cam_up.w) * dims.y * 1.6;
            let warna = textureSampleLevel(pra_tex, mirror_sam, h, clamp(log2(max(lebar, 1.0)), 0.0, 5.0)).rgb;
            return vec4<f32>(warna, smoothstep(0.0, 0.08, tepi) * smoothstep(0.75, 0.45, rough));
        }
        t0 = t;
        t = t * 1.28 + 0.002 * skala;
        if t > 4.0 * skala { break; }
    }
    return vec4<f32>(0.0);
}
// cahaya yang memantul dari benda di dekatnya, sudah dihaluskan. a = bagian langit yang tertutup
fn cahaya_pantul(view_depth: f32, px: vec2<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(gi_tex));
    let p = px * dims / g.potong2.xy - 0.5;
    let b = floor(p);
    let f = p - b;
    var s = vec4<f32>(0.0);
    var w = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let q = vec2<i32>(clamp(b + o, vec2<f32>(0.0), dims - 1.0));
        let bl = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        let k = (bl + 0.02) * max(0.002, 1.0 - abs(textureLoad(pra_tex, q, 0).a - view_depth) / (0.03 * view_depth));
        s += textureLoad(gi_tex, q, 0) * k;
        w += k;
    }
    return s / w;
}
fn shadow_atten(world: vec3<f32>) -> f32 {
    if g.shadow_params.x < 0.5 { return 1.0; }
    let clip = g.shadow_vp * vec4<f32>(world, 1.0);
    if clip.w <= 0.0 { return 1.0; }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z > 1.0 { return 1.0; }
    let dims = vec2<f32>(textureDimensions(shadow_tex));
    let texel = 1.0 / dims;
    let depth = ndc.z - g.shadow_params.y;
    // lingkaran luar + tengah dulu: kalau semuanya terang atau semuanya gelap, tidak ada tepi bayangan di sini
    var sum = textureSampleCompareLevel(shadow_tex, shadow_sam, uv, depth);
    for (var i = 11; i < 16; i++) {
        sum += textureSampleCompareLevel(shadow_tex, shadow_sam, uv + vogel(i, 16.0) * g.shadow_params.w * texel, depth);
    }
    if sum < 0.001 { return 0.0; }
    if sum > 5.999 { return 1.0; }
    sum = 0.0;
    for (var i = 0; i < 16; i++) {
        sum += textureSampleCompareLevel(shadow_tex, shadow_sam, uv + vogel(i, 16.0) * g.shadow_params.w * texel, depth);
    }
    return sum / 16.0;
}

@fragment
fn fs_main(in: VSOut) -> @location(0) vec4<f32> {
    if terpotong(in.world) { discard; }
    let role = obj.misc.w;
    let mirror = g.shadow_params.z > 0.5;
    let pra = g.shadow_params.z > 1.5;
    let nyata = NYATA;
    let face_n = cross(dpdx(in.world), dpdy(in.world));
    var base = obj.base.rgb;
    var alpha = obj.base.a;
    if obj.misc.y > 0.5 {
        // UV three.js: v=0 di bawah gambar; wgpu: v=0 di atas
        let uv = in.uv * obj.tex_fog.xy;
        let t = textureSample(map_tex, map_sam, vec2<f32>(uv.x, 1.0 - uv.y));
        if role > 2.5 && role < 3.5 {
            return vec4<f32>(0.0, 0.0, 0.0, t.a * alpha);
        }
        if obj.misc.y > 1.5 && t.a < 0.5 { discard; }
        if obj.misc.z > 1.5 { alpha = alpha * t.a; }
        base = base * t.rgb;
    }
    if obj.misc.z > 1.5 { base = base * in.col; } else if obj.misc.z > 0.5 { base = in.col; }
    var mr = vec2<f32>(1.0);
    var nt = vec3<f32>(0.0, 0.0, 1.0);
    if g.bg_color.w > 0.5 || nyata { mr = textureSample(mr_tex, map_sam, vec2<f32>(in.uv.x, 1.0 - in.uv.y)).gb; }
    if obj.fog_range.w > 0.5 { nt = textureSample(normal_tex, map_sam, vec2<f32>(in.uv.x, 1.0 - in.uv.y)).xyz * 2.0 - 1.0; }
    var rough = clamp(obj.params.x * mr.x, 0.04, 1.0);
    var metal = clamp(obj.params.y * mr.y, 0.0, 1.0);
    var cc = obj.params.z;
    let ccr = clamp(obj.params.w, 0.04, 1.0);
    if role > 0.5 && role < 1.5 {
        let lp = in.local;
        let eg = (lp.x - g.exposure_env.z) + 0.05 * sin(lp.y * 9.0 + lp.z * 5.0) + 0.03 * sin(lp.y * 23.0 - lp.z * 11.0);
        let gg = smoothstep(-0.05, 0.05, eg);
        base = mix(vec3<f32>(0.115, 0.122, 0.130), base, gg);
        rough = mix(0.62, rough, gg);
        metal = metal * gg;
        cc = cc * gg;
    }
    if role > 1.5 && role < 2.5 {
        base = vec3<f32>(0.12, 0.13, 0.14);
        alpha = alpha * 0.55;
    }
    var fog_f = select(0.0, smoothstep(obj.fog_color.w, obj.fog_range.x, in.view_depth), obj.tex_fog.z > 0.5);
    if nyata && role > 3.5 && role < 4.5 { fog_f = smoothstep(0.22, 0.85, length(in.world.xz - obj.model[3].xz) / length(obj.model[0].xyz)); }
    if obj.misc.x > 0.5 {
        let c = mix(base, obj.fog_color.rgb, fog_f);
        if mirror { return vec4<f32>(min(c, vec3<f32>(20.0)), select(max(in.world.y - g.atur.w, 0.0), in.view_depth, pra)); }
        return vec4<f32>(finalize(c), alpha);
    }
    var eye = g.cam_pos.xyz;
    if mirror && !pra { eye.y = 2.0 * g.atur.w - eye.y; }
    let V = normalize(eye - in.world);
    var N = normalize(in.normal);
    // sisi belakang permukaan (material dua sisi): balik normal supaya tidak hitam
    let fn_v = select(-face_n, face_n, dot(face_n, V) > 0.0);
    if dot(N, fn_v) < 0.0 { N = -N; }
    if obj.fog_range.w > 0.5 {
        let T = normalize(in.tan.xyz - N * dot(N, in.tan.xyz));
        let B = cross(normalize(in.normal), T) * in.tan.w;
        N = normalize(T * nt.x + B * nt.y + N * nt.z);
    }
    if obj.normal_mat[3].z > 0.5 && dot(in.normal, fn_v) < 0.0 {
        let c = g.warna_potong.rgb * (0.75 + 0.25 * abs(dot(g.potong.xyz, V)));
        if mirror { return vec4<f32>(c, select(max(in.world.y - g.atur.w, 0.0), in.view_depth, pra)); }
        return vec4<f32>(finalize(c), alpha);
    }
    let ndv = clamp(dot(N, V), 0.001, 1.0);
    let F0 = mix(vec3<f32>(0.04), base, metal);
    var lo = obj.emissive.rgb * obj.emissive.w;
    if nyata || g.bg_color.w > 0.5 { lo *= textureSample(emis_tex, map_sam, vec2<f32>(in.uv.x, 1.0 - in.uv.y)).rgb; }
    var gi = vec4<f32>(0.0);
    if nyata && !mirror && g.atur.z > 0.0 { gi = cahaya_pantul(in.view_depth, in.clip.xy) * g.atur.z; }
    let buka = 1.0 - min(gi.a, 0.75);
    let envi = obj.tex_fog.w * g.exposure_env.y;
    let kaca = select(0.0, obj.normal_mat[3].x, nyata);
    lo += base * (1.0 - metal) * (1.0 - kaca) * (sample_irradiance(N) * envi * buka + gi.rgb);
    let R = reflect(-V, N);
    let ab = env_brdf(ndv, rough);
    let coat_ab = env_brdf(ndv, ccr);
    if role > 3.5 && role < 4.5 {
        // lantai poles: yang terpantul adalah isi ruangan, bukan environment di balik dinding
        let coat_r = sample_mirror(in.world, in.view_depth, ccr);
        let base_r = sample_mirror(in.world, in.view_depth, rough);
        lo += base_r * (F0 * ab.x + ab.y) + coat_r * (0.053 * coat_ab.x + coat_ab.y) * cc;
    } else {
        var spek = sample_env_spec(R, rough) * envi;
        var lapis = vec3<f32>(0.0);
        if cc > 0.001 { lapis = sample_env_spec(R, ccr) * envi; }
        if nyata && !mirror {
            // permukaan yang tertutup benda lain tidak memantulkan studio sepenuhnya
            spek = mix(spek, gi.rgb, min(gi.a, 0.8) * smoothstep(0.15, 0.6, rough));
            let kr = select(rough, min(rough, ccr), cc > 0.3 && metal < 0.5);
            if g.atur.y > 0.0 && kr < 0.75 {
                let s = pantul_layar(in.world, N, R, in.view_depth, kr);
                let a = s.a * g.atur.y;
                if cc > 0.3 && metal < 0.5 { lapis = mix(lapis, s.rgb, a); spek = mix(spek, s.rgb, a * 0.6); } else { spek = mix(spek, s.rgb, a); lapis = mix(lapis, s.rgb, a); }
            }
        }
        lo += spek * (F0 * ab.x + ab.y);
        if cc > 0.001 {
            let fc = (0.04 * coat_ab.x + coat_ab.y) * cc;
            lo = lo * (1.0 - fc) + lapis * fc;
        }
    }
    let kilau = select(1.0, 0.0, nyata && role > 3.5 && role < 4.5); // lampu tidak meninggalkan bercak putih di lantai
    for (var i = 0u; i < 16u; i++) {
        let inten = g.light_pos[i].w;
        if inten <= 0.0 { break; } // hanya lampu aktif yang dikirim, berurutan
        let ltype = g.light_misc[i].w;
        var L: vec3<f32>;
        var att = inten;
        if ltype < 0.5 {
            L = -g.light_dir[i].xyz;
        } else {
            let to_l = g.light_pos[i].xyz - in.world;
            let d = length(to_l);
            L = to_l / max(d, 1e-5);
            att = inten / max(d * d, 1e-6);
            if ltype > 0.5 && ltype < 1.5 {
                let cos_t = dot(normalize(in.world - g.light_pos[i].xyz), g.light_dir[i].xyz);
                att = att * smoothstep(g.light_dir[i].w, g.light_misc[i].x, cos_t);
            }
        }
        let ndl = dot(N, L);
        if ndl <= 0.0 { continue; }
        if att <= 0.0 { continue; }
        let radiance = g.light_color[i].rgb * att;
        var shadow = 1.0;
        if g.light_misc[i].y > 1.5 {
            shadow = bayang_lunak(in.world, N, i32(g.light_misc[i].y) - 2);
        } else if g.light_misc[i].y > 0.5 { shadow = shadow_atten(in.world + N * g.cam_pos.w); }
        if shadow <= 0.0 { continue; }
        let H = normalize(L + V);
        let ndh = max(dot(N, H), 0.0);
        let hdv = max(dot(H, V), 0.0);
        let F = fresnel(hdv, F0);
        var spec = dist_ggx(ndh, rough) * geo_smith(ndv, ndl, rough) * F / max(4.0 * ndv * ndl, 1e-4);
        let kd = (vec3<f32>(1.0) - F) * (1.0 - metal) * (1.0 - kaca);
        if cc > 0.001 {
            let Fc = fresnel(hdv, vec3<f32>(0.04));
            spec += dist_ggx(ndh, ccr) * geo_smith(ndv, ndl, ccr) * Fc / max(4.0 * ndv * ndl, 1e-4) * cc;
        }
        lo += (kd * base / 3.1415927 + spec * g.light_misc[i].z * kilau) * radiance * ndl * shadow;
    }
    if g.bg_color.w > 0.5 && obj.pad.x > 0.5 {
        // cahaya tepi tipis untuk tokoh bertulang, dari belakang atas berlawanan dengan matahari
        let s = -g.light_dir[0].xyz;
        let l = normalize(vec3<f32>(-s.x, 0.85 * length(s.xz), -s.z));
        lo += g.light_color[0].rgb * pow(1.0 - ndv, 2.4) * smoothstep(-0.15, 0.55, dot(N, l)) * (vec3<f32>(0.16) + 0.95 * base);
    }
    if obj.normal_mat[3].x > 0.01 && nyata && !mirror {
        // kaca: benda di belakangnya terlihat bergeser sesuai indeks bias
        let k = obj.normal_mat[3].x;
        let q = g.view_proj * vec4<f32>(in.world, 1.0);
        let nv = vec2<f32>(dot(N, g.cam_right.xyz), -dot(N, g.cam_up.xyz));
        let tebal = (1.0 - 1.0 / max(obj.normal_mat[3].y, 1.0)) * 0.22 * g.warna_potong.w / (in.view_depth * g.cam_up.w);
        let asp = vec2<f32>(g.cam_up.w / g.cam_right.w, 1.0);
        let uv = clamp(vec2<f32>(q.x / q.w * 0.5 + 0.5, 0.5 - q.y / q.w * 0.5) - nv * tebal * asp, vec2<f32>(0.001), vec2<f32>(0.999));
        var blk = textureSampleLevel(pra_tex, mirror_sam, uv, rough * 6.0);
        if g.exposure_env.w < 0.5 && textureSampleLevel(pra_tex, mirror_sam, uv, 0.0).a > 200.0 {
            let d1 = refract(-V, N, 1.0 / max(obj.normal_mat[3].y, 1.001));
            blk = vec4<f32>(sample_env_spec(normalize(d1 - N * 0.35), rough) * 0.75, 1.0);
        }
        let fr = 0.04 + 0.96 * pow(1.0 - ndv, 5.0);
        let c = blk.rgb * base * (1.0 - fr) * k + lo;
        return vec4<f32>(finalize(c), 1.0);
    }
    var pudar = obj.fog_color.rgb;
    if nyata && role > 3.5 && role < 4.5 && g.exposure_env.w > 0.5 { pudar = textureSampleLevel(env_vis_tex, env_sam, equirect_uv(-V), 0.0).rgb; }
    let c = mix(lo, pudar, fog_f);
    if mirror { return vec4<f32>(min(c, vec3<f32>(20.0)), select(max(in.world.y - g.atur.w, 0.0), in.view_depth, pra)); }
    return vec4<f32>(finalize(c), alpha);
}

@fragment
fn fs_kosong() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }

struct BGOut { @builtin(position) clip: vec4<f32>, @location(0) ndc: vec2<f32> }
@vertex
fn vs_bg(@builtin(vertex_index) vi: u32) -> BGOut {
    var o: BGOut;
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    o.clip = vec4<f32>(p[vi], 1.0, 1.0);
    o.ndc = p[vi];
    return o;
}
@fragment
fn fs_bg(in: BGOut) -> @location(0) vec4<f32> {
    let dir = normalize(g.cam_fwd.xyz + g.cam_right.xyz * in.ndc.x * g.cam_right.w + g.cam_up.xyz * in.ndc.y * g.cam_up.w);
    var c: vec3<f32>;
    if g.exposure_env.w < 0.5 {
        c = g.bg_color.rgb;
    } else {
        c = textureSampleLevel(env_vis_tex, env_sam, equirect_uv(dir), 0.0).rgb;
    }
    if g.shadow_params.z > 1.5 { return vec4<f32>(c, 900.0); }
    return vec4<f32>(finalize(c), 1.0);
}
"#
);

const SHADOW_WGSL: &str = concat!(
    r#"
"#,
    r#"
struct VSIn {
    @location(0) pos: vec3<f32>,
}
@vertex
fn vs_shadow(in: VSIn, @builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let p = vec4<f32>(pose_pos(in.pos, vi), 1.0);
    if obj.pad.x > 0.5 { return g.shadow_vp * pose_mat(vi) * p; }
    return g.shadow_vp * obj.model * p;
}
struct SPot { @builtin(position) clip: vec4<f32>, @location(0) w: vec3<f32> }
@vertex
fn vs_shadow_p(in: VSIn, @builtin(vertex_index) vi: u32) -> SPot {
    var m = obj.model;
    if obj.pad.x > 0.5 { m = pose_mat(vi); }
    let w = m * vec4<f32>(pose_pos(in.pos, vi), 1.0);
    var o: SPot;
    o.w = w.xyz;
    o.clip = g.shadow_vp * w;
    return o;
}
@fragment
fn fs_shadow_p(in: SPot) { if terpotong(in.w) { discard; } }
"#
);

const SPARK_WGSL: &str = concat!(
    r#"
"#,
    r#"
struct VSIn {
    @location(0) pos: vec3<f32>,
    @location(1) col: vec3<f32>,
}
struct VSOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) col: vec3<f32>,
}
@vertex
fn vs_spark(in: VSIn) -> VSOut {
    var o: VSOut;
    o.clip = g.view_proj * vec4<f32>(in.pos, 1.0);
    o.col = in.col;
    return o;
}
"#
);

const FS_SPARK: &str = r#"
@fragment
fn fs_spark(in: VSOut) -> @location(0) vec4<f32> {
    return vec4<f32>(finalize(in.col), 1.0);
}
"#;

const MIST_WGSL: &str = concat!(
    r#"
"#,
    r#"
struct VSIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
}
struct VSOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
}
@vertex
fn vs_mist(in: VSIn) -> VSOut {
    var o: VSOut;
    o.clip = g.view_proj * vec4<f32>(in.pos, 1.0);
    o.uv = in.uv;
    o.alpha = in.alpha;
    return o;
}
fn mist_ramp(d: f32) -> f32 {
    if d < 0.2 { return mix(0.55, 0.18, d / 0.2); }
    if d < 0.5 { return mix(0.18, 0.0, (d - 0.2) / 0.3); }
    return 0.0;
}
@fragment
fn fs_mist(in: VSOut) -> @location(0) vec4<f32> {
    let d = length(in.uv - vec2<f32>(0.5));
    let a = mist_ramp(d) * in.alpha;
    if a <= 0.001 { discard; }
    return vec4<f32>(finalize(vec3<f32>(0.0356, 0.552, 0.631)), a);
}
"#
);

const PARTIKEL_WGSL: &str = r#"
struct VSIn { @location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) warna: vec4<f32>, @location(3) jenis: f32 }
struct VSOut { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) warna: vec4<f32>, @location(2) jenis: f32, @location(3) dunia: vec3<f32> }
@vertex
fn vs_partikel(in: VSIn) -> VSOut {
    var o: VSOut;
    o.clip = g.view_proj * vec4<f32>(in.pos, 1.0);
    o.uv = in.uv; o.warna = in.warna; o.jenis = in.jenis; o.dunia = in.pos;
    return o;
}
@fragment
fn fs_partikel(in: VSOut) -> @location(0) vec4<f32> {
    let r = length(in.uv);
    var a = 0.0;
    var c = in.warna.rgb;
    if in.jenis < 0.5 {
        // kepulan: pinggir bergelombang, sisi atas lebih terang
        let h = atan2(in.uv.y, in.uv.x);
        let e = 0.86 + 0.07 * sin(h * 5.0 + in.warna.r * 40.0) + 0.05 * sin(h * 9.0 + in.warna.g * 70.0);
        a = smoothstep(e, e * 0.35, r);
        c *= 0.88 + 0.16 * in.uv.y;
    } else if in.jenis < 1.5 {
        a = pow(max(1.0 - abs(in.uv.x), 0.0), 1.2) * smoothstep(1.0, 0.55, abs(in.uv.y));
    } else {
        // daun: runcing di dua ujung, dengan tulang tengah
        let l = (1.0 - in.uv.y * in.uv.y);
        a = step(abs(in.uv.x), l);
        c *= select(1.0, 0.75, abs(in.uv.x) < 0.08);
    }
    a *= in.warna.a;
    if a < 0.004 { discard; }
    return vec4<f32>(finalize(c), a);
}
"#;

const POST_WGSL: &str = r#"
struct PostU {
    texel: vec4<f32>,
    params: vec4<f32>,
    dof: vec4<f32>,
    fade_flash: vec4<f32>,
    misc: vec4<f32>,
    pad: array<vec4<f32>, 11>,
}
@group(0) @binding(0) var<uniform> u: PostU;
@group(1) @binding(0) var src_tex: texture_2d<f32>;
@group(1) @binding(1) var src_sam: sampler;
@group(2) @binding(0) var lin_tex: texture_2d<f32>; // jarak dari kamera (meter), satu sampel
@group(3) @binding(0) var bloom_tex: texture_2d<f32>;       // glow sempit (sigma W/240)
@group(3) @binding(1) var bloom_wide_tex: texture_2d<f32>;  // glow lebar (sigma W/60)
@group(3) @binding(2) var bloom_sam: sampler;
@group(3) @binding(3) var ao_tex: texture_2d<f32>;

struct VSOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex
fn vs_post(@builtin(vertex_index) vi: u32) -> VSOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VSOut;
    o.clip = vec4<f32>(p[vi], 0.0, 1.0);
    o.uv = vec2<f32>(p[vi].x * 0.5 + 0.5, 0.5 - p[vi].y * 0.5);
    return o;
}

@fragment
fn fs_bright(in: VSOut) -> @location(0) vec4<f32> {
    // rata-rata blok 8x8 piksel (16 sampel bilinear) agar kilau kecil tidak berkedip antar frame
    var c = vec3<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let o = vec2<f32>(f32(x), f32(y)) * 2.0 - 3.0;
            c += textureSampleLevel(src_tex, src_sam, in.uv + o * u.texel.xy, 0.0).rgb;
        }
    }
    c /= 16.0;
    let b2 = c * c;
    let b4 = b2 * b2;
    return vec4<f32>(b4, 1.0);
}

// perkecil 2x (rantai mipmap pantulan lantai)
@fragment
fn fs_half(in: VSOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(src_tex, src_sam, in.uv, 0.0);
}

@fragment
fn fs_blur(in: VSOut) -> @location(0) vec4<f32> {
    let dir = vec2<f32>(u.texel.z, u.texel.w);
    let texel = u.texel.xy;
    var c = textureSample(src_tex, src_sam, in.uv).rgb * 0.227027;
    var wsum = 0.227027;
    let weights = array<f32, 4>(0.1945946, 0.1216019, 0.05405406, 0.01621622);
    for (var i = 0; i < 4; i++) {
        let off = dir * (f32(i + 1) * texel);
        let w = weights[i];
        c += textureSample(src_tex, src_sam, in.uv + off).rgb * w;
        c += textureSample(src_tex, src_sam, in.uv - off).rgb * w;
        wsum += w * 2.0;
    }
    return vec4<f32>(c / wsum, 1.0);
}

// radius circle of confusion dalam piksel (lensa f/4, sensor tinggi 24 mm)
fn coc_px(depth_m: f32) -> f32 {
    if u.dof.x <= 0.0 || depth_m <= 0.0 { return 0.0; }
    let focal = u.dof.y;
    let focus_mm = u.dof.x * 1000.0;
    let d_mm = depth_m * 1000.0;
    let coc_mm = focal * (focal / 4.0) * abs(d_mm - focus_mm) / (d_mm * max(focus_mm - focal, 1.0));
    return clamp(coc_mm / 24.0 * u.dof.z * 0.5 * u.params.x, 0.0, u.misc.x);
}
fn vogel(i: i32, n: f32) -> vec2<f32> {
    let a = f32(i) * 2.3999632;
    return vec2<f32>(cos(a), sin(a)) * sqrt((f32(i) + 0.5) / n);
}
fn jarak(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(lin_tex));
    return textureLoad(lin_tex, vec2<i32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(0.99999)) * dims), 0).x;
}

// bayangan halus di celah dan titik sentuh, dihitung dari kedalaman.
// u.misc.zw = tan setengah sudut pandang (x, y)
fn view_pos(uv0: vec2<f32>) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(lin_tex));
    let uv = (floor(clamp(uv0, vec2<f32>(0.0), vec2<f32>(0.99999)) * dims) + 0.5) / dims;
    let q = jarak(uv);
    return vec3<f32>((uv.x * 2.0 - 1.0) * u.misc.z * q, (1.0 - uv.y * 2.0) * u.misc.w * q, -q);
}
fn celah(p: vec3<f32>, n: vec3<f32>, uv: vec2<f32>, r: f32, a: f32) -> f32 {
    let rs = min(r / (-p.z * u.misc.w) * 0.5, 0.22);
    var s = 0.0;
    for (var i = 0; i < 18; i++) {
        let h = f32(i) * 2.3999632 + a;
        let o = vec2<f32>(cos(h) * u.misc.w / u.misc.z, sin(h)) * rs * sqrt((f32(i) + 0.5) / 18.0);
        let v = view_pos(uv + o) - p;
        let l = length(v);
        s += max(0.0, dot(v, n) / max(l, 1e-4) - 0.12) * max(0.0, 1.0 - l * l / (r * r));
    }
    return s / 18.0;
}
@fragment
fn fs_ao(in: VSOut) -> @location(0) vec4<f32> {
    let p = view_pos(in.uv);
    if -p.z > 40.0 * max(u.pad[0].x, 1.0) { return vec4<f32>(1.0); }
    let t = u.texel.xy;
    let a = view_pos(in.uv + vec2<f32>(t.x, 0.0)) - p;
    let b = p - view_pos(in.uv - vec2<f32>(t.x, 0.0));
    let c = view_pos(in.uv - vec2<f32>(0.0, t.y)) - p;
    let d = p - view_pos(in.uv + vec2<f32>(0.0, t.y));
    let n = normalize(cross(select(b, a, abs(a.z) < abs(b.z)), select(d, c, abs(c.z) < abs(d.z))));
    let rot = 6.2831853 * fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))) + u.pad[0].w);
    // ambang: permukaan terbuka seperti pipi tidak ikut gelap
    let sk = u.pad[0].x;
    let g1 = max(0.0, 5.5 * celah(p, n, in.uv, 0.05 * sk, rot) - 0.17);
    let g2 = max(0.0, 6.5 * celah(p, n, in.uv, 0.24 * sk, rot + 1.7) - 0.28);
    return vec4<f32>(1.0 - clamp(g1 + g2, 0.0, 1.0) * smoothstep(40.0 * max(u.pad[0].x, 1.0), 14.0 * max(u.pad[0].x, 1.0), -p.z));
}
@fragment
fn fs_ao_blur(in: VSOut) -> @location(0) vec4<f32> {
    let z0 = jarak(in.uv);
    var s = 0.0;
    var w = 0.0;
    for (var i = -4; i <= 4; i++) {
        let q = in.uv + u.texel.zw * f32(i);
        let k = exp(-f32(i * i) / 9.0) * max(0.0, 1.0 - abs(jarak(q) - z0) / (0.02 * z0 + 0.01 * u.pad[0].x));
        s += textureSampleLevel(src_tex, src_sam, q, 0.0).x * k;
        w += k;
    }
    return vec4<f32>(s / max(w, 1e-4));
}
// AO dihitung setengah resolusi; `halus` memilih texel yang jaraknya sama supaya tepi objek tetap tajam
fn ao_di(uv: vec2<f32>, halus: bool) -> f32 {
    if !halus { return textureSampleLevel(ao_tex, src_sam, uv, 0.0).x; }
    let dims = vec2<f32>(textureDimensions(ao_tex));
    let p = uv * dims - 0.5;
    let b = floor(p);
    let f = p - b;
    let z0 = jarak(uv);
    var s = 0.0;
    var w = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let q = (b + o + 0.5) / dims;
        let bl = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        let k = (bl + 0.02) * max(0.002, 1.0 - abs(jarak(q) - z0) / (0.02 * z0 + 0.01 * u.pad[0].x));
        s += textureSampleLevel(ao_tex, src_sam, q, 0.0).x * k;
        w += k;
    }
    return s / w;
}
fn warna(uv: vec2<f32>, halus: bool) -> vec3<f32> {
    var c = textureSampleLevel(src_tex, src_sam, uv, 0.0).rgb;
    if u.params.w > 0.5 {
        // gambar sudah sRGB; gelapkan di ruang itu dengan rona hangat, tidak pernah hitam
        c *= mix(mix(vec3<f32>(0.66, 0.57, 0.60), vec3<f32>(0.72), u.pad[0].y), vec3<f32>(1.0), ao_di(uv, halus));
    }
    return c;
}

// RGB -> NV12 BT.709 (rentang TV) di GPU: data ke CPU dan ffmpeg jadi 3 MB, bukan 8 MB per gambar
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
@fragment
fn fs_y(in: VSOut) -> @location(0) vec4<f32> {
    return vec4<f32>((16.0 + 219.0 * luma(textureLoad(src_tex, vec2<i32>(in.clip.xy), 0).rgb)) / 255.0);
}
@fragment
fn fs_uv(in: VSOut) -> @location(0) vec4<f32> {
    // posisi kroma H.264: sejajar kolom genap, di antara dua baris
    let dims = vec2<f32>(textureDimensions(src_tex));
    let p = floor(in.clip.xy) * 2.0;
    let c = 0.5 * (textureSampleLevel(src_tex, src_sam, (p + vec2<f32>(0.0, 1.0)) / dims, 0.0).rgb
        + textureSampleLevel(src_tex, src_sam, (p + vec2<f32>(1.0, 1.0)) / dims, 0.0).rgb);
    let y = luma(c);
    return vec4<f32>(128.0 + 224.0 * (c.b - y) / 1.8556, 128.0 + 224.0 * (c.r - y) / 1.5748, 0.0, 0.0) / 255.0;
}

@fragment
fn fs_composite(in: VSOut) -> @location(0) vec4<f32> {
    var col: vec3<f32>;
    if u.dof.w > 0.5 {
        let d_c = jarak(in.uv);
        let coc_c = coc_px(d_c);
        // radius cari: CoC piksel ini, atau CoC objek kabur di depannya yang melebar sampai ke sini
        var rad = coc_c;
        for (var i = 0; i < 24; i++) {
            let o = vogel(i, 24.0) * u.misc.x;
            let ct = coc_px(jarak(in.uv + o * u.texel.xy));
            if ct + 1.0 >= length(o) { rad = max(rad, ct); }
        }
        var sum = warna(in.uv, true);
        var wsum = 1.0;
        if rad > 0.6 {
            // kabur kecil tidak butuh sampel sebanyak kabur besar
            let n = i32(clamp(rad * rad * 2.5, 10.0, 56.0));
            for (var i = 0; i < n; i++) {
                let o = vogel(i, f32(n)) * rad;
                let tuv = in.uv + o * u.texel.xy;
                let d_t = jarak(tuv);
                var ct = coc_px(d_t);
                if d_t > d_c { ct = min(ct, coc_c); } // latar tidak bocor ke objek tajam di depannya
                let w = clamp(ct - length(o) + 1.0, 0.0, 1.0);
                sum += warna(tuv, false) * w;
                wsum += w;
            }
        }
        col = sum / wsum;
    } else {
        col = warna(in.uv, true);
    }
    if u.params.z > 0.5 {
        let b = textureSample(bloom_tex, bloom_sam, in.uv).rgb;
        let bw = textureSample(bloom_wide_tex, bloom_sam, in.uv).rgb;
        col = vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - b * 0.5) * (vec3<f32>(1.0) - bw * 0.42);
    }
    if u.params.y > 0.5 {
        let dv = (in.uv - vec2<f32>(0.5)) * vec2<f32>(u.misc.y, 1.0);
        let f = clamp((length(dv) - 0.45) / (0.62 * u.misc.y - 0.45), 0.0, 1.0) * 0.42;
        col *= (1.0 - f);
    }
    col = mix(col, vec3<f32>(0.0), clamp(u.fade_flash.x, 0.0, 1.0));
    col = mix(col, vec3<f32>(1.0, 0.886, 0.745), clamp(u.fade_flash.y, 0.0, 1.0) * 0.9);
    return vec4<f32>(col, 1.0);
}
"#;

const LIN_WGSL: &str = r#"
struct PostU { texel: vec4<f32>, params: vec4<f32>, dof: vec4<f32>, fade_flash: vec4<f32>, misc: vec4<f32>, pad: array<vec4<f32>, 11> }
@group(0) @binding(0) var<uniform> u: PostU;
@group(1) @binding(0) var depth_tex: texture_depth_multisampled_2d;
@vertex
fn vs_lin(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[vi], 0.0, 1.0);
}
@fragment
fn fs_lin(@builtin(position) c: vec4<f32>) -> @location(0) vec4<f32> {
    let z = textureLoad(depth_tex, vec2<i32>(c.xy), 0);
    let near = u.fade_flash.z;
    let far = u.fade_flash.w;
    return vec4<f32>(near * far / max(far - z * (far - near), 1e-5));
}
"#;

// blur gerak: beberapa saat dalam satu gambar dirata-rata di ruang linear
const AKUM_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var sam: sampler;
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[vi], 0.0, 1.0);
}
@fragment
fn fs_tambah(@builtin(position) c: vec4<f32>) -> @location(0) vec4<f32> {
    let v = textureLoad(tex, vec2<i32>(c.xy), 0).rgb;
    return vec4<f32>(select(pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v / 12.92, v <= vec3<f32>(0.04045)), 1.0);
}
@fragment
fn fs_tutup(@builtin(position) c: vec4<f32>) -> @location(0) vec4<f32> {
    let v = textureLoad(tex, vec2<i32>(c.xy), 0).rgb;
    return vec4<f32>(select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308)), 1.0);
}
"#;

// cahaya pantul satu kali, dihitung setengah resolusi dari gambar pendahuluan
const GI_WGSL: &str = r#"
struct PostU { texel: vec4<f32>, params: vec4<f32>, dof: vec4<f32>, fade_flash: vec4<f32>, misc: vec4<f32>, pad: array<vec4<f32>, 11> }
@group(0) @binding(0) var<uniform> u: PostU;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var sam: sampler;
@group(2) @binding(0) var pra: texture_2d<f32>;
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[vi], 0.0, 1.0);
}
fn titik(q: vec2<i32>) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(pra));
    let c = clamp(q, vec2<i32>(0), vec2<i32>(dims) - 1);
    let uv = (vec2<f32>(c) + 0.5) / dims;
    let d = textureLoad(pra, c, 0).a;
    return vec3<f32>((uv.x * 2.0 - 1.0) * u.misc.z * d, (1.0 - uv.y * 2.0) * u.misc.w * d, -d);
}
@fragment
fn fs_gi(@builtin(position) c: vec4<f32>) -> @location(0) vec4<f32> {
    let q = vec2<i32>(c.xy);
    let p = titik(q);
    if -p.z > 800.0 { return vec4<f32>(0.0); }
    let a = titik(q + vec2<i32>(1, 0)) - p;
    let b = p - titik(q - vec2<i32>(1, 0));
    let e = titik(q - vec2<i32>(0, 1)) - p;
    let d = p - titik(q + vec2<i32>(0, 1));
    let n = normalize(cross(select(b, a, abs(a.z) < abs(b.z)), select(d, e, abs(e.z) < abs(d.z))));
    let dims = vec2<f32>(textureDimensions(pra));
    let jangkau = 0.35 * u.pad[0].z;
    let rs = min(jangkau / (-p.z * u.misc.w) * 0.5, 0.3) * dims.y;
    let putar = 6.2831853 * fract(52.9829189 * fract(dot(c.xy, vec2<f32>(0.06711056, 0.00583715))) + u.pad[0].w);
    var s = vec4<f32>(0.0);
    for (var k = 0; k < 18; k++) {
        let h = f32(k) * 2.3999632 + putar;
        let o = vec2<i32>(c.xy + vec2<f32>(cos(h), sin(h)) * rs * sqrt((f32(k) + 0.5) / 18.0));
        if any(o < vec2<i32>(0)) || any(o >= vec2<i32>(dims)) { continue; }
        let v = titik(o) - p;
        let l = length(v);
        if l > jangkau { continue; }
        let w = max(dot(n, v) / max(l, 1e-5) - 0.05, 0.0) * (1.0 - l * l / (jangkau * jangkau));
        if w > 0.0 { s += vec4<f32>(min(textureSampleLevel(tex, sam, (vec2<f32>(o) + 0.5) / dims, 2.0).rgb, vec3<f32>(4.0)), 1.0) * w; }
    }
    return s * (2.2 / 18.0);
}
@fragment
fn fs_halus(@builtin(position) c: vec4<f32>) -> @location(0) vec4<f32> {
    let q = vec2<i32>(c.xy);
    let z = textureLoad(pra, q, 0).a;
    let arah = vec2<i32>(u.texel.zw);
    var s = vec4<f32>(0.0);
    var w = 0.0;
    for (var i = -4; i <= 4; i++) {
        let o = q + arah * i * 2;
        let k = exp(-f32(i * i) / 7.0) * max(0.0, 1.0 - abs(textureLoad(pra, clamp(o, vec2<i32>(0), vec2<i32>(textureDimensions(pra)) - 1), 0).a - z) / (0.025 * z));
        if k > 0.0 { s += textureLoad(tex, clamp(o, vec2<i32>(0), vec2<i32>(textureDimensions(pra)) - 1), 0) * k; w += k; }
    }
    return s / max(w, 1e-4);
}
"#;

// caption: satu persegi bertekstur premultiplied, dengan fade/flash yang sama seperti gambarnya
const TEKS_WGSL: &str = r#"
struct TeksU { kotak: vec4<f32>, atur: vec4<f32>, garis: vec4<f32> }
// kotak = (x0, y0, x1, y1) NDC; atur = (opasitas, fade, flash, tebal). tebal > 0: garis dari titik 0 ke titik 1,
// garis = (tebal x, tebal y dalam NDC, 1 = bulat, -)
@group(0) @binding(0) var<uniform> u: TeksU;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var sam: sampler;
struct VO { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex
fn vs_teks(@builtin(vertex_index) vi: u32) -> VO {
    let q = vec2<f32>(f32(vi & 1u), f32(vi >> 1u));
    var o: VO;
    o.uv = q;
    o.clip = vec4<f32>(mix(u.kotak.x, u.kotak.z, q.x), mix(u.kotak.y, u.kotak.w, q.y), 0.0, 1.0);
    if u.atur.w > 0.0 {
        let px = u.garis.xy; // satu piksel dalam NDC
        let d = (u.kotak.zw - u.kotak.xy) / px;
        let l = max(length(d), 1e-3);
        let n = vec2<f32>(-d.y, d.x) / l;
        let t = d / l;
        let lebar = u.atur.w * 0.5 + 1.0;
        let p = u.kotak.xy + (t * mix(-lebar, l + lebar, q.x) + n * mix(-lebar, lebar, q.y)) * px;
        o.clip = vec4<f32>(p, 0.0, 1.0);
        o.uv = vec2<f32>(mix(-lebar, l + lebar, q.x), mix(-lebar, lebar, q.y));
    }
    return o;
}
@fragment
fn fs_teks(in: VO) -> @location(0) vec4<f32> {
    var s = textureSampleLevel(tex, sam, in.uv, 0.0) * u.atur.x;
    if u.atur.w > 0.0 {
        // tepi halus satu piksel; ujung garis membulat
        let l = u.garis.z;
        let d = length(vec2<f32>(in.uv.x - clamp(in.uv.x, 0.0, l), in.uv.y));
        s = vec4<f32>(textureSampleLevel(tex, sam, vec2<f32>(0.5), 0.0)) * clamp(u.atur.w * 0.5 + 0.5 - d, 0.0, 1.0) * u.atur.x;
    }
    let f = u.atur.z * 0.9;
    return vec4<f32>(s.rgb * (1.0 - u.atur.y) * (1.0 - f) + vec3<f32>(1.0, 0.886, 0.745) * s.a * f, s.a);
}
"#;

fn wgsl_module(device: &wgpu::Device, label: &str, code: &str) -> wgpu::ShaderModule {
    if let Err(e) = wgpu::naga::front::wgsl::parse_str(code) {
        gagal(&format!("shader {label}: {}", e.emit_to_string(code)));
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(code.into()),
    });
    let info = pollster::block_on(module.get_compilation_info());
    for msg in &info.messages {
        eprintln!("[shader {label} {:?}] {:?} {}", msg.message_type, msg.location, msg.message);
    }
    module
}

// ---------------------------------------------------------------- renderer

struct GpuGeo {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    n_idx: u32,
    kotak: (Vec3, Vec3),
    potong: Vec<Potong>, // mesh besar dibagi per petak supaya bagian di luar layar tidak digambar
}
#[derive(Clone, Copy)]
struct Potong {
    awal: u32,
    n: u32,
    kotak: (Vec3, Vec3),
}

// urutkan segitiga per petak ruang (sisi `sisi` satuan) dan catat rentang indeksnya
fn potong_ruang(verts: &[Vertex], idx: &mut Vec<u32>, sisi: f32) -> Vec<Potong> {
    let p = |i: u32| Vec3::from_array(verts[i as usize].pos);
    let mut petak: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    for t in idx.chunks_exact(3) {
        let c = (p(t[0]) + p(t[1]) + p(t[2])) / 3.0 / sisi;
        petak.entry((c.x.floor() as i32, c.z.floor() as i32)).or_default().extend_from_slice(t);
    }
    let mut petak: Vec<_> = petak.into_iter().collect();
    petak.sort_by_key(|x| x.0);
    idx.clear();
    petak
        .into_iter()
        .map(|(_, v)| {
            let kotak = v.iter().fold((Vec3::MAX, Vec3::MIN), |k, i| (k.0.min(p(*i)), k.1.max(p(*i))));
            let q = Potong { awal: idx.len() as u32, n: v.len() as u32, kotak };
            idx.extend(v);
            q
        })
        .collect()
}

// apakah kotak (ruang model) mungkin terlihat lewat matriks proyeksi mvp
fn terlihat(mvp: &Mat4, k: &(Vec3, Vec3)) -> bool {
    let mut luar = [0u8; 6];
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 > 0 { k.1.x } else { k.0.x },
            if i & 2 > 0 { k.1.y } else { k.0.y },
            if i & 4 > 0 { k.1.z } else { k.0.z },
        );
        let q = *mvp * c.extend(1.0);
        for (j, o) in [q.x < -q.w, q.x > q.w, q.y < -q.w, q.y > q.w, q.z < 0.0, q.z > q.w].into_iter().enumerate() {
            luar[j] += o as u8;
        }
    }
    luar.iter().all(|n| *n < 8)
}

// jalankan f(0..n) di semua inti CPU, hasil tetap berurutan
fn paralel<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let hasil: Vec<std::sync::Mutex<Option<T>>> = (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |x| x.get()).min(n) {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let v = f(i);
                    *hasil[i].lock().unwrap() = Some(v);
                }
            });
        }
    });
    hasil.into_iter().map(|m| m.into_inner().unwrap().unwrap()).collect()
}

struct Draw {
    obj: usize,
    awal: u32,
    n: u32,
}

struct Targets {
    msaa: wgpu::Texture,
    resolve: wgpu::Texture,
    depth: wgpu::Texture,
    mirror_msaa: wgpu::Texture,
    mirror_resolve: wgpu::Texture,
    mirror_depth: wgpu::Texture,
    mirror_mips: Vec<(wgpu::BindGroup, wgpu::TextureView)>, // (sumber level n, target level n+1)
    out: wgpu::Texture, // hasil post-processing
    ao: [(wgpu::TextureView, wgpu::BindGroup); 2],
    pra: wgpu::Texture, // adegan buram setengah resolusi (linear, jarak) untuk pantulan, cahaya pantul, dan kaca
    pra_depth: wgpu::TextureView,
    pra_mips: Vec<(wgpu::BindGroup, wgpu::TextureView)>,
    gi: [(wgpu::TextureView, wgpu::BindGroup); 2],
    bg_pra: wgpu::BindGroup,
    bg_pra_lin: wgpu::BindGroup,
    akum: wgpu::TextureView,
    bg_akum: wgpu::BindGroup,
    lin: wgpu::TextureView,
    bg_lin: wgpu::BindGroup,
    bidang: [wgpu::Texture; 2], // Y dan UV (NV12)
    bg_akhir: [wgpu::BindGroup; 2], // sumber NV12: resolve, out
    bg_scene: wgpu::BindGroup,
    bg_depth: wgpu::BindGroup,
    bg_mirror: wgpu::BindGroup,
    w: u32,
    h: u32,
}

struct PostTargets {
    a: wgpu::Texture, // glow sempit
    b: wgpu::Texture, // sementara
    c: wgpu::Texture, // glow lebar
    bg_a: wgpu::BindGroup,
    bg_b: wgpu::BindGroup,
    bg_bloom: wgpu::BindGroup,
    bw: u32,
    bh: u32,
    w: u32,
    h: u32,
}

// frame yang sudah dikirim ke GPU dan sedang disalin balik ke CPU
struct InFlight {
    f: usize,
    buf: wgpu::Buffer,
    rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    index: Option<wgpu::SubmissionIndex>,
}

// pilihan mutu: PC lemah bisa memakai "cepat"
#[derive(Clone, Copy)]
struct Mutu {
    pantul: f32,
    cahaya: f32,
    maks_blur: usize,
    min_saat: usize, // gambar yang dirata-rata walau tidak ada gerakan (tepi dan pantulan lebih halus)
}
impl Mutu {
    fn dari(n: &str) -> Mutu {
        match n {
            "fast" | "cepat" => Mutu { pantul: 0.0, cahaya: 0.0, maks_blur: 4, min_saat: 1 },
            "medium" | "sedang" => Mutu { pantul: 1.0, cahaya: 1.0, maks_blur: 8, min_saat: 1 },
            "high" | "tinggi" => Mutu { pantul: 1.0, cahaya: 1.0, maks_blur: 24, min_saat: 6 },
            x => gagal(&format!("unknown quality: {x} (fast|medium|high)")),
        }
    }
}

struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene: Scene,
    geos: Vec<GpuGeo>,
    inst_geos: HashMap<usize, GpuGeo>,
    inst_ready: bool,
    obj_uniforms: wgpu::Buffer,
    n_slots: usize, // objs + inst entries
    global_buf: wgpu::Buffer,
    global_buf_mirror: wgpu::Buffer,
    global_buf_pra: wgpu::Buffer,
    bg_global_pra: wgpu::BindGroup,
    bgl_mirror: wgpu::BindGroupLayout,
    bg_global: wgpu::BindGroup,
    bg_global_mirror: wgpu::BindGroup,
    bg_mirror_dummy: wgpu::BindGroup,
    bg_anim: wgpu::BindGroup,
    joint_buf: wgpu::Buffer,
    bobot_buf: wgpu::Buffer,
    bg_objs: Vec<wgpu::BindGroup>,
    bg_mats: Vec<wgpu::BindGroup>,
    bg_shadow: wgpu::BindGroup,
    bayang: Vec<(wgpu::Buffer, wgpu::BindGroup, wgpu::TextureView)>, // satu per lampu sorot berbayang
    pipe_shadow_potong: wgpu::RenderPipeline,
    pipe_pra: wgpu::RenderPipeline,
    pipe_bg_pra: wgpu::RenderPipeline,
    pipe_akum: [wgpu::RenderPipeline; 2],
    pipe_gi: [wgpu::RenderPipeline; 2],
    mutu: Mutu,
    blur_gerak: f32, // lama bukaan rana, bagian dari satu frame
    bg_env: [wgpu::BindGroup; 2], // 0 studio, 1 outdoor
    pipe_opaque: wgpu::RenderPipeline,
    pipe_dalam: wgpu::RenderPipeline,
    dalam_dulu: bool,
    pipe_sama: wgpu::RenderPipeline,
    pipe_transparent: wgpu::RenderPipeline,
    pipe_shadow: wgpu::RenderPipeline,
    pipe_bg: wgpu::RenderPipeline,
    pipe_spark: wgpu::RenderPipeline,
    pipe_mist: wgpu::RenderPipeline,
    pipe_partikel: wgpu::RenderPipeline,
    partikel_buf: Option<wgpu::Buffer>,
    pipe_add: wgpu::RenderPipeline,
    pipe_mirror: wgpu::RenderPipeline,
    pipe_ao: wgpu::RenderPipeline,
    pipe_lin: wgpu::RenderPipeline,
    pipe_nv12: [wgpu::RenderPipeline; 2],
    pipe_ao_blur: wgpu::RenderPipeline,
    pipe_half: wgpu::RenderPipeline,
    pipe_post_down: wgpu::RenderPipeline,
    pipe_post_blur: wgpu::RenderPipeline,
    pipe_post_composite: wgpu::RenderPipeline,
    post_buf_down: wgpu::Buffer,
    post_buf_blur_h: wgpu::Buffer,
    post_buf_blur_v: wgpu::Buffer,
    post_buf_composite: wgpu::Buffer,
    bg_post_down: wgpu::BindGroup,
    bg_post_blur_h: wgpu::BindGroup,
    bg_post_blur_v: wgpu::BindGroup,
    bg_post_composite: wgpu::BindGroup,
    post_buf_ao: [wgpu::Buffer; 2],
    bg_post_ao: [wgpu::BindGroup; 2],
    post_buf_gi: [wgpu::Buffer; 2],
    bg_post_gi: [wgpu::BindGroup; 2],
    bgl_post_tex: wgpu::BindGroupLayout,
    bgl_post_depth: wgpu::BindGroupLayout,
    bgl_bloom: wgpu::BindGroupLayout,
    bgl_lin: wgpu::BindGroupLayout,
    post_enabled: bool,
    waktu: Option<Waktu>,
    label: Option<(u32, Vec<LabelGpu>)>,
    captions: Option<(u32, Vec<CaptionGpu>)>, // (tinggi output, caption siap tempel)
    takarir: Option<((usize, u32, u32), Vec<TakarirGpu>)>, // ((halaman, w, h), kata biasa lalu kata sorot)
    pipe_teks: wgpu::RenderPipeline,
    bgl_teks: wgpu::BindGroupLayout,
    nv12: bool, // keluaran untuk video; kalau tidak, RGBA untuk PNG
    staging_pool: Vec<wgpu::Buffer>,
    post_targets: Option<PostTargets>,
    spark_buf: wgpu::Buffer,
    mist_buf: wgpu::Buffer,
    spark_offsets: Vec<u32>, // prefix sum f_spkn (len = frames+1)
    shadow_tex: wgpu::Texture,
    targets: Option<Targets>,
}

fn perspective_wgpu(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let corr = Mat4::from_cols(
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.5, 0.0),
        Vec4::new(0.0, 0.0, 0.5, 1.0),
    );
    corr * glam::camera::rh::proj::opengl::perspective(fovy, aspect, near, far)
}
fn ortho_wgpu(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32) -> Mat4 {
    let corr = Mat4::from_cols(
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.5, 0.0),
        Vec4::new(0.0, 0.0, 0.5, 1.0),
    );
    corr * glam::camera::rh::proj::opengl::orthographic(l, r, b, t, n, f)
}

fn buf_entry(binding: u32, stages: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
fn tex_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    tex_entry_ms(binding, sample_type, false)
}
fn tex_entry_ms(binding: u32, sample_type: wgpu::TextureSampleType, multisampled: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        },
        count: None,
    }
}
fn sam_entry(binding: u32, comparison: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(if comparison {
            wgpu::SamplerBindingType::Comparison
        } else {
            wgpu::SamplerBindingType::Filtering
        }),
        count: None,
    }
}

fn tangen(pos: &[f32], nor: &[f32], uv: &[f32], idx: &[u32]) -> Vec<[f32; 4]> {
    let v3 = |a: &[f32], i: usize| Vec3::new(a[i * 3], a[i * 3 + 1], a[i * 3 + 2]);
    let n = pos.len() / 3;
    let (mut t, mut b) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
    for f in idx.chunks_exact(3) {
        let i = [f[0] as usize, f[1] as usize, f[2] as usize];
        let p = i.map(|k| v3(pos, k));
        let q = i.map(|k| glam::Vec2::new(uv[k * 2], uv[k * 2 + 1]));
        let (e1, e2, d1, d2) = (p[1] - p[0], p[2] - p[0], q[1] - q[0], q[2] - q[0]);
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() < 1e-14 {
            continue;
        }
        let (ft, fb) = ((e1 * d2.y - e2 * d1.y) * det.signum(), (e2 * d1.x - e1 * d2.x) * det.signum());
        for k in 0..3 {
            // bobot sudut, sama seperti MikkTSpace yang dipakai Blender
            let (x, y) = ((p[(k + 1) % 3] - p[k]).normalize_or_zero(), (p[(k + 2) % 3] - p[k]).normalize_or_zero());
            let w = x.dot(y).clamp(-1.0, 1.0).acos();
            t[i[k]] += ft.normalize_or_zero() * w;
            b[i[k]] += fb.normalize_or_zero() * w;
        }
    }
    (0..n)
        .map(|i| {
            let nn = v3(nor, i);
            let x = (t[i] - nn * nn.dot(t[i])).normalize_or(nn.any_orthonormal_vector());
            x.extend(if nn.cross(x).dot(b[i]) < 0.0 { -1.0 } else { 1.0 }).to_array()
        })
        .collect()
}

fn make_geo(device: &wgpu::Device, queue: &wgpu::Queue, verts: &[Vertex], idx: &[u32], potong: Vec<Potong>) -> GpuGeo {
    let kotak = verts.iter().fold((Vec3::MAX, Vec3::MIN), |k, v| (k.0.min(v.pos.into()), k.1.max(v.pos.into())));
    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("geo-v"),
        size: (verts.len() * std::mem::size_of::<Vertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&vbuf, 0, bytemuck::cast_slice(verts));
    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("geo-i"),
        size: (idx.len() * 4) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ibuf, 0, bytemuck::cast_slice(idx));
    GpuGeo {
        vbuf,
        ibuf,
        n_idx: idx.len() as u32,
        kotak,
        potong,
    }
}

// bytes_per_row harus diset sesuai format; helper di bawah menghitung dari format
fn tex_bytes_per_row(fmt: wgpu::TextureFormat, w: u32) -> u32 {
    let bpp = match fmt {
        wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Rgba8Unorm => 4,
        wgpu::TextureFormat::Rgba16Float => 8,
        _ => 4,
    };
    w * bpp
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    data: &[u8],
) -> wgpu::Texture {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tex"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(tex_bytes_per_row(format, w)),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    tex
}

// rantai mipmap; warna sRGB dirata-rata di ruang linear supaya pola halus tidak berkedip di video
fn mipmap(img: image::RgbaImage, srgb: bool) -> Vec<image::RgbaImage> {
    let lin: Vec<f32> = (0..256)
        .map(|i| {
            let c = i as f32 / 255.0;
            if !srgb { c } else if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        })
        .collect();
    let balik: Vec<u8> = (0..=4096)
        .map(|i| {
            let c = i as f32 / 4096.0;
            let v = if !srgb { c } else if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
            (v * 255.0 + 0.5) as u8
        })
        .collect();
    let mut v = vec![img];
    while v.last().unwrap().dimensions() != (1, 1) {
        let p = v.last().unwrap();
        let (w, h) = p.dimensions();
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let (px, w4) = (p.as_raw(), w as usize * 4);
        let mut out = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            let (a, b) = ((y * 2) as usize * w4, (y * 2 + 1).min(h - 1) as usize * w4);
            for x in 0..nw {
                let (l, r) = ((x * 2) as usize * 4, (x * 2 + 1).min(w - 1) as usize * 4);
                let q = [a + l, a + r, b + l, b + r];
                for c in 0..3 {
                    let s: f32 = q.iter().map(|o| lin[px[o + c] as usize]).sum();
                    out.push(balik[(s * 1024.0 + 0.5) as usize]);
                }
                out.push((q.iter().map(|o| px[o + 3] as u32).sum::<u32>() / 4) as u8);
            }
        }
        v.push(image::RgbaImage::from_raw(nw, nh, out).unwrap());
    }
    v
}

fn upload_mipped(device: &wgpu::Device, queue: &wgpu::Queue, mips: &[image::RgbaImage], srgb: bool) -> wgpu::Texture {
    let (w, h) = mips[0].dimensions();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("map"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (lvl, m) in mips.iter().enumerate() {
        let (lw, lh) = m.dimensions();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: lvl as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            m.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
    }
    tex
}

// irradiance difus 32x16: tiap texel = rata-rata environment berbobot cosinus di hemisfer normalnya
fn upload_irradiance(device: &wgpu::Device, queue: &wgpu::Queue, env: &(u32, u32, Vec<f32>)) -> wgpu::Texture {
    use std::f32::consts::PI;
    let dir = |x: u32, y: u32, w: u32, h: u32| -> (Vec3, f32) {
        // kebalikan equirect_uv() di shader
        let f = ((x as f32 + 0.5) / w as f32 - 0.5) * 2.0 * PI;
        let l = ((y as f32 + 0.5) / h as f32 - 0.5) * PI;
        (Vec3::new(-f.cos() * l.cos(), l.sin(), -f.sin() * l.cos()), l.cos())
    };
    let (ew, eh, data) = env;
    let src: Vec<(Vec3, Vec3)> = (0..ew * eh)
        .map(|i| {
            let (d, omega) = dir(i % ew, i / ew, *ew, *eh);
            let p = &data[i as usize * 4..];
            (d, Vec3::new(p[0], p[1], p[2]) * omega)
        })
        .collect();
    let norm = 2.0 * PI * PI / (ew * eh) as f32 / PI; // sudut ruang per texel / pi
    let (w, h) = (32u32, 16u32);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..w * h {
        let (n, _) = dir(i % w, i / w, w, h);
        let e: Vec3 = src.iter().map(|(d, c)| *c * d.dot(n).max(0.0)).sum::<Vec3>() * norm;
        out.extend_from_slice(&[e.x, e.y, e.z, 1.0]);
    }
    upload_texture(device, queue, w, h, wgpu::TextureFormat::Rgba16Float, &f32_rgba_to_half_bytes(&out))
}

fn load_env_rgba_f32(path: &Path, w: u32, h: u32, channels: usize, clamp: f32) -> Vec<f32> {
    let data = read_f32(path);
    let mut out: Vec<f32> = Vec::with_capacity((w * h * 4) as usize);
    let cl = |v: f32| {
        if v.is_nan() {
            0.0
        } else if v.is_infinite() {
            v.signum() * clamp
        } else {
            v.clamp(-clamp, clamp)
        }
    };
    for px in data.chunks_exact(channels) {
        out.push(cl(px[0]));
        out.push(cl(px[1]));
        out.push(cl(px[2]));
        out.push(1.0);
    }
    out
}

fn f32_rgba_to_half_bytes(data: &[f32]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len() * 2);
    for v in data {
        out.extend_from_slice(&half::f16::from_f32(*v).to_bits().to_le_bytes());
    }
    out
}

// buat tekstur RGBA16Float dengan rantai mipmap box-filter di CPU
fn upload_env_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (w, h, base): (u32, u32, Vec<f32>),
) -> (wgpu::Texture, wgpu::Texture) {
    let mut levels: Vec<(u32, u32, Vec<f32>)> = vec![(w, h, base)];
    while levels.len() < 8 {
        let (pw, ph, prev) = levels.last().unwrap();
        let (nw, nh) = ((pw / 2).max(1), (ph / 2).max(1));
        if nw == *pw && nh == *ph {
            break;
        }
        let mut next = vec![0f32; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0f32; 4];
                let mut cnt = 0f32;
                for dy in 0..2u32 {
                    for dx in 0..2u32 {
                        let sx = (x * 2 + dx).min(*pw - 1);
                        let sy = (y * 2 + dy).min(*ph - 1);
                        let i = ((sy * pw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += prev[i + c];
                        }
                        cnt += 1.0;
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    next[o + c] = acc[c] / cnt;
                }
            }
        }
        levels.push((nw, nh, next));
        if nw == 1 && nh == 1 {
            break;
        }
    }
    let n_levels = levels.len() as u32;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("env"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: n_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (lvl, (lw, lh, data)) in levels.iter().enumerate() {
        let bytes = f32_rgba_to_half_bytes(data);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: lvl as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(lw * 8),
                rows_per_image: Some(*lh),
            },
            wgpu::Extent3d { width: *lw, height: *lh, depth_or_array_layers: 1 },
        );
    }
    let small = levels.iter().find(|l| l.0 <= 128).or(levels.last()).unwrap();
    let irr = upload_irradiance(device, queue, small);
    (tex, irr)
}

// ---------------------------------------------------------------- caption

// satu baris teks: coverage 0..1 seukuran layer; (x, baseline) dalam piksel layer
fn draw_text(font: &FontRef, text: &str, px: f32, x: f32, baseline: f32, w: usize, h: usize) -> Vec<f32> {
    // ukuran font CSS = em; ab_glyph memakai tinggi ascent+descent
    let em = font.units_per_em().unwrap_or(1000.0);
    let scaled = font.as_scaled(PxScale::from(px * font.height_unscaled() / em));
    let mut cov = vec![0f32; w * h];
    let mut cursor = x;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            cursor += scaled.kern(p, id);
        }
        prev = Some(id);
        let glyph = id.with_scale_and_position(scaled.scale(), ab_glyph::point(cursor, baseline));
        if let Some(o) = font.outline_glyph(glyph) {
            let b = o.px_bounds();
            o.draw(|gx, gy, v| {
                let (ix, iy) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if ix >= 0 && iy >= 0 && (ix as usize) < w && (iy as usize) < h {
                    let c = &mut cov[iy as usize * w + ix as usize];
                    *c = (*c + v).min(1.0);
                }
            });
        }
        cursor += scaled.h_advance(id);
    }
    cov
}

fn gauss_blur(data: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as i32;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let pass = |src: &[f32], dx: i32, dy: i32| -> Vec<f32> {
        let mut dst = vec![0f32; w * h];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let mut a = 0.0;
                for (j, kv) in k.iter().enumerate() {
                    let o = j as i32 - r;
                    let (sx, sy) = (x + o * dx, y + o * dy);
                    if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                        a += src[sy as usize * w + sx as usize] * kv;
                    }
                }
                dst[y as usize * w + x as usize] = a;
            }
        }
        dst
    };
    pass(&pass(data, 1, 0), 0, 1)
}

// caption siap tempel: RGBA premultiplied (warna sRGB), pojok kiri atas (x0, y0)
struct Caption {
    start: f32,
    end: f32,
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    rgba: Vec<[f32; 4]>,
}
// waktu GPU per tahap, untuk mencari yang lambat: jalankan `bench` dengan RR_TIMING=1
struct Waktu {
    qs: wgpu::QuerySet,
    buf: wgpu::Buffer,
    baca: wgpu::Buffer,
    nama: Vec<&'static str>,
    jumlah: Vec<f64>,
    n: usize,
}
impl Waktu {
    fn new(d: &wgpu::Device) -> Option<Waktu> {
        if !d.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
            return None;
        }
        let buf = |usage| d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 256, usage, mapped_at_creation: false });
        Some(Waktu {
            qs: d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 32 }),
            buf: buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            baca: buf(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            nama: vec![],
            jumlah: vec![0.0; 32],
            n: 0,
        })
    }
}
fn tanda(w: &mut Option<Waktu>, e: &mut wgpu::CommandEncoder, nama: &'static str) {
    if let Some(w) = w {
        e.write_timestamp(&w.qs, w.nama.len() as u32);
        w.nama.push(nama);
    }
}

struct LabelGpu {
    c: Caption,
    bufs: [wgpu::Buffer; 4], // tulisan, dua ruas garis, titik
    bgs: [wgpu::BindGroup; 4],
    kanan: bool,
}
struct TakarirGpu {
    g: caption::Gambar,
    buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}
// ukuran tulisan mengikuti sisi pendek gambar; di video tegak sedikit lebih besar karena dilihat di ponsel
fn skala_teks(w: u32, h: u32) -> f32 {
    if h > w { w as f32 / 1080.0 * 1.2 } else { h as f32 / 1080.0 }
}
struct CaptionGpu {
    c: Caption,
    buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

// tulisan tiap label dan sisinya; ditentukan sekali di tengah masa tampilnya, supaya tidak meloncat
fn susun_label(sc: &Scene, w: u32, h: u32) -> Vec<(Caption, bool)> {
    let Some(k) = &sc.kartun else { return vec![] };
    let terang = k.latar.is_some_and(|c| c.iter().sum::<f32>() > 0.9);
    let fps = sc.meta.fps;
    let mut v: Vec<(Caption, bool)> = Vec::new();
    let mut urut = Vec::new(); // (y, x, label) yang letaknya otomatis
    for l in &k.label {
        let c = Caption::label(&l.teks, &l.sub, l.mulai, l.selesai.min(1e6), skala_teks(w, h), terang);
        let n = l.titik.len();
        let fm = (((l.mulai + l.selesai.min(n as f32 / fps)) * 0.5 * fps) as usize).min(n - 1);
        let (x, y) = sc.ke_layar(fm, l.titik[fm], w, h).unwrap_or((0.0, 0.0));
        if l.geser.is_none() {
            urut.push((y, x, v.len()));
        }
        v.push((c, l.geser.map_or(x >= w as f32 * 0.5, |g| g[0] >= 0.0)));
    }
    // video tegak: dari atas ke bawah bergantian kiri dan kanan, supaya tidak menumpuk di satu sisi
    if h > w {
        urut.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (n, (_, _, i)) in urut.iter().enumerate() {
            v[*i].1 = (urut[0].1 >= w as f32 * 0.5) ^ (n % 2 == 1);
        }
    }
    v
}

struct LetakLabel {
    i: usize,
    titik: (f32, f32), // bagian yang ditunjuk
    siku: (f32, f32),
    op: f32,
    x0: f32, // sudut kiri atas gambar tulisan
    y0: f32,
}
// letak semua label yang tampil pada frame f; ukuran = (lebar, tinggi, di kanan) tiap label
fn letak_label(sc: &Scene, ukuran: &[(f32, f32, bool)], f: usize, w: u32, h: u32) -> Vec<LetakLabel> {
    let Some(k) = &sc.kartun else { return vec![] };
    let t = f as f32 / sc.meta.fps;
    let s = skala_teks(w, h);
    let (tegak, sisi_pendek) = (h > w, w.min(h) as f32);
    let tepi = if tegak { w as f32 * 0.04 } else { 0.0 };
    // menyamping dari titiknya, lalu didorong supaya tidak bertumpuk
    let mut v: Vec<(usize, (f32, f32), (f32, f32), f32)> = Vec::new();
    for (i, (l, d)) in k.label.iter().zip(ukuran).enumerate() {
        let (mulai, selesai) = (l.mulai, l.selesai.min(1e6));
        let buka = smoothstep(mulai, mulai + 0.45, t);
        let op = buka * (1.0 - smoothstep(selesai - 0.3, selesai, t));
        if op <= 0.0 || t < mulai {
            continue;
        }
        let Some((x, y)) = sc.ke_layar(f, l.titik[f], w, h) else { continue };
        let [gx, gy] = l.geser.unwrap_or([if d.2 { 0.2 } else { -0.2 }, -0.2]);
        let mut b = (x + gx * sisi_pendek, y + gy * sisi_pendek);
        if tegak && l.geser.is_none() {
            // layar sempit: tulisan dijajarkan di tepi kiri dan kanan
            b.0 = if d.2 { w as f32 } else { 0.0 };
        }
        v.push((i, (x, y), b, op));
    }
    for sisi in [false, true] {
        let mut u: Vec<usize> = (0..v.len()).filter(|i| ukuran[v[*i].0].2 == sisi && (tegak || k.label[v[*i].0].geser.is_none())).collect();
        u.sort_by(|a, b| v[*a].2.1.total_cmp(&v[*b].2.1));
        for j in 1..u.len() {
            let atas = v[u[j - 1]].2.1 + ukuran[v[u[j - 1]].0].1 * 0.82;
            v[u[j]].2.1 = v[u[j]].2.1.max(atas);
        }
    }
    let pad = 12.0 * s;
    v.into_iter()
        .map(|(i, titik, b, op)| {
            let (tw, th, kanan) = ukuran[i];
            let bx = b.0.clamp(tepi + if kanan { 0.0 } else { tw }, (w as f32 - tepi - if kanan { tw } else { 0.0 }).max(tepi + if kanan { 0.0 } else { tw }));
            let by = b.1.clamp(th, h as f32 - 6.0 * s);
            LetakLabel { i, titik, siku: (bx, by), op, x0: if kanan { bx - pad * 0.4 } else { bx - tw + pad * 0.4 }, y0: by - th + pad * 0.7 }
        })
        .collect()
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let u = ((x - a) / (b - a)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

impl Caption {
    // tata letak mengikuti draw() di main.js: nomor 38px di atas judul 84px, kiri bawah, bayangan blur 18px
    fn new(nomor: &str, judul: &str, start: f32, end: f32, w: u32, h: u32) -> Caption {
        let medium = FontRef::try_from_slice(include_bytes!("../assets/BarlowCondensed-Medium.ttf")).unwrap();
        let semi = FontRef::try_from_slice(include_bytes!("../assets/BarlowCondensed-SemiBold.ttf")).unwrap();
        let k = skala_teks(w, h);
        let turun = if h > w { (h as f32 - 1080.0 * k) as i32 } else { 0 }; // tetap di bawah pada video tegak
        let pad = 40.0 * k;
        let (x0, y0) = ((94.0 * k - pad).floor(), ((1080.0 - 158.0 - 38.0) * k - pad).floor());
        let h = ((1080.0 - 84.0 + 26.0) * k + pad - y0).ceil() as usize;
        let n_ch = judul.chars().count().max(nomor.chars().count()) as f32;
        let w = (n_ch * 60.0 * k + 2.0 * pad).ceil() as usize;
        let mut rgba = vec![[0f32; 4]; w * h];
        let lines = [
            (&medium, nomor, 38.0, 96.0, 158.0, [0x5f as f32 / 255.0, 0xe0 as f32 / 255.0, 0xea as f32 / 255.0]),
            (&semi, judul, 84.0, 94.0, 84.0, [1.0, 1.0, 1.0]),
        ];
        for (font, text, px, x, bottom, col) in lines {
            let cov = draw_text(font, text, px * k, x * k - x0, (1080.0 - bottom) * k - y0, w, h);
            let shadow = gauss_blur(&cov, w, h, 9.0 * k);
            for i in 0..w * h {
                let p = &mut rgba[i];
                for (a, c) in [(shadow[i] * 0.55, [0.0; 3]), (cov[i], col)] {
                    for j in 0..3 {
                        p[j] = p[j] * (1.0 - a) + c[j] * a;
                    }
                    p[3] = p[3] * (1.0 - a) + a;
                }
            }
        }
        Caption { start, end, x0: x0 as i32, y0: y0 as i32 + turun, w, h, rgba }
    }

    // label bagian: judul tegas dengan keterangan kecil di bawahnya
    fn label(teks: &str, sub: &str, mulai: f32, selesai: f32, k: f32, gelap: bool) -> Caption {
        let medium = FontRef::try_from_slice(include_bytes!("../assets/BarlowCondensed-Medium.ttf")).unwrap();
        let semi = FontRef::try_from_slice(include_bytes!("../assets/BarlowCondensed-SemiBold.ttf")).unwrap();
        let lebar = |font: &FontRef, t: &str, px: f32| {
            let em = font.units_per_em().unwrap_or(1000.0);
            let f = font.as_scaled(PxScale::from(px * k * font.height_unscaled() / em));
            t.chars().map(|c| f.h_advance(font.glyph_id(c))).sum::<f32>()
        };
        let pad = (12.0 * k).ceil();
        let w = (lebar(&semi, teks, 40.0).max(lebar(&medium, sub, 26.0)) + pad * 2.0).ceil() as usize;
        let h = ((if sub.is_empty() { 44.0 } else { 78.0 }) * k + pad * 2.0).ceil() as usize;
        let mut rgba = vec![[0f32; 4]; w * h];
        let (c1, c2, cb) = if gelap { ([0.07, 0.08, 0.09], [0.3, 0.33, 0.36], [1.0; 3]) } else { ([1.0; 3], [0.72, 0.78, 0.83], [0.0; 3]) };
        for (font, t, px, y, col) in [(&semi, teks, 40.0, 34.0, c1), (&medium, sub, 26.0, 67.0, c2)] {
            let cov = draw_text(font, t, px * k, pad, pad + y * k, w, h);
            let shadow = gauss_blur(&cov, w, h, 3.5 * k);
            for i in 0..w * h {
                let p = &mut rgba[i];
                for (a, c) in [(shadow[i] * 0.5, cb), (cov[i], col)] {
                    for j in 0..3 {
                        p[j] = p[j] * (1.0 - a) + c[j] * a;
                    }
                    p[3] = p[3] * (1.0 - a) + a;
                }
            }
        }
        Caption { start: mulai, end: selesai, x0: 0, y0: 0, w, h, rgba }
    }

    // (opasitas, geser x dalam piksel) pada detik t, atau None kalau tidak tampil
    fn keadaan(&self, t: f32, h: u32) -> Option<(f32, f32)> {
        if t <= self.start || t >= self.end {
            return None;
        }
        let op = smoothstep(self.start, self.start + 0.3, t) * (1.0 - smoothstep(self.end - 0.25, self.end, t));
        Some((op, (1.0 - smoothstep(self.start, self.start + 0.45, t)) * -26.0 * h as f32 / 1080.0))
    }
}

// fade ke hitam + kilat pada potongan adegan (0..1)
#[derive(Clone, Copy, Default)]
struct Grade {
    fade: f32,
    flash: f32,
}
impl Grade {
    fn at(teks: &Teks, t: f32, dur: f32) -> Grade {
        let fade = if teks.fade { (1.0 - smoothstep(0.0, 0.5, t)).max(smoothstep(dur - 1.0, dur, t)) } else { 0.0 };
        let flash = match teks.flash {
            Some(c) if t >= c - 0.14 && t < c => (t - (c - 0.14)) / 0.14,
            Some(c) if t >= c && t < c + 0.2 => 1.0 - (t - c) / 0.2,
            _ => 0.0,
        };
        Grade { fade, flash }
    }
}

thread_local! { static GPU: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }

// kartu grafis tercepat, atau yang diminta lewat --gpu (nama, nomor, atau "cpu"). Vulkan dulu, lalu DirectX 12 / Metal
fn pilih_gpu() -> wgpu::Adapter {
    let minta = GPU.with_borrow(|g| g.clone());
    let mut semua: Vec<wgpu::Adapter> = Vec::new();
    for b in [wgpu::Backends::VULKAN, wgpu::Backends::PRIMARY] {
        let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: b,
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        semua.extend(pollster::block_on(i.enumerate_adapters(b)));
        if minta.is_none() && semua.iter().any(|a| a.get_info().device_type != wgpu::DeviceType::Cpu) {
            break;
        }
    }
    // urutan: kartu terpisah, bawaan prosesor, lalu CPU
    let nilai = |a: &wgpu::Adapter| match a.get_info().device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 2,
        wgpu::DeviceType::Cpu => 3,
    };
    semua.sort_by_key(nilai);
    let mut nama: Vec<String> = Vec::new();
    semua.retain(|a| {
        let n = a.get_info().name;
        let baru = !nama.contains(&n);
        nama.push(n);
        baru
    });
    let daftar = || semua.iter().enumerate().map(|(i, a)| format!("{i}: {}", a.get_info().name)).collect::<Vec<_>>().join(", ");
    let j = match minta.as_deref() {
        None => 0,
        Some("cpu") => semua
            .iter()
            .position(|a| a.get_info().device_type == wgpu::DeviceType::Cpu)
            .unwrap_or_else(|| gagal(&format!("no CPU renderer on this machine; available: {}", daftar()))),
        Some(m) => m
            .parse::<usize>()
            .ok()
            .filter(|i| *i < semua.len())
            .or_else(|| semua.iter().position(|a| a.get_info().name.to_lowercase().contains(&m.to_lowercase())))
            .unwrap_or_else(|| gagal(&format!("no GPU \"{m}\"; available: {}", daftar()))),
    };
    if semua.is_empty() {
        gagal("no usable GPU or CPU renderer found; update your graphics driver");
    }
    if semua[j].get_info().backend == wgpu::Backend::Dx12 {
        gagal(&format!(
            "{} is only available through DirectX, which still produces empty images. A GPU with a Vulkan driver is required; install the latest driver from AMD, NVIDIA, or Intel",
            semua[j].get_info().name
        ));
    }
    semua.swap_remove(j)
}

impl Renderer {
    fn new(scene: Scene) -> Renderer {
        let t0 = Instant::now();
        let adapter = pilih_gpu();
        let info = adapter.get_info();
        println!(
            "adapter: {} | backend: {:?} device_type: {:?} driver: {} ({})",
            info.name, info.backend, info.device_type, info.driver, info.driver_info
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("render-rust"),
            required_features: adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .expect("request_device failed");

        // geometri reguler
        // tangen hanya untuk mesh yang memakai normal map
        let pakai_nmap: std::collections::HashSet<usize> =
            scene.meta.objs.iter().filter(|o| scene.meta.mats[o.mat].nmap >= 0).map(|o| o.geo).collect();
        let siap = paralel(scene.meta.geos.len(), |gi| {
            let (pos, nor, uv, col, mut idx) = scene.raw_geo(gi);
            let nv = pos.len() / 3;
            let tan = pakai_nmap.contains(&gi).then(|| tangen(&pos, &nor, &uv, &idx));
            let verts: Vec<Vertex> = (0..nv)
                .map(|i| Vertex {
                    pos: [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]],
                    nor: [nor[i * 3], nor[i * 3 + 1], nor[i * 3 + 2]],
                    uv: [uv[i * 2], uv[i * 2 + 1]],
                    col: [col[i * 3], col[i * 3 + 1], col[i * 3 + 2]],
                    tan: tan.as_ref().map_or([0.0; 4], |t| t[i]),
                })
                .collect();
            let besar = idx.len() > 6000 && scene.kartun.as_ref().is_some_and(|k| !k.geo_anim.contains_key(&gi));
            let potong = if besar { potong_ruang(&verts, &mut idx, 5.0) } else { vec![] };
            (verts, idx, potong)
        });
        let geos: Vec<GpuGeo> = siap.into_iter().map(|(v, i, p)| make_geo(&device, &queue, &v, &i, p)).collect();
        println!("GPU geometry: {} meshes ({:.2}s)", geos.len(), t0.elapsed().as_secs_f32());

        // tekstur peta (PNG dari export.html)
        let dummy = upload_texture(&device, &queue, 1, 1, wgpu::TextureFormat::Rgba8UnormSrgb, &[255, 255, 255, 255]);
        let mut map_views: Vec<Option<wgpu::TextureView>> = Vec::new();
        for i in 0..scene.meta.texs.len() {
            let tex = match &scene.kartun {
                Some(k) => upload_mipped(&device, &queue, &k.gambar[i].0, k.gambar[i].1),
                None => {
                    let p = scene.dir.join(format!("tex{i}.png"));
                    let img = image::open(&p).unwrap_or_else(|e| panic!("cannot open {}: {e}", p.display()));
                    upload_mipped(&device, &queue, &mipmap(img.to_rgba8(), true), true)
                }
            };
            map_views.push(Some(tex.create_view(&wgpu::TextureViewDescriptor::default())));
        }
        let dummy_view = dummy.create_view(&wgpu::TextureViewDescriptor::default());

        // environment (f32 -> half + mipmap untuk specular berdasarkan roughness)
        // langit luar ruang opsional: adegan studio saja tidak butuh sky_*.f32
        let env = |n: &str, w: u32, h: u32, ch: usize, clamp: f32| {
            let p = scene.dir.join(n);
            p.exists().then(|| (w, h, load_env_rgba_f32(&p, w, h, ch, clamp)))
        };
        let (studio, langit) = match &scene.kartun {
            Some(k) => ((1, 1, vec![0.0, 0.0, 0.0, 1.0]), Some(k.langit.clone())),
            None => (
                env("env_studio.f32", 512, 256, 3, 50.0).expect("env_studio.f32 is missing"),
                env("sky_env.f32", 2048, 1024, 4, 12.0).zip(env("sky_vis.f32", 2048, 1024, 4, 50.0)).map(|(a, b)| [a, b]),
            ),
        };
        let (env_studio, irr_studio) = upload_env_texture(&device, &queue, studio);
        let sky = langit.map(|[cahaya, (w, h, vis)]| {
            let (env, irr) = upload_env_texture(&device, &queue, cahaya);
            let vis = f32_rgba_to_half_bytes(&vis);
            (env, irr, upload_texture(&device, &queue, w, h, wgpu::TextureFormat::Rgba16Float, &vis))
        });
        let black_half = upload_texture(&device, &queue, 1, 1, wgpu::TextureFormat::Rgba16Float, &[0u8; 8]);

        let sam_repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("repeat"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            anisotropy_clamp: 16, // jalan & lantai dilihat sangat miring
            ..Default::default()
        });
        let sam_env = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("env"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let sam_shadow = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        // shadow texture
        let shadow_size = if scene.kartun.is_some() { SHADOW_KARTUN } else { SHADOW_SIZE };
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow"),
            size: wgpu::Extent3d { width: shadow_size, height: shadow_size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        // layout
        let bgl_global = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g0"),
            entries: &[buf_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT)],
        });
        let bgl_obj_one = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g1"),
            entries: &[buf_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT)],
        });
        let bgl_map = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g2"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(1, false),
                tex_entry(2, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(3, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(4, wgpu::TextureSampleType::Float { filterable: true }),
            ],
        });
        let bgl_shadow = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g3"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Depth),
                sam_entry(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bgl_env = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g4"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(1, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(2, false),
                tex_entry(3, wgpu::TextureSampleType::Float { filterable: true }),
            ],
        });
        let bgl_mirror = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g5"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(1, false),
                tex_entry(2, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(3, wgpu::TextureSampleType::Float { filterable: true }),
            ],
        });
        let sam_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let dummy_black = upload_texture(&device, &queue, 1, 1, wgpu::TextureFormat::Rgba8Unorm, &[0, 0, 0, 255]);
        let bgl_post_uniform = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post0"),
            entries: &[buf_entry(0, wgpu::ShaderStages::FRAGMENT)],
        });
        let bgl_post_tex = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post1"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(1, false),
            ],
        });
        let bgl_post_depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post2"),
            entries: &[tex_entry_ms(0, wgpu::TextureSampleType::Depth, true)],
        });
        let bgl_lin = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("jarak"),
            entries: &[tex_entry(0, wgpu::TextureSampleType::Float { filterable: false })],
        });
        let bgl_bloom = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post3"),
            entries: &[
                tex_entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                tex_entry(1, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(2, false),
                tex_entry(3, wgpu::TextureSampleType::Float { filterable: true }),
            ],
        });

        let n_slots = scene.meta.objs.len() + scene.meta.inst.len();
        let obj_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("obj-uniforms"),
            size: (n_slots * 256) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let global_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("global"),
            size: (GLOBAL_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let global_buf_mirror = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("global-mirror"),
            size: (GLOBAL_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // tulang & ekspresi: data vertex tetap, matriks dan bobot ditulis tiap frame
        let mk_store = |label: &str, isi: &[u8], min: usize| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: isi.len().max(min) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, isi);
            b
        };
        let k = scene.kartun.as_ref();
        let joint_buf = mk_store("joint", &[], 64 * k.map_or(1, |k| k.n_joint.max(1)));
        let bobot_buf = mk_store("bobot", &[], 4 * k.map_or(1, |k| k.n_bobot.max(1)));
        let skin_buf = mk_store("skin", k.map_or(&[], |k| bytemuck::cast_slice(&k.skin_v)), 32);
        let morph_buf = mk_store("morph", k.map_or(&[], |k| bytemuck::cast_slice(&k.morph)), 16);
        let store_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl_anim = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("g6"),
            entries: &[store_entry(0), store_entry(1), store_entry(2), store_entry(3)],
        });
        let bg_anim = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg6"),
            layout: &bgl_anim,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: joint_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: skin_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: morph_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: bobot_buf.as_entire_binding() },
            ],
        });

        let bg_global = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg0"),
            layout: &bgl_global,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: global_buf.as_entire_binding(),
            }],
        });
        let bg_global_mirror = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg0-mirror"),
            layout: &bgl_global,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: global_buf_mirror.as_entire_binding(),
            }],
        });
        let global_buf_pra = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("global-pra"),
            size: (GLOBAL_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_global_pra = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg0-pra"),
            layout: &bgl_global,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: global_buf_pra.as_entire_binding() }],
        });
        let bg_mirror_dummy = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg5-dummy"),
            layout: &bgl_mirror,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &dummy_black.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sam_clamp) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&black_half.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&black_half.create_view(&Default::default())) },
            ],
        });
        let mk_post_buf = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (POST_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let post_buf_down = mk_post_buf("post-down");
        let post_buf_blur_h = mk_post_buf("post-blur-h");
        let post_buf_blur_v = mk_post_buf("post-blur-v");
        let post_buf_composite = mk_post_buf("post-composite");
        let mk_post_bg = |buf: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg-post"),
                layout: &bgl_post_uniform,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                }],
            })
        };
        let bg_post_down = mk_post_bg(&post_buf_down);
        let bg_post_blur_h = mk_post_bg(&post_buf_blur_h);
        let bg_post_blur_v = mk_post_bg(&post_buf_blur_v);
        let bg_post_composite = mk_post_bg(&post_buf_composite);
        let post_buf_ao = [mk_post_buf("ao-h"), mk_post_buf("ao-v")];
        let bg_post_ao = [mk_post_bg(&post_buf_ao[0]), mk_post_bg(&post_buf_ao[1])];
        let post_buf_gi = [mk_post_buf("gi-h"), mk_post_buf("gi-v")];
        let bg_post_gi = [mk_post_bg(&post_buf_gi[0]), mk_post_bg(&post_buf_gi[1])];
        let mut bg_objs: Vec<wgpu::BindGroup> = Vec::with_capacity(n_slots);
        for s in 0..n_slots {
            bg_objs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg1"),
                layout: &bgl_obj_one,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &obj_uniforms,
                        offset: (s * 256) as u64,
                        size: Some(std::num::NonZeroU64::new(256).unwrap()),
                    }),
                }],
            }));
        }
        let mut bg_mats: Vec<wgpu::BindGroup> = Vec::with_capacity(scene.meta.mats.len());
        for m in &scene.meta.mats {
            let view = |i: i32| if i >= 0 { map_views[i as usize].as_ref().unwrap() } else { &dummy_view };
            bg_mats.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg2"),
                layout: &bgl_map,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view(m.map)) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sam_repeat) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(view(m.nmap)) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(view(m.mrmap)) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(view(m.emap)) },
                ],
            }));
        }
        // peta bayangan lampu sorot tambahan; satu lapis kecil saja kalau tidak dipakai
        let n_bayang = scene.meta.lights.iter().filter(|l| l.lunak > 0.0).count().min(MAX_BAYANG);
        let sisi = if n_bayang > 0 { BAYANG_SIZE } else { 1 };
        let bayang_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bayang-tambahan"),
            size: wgpu::Extent3d { width: sisi, height: sisi, depth_or_array_layers: n_bayang.max(2) as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let bayang: Vec<_> = (0..n_bayang)
            .map(|i| {
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("global-bayang"),
                    size: (GLOBAL_FLOATS * 4) as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bg0-bayang"),
                    layout: &bgl_global,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }],
                });
                let view = bayang_tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                (buf, bg, view)
            })
            .collect();
        let bg_shadow = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg3"),
            layout: &bgl_shadow,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &shadow_tex.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sam_shadow) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&bayang_tex.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    })),
                },
            ],
        });
        let mk_env_bg = |light: &wgpu::Texture, irr: &wgpu::Texture, vis: &wgpu::Texture| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg4"),
                layout: &bgl_env,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(
                            &light.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &vis.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sam_env) },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(
                            &irr.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                ],
            })
        };
        let bg_env = [
            mk_env_bg(&env_studio, &irr_studio, &black_half),
            match &sky {
                Some((env, irr, vis)) => mk_env_bg(env, irr, vis),
                None => mk_env_bg(&env_studio, &irr_studio, &black_half),
            },
        ];

        // pipelines
        let main_code = format!("{GLOBAL_WGSL}{POSE_WGSL}{MAIN_WGSL}");
        let main_mod = wgsl_module(&device, "main", &main_code);
        let shadow_code = format!("{GLOBAL_WGSL}{POSE_WGSL}{SHADOW_WGSL}");
        let shadow_mod = wgsl_module(&device, "shadow", &shadow_code);

        let layout_main = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("main"),
            bind_group_layouts: &[
                Some(&bgl_global),
                Some(&bgl_obj_one),
                Some(&bgl_map),
                Some(&bgl_shadow),
                Some(&bgl_env),
                Some(&bgl_mirror),
                Some(&bgl_anim),
            ],
            immediate_size: 0,
        });
        let layout_shadow = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow"),
            bind_group_layouts: &[Some(&bgl_global), Some(&bgl_obj_one), None, None, None, None, Some(&bgl_anim)],
            immediate_size: 0,
        });
        let layout_bg = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bg"),
            bind_group_layouts: &[
                Some(&bgl_global),
                None,
                None,
                None,
                Some(&bgl_env),
            ],
            immediate_size: 0,
        });

        let vlayout: &[Option<wgpu::VertexBufferLayout>] = &[Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
                wgpu::VertexAttribute { offset: 32, shader_location: 3, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 44, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
            ],
        })];
        let vlayout_shadow: &[Option<wgpu::VertexBufferLayout>] = &[Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            }],
        })];

        let prim = wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        };
        let nyata = scene.kartun.as_ref().is_some_and(|k| k.nyata) as u8 as f64;
        let mk_main_n = |n_samp: u32, fs: &str, topeng, blend: Option<wgpu::BlendState>, dw: bool, dc: wgpu::CompareFunction, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("main"),
                layout: Some(&layout_main),
                vertex: wgpu::VertexState {
                    module: &main_mod,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: vlayout,
                },
                primitive: prim,
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(dw),
                    depth_compare: Some(dc),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: n_samp, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &main_mod,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions { constants: &[("NYATA", nyata)], ..Default::default() },
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: topeng,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let mk_main = |fs: &str, topeng, blend, dw, dc, format| mk_main_n(SAMPLES, fs, topeng, blend, dw, dc, format);
        let pipe_pra = mk_main_n(1, "fs_main", wgpu::ColorWrites::ALL, None, true, wgpu::CompareFunction::Less, MIRROR_FMT);
        let mk_main_pipe = |blend, dw, dc, format| mk_main("fs_main", wgpu::ColorWrites::ALL, blend, dw, dc, format);
        // isi kedalaman dulu, lalu warnai tepat satu kali per piksel yang terlihat
        let pipe_dalam = mk_main("fs_kosong", wgpu::ColorWrites::empty(), None, true, wgpu::CompareFunction::Less, COLOR_FMT);
        let pipe_sama = mk_main_pipe(None, false, wgpu::CompareFunction::Equal, COLOR_FMT);
        let pipe_opaque = mk_main_pipe(None, true, wgpu::CompareFunction::Less, COLOR_FMT);
        let pipe_mirror = mk_main_pipe(None, true, wgpu::CompareFunction::Less, MIRROR_FMT);
        let alpha_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipe_transparent = mk_main_pipe(Some(alpha_blend), false, wgpu::CompareFunction::LessEqual, COLOR_FMT);
        // material aditif (api, cahaya): "screen" karena warna di target sudah di-tonemap
        let screen = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrc,
            operation: wgpu::BlendOperation::Add,
        };
        let keep = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipe_add = mk_main_pipe(
            Some(wgpu::BlendState { color: screen, alpha: keep }),
            false,
            wgpu::CompareFunction::LessEqual,
            COLOR_FMT,
        );

        let mk_shadow = |vs: &str, fs: Option<&str>| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&layout_shadow),
            vertex: wgpu::VertexState {
                module: &shadow_mod,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: vlayout_shadow,
            },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: fs.map(|fs| wgpu::FragmentState {
                module: &shadow_mod,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: None,
        });

        let pipe_shadow = mk_shadow("vs_shadow", None);
        let pipe_shadow_potong = mk_shadow("vs_shadow_p", Some("fs_shadow_p"));

        let mk_bg_pipe = |n_samp: u32, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bg"),
                layout: Some(&layout_bg),
                vertex: wgpu::VertexState {
                    module: &main_mod,
                    entry_point: Some("vs_bg"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: prim,
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: n_samp, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &main_mod,
                    entry_point: Some("fs_bg"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipe_bg = mk_bg_pipe(SAMPLES, COLOR_FMT);
        let pipe_bg_pra = mk_bg_pipe(1, MIRROR_FMT);

        // ---- post pipelines (bloom / blur / composite+DOF)
        let post_mod = wgsl_module(&device, "post", POST_WGSL);
        let layout_post2 = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post2"),
            bind_group_layouts: &[Some(&bgl_post_uniform), Some(&bgl_post_tex)],
            immediate_size: 0,
        });
        let layout_post_comp = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post-comp"),
            bind_group_layouts: &[
                Some(&bgl_post_uniform),
                Some(&bgl_post_tex),
                Some(&bgl_lin),
                Some(&bgl_bloom),
            ],
            immediate_size: 0,
        });
        let layout_ao = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ao"),
            bind_group_layouts: &[Some(&bgl_post_uniform), Some(&bgl_post_tex), Some(&bgl_lin)],
            immediate_size: 0,
        });
        let mk_post_pipe = |entry: &str, layout: &wgpu::PipelineLayout, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &post_mod,
                    entry_point: Some("vs_post"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState { count: 1, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &post_mod,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipe_post_down = mk_post_pipe("fs_bright", &layout_post2, COLOR_FMT);
        let pipe_post_blur = mk_post_pipe("fs_blur", &layout_post2, COLOR_FMT);
        let pipe_ao = mk_post_pipe("fs_ao", &layout_ao, wgpu::TextureFormat::R8Unorm);
        let pipe_ao_blur = mk_post_pipe("fs_ao_blur", &layout_ao, wgpu::TextureFormat::R8Unorm);
        let pipe_nv12 = [
            mk_post_pipe("fs_y", &layout_post2, wgpu::TextureFormat::R8Unorm),
            mk_post_pipe("fs_uv", &layout_post2, wgpu::TextureFormat::Rg8Unorm),
        ];
        let layar = |label: &str, kode: &str, vs: &str, fs: &str, bgl: &[Option<&wgpu::BindGroupLayout>], topologi, format, blend| {
            let module = wgsl_module(&device, label, kode);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: bgl,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState { topology: topologi, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipe_lin = layar(
            "jarak",
            LIN_WGSL,
            "vs_lin",
            "fs_lin",
            &[Some(&bgl_post_uniform), Some(&bgl_post_depth)],
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::TextureFormat::R32Float,
            None,
        );
        let pipe_gi = ["fs_gi", "fs_halus"].map(|fs| {
            let bgl = [Some(&bgl_post_uniform), Some(&bgl_post_tex), Some(&bgl_lin)];
            layar("gi", GI_WGSL, "vs", fs, &bgl, wgpu::PrimitiveTopology::TriangleList, MIRROR_FMT, None)
        });
        let tambah = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipe_akum = [("fs_tambah", MIRROR_FMT, Some(wgpu::BlendState { color: tambah, alpha: tambah })), ("fs_tutup", COLOR_FMT, None)]
            .map(|(fs, fmt, blend)| layar("akum", AKUM_WGSL, "vs", fs, &[Some(&bgl_post_tex)], wgpu::PrimitiveTopology::TriangleList, fmt, blend));
        let bgl_teks = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("teks"),
            entries: &[
                buf_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                tex_entry(1, wgpu::TextureSampleType::Float { filterable: true }),
                sam_entry(2, false),
            ],
        });
        let pipe_teks = layar(
            "teks",
            TEKS_WGSL,
            "vs_teks",
            "fs_teks",
            &[Some(&bgl_teks)],
            wgpu::PrimitiveTopology::TriangleStrip,
            COLOR_FMT,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let pipe_half = mk_post_pipe("fs_half", &layout_post2, MIRROR_FMT);
        let pipe_post_composite = mk_post_pipe("fs_composite", &layout_post_comp, COLOR_FMT);

        // ---- sparks & mist: buffer dinamis + pipeline
        let mut spark_offsets: Vec<u32> = Vec::with_capacity(scene.f_spkn.len() + 1);
        spark_offsets.push(0);
        for n in &scene.f_spkn {
            let prev = *spark_offsets.last().unwrap();
            spark_offsets.push(prev + n);
        }
        let max_sparks = scene.f_spkn.iter().copied().max().unwrap_or(0) as usize;
        let spark_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sparks"),
            size: ((max_sparks * 36).max(36) * std::mem::size_of::<SparkVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mist_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mist"),
            size: ((scene.meta.mist * 6).max(6) * std::mem::size_of::<MistVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout_particle = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("particle"),
            bind_group_layouts: &[Some(&bgl_global)],
            immediate_size: 0,
        });
        let spark_code = format!("{GLOBAL_WGSL}{SPARK_WGSL}{FS_SPARK}");
        let spark_mod = wgsl_module(&device, "spark", &spark_code);
        let mist_code = format!("{GLOBAL_WGSL}{MIST_WGSL}");
        let mist_mod = wgsl_module(&device, "mist", &mist_code);
        let spark_vlayout: &[Option<wgpu::VertexBufferLayout>] = &[Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SparkVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            ],
        })];
        let mist_vlayout: &[Option<wgpu::VertexBufferLayout>] = &[Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MistVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x2 },
                wgpu::VertexAttribute { offset: 20, shader_location: 2, format: wgpu::VertexFormat::Float32 },
            ],
        })];
        let mk_spark = || {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("spark"),
                layout: Some(&layout_particle),
                vertex: wgpu::VertexState {
                    module: &spark_mod,
                    entry_point: Some("vs_spark"),
                    compilation_options: Default::default(),
                    buffers: spark_vlayout,
                },
                primitive: prim,
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &spark_mod,
                    entry_point: Some("fs_spark"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let mk_mist = || {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mist"),
                layout: Some(&layout_particle),
                vertex: wgpu::VertexState {
                    module: &mist_mod,
                    entry_point: Some("vs_mist"),
                    compilation_options: Default::default(),
                    buffers: mist_vlayout,
                },
                primitive: prim,
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &mist_mod,
                    entry_point: Some("fs_mist"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(alpha_blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let partikel_mod = wgsl_module(&device, "partikel", &format!("{GLOBAL_WGSL}{PARTIKEL_WGSL}"));
        let pipe_partikel = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("partikel"),
            layout: Some(&layout_particle),
            vertex: wgpu::VertexState {
                module: &partikel_mod,
                entry_point: Some("vs_partikel"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 40,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32],
                })],
            },
            primitive: prim,
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &partikel_mod,
                entry_point: Some("fs_partikel"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FMT, blend: Some(alpha_blend), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let pipe_spark = mk_spark();
        let pipe_mist = mk_mist();

        println!("GPU ready ({:.2}s)", t0.elapsed().as_secs_f32());
        Renderer {
            device,
            queue,
            scene,
            geos,
            inst_geos: HashMap::new(),
            inst_ready: false,
            obj_uniforms,
            n_slots,
            global_buf,
            global_buf_mirror,
            global_buf_pra,
            bg_global_pra,
            bgl_mirror,
            bg_global,
            bg_global_mirror,
            bg_mirror_dummy,
            bg_anim,
            joint_buf,
            bobot_buf,
            bg_objs,
            bg_mats,
            bg_shadow,
            bayang,
            pipe_shadow_potong,
            pipe_pra,
            pipe_bg_pra,
            pipe_akum,
            pipe_gi,
            mutu: Mutu::dari("sedang"),
            blur_gerak: 0.0,
            bg_env,
            pipe_opaque,
            pipe_dalam,
            dalam_dulu: info.backend != wgpu::Backend::Dx12,
            pipe_sama,
            pipe_transparent,
            pipe_shadow,
            pipe_bg,
            pipe_spark,
            pipe_mist,
            pipe_partikel,
            partikel_buf: None,
            pipe_add,
            pipe_mirror,
            pipe_ao,
            pipe_lin,
            pipe_nv12,
            pipe_ao_blur,
            pipe_half,
            pipe_post_down,
            pipe_post_blur,
            pipe_post_composite,
            post_buf_down,
            post_buf_blur_h,
            post_buf_blur_v,
            post_buf_composite,
            bg_post_down,
            bg_post_blur_h,
            bg_post_blur_v,
            bg_post_composite,
            post_buf_ao,
            bg_post_ao,
            post_buf_gi,
            bg_post_gi,
            bgl_post_tex,
            bgl_post_depth,
            bgl_bloom,
            bgl_lin,
            post_enabled: false,
            waktu: None,
            label: None,
            captions: None,
            takarir: None,
            pipe_teks,
            bgl_teks,
            nv12: false,
            staging_pool: Vec::new(),
            post_targets: None,
            spark_buf,
            mist_buf,
            spark_offsets,
            shadow_tex,
            targets: None,
        }
    }

    fn ensure_instanced(&mut self) {
        if self.inst_ready {
            return;
        }
        self.inst_ready = true;
        let inst_list = self.scene.meta.inst.clone();
        for (k, it) in inst_list.iter().enumerate() {
            let (pos, nor, _uv, col, idx) = self.scene.raw_geo(it.geo);
            let nv = pos.len() / 3;
            let mut verts: Vec<Vertex> = Vec::new();
            let mut indices: Vec<u32> = Vec::new();
            let mut base: u32 = 0;
            for [x, y, z, r, s] in &it.list {
                let (c, sn) = (r.cos(), r.sin());
                for kk in -1i32..3 {
                    let xx = x - 102.4 + 320.0 * kk as f32;
                    if !(-103.0..=440.0).contains(&xx) {
                        continue;
                    }
                    for i in 0..nv {
                        let px = pos[i * 3];
                        let py = pos[i * 3 + 1];
                        let pz = pos[i * 3 + 2];
                        let nx = nor[i * 3];
                        let nz = nor[i * 3 + 2];
                        verts.push(Vertex {
                            pos: [
                                (c * px + sn * pz) * s + xx,
                                py * s + y,
                                (-sn * px + c * pz) * s + z,
                            ],
                            nor: [c * nx + sn * nz, nor[i * 3 + 1], -sn * nx + c * nz],
                            uv: [0.0, 0.0],
                            col: [col[i * 3], col[i * 3 + 1], col[i * 3 + 2]],
                            tan: [0.0; 4],
                        });
                    }
                    indices.extend(idx.iter().map(|v| v + base));
                    base += nv as u32;
                }
            }
            let g = make_geo(&self.device, &self.queue, &verts, &indices, vec![]);
            println!("instanced[{k}]: {} verts, {} idx (mat {})", verts.len(), indices.len(), it.mat);
            self.inst_geos.insert(k, g);
        }
    }

    fn ensure_targets(&mut self, w: u32, h: u32) {
        let need = match &self.targets {
            Some(t) => t.w != w || t.h != h,
            None => true,
        };
        if !need {
            return;
        }
        let mk = |fmt: wgpu::TextureFormat, samples: u32, usage: wgpu::TextureUsages, label: &str, device: &wgpu::Device| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: if label == "mirror-resolve" { MIRROR_MIPS } else { 1 },
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let msaa = mk(
            COLOR_FMT,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            "msaa",
            &self.device,
        );
        let resolve = mk(
            COLOR_FMT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            "resolve",
            &self.device,
        );
        let depth = mk(
            wgpu::TextureFormat::Depth32Float,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "depth",
            &self.device,
        );
        let mirror_msaa = mk(
            MIRROR_FMT,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            "mirror-msaa",
            &self.device,
        );
        let mirror_resolve = mk(
            MIRROR_FMT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "mirror-resolve",
            &self.device,
        );
        let mirror_depth = mk(
            wgpu::TextureFormat::Depth32Float,
            SAMPLES,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            "mirror-depth",
            &self.device,
        );
        let out = mk(
            COLOR_FMT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            "post-out",
            &self.device,
        );
        let sam = self.post_sampler();
        let kecil = |label: &str, format: wgpu::TextureFormat, w: u32, h: u32, usage: wgpu::TextureUsages| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let (baca, salin) = (wgpu::TextureUsages::TEXTURE_BINDING, wgpu::TextureUsages::COPY_SRC);
        let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
        let bidang = [
            kecil("nv12-y", wgpu::TextureFormat::R8Unorm, w, h, salin),
            kecil("nv12-uv", wgpu::TextureFormat::Rg8Unorm, w2, h2, salin),
        ];
        let lin = kecil("jarak", wgpu::TextureFormat::R32Float, w, h, baca).create_view(&Default::default());
        let bg_lin = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg-jarak"),
            layout: &self.bgl_lin,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&lin) }],
        });
        let bg_akhir =
            [&resolve, &out].map(|t| self.tex_bg(&self.bgl_post_tex, &t.create_view(&Default::default()), &sam));
        let ao = ["ao-a", "ao-b"].map(|label| {
            let v = kecil(label, wgpu::TextureFormat::R8Unorm, w2, h2, baca).create_view(&Default::default());
            let bg = self.tex_bg(&self.bgl_post_tex, &v, &sam);
            (v, bg)
        });
        let pakai_pra = self.scene.kartun.as_ref().is_some_and(|k| k.nyata);
        let (pw, ph) = if pakai_pra { (w2, h2) } else { (1, 1) };
        let n_mip = if pakai_pra { MIRROR_MIPS } else { 1 };
        let pra = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pra"),
            size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
            mip_level_count: n_mip,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MIRROR_FMT,
            usage: baca | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let pra_depth = kecil("pra-depth", wgpu::TextureFormat::Depth32Float, pw, ph, baca).create_view(&Default::default());
        let pra_mips = (0..n_mip - 1)
            .map(|l| (self.tex_bg(&self.bgl_post_tex, &mip_view(&pra, l), &sam), mip_view(&pra, l + 1)))
            .collect();
        let akum = kecil("akum", MIRROR_FMT, w, h, baca).create_view(&Default::default());
        let bg_akum = self.tex_bg(&self.bgl_post_tex, &akum, &sam);
        let gi = ["gi-a", "gi-b"].map(|l| {
            let v = kecil(l, MIRROR_FMT, pw, ph, baca).create_view(&Default::default());
            let bg = self.tex_bg(&self.bgl_post_tex, &v, &sam);
            (v, bg)
        });
        let bg_pra = self.tex_bg(&self.bgl_post_tex, &pra.create_view(&Default::default()), &sam);
        let bg_pra_lin = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg-pra-lin"),
            layout: &self.bgl_lin,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&pra.create_view(&Default::default())),
            }],
        });
        let bg_mirror = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg5"),
            layout: &self.bgl_mirror,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&mirror_resolve.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sam) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&pra.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&gi[0].0) },
            ],
        });
        let mirror_mips = (0..MIRROR_MIPS - 1)
            .map(|l| (self.tex_bg(&self.bgl_post_tex, &mip_view(&mirror_resolve, l), &sam), mip_view(&mirror_resolve, l + 1)))
            .collect();
        let bg_scene = self.tex_bg(&self.bgl_post_tex, &resolve.create_view(&Default::default()), &sam);
        let bg_depth = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg-post-depth"),
            layout: &self.bgl_post_depth,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &depth.create_view(&wgpu::TextureViewDescriptor::default()),
                ),
            }],
        });
        self.staging_pool.clear(); // ukuran lama tidak cocok lagi
        self.targets = Some(Targets {
            msaa,
            resolve,
            depth,
            mirror_msaa,
            mirror_resolve,
            mirror_depth,
            mirror_mips,
            out,
            ao,
            pra,
            pra_depth,
            pra_mips,
            gi,
            bg_pra,
            bg_pra_lin,
            akum,
            bg_akum,
            lin,
            bg_lin,
            bidang,
            bg_akhir,
            bg_scene,
            bg_depth,
            bg_mirror,
            w,
            h,
        });
    }

    fn tex_bg(&self, layout: &wgpu::BindGroupLayout, tex: &wgpu::TextureView, sam: &wgpu::Sampler) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tex+sampler"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(tex),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sam) },
            ],
        })
    }

    fn post_sampler(&self) -> wgpu::Sampler {
        self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post-sam"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        })
    }

    fn ensure_post_targets(&mut self, w: u32, h: u32) {
        let need = match &self.post_targets {
            Some(t) => t.w != w || t.h != h,
            None => true,
        };
        if !need {
            return;
        }
        let bw = (w / 8).max(2);
        let bh = (h / 8).max(2);
        let mk = |label: &str, device: &wgpu::Device| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: bw, height: bh, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let a = mk("bloom-a", &self.device);
        let b = mk("bloom-b", &self.device);
        let c = mk("bloom-c", &self.device);
        let sam = self.post_sampler();
        let bg_a = self.tex_bg(&self.bgl_post_tex, &a.create_view(&Default::default()), &sam);
        let bg_b = self.tex_bg(&self.bgl_post_tex, &b.create_view(&Default::default()), &sam);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let bg_bloom = bloom_bg(&self.device, &self.bgl_bloom, &view(&a), &view(&c), &self.targets.as_ref().unwrap().ao[0].0, &sam);
        self.post_targets = Some(PostTargets { a, b, c, bg_a, bg_b, bg_bloom, bw, bh, w, h });
    }

    // siapkan uniform untuk satu frame; mengembalikan daftar gambar
    // matriks 3x4 di antara frame f dan f+1 (untuk blur gerak)
    fn antara(&self, data: &[f32], base: usize, langkah: usize, u: f32) -> Mat4 {
        let a = self.scene.mat4_at(data, base);
        if u <= 0.0 || base + langkah + 12 > data.len() {
            return a;
        }
        let b = self.scene.mat4_at(data, base + langkah);
        if a == b {
            return a;
        }
        let ((s0, r0, t0), (s1, r1, t1)) = (a.to_scale_rotation_translation(), b.to_scale_rotation_translation());
        Mat4::from_scale_rotation_translation(s0.lerp(s1, u), r0.slerp(r1, u), t0.lerp(t1, u))
    }

    fn prepare(&mut self, f: usize, u: f32) -> FramePrep {
        let sc = &self.scene;
        let m = &sc.meta;
        let no = m.objs.len();
        let nm = m.mats.len();
        let nl = m.lights.len();
        let road = sc.f_cam[f * 16 + 15] > 0.5;
        let t = (f as f32 + u) / m.fps;
        let dist = if road { (t - 26.0) * 19.0 } else { 0.0 };

        let mut models: Vec<Mat4> = Vec::with_capacity(no);
        let mut visible: Vec<bool> = Vec::with_capacity(no);
        for i in 0..no {
            let alfa = sc.kartun.as_ref().map_or(1.0, |k| k.alfa_di(f * no + i));
            visible.push(sc.f_vis[f * no + i] != 0 && alfa > 0.004);
            let mut mat = self.antara(&sc.f_mat4, (f * no + i) * 12, no * 12, u);
            if let Some(period) = sc.roads.get(&i) {
                let tr = mat.w_axis;
                mat.w_axis.x = tr.x - (dist % period);
                models.push(mat);
            } else {
                models.push(mat);
            }
        }

        // uniform material per-frame (cache per mat index)
        let mut mat_u: Vec<(ObjU, bool, f32)> = Vec::with_capacity(nm); // (template, transparent, role)
        for mi in 0..nm {
            let d = &m.mats[mi];
            let ftv = &sc.f_material[(f * nm + mi) * 5..(f * nm + mi) * 5 + 5];
            let mut role = match d.role.as_str() {
                "paint" => 1.0,
                "lens" => 2.0,
                "cs" => 3.0,
                "add" => 5.0,
                "glb" => 6.0,
                "lantai" => 4.0,
                _ => 0.0,
            };
            let unlit = d.typ == "MeshBasicMaterial";
            let (base_rgb, alpha, use_tex): ([f32; 3], f32, bool) = if role == 3.0 {
                ([0.0, 0.0, 0.0], ftv[4], d.map >= 0)
            } else if unlit {
                if d.map >= 0 {
                    (d.color, d.opacity, true)
                } else {
                    ([ftv[0], ftv[1], ftv[2]], d.opacity, false)
                }
            } else {
                (d.color, d.opacity, d.map >= 0)
            };
            let emissive = if unlit {
                [0.0, 0.0, 0.0, 0.0]
            } else if d.emis.iter().any(|v| *v > 0.0) {
                [d.emis[0], d.emis[1], d.emis[2], ftv[3]]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };
            let mut cc = d.cc;
            let mut ccr = d.ccr;
            if d.map >= 0 && m.texs[d.map as usize].repeat[0] == 24.0 {
                // lantai studio poles (di Blender: coat khusus) -> role 4 = planar reflection
                cc = 1.0;
                ccr = 0.13;
                if role == 0.0 {
                    role = 4.0;
                }
            }
            let rep = if d.map >= 0 {
                m.texs[d.map as usize].repeat
            } else {
                [1.0, 1.0]
            };
            let u = ObjU {
                model: [0.0; 16],
                normal_mat: [0.0; 16],
                base: [base_rgb[0], base_rgb[1], base_rgb[2], alpha],
                emissive,
                params: [d.rough, d.metal, cc, ccr],
                misc: [
                    if unlit { 1.0 } else { 0.0 },
                    if use_tex { if d.potong { 2.0 } else { 1.0 } } else { 0.0 },
                    if role == 6.0 || d.role == "lantai" { 2.0 } else if d.vcol { 1.0 } else { 0.0 }, // 2 = dikalikan dengan warna dasar
                    role,
                ],
                tex_fog: [rep[0], rep[1], 0.0, d.envi],
                fog_color: [0.0; 4],
                fog_range: [0.0; 4],
                pad: [0.0; 4],
            };
            mat_u.push((u, d.transparent, role));
        }

        // fog per scene objek diterapkan saat menulis uniform objek
        let fog_for = |scene_name: &str, mi: usize| -> ([f32; 4], [f32; 4]) {
            let d = &m.mats[mi];
            if d.fog && !d.transparent {
                match scene_name {
                    "A" => ([FOG_A.0[0], FOG_A.0[1], FOG_A.0[2], FOG_A.1], [FOG_A.2, 0.0, 0.0, 0.0]),
                    "G" => {
                        let (c, a, z) = sc.kartun.as_ref().unwrap().kabut;
                        ([c[0], c[1], c[2], a], [z, 0.0, 0.0, 0.0])
                    }
                    "O" => ([FOG_O.0[0], FOG_O.0[1], FOG_O.0[2], FOG_O.1], [FOG_O.2, 0.0, 0.0, 0.0]),
                    _ => ([0.0; 4], [0.0; 4]),
                }
            } else {
                ([0.0; 4], [0.0; 4])
            }
        };

        let mut staging: Vec<u8> = vec![0u8; self.n_slots * 256];
        let write_slot = |slot: usize, model: Mat4, tu: &ObjU, fog_c: [f32; 4], fog_r: [f32; 4], fog_on: bool, staging: &mut Vec<u8>| {
            let mut u = *tu;
            u.model = model.to_cols_array();
            let m3 = Mat3::from_mat4(model);
            let nm = if m3.determinant().abs() > 1e-12 {
                m3.inverse().transpose()
            } else {
                Mat3::IDENTITY
            };
            u.normal_mat = Mat4::from_mat3(nm).to_cols_array();
            u.fog_color = fog_c;
            u.fog_range = fog_r;
            u.tex_fog[2] = if fog_on { 1.0 } else { 0.0 };
            staging[slot * 256..(slot + 1) * 256].copy_from_slice(bytemuck::bytes_of(&u));
        };
        for i in 0..no {
            let (tu, _, _) = mat_u[m.objs[i].mat];
            let (fc, fr) = fog_for(&m.objs[i].scene, m.objs[i].mat);
            let on = fc[3] > 0.0 || fr[0] > 0.0;
            write_slot(i, models[i], &tu, fc, fr, on, &mut staging);
            let d = &m.mats[m.objs[i].mat];
            if let Some(k) = &sc.kartun {
                let u: &mut ObjU = bytemuck::from_bytes_mut(&mut staging[i * 256..(i + 1) * 256]);
                u.normal_mat[12] = d.kaca;
                u.normal_mat[13] = d.ior;
                u.normal_mat[14] = k.kena_potong[i] as u8 as f32;
                u.base[3] *= k.alfa_di(f * no + i);
                if let Some(n) = k.nyala_di(f * no + i) {
                    u.emissive = n;
                }
                u.fog_range[3] = if d.nmap >= 0 { 1.0 } else { 0.0 };
                if let Some(o) = k.obj_anim.get(&i) {
                    let a = k.geo_anim[&o.geo];
                    u.pad = [o.joint_base as f32 + 1.0, a.vert_base as f32, a.morph_base as f32, a.n_morph as f32];
                    u.fog_range[1] = o.bobot_base as f32;
                    u.fog_range[2] = a.n_vert as f32;
                }
            }
        }
        // slot instanced: model = translasi -dist di x
        if road {
            for (k, it) in m.inst.iter().enumerate() {
                let (tu, _, _) = mat_u[it.mat];
                let (fc, fr) = fog_for("O", it.mat);
                let on = fc[3] > 0.0 || fr[0] > 0.0;
                let model = Mat4::from_translation(Vec3::new(-dist, 0.0, 0.0));
                write_slot(no + k, model, &tu, fc, fr, on, &mut staging);
            }
        }

        // kamera
        let cam_world = self.antara(&sc.f_cam, f * 16, 16, u);
        let fov_deg = {
            let a = sc.f_cam[f * 16 + 12];
            a + (sc.f_cam.get((f + 1) * 16 + 12).copied().unwrap_or(a) - a) * u
        };
        let env_i = sc.f_cam[f * 16 + 13];
        let sweep = sc.f_cam[f * 16 + 14];

        // lampu + shadow light aktif (pertama yang shadow && intensity>0)
        let mut shadow_light: Option<usize> = None;
        for i in 0..nl {
            if m.lights[i].shadow && m.lights[i].lunak <= 0.0 && sc.f_light[(f * nl + i) * 7 + 6] > 0.0 {
                shadow_light = Some(i);
                break;
            }
        }

        // transparan digambar dari yang terjauh ke yang terdekat
        let cam_pos = cam_world.w_axis.truncate();
        let tembus: Vec<bool> =
            (0..no).map(|i| mat_u[m.objs[i].mat].1 || sc.kartun.as_ref().is_some_and(|k| k.alfa_di(f * no + i) < 0.998)).collect();
        let mut transparent: Vec<(f32, usize)> = (0..no)
            .filter(|&i| visible[i] && tembus[i])
            .map(|i| {
                let role = mat_u[m.objs[i].mat].2;
                let c = models[i].transform_point3({
                    let k = self.geos[m.objs[i].geo].kotak;
                    (k.0 + k.1) * 0.5
                });
                // bayangan kontak menempel di lantai: selalu paling dulu
                (if role == 3.0 { f32::MAX } else { c.distance_squared(cam_pos) }, i)
            })
            .collect();
        transparent.sort_by(|a, b| b.0.total_cmp(&a.0));

        FramePrep {
            f,
            staging,
            transparent: transparent.into_iter().map(|x| x.1).collect(),
            models,
            visible,
            road,
            cam_world,
            fov_deg,
            env_i,
            sweep,
            shadow_light,
            tembus,
            mat_role: mat_u.iter().map(|x| x.2).collect(),
        }
    }

    // bangun vertex sparks + mist untuk frame ini, tulis ke buffer dinamis
    fn update_particles(&self, f: usize, cam_world: Mat4) -> (u32, u32) {
        let sc = &self.scene;
        let mut spark_verts: u32 = 0;
        let n = sc.f_spkn.get(f).copied().unwrap_or(0) as usize;
        if n > 0 {
            let off = self.spark_offsets[f] as usize;
            let mut verts: Vec<SparkVertex> = Vec::with_capacity(n * 36);
            for i in 0..n {
                let p = &sc.f_spk[(off + i) * 15..(off + i) * 15 + 15];
                let col = [p[12], p[13], p[14]];
                for ci in BOX_TRIS {
                    let c = BOX_CORNERS[ci];
                    verts.push(SparkVertex {
                        pos: [
                            p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3],
                            p[4] * c[0] + p[5] * c[1] + p[6] * c[2] + p[7],
                            p[8] * c[0] + p[9] * c[1] + p[10] * c[2] + p[11],
                        ],
                        col,
                    });
                }
            }
            spark_verts = verts.len() as u32;
            self.queue.write_buffer(&self.spark_buf, 0, bytemuck::cast_slice(&verts));
        }
        let mut mist_verts: u32 = 0;
        let nmist = sc.meta.mist;
        if nmist > 0 {
            let right = cam_world.x_axis.truncate().normalize();
            let up = cam_world.y_axis.truncate().normalize();
            let mut verts: Vec<MistVertex> = Vec::with_capacity(nmist * 6);
            let quad_uv = [[0.0f32, 0.0f32], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            for i in 0..nmist {
                let q = &sc.f_mist[(f * nmist + i) * 5..(f * nmist + i) * 5 + 5];
                if q[4] <= 0.0 {
                    continue;
                }
                let center = Vec3::new(q[0], q[1], q[2]);
                let alpha = q[4] * 0.5;
                let mut cv: Vec<MistVertex> = Vec::with_capacity(4);
                for [u, v] in quad_uv {
                    let pos = center + (right * (u - 0.5) + up * (v - 0.5)) * q[3];
                    cv.push(MistVertex {
                        pos: pos.to_array(),
                        uv: [u, v],
                        alpha,
                        _pad: 0.0,
                    });
                }
                verts.extend_from_slice(&[cv[0], cv[1], cv[2], cv[0], cv[2], cv[3]]);
            }
            mist_verts = verts.len() as u32;
            if mist_verts > 0 {
                self.queue.write_buffer(&self.mist_buf, 0, bytemuck::cast_slice(&verts));
            }
        }
        (spark_verts, mist_verts)
    }

    // objek buram yang terlihat lewat `vp`; `kotak` = batas dunia objek bertulang frame ini
    fn daftar(&self, prep: &FramePrep, vp: &Mat4, kotak: &HashMap<usize, (Vec3, Vec3)>, saring: impl Fn(usize) -> bool) -> Vec<Draw> {
        let objs = &self.scene.meta.objs;
        let mut v: Vec<(f32, Draw)> = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            if !prep.visible[i] || prep.tembus[i] || !saring(i) {
                continue;
            }
            let g = &self.geos[o.geo];
            let (mvp, k) = match kotak.get(&i) {
                Some(k) => (*vp, k),
                None => (*vp * prep.models[i], &g.kotak),
            };
            if !terlihat(&mvp, k) {
                continue;
            }
            let dekat = |k: &(Vec3, Vec3)| (mvp * ((k.0 + k.1) * 0.5).extend(1.0)).w;
            if g.potong.is_empty() {
                v.push((dekat(k), Draw { obj: i, awal: 0, n: g.n_idx }));
            }
            v.extend(
                g.potong.iter().filter(|p| terlihat(&mvp, &p.kotak)).map(|p| (dekat(&p.kotak), Draw { obj: i, awal: p.awal, n: p.n })),
            );
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0)); // depan dulu: piksel di belakangnya tidak perlu dihitung
        v.into_iter().map(|x| x.1).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scene(
        &self,
        rp: &mut wgpu::RenderPass<'_>,
        prep: &FramePrep,
        buram: &[Draw],
        global_bg: &wgpu::BindGroup,
        env_bg: &wgpu::BindGroup,
        mirror_bg: &wgpu::BindGroup,
        mirror: bool,
        spark_verts: u32,
        mist_verts: u32,
    ) {
        let m = &self.scene.meta;
        let no = m.objs.len();
        if prep.road && !mirror {
            rp.set_pipeline(&self.pipe_opaque);
            rp.set_bind_group(0, global_bg, &[]);
            rp.set_bind_group(3, &self.bg_shadow, &[]);
            rp.set_bind_group(4, env_bg, &[]);
            rp.set_bind_group(5, mirror_bg, &[]);
            rp.set_bind_group(6, &self.bg_anim, &[]);
            for k in 0..m.inst.len() {
                if let Some(g) = self.inst_geos.get(&k) {
                    let mat = m.inst[k].mat;
                    rp.set_bind_group(1, &self.bg_objs[no + k], &[]);
                    rp.set_bind_group(2, &self.bg_mats[mat], &[]);
                    rp.set_vertex_buffer(0, g.vbuf.slice(..));
                    rp.set_index_buffer(g.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..g.n_idx, 0, 0..1);
                }
            }
        }
        if !mirror && spark_verts > 0 {
            rp.set_pipeline(&self.pipe_spark);
            rp.set_bind_group(0, global_bg, &[]);
            rp.set_vertex_buffer(0, self.spark_buf.slice(..));
            rp.draw(0..spark_verts, 0..1);
        }
        rp.set_pipeline(if mirror { &self.pipe_mirror } else { &self.pipe_opaque });
        rp.set_bind_group(0, global_bg, &[]);
        rp.set_bind_group(3, &self.bg_shadow, &[]);
        rp.set_bind_group(4, env_bg, &[]);
        rp.set_bind_group(5, mirror_bg, &[]);
        rp.set_bind_group(6, &self.bg_anim, &[]);
        let draw = |rp: &mut wgpu::RenderPass<'_>, i: usize, r: std::ops::Range<u32>| {
            let g = &self.geos[m.objs[i].geo];
            rp.set_bind_group(1, &self.bg_objs[i], &[]);
            rp.set_bind_group(2, &self.bg_mats[m.objs[i].mat], &[]);
            rp.set_vertex_buffer(0, g.vbuf.slice(..));
            rp.set_index_buffer(g.ibuf.slice(..), wgpu::IndexFormat::Uint32);
            rp.draw_indexed(r, 0, 0..1);
        };
        if mirror {
            for d in buram {
                draw(rp, d.obj, d.awal..d.awal + d.n);
            }
        } else {
            // bahan berlubang (alpha mask) harus melihat teksturnya, jadi digambar dengan cara biasa
            let lubang = |d: &&Draw| {
                !self.dalam_dulu ||
                m.mats[m.objs[d.obj].mat].potong || self.scene.kartun.as_ref().is_some_and(|k| k.kena_potong[d.obj])
            };
            rp.set_pipeline(&self.pipe_dalam);
            for d in buram.iter().filter(|d| !lubang(d)) {
                draw(rp, d.obj, d.awal..d.awal + d.n);
            }
            rp.set_pipeline(&self.pipe_sama);
            for d in buram.iter().rev().filter(|d| !lubang(d)) {
                draw(rp, d.obj, d.awal..d.awal + d.n);
            }
            rp.set_pipeline(&self.pipe_opaque);
            for d in buram.iter().filter(lubang) {
                draw(rp, d.obj, d.awal..d.awal + d.n);
            }
            // langit terakhir: hanya di piksel yang masih kosong
            rp.set_pipeline(&self.pipe_bg);
            rp.draw(0..3, 0..1);
            rp.set_pipeline(&self.pipe_transparent);
            rp.set_bind_group(3, &self.bg_shadow, &[]);
            rp.set_bind_group(5, mirror_bg, &[]);
            rp.set_bind_group(6, &self.bg_anim, &[]);
        }
        if !mirror {
            for &i in &prep.transparent {
                let add = prep.mat_role[m.objs[i].mat] == 5.0;
                // kaca dan benda tembus pandang: hanya permukaan terdepannya yang terlihat
                if self.dalam_dulu && self.scene.kartun.as_ref().is_some_and(|k| k.nyata || k.alfa_di(prep.f * no + i) < 0.998) {
                    rp.set_pipeline(&self.pipe_dalam);
                    draw(rp, i, 0..self.geos[m.objs[i].geo].n_idx);
                }
                rp.set_pipeline(if add { &self.pipe_add } else { &self.pipe_transparent });
                draw(rp, i, 0..self.geos[m.objs[i].geo].n_idx);
            }
        }
        if !mirror && mist_verts > 0 {
            rp.set_pipeline(&self.pipe_mist);
            rp.set_bind_group(0, global_bg, &[]);
            rp.set_vertex_buffer(0, self.mist_buf.slice(..));
            rp.draw(0..mist_verts, 0..1);
        }
    }

    fn grade(&self, f: usize) -> Grade {
        let m = &self.scene.meta;
        if self.post_enabled {
            Grade::at(&self.scene.teks, f as f32 / m.fps, m.frames as f32 / m.fps)
        } else {
            Grade::default()
        }
    }

    // kirim satu frame ke GPU tanpa menunggu selesai
    // jumlah saat yang dirata-rata untuk frame ini: makin jauh geraknya di layar makin banyak
    fn n_blur(&self, f: usize, w: u32, h: u32) -> usize {
        let m = &self.scene.meta;
        if self.blur_gerak <= 0.0 || f + 1 >= m.frames {
            return 1;
        }
        let sc = &self.scene;
        let no = m.objs.len();
        let kam = |f: usize| sc.mat4_at(&sc.f_cam, f * 16);
        let (k0, k1) = (kam(f), kam(f + 1));
        // potongan kamera: jangan mencampur dua adegan
        let jarak = sc.kartun.as_ref().map_or(5.0, |k| k.jarak[f]);
        if k0.w_axis.distance(k1.w_axis) > jarak * 0.5 || k0.z_axis.dot(k1.z_axis) < 0.94 {
            return 1;
        }
        let vp = |k: Mat4, f: usize| {
            perspective_wgpu(sc.f_cam[f * 16 + 12].to_radians(), w as f32 / h as f32, 0.01, 900.0) * k.inverse()
        };
        let (v0, v1) = (vp(k0, f), vp(k1, f + 1));
        let mut geser = 0f32;
        let mut titik = |a: Vec3, b: Vec3| {
            let (p, q) = (v0 * a.extend(1.0), v1 * b.extend(1.0));
            if p.w > 0.05 && q.w > 0.05 {
                let (p, q) = (p.truncate() / p.w, q.truncate() / q.w);
                if p.x.abs() < 1.1 && p.y.abs() < 1.1 {
                    geser = geser.max(((p.x - q.x) * w as f32 * 0.5).hypot((p.y - q.y) * h as f32 * 0.5));
                }
            }
        };
        let depan = k0.transform_point3(Vec3::new(0.0, 0.0, -jarak));
        titik(depan, depan);
        for i in 0..no {
            if sc.f_vis[f * no + i] == 0 {
                continue;
            }
            let (a, b) = (sc.mat4_at(&sc.f_mat4, (f * no + i) * 12), sc.mat4_at(&sc.f_mat4, ((f + 1) * no + i) * 12));
            if a == b {
                continue;
            }
            let k = self.geos[m.objs[i].geo].kotak;
            for j in 0..8 {
                let c = Vec3::new(if j & 1 > 0 { k.1.x } else { k.0.x }, if j & 2 > 0 { k.1.y } else { k.0.y }, if j & 4 > 0 { k.1.z } else { k.0.z });
                titik(a.transform_point3(c), b.transform_point3(c));
            }
        }
        if let Some(k) = &sc.kartun {
            for (a, b) in k.titik_tulang(f).into_iter().zip(k.titik_tulang(f + 1)) {
                titik(a, b);
            }
        }
        ((geser * self.blur_gerak / 2.5).ceil() as usize).clamp(1, self.mutu.maks_blur)
    }

    fn submit_frame(&mut self, f: usize, w: u32, h: u32) -> InFlight {
        let n = self.n_blur(f, w, h).max(self.mutu.min_saat);
        for k in 0..n - 1 {
            self.submit_saat(f, k, n, w, h);
        }
        self.submit_saat(f, n - 1, n, w, h).unwrap()
    }

    // gambar satu saat (ke-k dari n) pada frame f; yang terakhir menutup rata-rata dan mengirim hasilnya
    fn submit_saat(&mut self, f: usize, k_saat: usize, n_saat: usize, w: u32, h: u32) -> Option<InFlight> {
        // potongan kamera dan adegan diam: semua saat memakai waktu yang sama
        let bergerak = self.n_blur(f, w, h) > 1;
        let u = if bergerak { (k_saat as f32 + 0.5) / n_saat as f32 * self.blur_gerak } else { 0.0 };
        let fase = if n_saat > 1 { (k_saat as f32 * 0.618034).fract() } else { 0.0 };
        self.ensure_targets(w, h);
        self.ensure_teks(w, h);
        self.ensure_label(w, h);
        self.ensure_takarir(f, w, h);
        let focus_m = self.scene.f_focus.get(f).copied().unwrap_or(0.0);
        let use_dof = focus_m > 0.0;
        let use_post = use_dof || self.post_enabled;
        let use_ao = self.scene.kartun.is_some();
        let use_post = use_post || use_ao;
        if use_post {
            self.ensure_post_targets(w, h);
        }
        let prep = self.prepare(f, u);
        let titik = self.scene.kartun.as_ref().map_or(vec![], |k| {
            let c = prep.cam_world;
            k.partikel(f, u, c.x_axis.truncate().normalize(), c.y_axis.truncate().normalize(), c.w_axis.truncate())
        });
        let n_partikel = titik.len() as u32;
        if n_partikel > 0 {
            let isi: &[u8] = bytemuck::cast_slice(&titik);
            if self.partikel_buf.as_ref().is_none_or(|b| b.size() < isi.len() as u64) {
                self.partikel_buf = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("partikel"),
                    size: (isi.len() as u64 * 3 / 2).next_multiple_of(4),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            self.queue.write_buffer(self.partikel_buf.as_ref().unwrap(), 0, isi);
        }
        if prep.road {
            self.ensure_instanced();
        }
        let sc = &self.scene;
        let m = &sc.meta;
        self.queue.write_buffer(&self.obj_uniforms, 0, &prep.staging);
        let mut kotak = HashMap::new();
        if let Some(k) = &sc.kartun {
            let (joint, bobot, k_tulang) = k.frame(f, u);
            kotak = k_tulang;
            self.queue.write_buffer(&self.joint_buf, 0, bytemuck::cast_slice(&joint));
            self.queue.write_buffer(&self.bobot_buf, 0, bytemuck::cast_slice(&bobot));
        }

        let aspect = w as f32 / h as f32;
        let cam_world = prep.cam_world;
        let cam_pos = cam_world.w_axis.truncate();
        let view = cam_world.inverse();
        let nyata = sc.kartun.as_ref().filter(|k| k.nyata);
        let dekat = nyata.map_or(0.1, |k| (k.jarak[f] * 0.04).min(0.1));
        let proj = perspective_wgpu(prep.fov_deg.to_radians(), aspect, dekat, 900.0);
        // geser pecahan piksel tiap saat: sekalian menghaluskan tepi
        let geser = if n_saat > 1 {
            let halton = |mut i: usize, b: usize| {
                let (mut f, mut r) = (1.0f32, 0.0);
                while i > 0 {
                    f /= b as f32;
                    r += f * (i % b) as f32;
                    i /= b;
                }
                r - 0.5
            };
            Vec3::new(halton(k_saat + 1, 2) * 2.0 / w as f32, halton(k_saat + 1, 3) * 2.0 / h as f32, 0.0)
        } else {
            Vec3::ZERO
        };
        let vp = Mat4::from_translation(geser) * proj * view;
        let right = cam_world.x_axis.truncate().normalize();
        let up = cam_world.y_axis.truncate().normalize();
        let fwd = (-cam_world.z_axis).truncate().normalize();
        let tan_half = (prep.fov_deg.to_radians() * 0.5).tan();

        // shadow VP
        let mut shadow_vp = Mat4::IDENTITY;
        let mut shadow_enabled = 0.0f32;
        let mut shadow_bias = 0.0002f32;
        let mut shadow_soft = 1.5f32;
        let mut normal_geser = 0.0f32;
        if let Some(si) = prep.shadow_light {
            let l = &m.lights[si];
            let base = (f * m.lights.len() + si) * 7;
            let pos = Vec3::new(sc.f_light[base], sc.f_light[base + 1], sc.f_light[base + 2]);
            let tgt = Vec3::new(sc.f_light[base + 3], sc.f_light[base + 4], sc.f_light[base + 5]);
            if l.typ == "SpotLight" {
                let d = (tgt - pos).length();
                let upv = if (tgt - pos).normalize().dot(Vec3::Y).abs() > 0.95 {
                    Vec3::X
                } else {
                    Vec3::Y
                };
                let v = glam::camera::rh::view::look_at_mat4(pos, tgt, upv);
                let p = perspective_wgpu(l.angle * 2.0, 1.0, 0.5, d + 30.0);
                shadow_vp = p * v;
                shadow_bias = 0.0005;
                shadow_soft = 3.5;
            } else {
                // directional: ortho mengelilingi target
                let dir = (tgt - pos).normalize();
                let center = tgt;
                let eye = center - dir * 40.0;
                let upv = if dir.dot(Vec3::Y).abs() > 0.95 { Vec3::X } else { Vec3::Y };
                let v = glam::camera::rh::view::look_at_mat4(eye, center, upv);
                shadow_vp = ortho_wgpu(-18.0, 18.0, -18.0, 18.0, 1.0, 90.0) * v;
                shadow_bias = 0.001;
                if let Some(k) = &sc.kartun {
                    // bias kecil + geser sepanjang normal sesuai ukuran texel, supaya bayangan menempel di kaki
                    let r = k.radius[f];
                    shadow_vp = ortho_wgpu(-r, r, -r, r, -60.0, 140.0) * v;
                    let texel = 2.0 * r / SHADOW_KARTUN as f32;
                    shadow_bias = texel * 1.5 / 200.0;
                    normal_geser = texel * 2.0;
                    shadow_soft = (0.012 / texel).clamp(1.2, 6.0);
                }
            }
            shadow_enabled = 1.0;
        }

        // global uniform
        let mut gu = GlobalU { data: [0.0; GLOBAL_FLOATS] };
        gu.set_mat(G_VP, vp);
        gu.set4(G_CAMPOS, cam_pos.extend(normal_geser));
        gu.set4(G_RIGHT, right.extend(tan_half * aspect));
        gu.set4(G_UP, up.extend(tan_half));
        gu.set4(G_FWD, fwd.extend(0.0));
        let exposure = nyata.map_or(if prep.road { 0.92 / 0.6 } else { 1.0 / 0.6 }, |k| k.pajanan);
        // latar dari peta langit, atau satu warna (studio)
        let langit = match &sc.kartun {
            Some(k) => k.latar.is_none(),
            None => prep.road,
        };
        let cermin = match &sc.kartun {
            Some(k) => k.lantai.is_some(),
            None => !prep.road,
        };
        let lantai = sc.kartun.as_ref().and_then(|k| k.lantai).unwrap_or(0.0);
        gu.set4(
            G_EXPO,
            Vec4::new(exposure, prep.env_i, prep.sweep, if langit { 1.0 } else { 0.0 }),
        );
        let bg = if let Some(k) = &sc.kartun {
            let c = k.latar.unwrap_or([0.0; 3]);
            [c[0], c[1], c[2], if k.nyata { 0.0 } else { 1.0 }]
        } else if prep.road {
            [0.0; 4]
        } else {
            [FOG_A.0[0], FOG_A.0[1], FOG_A.0[2], 0.0]
        };
        gu.set4(G_BG, Vec4::from_array(bg));
        gu.set_mat(G_SHADOW_VP, shadow_vp);
        gu.set4(G_SHADOW_P, Vec4::new(shadow_enabled, shadow_bias, 0.0, shadow_soft));
        gu.set4(
            G_ATUR,
            Vec4::new(nyata.is_some() as u8 as f32, self.mutu.pantul, self.mutu.cahaya, lantai),
        );
        gu.set4(G_LAYAR, Vec4::new(w as f32, h as f32, 0.0, 0.0));
        if let Some(k) = &sc.kartun {
            gu.set4(G_POTONG, Vec4::from_array(k.potong[f]));
            gu.set4(G_WPOTONG, Vec3::from_array(k.warna_potong).extend(k.ukuran));
        }
        let mut vp_bayang: Vec<Mat4> = Vec::new();
        // lampu
        let aktif = (0..m.lights.len()).filter(|i| sc.f_light[(f * m.lights.len() + i) * 7 + 6] > 0.0);
        let mut aktif: Vec<usize> = aktif.collect();
        if aktif.len() > MAX_LIGHTS {
            let ke = cam_pos + fwd * sc.kartun.as_ref().map_or(5.0, |k| k.jarak[f]);
            let terang = |i: usize| {
                let b = &sc.f_light[(f * m.lights.len() + i) * 7..];
                if m.lights[i].typ == "DirectionalLight" { f32::MAX } else { b[6] / Vec3::new(b[0], b[1], b[2]).distance_squared(ke).max(0.01) }
            };
            aktif.sort_by(|a, b| terang(*b).total_cmp(&terang(*a)));
        }
        for (slot, i) in aktif.into_iter().take(MAX_LIGHTS).enumerate() {
            let l = &m.lights[i];
            let base = (f * m.lights.len() + i) * 7;
            let pos = Vec3::new(sc.f_light[base], sc.f_light[base + 1], sc.f_light[base + 2]);
            let tgt = Vec3::new(sc.f_light[base + 3], sc.f_light[base + 4], sc.f_light[base + 5]);
            let inten = sc.f_light[base + 6];
            let dirv = tgt - pos;
            let dirn = if dirv.length_squared() > 1e-12 {
                dirv.normalize()
            } else {
                Vec3::new(0.0, 0.0, -1.0)
            };
            let (cos_outer, cos_inner, ltype): (f32, f32, f32) = match l.typ.as_str() {
                "SpotLight" => (
                    l.angle.cos(),
                    (l.angle * (1.0 - l.pen)).cos(),
                    1.0,
                ),
                "DirectionalLight" => (0.0, 0.0, 0.0),
                _ => (0.0, 0.0, 2.0),
            };
            let mut shadow_slot = if prep.shadow_light == Some(i) { 1.0 } else { 0.0 };
            if l.lunak > 0.0 && l.typ == "SpotLight" && vp_bayang.len() < self.bayang.len() {
                let d = dirv.length();
                let upv = if dirn.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
                let sudut = (l.angle * 2.0).min(2.6);
                let (n, j) = (d * 0.08, d * 6.0);
                let v = perspective_wgpu(sudut, 1.0, n, j) * glam::camera::rh::view::look_at_mat4(pos, tgt, upv);
                let t = (sudut * 0.5).tan();
                let k = vp_bayang.len();
                gu.set_mat(G_SVP2 + k * 16, v);
                gu.set4(G_SP2 + k * 4, Vec4::new(2.0 * t / BAYANG_SIZE as f32 * 1.5, l.lunak / (2.0 * t), n, j));
                vp_bayang.push(v);
                shadow_slot = 2.0 + k as f32;
            }
            // sama dengan specular_factor di render_eevee.py
            let spec = if l.typ == "SpotLight" && l.scene == "A" && (l.angle - 0.5).abs() > 0.01 { 0.12 } else { 1.0 };
            gu.set4(G_LCOL + slot * 4, Vec3::from_array(l.color).extend(0.0));
            gu.set4(G_LPOS + slot * 4, pos.extend(inten));
            gu.set4(G_LDIR + slot * 4, dirn.extend(cos_outer));
            gu.set4(G_LMISC + slot * 4, Vec4::new(cos_inner, shadow_slot, spec, ltype));
        }
        self.queue.write_buffer(&self.global_buf, 0, bytemuck::cast_slice(&[gu]));
        let mut gu_mirror = gu;
        gu_mirror.data[G_SHADOW_P + 2] = 1.0; // flag mirror ada di shadow_params.z
        self.queue.write_buffer(&self.global_buf_mirror, 0, bytemuck::cast_slice(&[gu_mirror]));
        for (v, (buf, ..)) in vp_bayang.iter().zip(&self.bayang) {
            let mut g = gu;
            g.set_mat(G_SHADOW_VP, *v);
            self.queue.write_buffer(buf, 0, bytemuck::cast_slice(&[g]));
        }
        let (spark_verts, mist_verts) = self.update_particles(f, cam_world);

        if use_post {
            let pt = self.post_targets.as_ref().unwrap();
            let (bw, bh) = (pt.bw, pt.bh);
            let mut pd = PostU { data: [0.0; POST_FLOATS] };
            pd.set4(P_TEXEL, [1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0]);
            self.queue.write_buffer(&self.post_buf_down, 0, bytemuck::cast_slice(&[pd]));
            let mut ph = PostU { data: [0.0; POST_FLOATS] };
            ph.set4(P_TEXEL, [1.0 / bw as f32, 1.0 / bh as f32, 2.3, 0.0]);
            self.queue.write_buffer(&self.post_buf_blur_h, 0, bytemuck::cast_slice(&[ph]));
            let mut pv = PostU { data: [0.0; POST_FLOATS] };
            pv.set4(P_TEXEL, [1.0 / bw as f32, 1.0 / bh as f32, 0.0, 2.3]);
            self.queue.write_buffer(&self.post_buf_blur_v, 0, bytemuck::cast_slice(&[pv]));
            // fade & flash seperti draw() di main.js
            let grade = self.grade(f);
            let focal_mm = 12.0 / (prep.fov_deg.to_radians() * 0.5).tan();
            let mut pc = PostU { data: [0.0; POST_FLOATS] };
            pc.set4(P_TEXEL, [1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0]);
            pc.set4(
                P_PARAMS,
                [
                    sc.kartun.as_ref().map_or(1.0, |k| k.blur[f]),
                    if self.post_enabled { 1.0 } else { 0.0 },
                    if self.post_enabled { 1.0 } else { 0.0 },
                    if use_ao { 1.0 } else { 0.0 },
                ],
            );
            pc.set4(P_DOF, [focus_m, focal_mm, h as f32, if use_dof { 1.0 } else { 0.0 }]);
            pc.set4(P_FADE, [grade.fade, grade.flash, dekat, 900.0]);
            pc.set4(P_MISC, [40.0 * h as f32 / 1080.0, w as f32 / h as f32, tan_half * aspect, tan_half]);
            self.queue.write_buffer(&self.post_buf_composite, 0, bytemuck::cast_slice(&[pc]));
            pc.set4(20, [nyata.map_or(1.0, |k| k.ukuran * 0.5), nyata.is_some() as u8 as f32, nyata.map_or(1.0, |k| k.ukuran), fase]);
            for (buf, d) in self.post_buf_gi.iter().zip([[1.0, 0.0], [0.0, 1.0]]) {
                let mut q = pc;
                q.set4(P_TEXEL, [0.0, 0.0, d[0], d[1]]);
                self.queue.write_buffer(buf, 0, bytemuck::cast_slice(&[q]));
            }
            self.queue.write_buffer(&self.post_buf_composite, 0, bytemuck::cast_slice(&[pc]));
            for (buf, d) in self.post_buf_ao.iter().zip([[2.6 / w as f32, 0.0], [0.0, 2.6 / h as f32]]) {
                pc.set4(P_TEXEL, [1.0 / w as f32, 1.0 / h as f32, d[0], d[1]]);
                self.queue.write_buffer(buf, 0, bytemuck::cast_slice(&[pc]));
            }
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let mut waktu = self.waktu.take();
        if let Some(w) = &mut waktu {
            w.nama.clear();
        }
        tanda(&mut waktu, &mut encoder, "");

        // pass bayangan: lampu utama, lalu tiap lampu sorot berbayang
        let utama = prep.shadow_light.is_some().then(|| (self.shadow_tex.create_view(&Default::default()), shadow_vp, &self.bg_global));
        let tambahan = vp_bayang.iter().zip(&self.bayang).map(|(v, (_, bg, view))| (view.clone(), *v, bg));
        for (peta, vp_b, bg) in utama.into_iter().chain(tambahan) {
            let mut sp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &peta,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            sp.set_pipeline(&self.pipe_shadow);
            sp.set_bind_group(0, bg, &[]);
            sp.set_bind_group(6, &self.bg_anim, &[]);
            let kena = |i: usize| sc.kartun.as_ref().is_some_and(|k| k.kena_potong[i]);
            let mut tadi = false;
            for d in self.daftar(&prep, &vp_b, &kotak, |i| m.objs[i].cast) {
                let g = &self.geos[m.objs[d.obj].geo];
                if kena(d.obj) != tadi {
                    tadi = !tadi;
                    sp.set_pipeline(if tadi { &self.pipe_shadow_potong } else { &self.pipe_shadow });
                }
                sp.set_bind_group(1, &self.bg_objs[d.obj], &[]);
                sp.set_vertex_buffer(0, g.vbuf.slice(..));
                sp.set_index_buffer(g.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                sp.draw_indexed(d.awal..d.awal + d.n, 0, 0..1);
            }
        }
        tanda(&mut waktu, &mut encoder, "shadows");

        let t = self.targets.as_ref().unwrap();
        let view = |x: &wgpu::Texture| x.create_view(&wgpu::TextureViewDescriptor::default());
        let (msaa_view, resolve_view, depth_view) = (view(&t.msaa), view(&t.resolve), view(&t.depth));
        let env_bg = &self.bg_env[if prep.road || sc.kartun.is_some() { 1 } else { 0 }];
        // pass refleksi planar (studio saja): scene dimirorkan terhadap bidang y=0
        if cermin {
            let latar_cermin = sc.kartun.as_ref().and_then(|k| k.latar).unwrap_or(FOG_A.0);
            let (m_msaa, m_resolve, m_depth) = (view(&t.mirror_msaa), mip_view(&t.mirror_resolve, 0), view(&t.mirror_depth));
            let mut mp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mirror"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &m_msaa,
                    depth_slice: None,
                    resolve_target: Some(&m_resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: latar_cermin[0] as f64,
                            g: latar_cermin[1] as f64,
                            b: latar_cermin[2] as f64,
                            a: 3.0, // anggap latar 3 m di atas lantai
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &m_depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // lantai reflektor sendiri tidak ikut di pass pantulan
            let balik = vp * Mat4::from_translation(Vec3::Y * 2.0 * lantai) * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
            let buram = self.daftar(&prep, &balik, &kotak, |i| prep.mat_role[m.objs[i].mat] != 4.0);
            self.draw_scene(&mut mp, &prep, &buram, &self.bg_global_mirror, env_bg, &self.bg_mirror_dummy, true, 0, 0);
            drop(mp);
            for (src, dst) in &t.mirror_mips {
                run_post_pass(&mut encoder, &self.pipe_half, &self.bg_post_down, src, dst, &[]);
            }
            tanda(&mut waktu, &mut encoder, "mirror");
        }
        // gambar pendahuluan setengah resolusi: sumber pantulan antar-benda, cahaya pantul, dan kaca
        if nyata.is_some() {
            gu.data[G_SHADOW_P + 2] = 2.0;
            self.queue.write_buffer(&self.global_buf_pra, 0, bytemuck::cast_slice(&[gu]));
            let target = mip_view(&t.pra, 0);
            let mut pp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pra"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.pra_depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pp.set_pipeline(&self.pipe_pra);
            pp.set_bind_group(0, &self.bg_global_pra, &[]);
            pp.set_bind_group(3, &self.bg_shadow, &[]);
            pp.set_bind_group(4, env_bg, &[]);
            pp.set_bind_group(5, &self.bg_mirror_dummy, &[]);
            pp.set_bind_group(6, &self.bg_anim, &[]);
            for d in self.daftar(&prep, &vp, &kotak, |_| true) {
                let g = &self.geos[m.objs[d.obj].geo];
                pp.set_bind_group(1, &self.bg_objs[d.obj], &[]);
                pp.set_bind_group(2, &self.bg_mats[m.objs[d.obj].mat], &[]);
                pp.set_vertex_buffer(0, g.vbuf.slice(..));
                pp.set_index_buffer(g.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pp.draw_indexed(d.awal..d.awal + d.n, 0, 0..1);
            }
            pp.set_pipeline(&self.pipe_bg_pra);
            pp.draw(0..3, 0..1);
            drop(pp);
            for (src, dst) in &t.pra_mips {
                run_post_pass(&mut encoder, &self.pipe_half, &self.bg_post_down, src, dst, &[]);
            }
            if self.mutu.cahaya > 0.0 {
                let d: &[_] = &[(2, &t.bg_pra_lin)];
                run_post_pass(&mut encoder, &self.pipe_gi[0], &self.bg_post_gi[0], &t.bg_pra, &t.gi[0].0, d);
                run_post_pass(&mut encoder, &self.pipe_gi[1], &self.bg_post_gi[0], &t.gi[0].1, &t.gi[1].0, d);
                run_post_pass(&mut encoder, &self.pipe_gi[1], &self.bg_post_gi[1], &t.gi[1].1, &t.gi[0].0, d);
            }
            tanda(&mut waktu, &mut encoder, "prepass+GI");
        }
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let buram = self.daftar(&prep, &vp, &kotak, |_| true);
            self.draw_scene(&mut rp, &prep, &buram, &self.bg_global, env_bg, &t.bg_mirror, false, spark_verts, mist_verts);
            if n_partikel > 0 {
                rp.set_pipeline(&self.pipe_partikel);
                rp.set_bind_group(0, &self.bg_global, &[]);
                rp.set_vertex_buffer(0, self.partikel_buf.as_ref().unwrap().slice(..));
                rp.draw(0..n_partikel, 0..1);
            }
            drop(rp);
        }
        tanda(&mut waktu, &mut encoder, "main");

        let mut copy_src = &t.resolve;
        if use_post {
            let pt = self.post_targets.as_ref().unwrap();
            run_post_pass(&mut encoder, &self.pipe_lin, &self.bg_post_composite, &t.bg_depth, &t.lin, &[]);
            if use_ao {
                let [(va, ba), (vb, bb)] = &t.ao;
                let [h, v] = &self.bg_post_ao;
                let d: &[_] = &[(2, &t.bg_lin)];
                run_post_pass(&mut encoder, &self.pipe_ao, h, &t.bg_scene, va, d);
                run_post_pass(&mut encoder, &self.pipe_ao_blur, h, ba, vb, d);
                run_post_pass(&mut encoder, &self.pipe_ao_blur, v, bb, va, d);
            }
            tanda(&mut waktu, &mut encoder, "depth+AO");
            if self.post_enabled {
                let (a, b, c) = (view(&pt.a), view(&pt.b), view(&pt.c));
                run_post_pass(&mut encoder, &self.pipe_post_down, &self.bg_post_down, &t.bg_scene, &a, &[]);
                run_post_pass(&mut encoder, &self.pipe_post_blur, &self.bg_post_blur_h, &pt.bg_a, &b, &[]);
                run_post_pass(&mut encoder, &self.pipe_post_blur, &self.bg_post_blur_v, &pt.bg_b, &c, &[]);
            }
            tanda(&mut waktu, &mut encoder, "bloom");
            let out_view = view(&t.out);
            run_post_pass(
                &mut encoder,
                &self.pipe_post_composite,
                &self.bg_post_composite,
                &t.bg_scene,
                &out_view,
                &[(2, &t.bg_lin), (3, &pt.bg_bloom)],
            );
            copy_src = &t.out;
        }
        tanda(&mut waktu, &mut encoder, "composite");

        if n_saat > 1 {
            let mut akum = |target: &wgpu::TextureView, pipa: &wgpu::RenderPipeline, src: &wgpu::BindGroup, mulai: bool, bobot: f64| {
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("akum"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: if mulai { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rp.set_pipeline(pipa);
                rp.set_blend_constant(wgpu::Color { r: bobot, g: bobot, b: bobot, a: bobot });
                rp.set_bind_group(0, src, &[]);
                rp.draw(0..3, 0..1);
            };
            akum(&t.akum, &self.pipe_akum[0], &t.bg_akhir[use_post as usize], k_saat == 0, 1.0 / n_saat as f64);
            if k_saat + 1 < n_saat {
                self.waktu = waktu;
                self.queue.submit(Some(encoder.finish()));
                return None;
            }
            akum(&view(copy_src), &self.pipe_akum[1], &t.bg_akum, true, 1.0);
        }
        self.label_pass(&mut encoder, f, w, h, &view(copy_src));
        if self.post_enabled {
            self.teks_pass(&mut encoder, f, w, h, &view(copy_src));
        }
        self.takarir_pass(&mut encoder, f, w, h, &view(copy_src));

        // readback: NV12 (video) atau RGBA (PNG)
        let bagian: Vec<(&wgpu::Texture, u32, u32, u32)> = if self.nv12 {
            let bg = &t.bg_akhir[use_post as usize];
            for (p, x) in self.pipe_nv12.iter().zip(&t.bidang) {
                run_post_pass(&mut encoder, p, &self.bg_post_down, bg, &view(x), &[]);
            }
            vec![(&t.bidang[0], w, h, w), (&t.bidang[1], w / 2, h / 2, w)]
        } else {
            vec![(copy_src, w, h, w * 4)]
        };
        let ukuran: u32 = bagian.iter().map(|b| align256(b.3) * b.2).sum();
        let staging_buf = self.staging_pool.pop().unwrap_or_else(|| self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("staging"),
            size: ukuran as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        let mut offset = 0u64;
        for (tex, bw, bh, baris) in &bagian {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging_buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(align256(*baris)),
                        rows_per_image: Some(*bh),
                    },
                },
                wgpu::Extent3d { width: *bw, height: *bh, depth_or_array_layers: 1 },
            );
            offset += (align256(*baris) * bh) as u64;
        }
        tanda(&mut waktu, &mut encoder, "readback");
        if let Some(w) = &waktu {
            encoder.resolve_query_set(&w.qs, 0..w.nama.len() as u32, &w.buf, 0);
            encoder.copy_buffer_to_buffer(&w.buf, 0, &w.baca, 0, 256);
        }
        let index = self.queue.submit(Some(encoder.finish()));
        if let Some(w) = &mut waktu {
            w.baca.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::Wait { submission_index: index.clone(), timeout: None });
            {
                let m = w.baca.slice(..).get_mapped_range().expect("read timings");
                let v: Vec<u64> = m.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
                for i in 1..w.nama.len() {
                    w.jumlah[i] += v[i].saturating_sub(v[i - 1]) as f64 * self.queue.get_timestamp_period() as f64 / 1e6;
                }
            }
            w.baca.unmap();
            w.n += 1;
        }
        self.waktu = waktu;
        let (tx, rx) = mpsc::channel();
        staging_buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        Some(InFlight { f, buf: staging_buf, rx, index })
    }

    // siapkan tekstur caption (sekali per ukuran)
    fn ensure_teks(&mut self, w: u32, h: u32) {
        if !self.post_enabled || self.captions.as_ref().is_some_and(|c| c.0 == h) {
            return;
        }
        let sam = self.post_sampler();
        let list = self.scene.teks.label.iter().map(|(n, j, a, b)| {
            let c = Caption::new(n, j, *a, *b, w, h);
            let px: Vec<u8> = c.rgba.iter().flatten().map(|v| (v * 255.0 + 0.5) as u8).collect();
            let tex = upload_texture(&self.device, &self.queue, c.w as u32, c.h as u32, COLOR_FMT, &px);
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("teks"),
                size: 48,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("teks"),
                layout: &self.bgl_teks,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())),
                    },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sam) },
                ],
            });
            CaptionGpu { c, buf, bg }
        });
        self.captions = Some((h, list.collect()));
    }

    fn teks_bg(&self, tex: &wgpu::Texture, sam: &wgpu::Sampler) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("teks"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("teks"),
            layout: &self.bgl_teks,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&tex.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sam) },
            ],
        });
        (buf, bg)
    }

    fn ensure_label(&mut self, w: u32, h: u32) {
        if self.label.as_ref().is_some_and(|c| c.0 == h) {
            return;
        }
        let sam = self.post_sampler();
        let mut v: Vec<LabelGpu> = Vec::new();
        if let Some(k) = self.scene.kartun.as_ref().filter(|k| !k.label.is_empty()) {
            let terang = k.latar.is_some_and(|c| c.iter().sum::<f32>() > 0.9);
            let garis: [u8; 4] = if terang { [40, 44, 48, 255] } else { [235, 240, 245, 255] };
            let titik: [u8; 4] = [255, 150, 40, 255];
            let (tg, tt) = (
                upload_texture(&self.device, &self.queue, 1, 1, COLOR_FMT, &garis),
                upload_texture(&self.device, &self.queue, 1, 1, COLOR_FMT, &titik),
            );
            for (c, kanan) in susun_label(&self.scene, w, h) {
                let px: Vec<u8> = c.rgba.iter().flatten().map(|v| (v * 255.0 + 0.5) as u8).collect();
                let tex = upload_texture(&self.device, &self.queue, c.w as u32, c.h as u32, COLOR_FMT, &px);
                let (bufs, bgs): (Vec<_>, Vec<_>) = [&tex, &tg, &tg, &tt].map(|t| self.teks_bg(t, &sam)).into_iter().unzip();
                v.push(LabelGpu { c, bufs: bufs.try_into().unwrap(), bgs: bgs.try_into().ok().unwrap(), kanan });
            }
        }
        self.label = Some((h, v));
    }

    fn label_pass(&self, encoder: &mut wgpu::CommandEncoder, f: usize, w: u32, h: u32, target: &wgpu::TextureView) {
        let Some((_, daftar)) = &self.label else { return };
        let t = f as f32 / self.scene.meta.fps;
        let g = if self.post_enabled { self.grade(f) } else { Grade { fade: 0.0, flash: 0.0 } };
        let s = skala_teks(w, h);
        let ukuran: Vec<_> = daftar.iter().map(|d| (d.c.w as f32, d.c.h as f32, d.kanan)).collect();
        let v = letak_label(&self.scene, &ukuran, f, w, h);
        if v.is_empty() {
            return;
        }
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("label"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipe_teks);
        let nx = |v: f32| v / w as f32 * 2.0 - 1.0;
        let ny = |v: f32| 1.0 - v / h as f32 * 2.0;
        for LetakLabel { i, titik: a, siku: (bx, by), op, x0, y0 } in v {
            let d = &daftar[i];
            let (tw, th) = (d.c.w as f32, d.c.h as f32);
            // garis miring dari titik ke siku, lalu garis bawah sepanjang tulisan
            let pad = 12.0 * s;
            let ujung = if d.kanan { bx + (tw - pad) * op } else { bx - (tw - pad) * op };
            let siku = (a.0 + (bx - a.0) * op, a.1 + (by - a.1) * op);
            let mut garis = |n: usize, p: (f32, f32), q: (f32, f32), tebal: f32| {
                let l = (q.0 - p.0).hypot(q.1 - p.1);
                let u = [nx(p.0), ny(p.1), nx(q.0), ny(q.1), op, g.fade, g.flash, tebal, 2.0 / w as f32, -2.0 / h as f32, l, 0.0];
                self.queue.write_buffer(&d.bufs[n], 0, bytemuck::cast_slice(&u));
                rp.set_bind_group(0, &d.bgs[n], &[]);
                rp.draw(0..4, 0..1);
            };
            garis(1, a, siku, 2.4 * s);
            if op > 0.99 || t < d.c.end - 0.3 {
                garis(2, siku, (if op > 0.5 { ujung } else { siku.0 }, siku.1), 2.4 * s);
            }
            garis(3, a, (a.0 + 0.01, a.1), 11.0 * s);
            let ot = smoothstep(0.45, 1.0, op);
            let u = [nx(x0), ny(y0), nx(x0 + tw), ny(y0 + th), ot, g.fade, g.flash, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.queue.write_buffer(&d.bufs[0], 0, bytemuck::cast_slice(&u));
            rp.set_bind_group(0, &d.bgs[0], &[]);
            rp.draw(0..4, 0..1);
        }
    }

    fn teks_pass(&self, encoder: &mut wgpu::CommandEncoder, f: usize, w: u32, h: u32, target: &wgpu::TextureView) {
        let (t, g) = (f as f32 / self.scene.meta.fps, self.grade(f));
        let tampil: Vec<_> = self.captions.iter().flat_map(|c| &c.1).filter_map(|c| Some((c, c.c.keadaan(t, h)?))).collect();
        if tampil.is_empty() {
            return;
        }
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("teks"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipe_teks);
        for (c, (op, dx)) in tampil {
            let (x, y) = (c.c.x0 as f32 + dx, c.c.y0 as f32);
            let nx = |v: f32| v / w as f32 * 2.0 - 1.0;
            let ny = |v: f32| 1.0 - v / h as f32 * 2.0;
            let u = [nx(x), ny(y), nx(x + c.c.w as f32), ny(y + c.c.h as f32), op, g.fade, g.flash, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.queue.write_buffer(&c.buf, 0, bytemuck::cast_slice(&u));
            rp.set_bind_group(0, &c.bg, &[]);
            rp.draw(0..4, 0..1);
        }
    }

    // caption per kata: hanya halaman yang sedang tampil yang disimpan
    fn ensure_takarir(&mut self, f: usize, w: u32, h: u32) {
        let Some(b) = self.scene.kartun.as_ref().and_then(|k| k.takarir.as_ref()) else { return };
        let Some(i) = b.halaman_di(f as f32 / self.scene.meta.fps + 1e-4) else { return };
        if self.takarir.as_ref().is_some_and(|c| c.0 == (i, w, h)) {
            return;
        }
        let sam = self.post_sampler();
        let v = b.gambar(i, w, h).into_iter().map(|g| {
            let px: Vec<u8> = g.rgba.iter().flatten().map(|v| (v * 255.0 + 0.5) as u8).collect();
            let tex = upload_texture(&self.device, &self.queue, g.w as u32, g.h as u32, COLOR_FMT, &px);
            let (buf, bg) = self.teks_bg(&tex, &sam);
            TakarirGpu { g, buf, bg }
        });
        self.takarir = Some(((i, w, h), v.collect()));
    }

    fn takarir_pass(&self, encoder: &mut wgpu::CommandEncoder, f: usize, w: u32, h: u32, target: &wgpu::TextureView) {
        let t = f as f32 / self.scene.meta.fps + 1e-4;
        let (Some(b), Some(((i, ..), v))) = (self.scene.kartun.as_ref().and_then(|k| k.takarir.as_ref()), &self.takarir) else { return };
        if b.halaman_di(t) != Some(*i) {
            return;
        }
        let hal = &b.halaman[*i];
        let Some(aktif) = hal.kata.iter().rposition(|k| k.mulai <= t) else { return };
        let g = if self.post_enabled { self.grade(f) } else { Grade { fade: 0.0, flash: 0.0 } };
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("takarir"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.pipe_teks);
        // kata aktif sedikit membesar saat mulai diucapkan
        let besar = 1.0 + 0.07 * smoothstep(0.0, 0.09, t - hal.kata[aktif].mulai);
        let banyak = hal.kata.len();
        let lain = (0..banyak).filter(|n| *n != aktif).map(|n| (n, 1.0));
        for (n, s) in lain.chain([(banyak + aktif, besar)]) {
            let q = &v[n];
            let (cx, cy) = (q.g.x0 + q.g.w as f32 * 0.5, q.g.y0 + q.g.h as f32 * 0.5);
            let (dx, dy) = (q.g.w as f32 * 0.5 * s, q.g.h as f32 * 0.5 * s);
            let nx = |v: f32| v / w as f32 * 2.0 - 1.0;
            let ny = |v: f32| 1.0 - v / h as f32 * 2.0;
            let u = [nx(cx - dx), ny(cy - dy), nx(cx + dx), ny(cy + dy), 1.0, g.fade, g.flash, 0.0, 0.0, 0.0, 0.0, 0.0];
            self.queue.write_buffer(&q.buf, 0, bytemuck::cast_slice(&u));
            rp.set_bind_group(0, &q.bg, &[]);
            rp.draw(0..4, 0..1);
        }
    }

    // tunggu satu frame lalu salin rapat ke `out`
    fn collect(&mut self, job: InFlight, w: u32, h: u32, out: &mut Vec<u8>) {
        let _ = self.device.poll(wgpu::PollType::Wait { submission_index: job.index, timeout: None });
        job.rx.recv().expect("map_async did not finish").expect("map_async failed");
        let (baris, n) = if self.nv12 { (w, h + h / 2) } else { (w * 4, h) };
        {
            let mapped = job.buf.slice(..).get_mapped_range().expect("get_mapped_range failed");
            out.clear();
            for row in mapped.chunks_exact(align256(baris) as usize).take(n as usize) {
                out.extend_from_slice(&row[..baris as usize]);
            }
        }
        job.buf.unmap();
        self.staging_pool.push(job.buf);
    }

    // render [a, b) berurutan; GPU, penyalinan, dan `sink` berjalan tumpang-tindih.
    // `sink` menerima (frame, piksel) dan mengembalikan buffer bekas pakai, atau None untuk berhenti.
    fn render_range(&mut self, a: usize, b: usize, w: u32, h: u32, mut sink: impl FnMut(usize, Vec<u8>) -> Option<Vec<u8>>) -> bool {
        let mut queue = VecDeque::new();
        let mut buf = Vec::new();
        let mut next = a;
        while next < b || !queue.is_empty() {
            while next < b && queue.len() < IN_FLIGHT {
                queue.push_back(self.submit_frame(next, w, h));
                next += 1;
            }
            let job = queue.pop_front().unwrap();
            let f = job.f;
            self.collect(job, w, h, &mut buf);
            match sink(f, buf) {
                Some(bekas) => buf = bekas,
                None => return false,
            }
        }
        true
    }
}

fn mip_view(tex: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    tex.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn bloom_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    narrow: &wgpu::TextureView,
    wide: &wgpu::TextureView,
    ao: &wgpu::TextureView,
    sam: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bg-bloom-mix"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(narrow) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(wide) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sam) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(ao) },
        ],
    })
}

fn align256(v: u32) -> u32 {
    (v + 255) & !255
}

#[allow(clippy::too_many_arguments)]
fn run_post_pass(
    encoder: &mut wgpu::CommandEncoder,
    pipe: &wgpu::RenderPipeline,
    bg0: &wgpu::BindGroup,
    bg_src: &wgpu::BindGroup,
    target: &wgpu::TextureView,
    extra: &[(u32, &wgpu::BindGroup)],
) {
    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("post"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rp.set_pipeline(pipe);
    rp.set_bind_group(0, bg0, &[]);
    rp.set_bind_group(1, bg_src, &[]);
    for (idx, bg) in extra {
        rp.set_bind_group(*idx, *bg, &[]);
    }
    rp.draw(0..3, 0..1);
}

struct FramePrep {
    f: usize,
    staging: Vec<u8>,
    transparent: Vec<usize>, // indeks objek, jauh -> dekat
    models: Vec<Mat4>,
    visible: Vec<bool>,
    road: bool,
    cam_world: Mat4,
    fov_deg: f32,
    env_i: f32,
    sweep: f32,
    shadow_light: Option<usize>,
    tembus: Vec<bool>, // per objek
    mat_role: Vec<f32>,
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let file = std::fs::File::create(path).map_err(|e| format!("simpan {}: {e}", path.display()))?;
    PngEncoder::new_with_quality(std::io::BufWriter::new(file), CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("simpan {}: {e}", path.display()))
}

// ---------------------------------------------------------------- program

const PAKAI: &str = "usage:
  render-rust <input> video <out.mp4> [options]                 whole scene to MP4
  render-rust <input> video <a> <b> <out.mp4> [options]         frames a..b-1 to MP4
  render-rust film <out.mp4> <input>:<a>:<b> ... [options]      join several segments into one MP4
  render-rust <input> range <a> <b> <outdir> [w h] [options]    PNG sequence
  render-rust <input> frame <f> <out.png> [w h] [options]       single PNG
  render-rust <input> check [options]                           find layout problems without rendering
  render-rust <input> sheet <out.png> [count] [options]         many moments in one picture (default 12)
  render-rust <input> bench <start> <count> [w h] [options]     measure render speed only
  render-rust --version

<input> is a .glb file, a scene.json, or a folder exported from Three.js

options:
  --size 1280x720             resolution (default 1920x1080)
  --quality fast|medium|high  reflections, bounce light, edge smoothness (default medium)
  --motion-blur 0..1          0.5 looks like a film camera (default: 0.5 realistic, 0 toon)
  --audio <file>              soundtrack for video/film
  --loudness <LUFS>           bring the soundtrack to this loudness, for example -14 for TikTok and YouTube
  --post                      bloom, vignette, captions, fade
  --times 1,4.5,9             moments for sheet, in seconds
  --no-check                  skip the layout check that runs before every render
  --gpu <name|number>         choose a graphics card (Vulkan driver required)
  --encoder x264|amf|nvenc|qsv  best left out: the video chip on your GPU is used automatically. x264 runs on the CPU";

struct Opsi {
    post: bool,
    w: u32,
    h: u32,
    audio: Option<String>,
    lufs: Option<f32>,
    encoder: String,
    mutu: String,
    blur_gerak: Option<f32>,
    periksa: bool,
    saat: Vec<f32>,
}

#[derive(Clone)]
struct Shot {
    dir: PathBuf,
    a: usize,
    b: usize,
}

fn gagal(pesan: &str) -> ! {
    eprintln!("ERROR: {pesan}");
    std::process::exit(1);
}

fn open_renderer(dir: &Path, o: &Opsi) -> Renderer {
    let scene = Scene::load(dir);
    let m = &scene.meta;
    println!(
        "scene {}: {} frames @{}fps, {} objects, {} materials, {} meshes, {} lights",
        dir.display(),
        m.frames,
        m.fps,
        m.objs.len(),
        m.mats.len(),
        m.geos.len(),
        m.lights.len()
    );
    let mut r = Renderer::new(scene);
    r.post_enabled = o.post;
    r.blur_gerak = o.blur_gerak.unwrap_or(r.scene.kartun.as_ref().map_or(0.0, |k| k.blur_gerak)).clamp(0.0, 1.0);
    r.mutu = Mutu::dari(&o.mutu);
    r
}

fn cek_rentang(r: &Renderer, a: usize, b: usize) {
    let n = r.scene.meta.frames;
    if a >= b || b > n {
        gagal(&format!("range {a}..{b} is outside the data (available 0..{n})"));
    }
}

// peringatan tata letak sebelum merender; tidak pernah menghentikan render
fn periksa(sc: &Scene, a: usize, b: usize, o: &Opsi) -> Vec<check::Masalah> {
    if !o.periksa || sc.kartun.is_none() {
        return vec![];
    }
    let t0 = Instant::now();
    let v = check::periksa(sc, a, b, o.w, o.h, o.post);
    check::laporkan(&v, a, b, sc.meta.fps, (o.w, o.h), t0.elapsed().as_secs_f32());
    v
}

// banyak saat dalam satu gambar, tiap petak diberi detik dan nomor frame
fn render_lembar(dir: &Path, out: &Path, banyak: usize, o: &Opsi) {
    let mut r = open_renderer(dir, o);
    let (fps, n) = (r.scene.meta.fps, r.scene.meta.frames);
    let masalah = periksa(&r.scene, 0, n, o);
    let saat: Vec<usize> = if o.saat.is_empty() {
        let banyak = banyak.clamp(1, 40).min(n);
        (0..banyak).map(|i| ((i as f32 + 0.5) / banyak as f32 * n as f32) as usize).collect()
    } else {
        o.saat.iter().map(|t| ((t * fps).round() as usize).min(n - 1)).collect()
    };
    // susunan kolom yang membuat petaknya paling besar dalam 1600x1600
    const MAKS: f32 = 1600.0;
    let muat = |k: usize| (MAKS / k as f32 / o.w as f32).min((MAKS / saat.len().div_ceil(k) as f32 - 40.0) / o.h as f32);
    let kolom = (1..=saat.len()).max_by(|a, b| muat(*a).total_cmp(&muat(*b)).then(b.cmp(a))).unwrap();
    let skala = muat(kolom).min(1.0);
    let (pw, ph) = ((o.w as f32 * skala) as u32 - 6, (o.h as f32 * skala) as u32);
    let (lw, lh) = (kolom as u32 * (pw + 6) + 6, saat.len().div_ceil(kolom) as u32 * (ph + 40) + 6);
    let mut lembar = image::RgbaImage::from_pixel(lw, lh, image::Rgba([24, 26, 30, 255]));
    let font = FontRef::try_from_slice(include_bytes!("../assets/BarlowCondensed-SemiBold.ttf")).unwrap();
    // digambar dua kali lebih besar lalu dikecilkan, supaya tulisannya tetap terbaca
    let (gw, gh) = ((pw * 2).min(o.w), (ph * 2).min(o.h));
    for (i, f) in saat.iter().enumerate() {
        let (x, y) = (6 + (i % kolom) as u32 * (pw + 6), (i / kolom) as u32 * (ph + 40));
        let t = *f as f32 / fps;
        let salah = masalah.iter().any(|m| m.parah && t >= m.mulai - 0.05 && t <= m.selesai + 0.05);
        let cov = draw_text(&font, &format!("{t:.1}s   frame {f}{}", if salah { "   PROBLEM" } else { "" }), 25.0, 4.0, 29.0, pw as usize, 40);
        let warna = if salah { [255.0, 150.0, 40.0] } else { [235.0, 240.0, 245.0] };
        for (j, c) in cov.iter().enumerate().filter(|x| *x.1 > 0.0) {
            let p = lembar.get_pixel_mut(x + j as u32 % pw, y + j as u32 / pw);
            for q in 0..3 {
                p.0[q] = (p.0[q] as f32 * (1.0 - c) + warna[q] * c) as u8;
            }
        }
        r.render_range(*f, f + 1, gw, gh, |_, px| {
            let g = image::RgbaImage::from_raw(gw, gh, px).unwrap();
            let g = image::imageops::resize(&g, pw, ph, image::imageops::FilterType::Triangle);
            image::imageops::replace(&mut lembar, &g, x as i64, y as i64 + 40);
            Some(vec![])
        });
    }
    save_png(out, lw, lh, &lembar).unwrap_or_else(|e| gagal(&e));
    println!("saved: {} ({} moments, {lw}x{lh})", out.display(), saat.len());
}

fn laporan(nama: &str, n: usize, t0: Instant) {
    let s = t0.elapsed().as_secs_f64();
    println!("{nama}: {n} frames in {s:.1}s = {:.1} fps ({:.1} ms/frame)", n as f64 / s, s * 1000.0 / n as f64);
}

fn render_png(r: &mut Renderer, a: usize, b: usize, outdir: &Path, o: &Opsi) {
    std::fs::create_dir_all(outdir).unwrap_or_else(|e| gagal(&format!("cannot create {}: {e}", outdir.display())));
    let n_worker = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (tx, rx) = mpsc::sync_channel::<(usize, Vec<u8>)>(n_worker);
    let rx = std::sync::Mutex::new(rx);
    let (back_tx, back_rx) = mpsc::channel::<Vec<u8>>();
    std::thread::scope(|sc| {
        for _ in 0..n_worker {
            let (rx, back_tx) = (&rx, back_tx.clone());
            sc.spawn(move || {
                loop {
                    let job = rx.lock().unwrap().recv();
                    let Ok((f, px)) = job else { break };
                    if let Err(e) = save_png(&outdir.join(format!("{f:04}.png")), o.w, o.h, &px) {
                        gagal(&e);
                    }
                    let _ = back_tx.send(px);
                }
            });
        }
        r.render_range(a, b, o.w, o.h, |f, px| {
            tx.send((f, px)).ok()?;
            Some(back_rx.try_recv().unwrap_or_default())
        });
        drop(tx);
    });
}

// ukur kerasnya suara dulu, supaya penyesuaiannya rata dari awal sampai akhir
fn samakan_suara(audio: &str, lufs: f32, detik: f32) -> Option<String> {
    let dasar = format!("loudnorm=I={lufs}:TP=-1.5:LRA=11");
    let h = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-t", &format!("{detik:.4}"), "-i", audio, "-map", "0:a:0", "-af", &format!("{dasar}:print_format=json"), "-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap_or_else(|e| gagal(&format!("cannot start ffmpeg ({e}); make sure ffmpeg is on PATH")));
    let log = String::from_utf8_lossy(&h.stderr);
    if !h.status.success() {
        gagal(&format!("cannot measure the loudness of {audio}: {}", log.lines().last().unwrap_or("")));
    }
    let j: serde_json::Value = log.rfind('{').and_then(|i| serde_json::from_str(log[i..=log.rfind('}')?].trim()).ok()).unwrap_or_default();
    let x = |k: &str| j[k].as_str().and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite());
    let (Some(i), Some(tp), Some(lra), Some(th)) = (x("input_i"), x("input_tp"), x("input_lra"), x("input_thresh")) else {
        println!("WARNING: the soundtrack is silent or too short to measure; its loudness is unchanged");
        return None;
    };
    println!("loudness: {i:.1} LUFS -> {lufs} LUFS");
    Some(format!("{dasar}:measured_I={i}:measured_TP={tp}:measured_LRA={lra}:measured_thresh={th}:linear=true"))
}

fn render_video(shots: &[Shot], out: &Path, o: &Opsi) {
    let mut shots: Vec<Shot> = shots.to_vec();
    use std::io::Write;
    use std::process::{Command, Stdio};
    if o.w % 2 != 0 || o.h % 2 != 0 {
        gagal("video width and height must be even");
    }
    // chip video di kartu grafis dicoba sambil memuat adegan; CPU jadi bebas dan render tidak menunggu
    let coba = (o.encoder == "auto").then(|| {
        std::thread::spawn(|| {
            ["amf", "nvenc", "qsv"].into_iter().find(|e| {
                Command::new("ffmpeg")
                    .args(["-v", "quiet", "-f", "lavfi", "-i", "color=s=640x360", "-frames:v", "1", "-c:v", &format!("h264_{e}"), "-f", "null", "-"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            })
        })
    });
    // tiap folder data dimuat sekali saja walau dipakai di beberapa potongan
    let mut rends: Vec<(PathBuf, Renderer)> = Vec::new();
    for s in &mut shots {
        if !rends.iter().any(|(d, _)| *d == s.dir) {
            let mut r = open_renderer(&s.dir, o);
            r.nv12 = true;
            rends.push((s.dir.clone(), r));
        }
        let r = &rends.iter().find(|(d, _)| *d == s.dir).unwrap().1;
        if s.b == usize::MAX {
            s.b = r.scene.meta.frames;
        }
        cek_rentang(r, s.a, s.b);
        periksa(&r.scene, s.a, s.b, o);
    }
    let fps = rends[0].1.scene.meta.fps;
    if rends.iter().any(|(_, r)| r.scene.meta.fps != fps) {
        gagal("all segments must share the same fps");
    }
    let n: usize = shots.iter().map(|s| s.b - s.a).sum();

    let encoder = match coba {
        Some(c) => c.join().ok().flatten().unwrap_or("x264"),
        None => &o.encoder,
    };
    let ket = match (encoder, o.encoder.as_str()) {
        ("x264", "auto") => " (CPU; no video chip could be used)",
        ("x264", _) => " (CPU, asked for with --encoder; leave that out to use the video chip)",
        (_, "auto") => " (video chip, chosen automatically)",
        _ => "",
    };
    println!("encoder: {encoder}{ket}");
    let filter_suara = o.audio.as_ref().zip(o.lufs).and_then(|(a, l)| samakan_suara(a, l, n as f32 / fps));
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "nv12", "-color_range", "tv"]);
    cmd.args(["-s", &format!("{}x{}", o.w, o.h), "-r", &fps.to_string(), "-i", "-"]);
    if let Some(a) = &o.audio {
        cmd.args(["-i", a, "-map", "0:v", "-map", "1:a", "-c:a", "aac", "-b:a", "192k"]);
        if let Some(af) = &filter_suara {
            cmd.args(["-af", af, "-ar", "48000"]);
        }
    }
    cmd.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
    cmd.args::<&[&str], _>(match encoder {
        x if x.starts_with('-') => &[], // argumen ffmpeg sendiri
        "x264" => &["-c:v", "libx264", "-preset", "veryfast", "-crf", "17"],
        "amf" => &["-c:v", "h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", "18", "-qp_p", "20"],
        "nvenc" => &["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "19", "-b:v", "0"],
        "qsv" => &["-c:v", "h264_qsv", "-preset", "faster", "-global_quality", "19"],
        lain => gagal(&format!("unknown encoder: {lain} (x264|amf|nvenc|qsv)")),
    });
    if encoder.starts_with('-') {
        cmd.args(encoder.split_whitespace());
    } else {
        // chip video AMD tidak menulis label warna; tanpa label sebagian pemutar menampilkannya kehijauan
        cmd.args(["-bsf:v", "h264_metadata=video_full_range_flag=0:colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1"]);
    }
    cmd.args(["-t", &format!("{:.4}", n as f32 / fps), "-movflags", "+faststart"]).arg(out);
    let mut ff = cmd
        .stdin(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| gagal(&format!("cannot start ffmpeg ({e}); make sure ffmpeg is on PATH")));
    let mut stdin = ff.stdin.take().unwrap();

    let t0 = Instant::now();
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
    let (back_tx, back_rx) = mpsc::channel::<Vec<u8>>();
    std::thread::scope(|sc| {
        sc.spawn(move || {
            for px in rx {
                if stdin.write_all(&px).is_err() {
                    return; // ffmpeg berhenti; kode keluarnya diperiksa di bawah
                }
                let _ = back_tx.send(px);
            }
        });
        let mut done = 0;
        for s in &shots {
            let r = &mut rends.iter_mut().find(|(d, _)| *d == s.dir).unwrap().1;
            let lanjut = r.render_range(s.a, s.b, o.w, o.h, |_, px| {
                tx.send(px).ok()?;
                done += 1;
                if done % 150 == 0 {
                    println!("  {done}/{n} frames, {:.1} fps", done as f64 / t0.elapsed().as_secs_f64());
                }
                Some(back_rx.try_recv().unwrap_or_default())
            });
            if !lanjut {
                break;
            }
        }
        drop(tx);
    });
    let status = ff.wait().unwrap_or_else(|e| gagal(&format!("ffmpeg: {e}")));
    if !status.success() {
        gagal(&format!("ffmpeg exited with {status}; see its message above"));
    }
    laporan("video", n, t0);
    println!("saved: {}", out.display());
}

fn main() {
    let t_all = Instant::now();
    let mut o = Opsi { post: false, w: 1920, h: 1080, audio: None, lufs: None, encoder: "auto".into(), mutu: "sedang".into(), blur_gerak: None, periksa: true, saat: vec![] };
    let mut args: Vec<String> = Vec::new();
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("render-rust {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!("render-rust {}\n\n{PAKAI}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    let mut it = std::env::args().skip(1);
    let ukuran = |w: &str, h: &str| -> (u32, u32) {
        match (w.parse(), h.parse()) {
            (Ok(w), Ok(h)) if w > 0 && h > 0 => (w, h),
            _ => gagal(&format!("cannot parse size: {w}x{h}")),
        }
    };
    while let Some(a) = it.next() {
        let mut nilai = || it.next().unwrap_or_else(|| gagal(&format!("{a} needs a value")));
        match a.as_str() {
            "--post" => o.post = true,
            "--no-check" => o.periksa = false,
            "--times" => {
                o.saat = nilai().split(',').map(|t| t.trim().parse().ok().filter(|t| *t >= 0.0).unwrap_or_else(|| gagal("--times must be seconds separated by commas, for example 1,4.5,9"))).collect();
                if o.saat.len() > 40 {
                    gagal("--times takes at most 40 moments");
                }
            }
            "--audio" => o.audio = Some(nilai()),
            "--loudness" => match nilai().parse() {
                Ok(v) if (-70.0..=-5.0).contains(&v) => o.lufs = Some(v),
                _ => gagal("--loudness must be between -70 and -5, for example -14"),
            },
            "--encoder" => o.encoder = nilai(),
            "--quality" | "--mutu" => o.mutu = nilai(),
            "--motion-blur" | "--blur-gerak" => o.blur_gerak = Some(nilai().parse().unwrap_or_else(|_| gagal("--motion-blur must be a number 0..1"))),
            "--gpu" => GPU.with_borrow_mut(|g| *g = Some(nilai())),
            "--size" | "--ukuran" => {
                let v = nilai();
                let (w, h) = v.split_once('x').unwrap_or_else(|| gagal("--size must look like 1920x1080"));
                (o.w, o.h) = ukuran(w, h);
            }
            _ if a.starts_with("--") => gagal(&format!("unknown option: {a}\n{PAKAI}")),
            _ => args.push(a),
        }
    }
    if o.lufs.is_some() && o.audio.is_none() {
        gagal("--loudness needs --audio");
    }
    let arg = |i: usize| -> &str { args.get(i).map(|s| s.as_str()).unwrap_or_else(|| gagal(&format!("missing argument\n{PAKAI}"))) };
    let num = |s: &str| -> usize { s.parse().unwrap_or_else(|_| gagal(&format!("not a number: {s}"))) };

    if arg(0) == "film" {
        let shots: Vec<Shot> = args[1..]
            .iter()
            .skip(1)
            .map(|s| {
                // dipisah dari kanan karena path Windows juga memakai ':'
                let p: Vec<&str> = s.rsplitn(3, ':').collect();
                if p.len() != 3 {
                    gagal(&format!("a segment must be <input>:<a>:<b>, not {s}"));
                }
                Shot { dir: PathBuf::from(p[2]), a: num(p[1]), b: num(p[0]) }
            })
            .collect();
        if shots.is_empty() {
            gagal(&format!("no segments given\n{PAKAI}"));
        }
        render_video(&shots, Path::new(arg(1)), &o);
        println!("total time: {:.2}s", t_all.elapsed().as_secs_f32());
        return;
    }

    let dir = PathBuf::from(arg(0));
    let mode = arg(1);
    let i_wh = if mode == "range" { 5 } else { 4 };
    if !matches!(mode, "video" | "sheet" | "check") && args.len() > i_wh {
        (o.w, o.h) = ukuran(arg(i_wh), arg(i_wh + 1));
    }
    match mode {
        "video" => {
            // tanpa rentang: seluruh adegan
            let (a, b, out) = if args.len() == 3 { (0, usize::MAX, arg(2)) } else { (num(arg(2)), num(arg(3)), arg(4)) };
            render_video(&[Shot { dir, a, b }], Path::new(out), &o);
        }
        "range" => {
            let (a, b) = (num(arg(2)), num(arg(3)));
            let outdir = PathBuf::from(arg(4));
            let mut r = open_renderer(&dir, &o);
            cek_rentang(&r, a, b);
            periksa(&r.scene, a, b, &o);
            let t0 = Instant::now();
            render_png(&mut r, a, b, &outdir, &o);
            laporan("range", b - a, t0);
        }
        "frame" => {
            let f = num(arg(2));
            let out = PathBuf::from(arg(3));
            let mut r = open_renderer(&dir, &o);
            cek_rentang(&r, f, f + 1);
            periksa(&r.scene, f, f + 1, &o);
            r.render_range(f, f + 1, o.w, o.h, |_, px| {
                save_png(&out, o.w, o.h, &px).unwrap_or_else(|e| gagal(&e));
                Some(px)
            });
            println!("saved: {}", out.display());
        }
        "check" => {
            let sc = Scene::load(&dir);
            if sc.kartun.is_none() {
                gagal("check needs a scene.json or a .glb");
            }
            o.periksa = true;
            periksa(&sc, 0, sc.meta.frames, &o);
        }
        "sheet" => render_lembar(&dir, Path::new(arg(2)), args.get(3).map_or(12, |s| num(s)), &o),
        "bench" => {
            let (a, n) = (num(arg(2)), num(arg(3)));
            let mut r = open_renderer(&dir, &o);
            cek_rentang(&r, a, a + n.max(2));
            r.nv12 = true;
            r.render_range(a, a + 2, o.w, o.h, |_, px| Some(px)); // pemanasan
            if std::env::var_os("RR_TIMING").is_some() {
                r.waktu = Waktu::new(&r.device);
            }
            let t0 = Instant::now();
            r.render_range(a, a + n, o.w, o.h, |_, px| Some(px));
            laporan("bench", n, t0);
            if let Some(w) = &r.waktu {
                for i in 1..w.nama.len() {
                    println!("  {:<12} {:.2} ms", w.nama[i], w.jumlah[i] / w.n as f64);
                }
            }
        }
        _ => gagal(&format!("unknown mode: {mode}\n{PAKAI}")),
    }
    println!("total time: {:.2}s", t_all.elapsed().as_secs_f32());
}
