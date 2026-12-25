// Adegan kartun dari file GLB: tulang (skinning), ekspresi wajah (morph target), gerakan, kamera.
// Masukan berupa satu .glb, atau adegan.json yang menyusun beberapa .glb. Hasilnya Scene yang sama
// dengan data film mobil, sehingga shader, post, dan pembuatan video dipakai bersama.

use super::{GeoDesc, LightDesc, MatDesc, Meta, ObjDesc, Scene, Teks, TexDesc, gagal};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- adegan.json

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Adegan {
    fps: Option<f32>,
    #[serde(alias = "duration")]
    detik: Option<f32>,
    #[serde(alias = "sky")]
    langit: String, // siang | sore | malam
    #[serde(alias = "objects")]
    benda: Vec<Benda>,
    #[serde(alias = "camera")]
    kamera: Vec<Kunci>,
    #[serde(alias = "lights")]
    lampu: Vec<Lampu>,
    #[serde(alias = "text")]
    teks: Teks,
    #[serde(alias = "style")]
    gaya: String, // kartun (bawaan) | nyata
    #[serde(alias = "exposure")]
    terang: Option<f32>, // pengali pajanan gaya nyata
    hdri: Option<String>, // foto 360 .hdr/.exr sebagai cahaya sekitar
    #[serde(alias = "hdri_rotate")]
    hdri_putar: f32,
    #[serde(alias = "hdri_strength")]
    hdri_kuat: Option<f32>,
    #[serde(alias = "background")]
    latar: Option<String>, // satu warna latar
    #[serde(alias = "floor")]
    lantai: serde_json::Value, // true | false | {"y", "warna", "kasar", "kilap"}
    #[serde(alias = "motion_blur")]
    blur_gerak: Option<f32>, // 0 mati, 0.5 seperti kamera film
    #[serde(alias = "section")]
    potong: Option<Potongan>,
    #[serde(alias = "labels")]
    label: Vec<Label>,
    #[serde(alias = "captions")]
    takarir: Option<super::caption::Takarir>, // caption per kata mengikuti suara
    #[serde(alias = "particles")]
    partikel: Vec<Partikel>,
    #[serde(alias = "materials")]
    bahan: BTreeMap<String, Bahan>,
}

// penampang: bagian di sisi `arah` dari bidang dibuang
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Potongan {
    #[serde(default)]
    #[serde(alias = "objects")]
    benda: Vec<String>, // benda atau bagian yang dipotong; kosong = semua
    #[serde(default)]
    #[serde(alias = "except")]
    kecuali: Vec<String>,
    #[serde(default)]
    #[serde(alias = "point")]
    titik: Option<[f32; 3]>, // bawaan: tengah adegan
    #[serde(alias = "direction")]
    arah: [f32; 3],
    #[serde(default = "merah")]
    #[serde(alias = "color")]
    warna: String,
    #[serde(default)]
    #[serde(alias = "keys")]
    kunci: Vec<[f32; 2]>, // [[detik, geser bidang sepanjang arah], ...]
}
fn merah() -> String {
    "#d2452e".into()
}

// tulisan bergaris yang mengikuti sebuah bagian
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Label {
    #[serde(alias = "part")]
    ke: String, // nama benda, nama bagian, atau "benda/bagian"
    #[serde(alias = "text")]
    teks: String,
    #[serde(default)]
    sub: String,
    #[serde(default)]
    #[serde(alias = "start")]
    mulai: f32,
    #[serde(default = "selamanya")]
    #[serde(alias = "end")]
    selesai: f32,
    #[serde(default)]
    #[serde(alias = "offset")]
    geser: Option<[f32; 2]>, // letak tulisan dari titiknya, bagian dari tinggi gambar
}

// percikan, asap, debu, hujan, salju, daun
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Partikel {
    #[serde(alias = "type")]
    jenis: String,
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    #[serde(alias = "attach")]
    ikut: Option<Tempel>,
    #[serde(default)]
    #[serde(alias = "start")]
    mulai: f32,
    #[serde(default = "selamanya")]
    #[serde(alias = "end")]
    selesai: f32,
    #[serde(default)]
    #[serde(alias = "rate")]
    banyak: Option<f32>, // per detik; untuk hujan, salju, daun: jumlah sekaligus
    #[serde(default)]
    #[serde(alias = "direction")]
    arah: Option<[f32; 3]>,
    #[serde(default)]
    #[serde(alias = "speed")]
    laju: Option<f32>,
    #[serde(default)]
    #[serde(alias = "spread")]
    sebar: Option<f32>, // derajat
    #[serde(default)]
    #[serde(alias = "life")]
    umur: Option<f32>,
    #[serde(default)]
    #[serde(alias = "size")]
    ukuran: Option<f32>,
    #[serde(default)]
    #[serde(alias = "color")]
    warna: Option<String>,
    #[serde(default)]
    #[serde(alias = "area")]
    luas: Option<[f32; 3]>, // kotak hujan/salju/daun
}

// ubah bahan GLB tanpa membuka Blender
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
#[derive(Default)]
struct Bahan {
    #[serde(alias = "color")]
    warna: Option<String>,
    #[serde(alias = "roughness")]
    kasar: Option<f32>,
    #[serde(alias = "metallic")]
    logam: Option<f32>,
    #[serde(alias = "clearcoat")]
    lapis: Option<f32>, // lapisan pernis mengilap (cat mobil)
    #[serde(alias = "transmission")]
    kaca: Option<f32>,
    #[serde(alias = "emission")]
    cahaya: Option<f32>,
}

// urai: bagian-bagian model menyebar lalu menyatu lagi
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Urai {
    #[serde(alias = "keys")]
    kunci: Vec<[f32; 2]>, // [[detik, 0 = utuh .. 1 = terurai], ...]
    #[serde(default = "luar")]
    #[serde(alias = "direction")]
    arah: String, // luar | x | y | z
    #[serde(default = "satu")]
    #[serde(alias = "distance")]
    jarak: f32,
    #[serde(default)]
    #[serde(alias = "stagger")]
    susul: f32, // detik: bagian bergerak bergantian, bukan serentak
    #[serde(default)]
    #[serde(alias = "groups")]
    kelompok: Vec<Vec<String>>, // bagian yang bergerak bersama
    #[serde(default)]
    #[serde(alias = "fixed")]
    diam: Vec<String>, // bagian yang tidak ikut bergerak
}
fn luar() -> String {
    "luar".into()
}

// gerakan dan tampilan satu bagian; nama boleh berakhiran * ("Baut*")
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Bagian {
    #[serde(alias = "move")]
    geser: Vec<[f32; 4]>, // [[detik, x, y, z], ...]
    #[serde(alias = "rotate")]
    putar: Vec<[f32; 4]>, // [[detik, x, y, z derajat], ...] di titik tengahnya
    #[serde(alias = "spin")]
    putaran: Option<[f32; 3]>, // putaran per detik terus-menerus
    #[serde(alias = "pivot")]
    pusat: Option<String>, // berputar di tengah bagian ini, misalnya semua isi roda di tengah velg
    #[serde(alias = "opacity")]
    tembus: Vec<[f32; 2]>, // [[detik, 1 = padat .. 0 = hilang], ...]
    #[serde(alias = "glow")]
    nyala: Vec<[f32; 2]>, // [[detik, kuat], ...] sorotan
    #[serde(alias = "glow_color")]
    warna_nyala: Option<String>,
    #[serde(alias = "visible")]
    tampil: Option<[f32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lampu {
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default = "putih")]
    #[serde(alias = "color")]
    warna: String,
    #[serde(default = "satu")]
    #[serde(alias = "intensity")]
    kuat: f32,
    #[serde(default)]
    #[serde(alias = "to")]
    ke: Option<[f32; 3]>, // kalau diisi: lampu sorot ke titik ini
    #[serde(default = "sudut")]
    #[serde(alias = "angle")]
    sudut: f32,
    #[serde(default)]
    #[serde(alias = "shadow")]
    bayangan: Option<bool>, // bawaan: lampu sorot berbayang
    #[serde(default)]
    #[serde(alias = "softness")]
    lunak: Option<f32>, // jari-jari sumber cahaya; besar = bayangan lembut
    #[serde(default)]
    #[serde(alias = "attach")]
    ikut: Option<Tempel>, // menempel pada benda; `pos` dan `ke` jadi relatif
    #[serde(default)]
    #[serde(alias = "dim")]
    redup: Vec<[f32; 2]>, // [[detik, 0..1], ...]
}
fn putih() -> String {
    "#ffd9a0".into()
}
fn sudut() -> f32 {
    35.0
}

// menempel pada benda lain (atau tulangnya)
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Tempel {
    #[serde(alias = "to")]
    oleh: String,
    #[serde(default)]
    #[serde(alias = "bone")]
    tulang: Option<String>, // kosong = ikut badan bendanya
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    #[serde(alias = "rotate")]
    putar: [f32; 3], // derajat x, y, z
    #[serde(default)]
    #[serde(alias = "start")]
    mulai: f32,
    #[serde(default = "selamanya")]
    #[serde(alias = "end")]
    selesai: f32,
}
fn selamanya() -> f32 {
    f32::MAX
}

// satu langkah dalam urutan gerakan
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Langkah {
    t: f32,
    #[serde(alias = "animation")]
    gerak: String, // "" pada gerak_atas = lepas
    #[serde(default)]
    #[serde(alias = "from")]
    dari: Option<String>,
    #[serde(default)]
    #[serde(alias = "speed")]
    tempo: Option<f32>,
    #[serde(default)]
    #[serde(alias = "offset")]
    mulai: f32,
    #[serde(default)]
    #[serde(alias = "once")]
    sekali: bool, // berhenti di pose terakhir, tidak mengulang
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Benda {
    #[serde(alias = "file")]
    berkas: String,
    #[serde(default)]
    #[serde(alias = "name")]
    nama: String, // untuk dirujuk benda lain, kamera, dan lampu
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    #[serde(alias = "rotate")]
    putar: f32, // derajat, sumbu tegak
    #[serde(default = "satu")]
    #[serde(alias = "scale")]
    skala: f32,
    #[serde(default)]
    #[serde(alias = "animation")]
    gerak: serde_json::Value, // "Jalan" atau [{"t": 0, "gerak": "Diam"}, {"t": 2, "gerak": "Melambai"}]
    #[serde(default)]
    #[serde(alias = "upper_animation")]
    gerak_atas: serde_json::Value, // sama, tapi hanya pinggang ke atas
    #[serde(default)]
    #[serde(alias = "animation_from")]
    gerak_dari: Option<String>, // pinjam gerakan dari .glb lain yang nama tulangnya sama
    #[serde(default)]
    #[serde(alias = "idle_animation")]
    gerak_diam: Option<String>, // dipakai otomatis saat berhenti di jalur
    #[serde(default)]
    #[serde(alias = "speed")]
    tempo: Option<f32>, // kosong = irama kaki mengikuti kecepatan jalan
    #[serde(default = "transisi")]
    #[serde(alias = "transition")]
    transisi: f32, // detik peralihan antar gerakan
    #[serde(default)]
    #[serde(alias = "offset")]
    mulai: f32, // geser irama gerakan (detik)
    #[serde(default)]
    #[serde(alias = "walk_speed")]
    laju: f32, // maju ke arah hadap, satuan per detik
    #[serde(default)]
    #[serde(alias = "path")]
    jalur: Vec<Vec<f32>>, // [[detik, x, z], ...] atau [detik, x, z, y]
    #[serde(default)]
    #[serde(alias = "facing")]
    hadap: Vec<[f32; 2]>, // [[detik, derajat], ...] saat tidak berjalan
    #[serde(default)]
    #[serde(alias = "head_turn")]
    tengok: Vec<[f32; 3]>, // [[detik, kanan+/kiri-, atas+/bawah-], ...] derajat
    #[serde(default)]
    #[serde(alias = "look_at")]
    tatap: Vec<(f32, String)>, // [[detik, "nama benda" | "kamera" | ""], ...]
    #[serde(default)]
    #[serde(alias = "attach")]
    pegang: Option<Tempel>,
    #[serde(default)]
    #[serde(alias = "visible")]
    tampil: Option<[f32; 2]>,
    #[serde(default)]
    #[serde(alias = "glow")]
    nyala: BTreeMap<String, f32>, // material yang memancarkan cahaya: {"LOK_lampu": 1.5}
    #[serde(default)]
    #[serde(alias = "explode")]
    urai: Option<Urai>,
    #[serde(default)]
    #[serde(alias = "parts")]
    bagian: BTreeMap<String, Bagian>,
    #[serde(default)]
    #[serde(alias = "opacity")]
    tembus: Vec<[f32; 2]>,
    #[serde(default = "ya")]
    #[serde(alias = "blink")]
    kedip: bool, // kedip otomatis kalau modelnya punya kedip_kiri dan kedip_kanan
    #[serde(default)]
    #[serde(alias = "face")]
    wajah: Vec<(f32, BTreeMap<String, f32>)>, // [[detik, {"mulut_a": 1}], ...]
}
fn ya() -> bool {
    true
}
fn transisi() -> f32 {
    0.3
}
fn satu() -> f32 {
    1.0
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Kunci {
    t: f32,
    #[serde(alias = "from")]
    dari: [f32; 3],
    #[serde(alias = "to")]
    ke: [f32; 3],
    #[serde(default = "fov")]
    fov: f32,
    #[serde(default)]
    #[serde(alias = "follow")]
    ikut: Option<String>, // `dari` dan `ke` dihitung dari posisi benda ini
    #[serde(default)]
    blur: f32, // 0 tajam semua; 1 tipis; 4 kuat. Yang tajam ada di jarak titik `ke`
    #[serde(default)]
    #[serde(alias = "closeup")]
    dekat: bool, // sengaja mendekat: pemeriksa tidak menegur benda yang terpotong
}
fn fov() -> f32 {
    30.0
}

// ---------------------------------------------------------------- model

#[derive(Clone, Copy)]
struct Trs {
    t: Vec3,
    r: Quat,
    s: Vec3,
}
impl Trs {
    fn mat(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.s, self.r, self.t)
    }
}

struct Node {
    nama: String,
    induk: Option<usize>,
    trs: Trs,
}

enum Nilai {
    T(Vec<Vec3>),
    R(Vec<Quat>),
    S(Vec<Vec3>),
    W(Vec<f32>),
}
struct Kanal {
    node: usize,
    waktu: Vec<f32>,
    loncat: bool, // interpolasi STEP
    nilai: Nilai,
}
struct Klip {
    nama: String,
    dur: f32,
    kanal: Vec<Kanal>,
    laju: f32,   // kecepatan jalan alami (satuan model per detik); 0 = bukan gerakan berjalan
    geser: Vec3, // perpindahan badan dalam satu putaran, dibuang karena posisi diatur adegan
    ujung: [Vec3; 2], // letak datar pinggul di awal dan akhir
}

struct Prim {
    node: usize,
    geo: usize,
    mat: usize,
    skin: Option<usize>,
}
struct Model {
    nodes: Vec<Node>,
    urut: Vec<usize>, // induk selalu sebelum anak
    klip: Vec<Klip>,
    prims: Vec<Prim>,
    skins: Vec<(Vec<usize>, Vec<Mat4>)>, // (node tulang, inverse bind)
    morph_nama: Vec<String>,
    morph_node: Option<usize>,
    kamera: Option<(usize, f32)>, // (node, fov tegak derajat)
    kotak: (Vec3, Vec3),
    mats: Vec<(String, usize)>,
}

fn nama_tulang(n: &str) -> &str {
    n.strip_prefix("mixamorig:").or(n.strip_prefix("mixamorig")).unwrap_or(n)
}

impl Klip {
    fn isi(&self, t: f32, pose: &mut [Trs], bobot: &mut Vec<f32>) {
        for k in &self.kanal {
            let n = k.waktu.len();
            if n == 0 {
                continue;
            }
            let j = k.waktu.partition_point(|x| *x <= t);
            let (a, b, u) = if j == 0 {
                (0, 0, 0.0)
            } else if j >= n || k.loncat {
                (j - 1, j - 1, 0.0)
            } else {
                (j - 1, j, (t - k.waktu[j - 1]) / (k.waktu[j] - k.waktu[j - 1]).max(1e-6))
            };
            match &k.nilai {
                Nilai::T(v) => pose[k.node].t = v[a].lerp(v[b], u),
                Nilai::S(v) => pose[k.node].s = v[a].lerp(v[b], u),
                Nilai::R(v) => pose[k.node].r = v[a].slerp(v[b], u),
                Nilai::W(v) => {
                    let m = v.len() / n;
                    *bobot = (0..m).map(|i| v[a * m + i] * (1.0 - u) + v[b * m + i] * u).collect();
                }
            }
        }
    }
}

impl Model {
    fn dunia(&self, pose: &[Trs]) -> Vec<Mat4> {
        let mut w = vec![Mat4::IDENTITY; self.nodes.len()];
        for &i in &self.urut {
            let l = pose[i].mat();
            w[i] = self.nodes[i].induk.map_or(l, |p| w[p] * l);
        }
        w
    }
    fn diam(&self) -> Vec<Trs> {
        self.nodes.iter().map(|n| n.trs).collect()
    }
    fn geser_pinggul(&self, pose: &mut [Trs], d: Vec3) {
        if let (Some(h), true) = (self.tulang("Hips"), d != Vec3::ZERO) {
            let w = self.dunia(pose);
            let induk = self.nodes[h].induk.map_or(Mat4::IDENTITY, |p| w[p]);
            pose[h].t = induk.inverse().transform_point3(w[h].w_axis.truncate() + d);
        }
    }
    fn tulang(&self, nama: &str) -> Option<usize> {
        self.nodes.iter().position(|n| nama_tulang(&n.nama) == nama_tulang(nama))
    }
    // node ini dan semua keturunannya
    fn cabang(&self, akar: usize) -> Vec<bool> {
        let mut v = vec![false; self.nodes.len()];
        for &i in &self.urut {
            v[i] = i == akar || self.nodes[i].induk.is_some_and(|p| v[p]);
        }
        v
    }
    // kecepatan jalan alami sebuah klip: seberapa cepat telapak yang menapak bergerak mundur
    fn ukur_langkah(&self, k: &Klip) -> (f32, Vec3, [Vec3; 2]) {
        let (Some(h), Some(a), Some(b)) = (self.tulang("Hips"), self.tulang("LeftToeBase"), self.tulang("RightToeBase")) else {
            return (0.0, Vec3::ZERO, [Vec3::ZERO; 2]);
        };
        const N: usize = 48;
        let titik: Vec<[Vec3; 3]> = (0..=N)
            .map(|i| {
                let mut p = self.diam();
                k.isi(k.dur * i as f32 / N as f32, &mut p, &mut vec![]);
                let w = self.dunia(&p);
                [h, a, b].map(|j| w[j].w_axis.truncate())
            })
            .collect();
        let datar = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let ujung = [datar(titik[0][0]), datar(titik[N][0])];
        let geser = ujung[1] - ujung[0];
        let tinggi = titik[0][0].y.abs().max(1e-3);
        if geser.length() > tinggi * 0.3 {
            return (geser.length() / k.dur.max(1e-3), geser, ujung);
        }
        let rendah = titik.iter().map(|p| p[1].y.min(p[2].y)).fold(f32::MAX, f32::min);
        let mut v: Vec<f32> = titik
            .windows(2)
            .filter_map(|w| {
                let j = if w[0][1].y < w[0][2].y { 1 } else { 2 };
                (w[0][j].y < rendah + tinggi * 0.06).then(|| (w[0][j].z - w[1][j].z) * N as f32 / k.dur.max(1e-3))
            })
            .collect();
        v.sort_by(f32::total_cmp);
        let laju = v.get(v.len() / 2).copied().unwrap_or(0.0);
        (if laju > tinggi * 0.25 { laju } else { 0.0 }, Vec3::ZERO, ujung)
    }
}

// pindahkan pose `sumber` ke rangka `tujuan` lewat putaran relatif pose istirahat, per nama tulang
fn pinjam(sumber: &Model, pose: &[Trs], tujuan: &Model) -> Vec<Trs> {
    let rot = |m: &Mat4| m.to_scale_rotation_translation().1;
    let (s0, s1) = (sumber.dunia(&sumber.diam()), sumber.dunia(pose));
    let t0 = tujuan.dunia(&tujuan.diam());
    let peta: HashMap<&str, usize> = sumber.nodes.iter().enumerate().map(|(i, n)| (nama_tulang(&n.nama), i)).collect();
    let mut out = tujuan.diam();
    let mut w = vec![Mat4::IDENTITY; out.len()];
    // pose istirahat bisa beda (tangan lurus ke samping vs turun): samakan dulu arah lengan dan kaki
    let arah = |m: &Model, w: &[Mat4], a: &str, b: &str| -> Option<Vec3> {
        let d = w[m.tulang(b)?].w_axis.truncate() - w[m.tulang(a)?].w_axis.truncate();
        d.try_normalize()
    };
    let mut lurus = vec![Quat::IDENTITY; out.len()];
    for &i in &tujuan.urut {
        let induk = tujuan.nodes[i].induk.map_or(Mat4::IDENTITY, |p| w[p]);
        let nama = nama_tulang(&tujuan.nodes[i].nama);
        if let Some(&s) = peta.get(nama).filter(|s| sumber.nodes[**s].induk.is_some()) {
            let sisi = if nama.starts_with("Left") { "Left" } else { "Right" };
            let anak = match nama.strip_prefix(sisi).unwrap_or("") {
                "Arm" => "ForeArm",
                "ForeArm" => "Hand",
                "UpLeg" => "Leg",
                "Leg" => "Foot",
                _ => "",
            };
            if !anak.is_empty() {
                let anak = format!("{sisi}{anak}");
                if let (Some(a), Some(b)) = (arah(tujuan, &t0, nama, &anak), arah(sumber, &s0, nama, &anak)) {
                    lurus[i] = Quat::from_rotation_arc(a, b);
                }
            } else if nama.contains("Hand") {
                lurus[i] = tujuan.nodes[i].induk.map_or(Quat::IDENTITY, |p| lurus[p]); // telapak dan jari ikut lengan
            }
            let dunia = rot(&s1[s]) * rot(&s0[s]).inverse() * lurus[i] * rot(&t0[i]);
            out[i].r = (rot(&induk).inverse() * dunia).normalize();
            if nama == "Hips" {
                let (hs, ht) = (s0[s].w_axis.truncate(), t0[i].w_axis.truncate());
                let geser = (s1[s].w_axis.truncate() - hs) * (ht.y / hs.y.max(1e-4));
                out[i].t = induk.inverse().transform_point3(ht + geser);
            }
        }
        w[i] = induk * out[i].mat();
    }
    out
}

// ---------------------------------------------------------------- isi GPU yang berubah tiap frame

struct Tahap {
    t: f32,
    klip: Option<(usize, usize)>, // (model sumber, klip); None = lepas
    tempo: Option<f32>,
    mulai: f32,
    sekali: bool,
    geser: Vec3, // sambungan dari gerakan "pindah tempat" sebelumnya (satuan model tujuan)
}

#[derive(Clone, Copy, Default)]
struct Jejak {
    pos: Vec3,
    putar: f32, // radian
    jarak: f32, // panjang jalan yang sudah ditempuh
    laju: f32,
    tengok: [f32; 2], // radian: kanan-kiri, atas-bawah
}

struct Aktor {
    model: usize,
    tahap: Vec<Tahap>,
    atas: Vec<Tahap>,
    diam: Option<(usize, usize)>,
    b: Benda,
    wajah: Vec<(f32, Vec<f32>)>,
    kedip: Option<(usize, usize)>,
    pemegang: Option<(usize, Option<usize>)>, // (aktor, node tulang)
    jejak: Vec<Jejak>, // per frame
    obj0: usize,       // indeks ObjDesc pertama
}

fn halus(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}
// nilai di antara kunci [[t, ...], ...] dengan peralihan halus
fn kunci<const N: usize>(v: &[[f32; N]], t: f32) -> [f32; N] {
    let Some(p) = v.iter().rposition(|x| x[0] <= t).or((!v.is_empty()).then_some(0)) else { return [0.0; N] };
    let (a, b) = (v[p], *v.get(p + 1).unwrap_or(&v[p]));
    let u = halus((t - a[0]) / (b[0] - a[0]).max(1e-4));
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}
fn campur(a: &mut [Trs], b: &[Trs], u: f32, hanya: Option<&[bool]>) {
    for (i, (p, q)) in a.iter_mut().zip(b).enumerate() {
        if hanya.is_none_or(|m| m[i]) {
            *p = Trs { t: p.t.lerp(q.t, u), r: p.r.slerp(q.r, u), s: p.s.lerp(q.s, u) };
        }
    }
}

// rata-rata sebuah fungsi waktu di sekitar t: sudut jalur jadi membulat, mulai dan berhenti jadi halus
const LICIN: f32 = 0.32;
fn licin(t: f32, f: impl Fn(f32) -> Vec3) -> Vec3 {
    const N: i32 = 12;
    let (mut s, mut w) = (Vec3::ZERO, 0.0);
    for i in -N..=N {
        let x = i as f32 / (N + 1) as f32;
        let k = 1.0 + (x * std::f32::consts::PI).cos();
        s += f(t + x * LICIN) * k;
        w += k;
    }
    s / w
}

impl Benda {
    // letak, arah, dan jarak tempuh tiap frame dari `jalur`, `hadap`, `laju`
    fn jejak(&self, frames: usize, fps: f32) -> Vec<Jejak> {
        let p: Vec<(f32, Vec3)> = self
            .jalur
            .iter()
            .map(|v| (v[0], Vec3::new(v[1], v.get(3).copied().unwrap_or(self.pos[1]), v[2])))
            .collect();
        let maju = Quat::from_rotation_y(self.putar.to_radians()) * Vec3::Z * self.laju;
        let di = |t: f32| -> Vec3 {
            let Some(j) = p.iter().rposition(|q| q.0 <= t) else {
                return p.first().map_or(Vec3::from(self.pos) + maju * t, |q| q.1);
            };
            let (a, b) = (p[j], *p.get(j + 1).unwrap_or(&p[j]));
            a.1.lerp(b.1, ((t - a.0) / (b.0 - a.0).max(1e-4)).clamp(0.0, 1.0))
        };
        // arah hadap: mengikuti ruas jalur; saat diam memakai `hadap` terakhir
        let mut arah: Vec<(f32, f32)> = vec![(f32::MIN, self.putar)];
        let mut ruas: Vec<(f32, Option<f32>)> = vec![];
        for q in p.windows(2) {
            let d = q[1].1 - q[0].1;
            let jalan = Vec3::new(d.x, 0.0, d.z).length() > 0.02;
            ruas.push((q[0].0, jalan.then(|| d.x.atan2(d.z).to_degrees())));
        }
        ruas.push((p.last().map_or(f32::MIN, |q| q.0), None));
        let berjalan = |t: f32| ruas.iter().rev().find(|r| r.0 <= t).is_some_and(|r| r.1.is_some());
        let mut kejadian: Vec<(f32, f32)> = ruas.iter().filter_map(|r| r.1.map(|d| (r.0, d))).collect();
        for h in &self.hadap {
            // `hadap` yang jatuh saat sedang berjalan berlaku begitu benda berhenti
            let t = if berjalan(h[0]) { ruas.iter().find(|r| r.0 > h[0] && r.1.is_none()).map_or(h[0], |r| r.0) } else { h[0] };
            kejadian.push((t, h[1]));
        }
        kejadian.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (t, d) in kejadian {
            let lama = arah.last().unwrap().1;
            arah.push((t, lama + (d - lama + 180.0).rem_euclid(360.0) - 180.0));
        }
        let mut jarak = 0.0;
        let mut lalu = licin(0.0, di);
        (0..frames)
            .map(|f| {
                let t = f as f32 / fps;
                let pos = licin(t, di);
                jarak += pos.distance(lalu);
                lalu = pos;
                let laju = licin(t + 0.02, di).distance(licin(t - 0.02, di)) / 0.04;
                let putar = licin(t, |t| Vec3::X * arah.iter().rev().find(|a| a.0 <= t).unwrap().1).x;
                Jejak { pos, putar: putar.to_radians(), jarak, laju, tengok: [0.0; 2] }
            })
            .collect()
    }
}

pub struct ObjAnim {
    pub joint_base: usize,
    pub geo: usize,
    pub bobot_base: usize,
}

// data per-geo untuk vertex shader
#[derive(Clone, Copy)]
pub struct GeoAnim {
    pub vert_base: u32,  // awal di skin_v
    pub morph_base: u32, // awal di morph
    pub n_morph: u32,
    pub n_vert: u32,
}

pub struct Kartun {
    models: Vec<Model>,
    aktor: Vec<Aktor>,
    pub skin_v: Vec<[u32; 8]>,   // joints vec4<u32>, weights vec4<f32>
    pub morph: Vec<[f32; 4]>,    // delta posisi per vertex per bentuk
    pub geo_anim: HashMap<usize, GeoAnim>,
    pub obj_anim: HashMap<usize, ObjAnim>,
    pub n_joint: usize,
    pub n_bobot: usize,
    pub gambar: Vec<(Vec<image::RgbaImage>, bool)>, // (rantai mipmap, sRGB)
    pub langit: [(u32, u32, Vec<f32>); 2],     // cahaya sekitar, langit terlihat
    pub kabut: ([f32; 3], f32, f32),
    pub radius: Vec<f32>, // setengah lebar peta bayangan per frame
    pub blur: Vec<f32>,   // kuat blur kamera per frame
    pub jarak: Vec<f32>,  // jarak kamera ke titik yang dilihat
    pub dekat: Vec<bool>, // kamera sengaja mendekat, per frame
    pub nyata: bool,      // bahan dan cahaya realistis, bukan kartun
    pub latar: Option<[f32; 3]>, // satu warna; None = langit
    pub lantai: Option<f32>, // tinggi lantai mengilap
    pub ukuran: f32,
    pub pajanan: f32,
    pub blur_gerak: f32,
    pub potong: Vec<[f32; 4]>, // bidang penampang per frame
    pub kena_potong: Vec<bool>, // per objek
    pub warna_potong: [f32; 3],
    pub label: Vec<Tulisan>,
    pub takarir: Option<super::caption::Baris>,
    emiter: Vec<Emiter>,
    sekitar: Vec3, // terang rata-rata, supaya asap ikut gelap di malam hari
    alfa: Vec<f32>, // per frame per objek; kosong = padat semua
    nyala: HashMap<usize, [f32; 4]>,
    fps: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Jenis {
    Percikan,
    Asap,
    Debu,
    Hujan,
    Salju,
    Daun,
}
struct Emiter {
    jenis: Jenis,
    mulai: f32,
    selesai: f32,
    banyak: f32,
    arah: Vec3,
    laju: f32,
    sebar: f32,
    umur: f32,
    ukuran: f32,
    warna: Vec3,
    luas: Vec3,
    tempat: Vec<Vec3>, // per frame
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PVert {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub warna: [f32; 4],
    pub jenis: f32, // 0 kepulan, 1 garis, 2 daun
}
fn acak(n: u32, k: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
    x = (x ^ (x >> 12)).wrapping_mul(0x297A_2D39);
    (x ^ (x >> 15)) as f32 / u32::MAX as f32
}

pub struct Tulisan {
    pub teks: String,
    pub sub: String,
    pub mulai: f32,
    pub selesai: f32,
    pub geser: Option<[f32; 2]>,
    pub titik: Vec<Vec3>, // per frame
    pub ke: String,
    pub bagian: Vec<usize>, // nomor objek yang ditunjuk
}

// daftar nama untuk pesan salah; yang kembar diringkas: "Baut* x12"
fn ringkas<'a>(nama: impl Iterator<Item = &'a str>) -> String {
    let mut v: Vec<(String, usize, String)> = Vec::new();
    for n in nama {
        let d = n.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '_' | ' ' | '-')).to_owned();
        match v.iter_mut().find(|x| x.0 == d && !d.is_empty()) {
            Some(x) => x.1 += 1,
            None => v.push((d, 1, n.to_owned())),
        }
    }
    v.iter().map(|(d, k, n)| if *k > 1 { format!("{d}* x{k}") } else { n.clone() }).collect::<Vec<_>>().join(", ")
}

fn cocok(pola: &str, nama: &str) -> bool {
    pola.strip_suffix('*').map_or(pola == nama, |p| nama.starts_with(p))
}

fn banding(models: &[Model], model: usize, sumber: usize) -> f32 {
    let tinggi = |m: &Model| m.tulang("Hips").map_or(1.0, |h| m.dunia(&m.diam())[h].w_axis.y.abs().max(1e-3));
    if model == sumber { 1.0 } else { tinggi(&models[model]) / tinggi(&models[sumber]) }
}

impl Kartun {
    // pose satu klip pada detik klip `u`, sudah dipindah ke rangka `model`
    fn klip(&self, model: usize, (sumber, klip): (usize, usize), u: f32, sekali: bool, bobot: &mut Vec<f32>) -> Vec<Trs> {
        let s = &self.models[sumber];
        let k = &s.klip[klip];
        let mut pose = s.diam();
        k.isi(u, &mut pose, bobot);
        if !sekali {
            s.geser_pinggul(&mut pose, -k.geser * (u / k.dur.max(1e-4)));
        }
        if model != sumber {
            bobot.clear();
            return pinjam(s, &pose, &self.models[model]);
        }
        pose
    }
    // skala langkah: model yang lebih kecil melangkah lebih pendek
    fn langkah(&self, a: &Aktor, (sumber, klip): (usize, usize)) -> f32 {
        self.models[sumber].klip[klip].laju * banding(&self.models, a.model, sumber) * a.b.skala
    }
    fn tahap(&self, a: &Aktor, h: &Tahap, f: usize, bobot: &mut Vec<f32>) -> Option<Vec<Trs>> {
        let k = h.klip?;
        let dur = self.models[k.0].klip[k.1].dur.max(1e-4);
        let t = f as f32 / self.fps;
        let mulai = if a.b.gerak.is_array() || h.t > 0.0 { h.t } else { 0.0 };
        let j = a.jejak[f];
        let alami = self.langkah(a, k);
        let u = match h.tempo {
            // kaki tidak terseret: irama dihitung dari jarak yang benar-benar ditempuh
            None if alami > 0.0 && a.jejak.last().unwrap().jarak > 0.05 => j.jarak / alami,
            x => (t - mulai) * x.unwrap_or(1.0),
        } + h.mulai;
        let u = if h.sekali { u.clamp(0.0, dur) } else { u.rem_euclid(dur) };
        let mut pose = self.klip(a.model, k, u, h.sekali, bobot);
        if let (Some(d), true) = (a.diam, alami > 0.0) {
            let dur = self.models[d.0].klip[d.1].dur.max(1e-4);
            let diam = self.klip(a.model, d, t.rem_euclid(dur), false, &mut vec![]);
            campur(&mut pose, &diam, 1.0 - halus(j.laju / (alami * 0.45).min(0.5)), None);
        }
        self.models[a.model].geser_pinggul(&mut pose, h.geser);
        Some(pose)
    }
    // (tahap sekarang, tahap sebelumnya, kemajuan peralihan 0..1)
    fn saat<'a>(v: &'a [Tahap], t: f32, transisi: f32) -> Option<(&'a Tahap, Option<&'a Tahap>, f32)> {
        let j = v.iter().rposition(|h| h.t <= t).or((!v.is_empty()).then_some(0))?;
        let u = halus((t - v[j].t) / transisi.max(1e-4));
        Some((&v[j], if j > 0 && u < 1.0 { Some(&v[j - 1]) } else { None }, u))
    }

    fn pose(&self, a: &Aktor, f: usize) -> (Vec<Trs>, Vec<f32>) {
        let t = f as f32 / self.fps;
        let m = &self.models[a.model];
        let mut bobot = Vec::new();
        let mut pose = m.diam();
        if let Some((kini, lama, u)) = Self::saat(&a.tahap, t, a.b.transisi) {
            pose = self.tahap(a, kini, f, &mut bobot).unwrap_or(pose);
            if let Some(mut p) = lama.and_then(|h| self.tahap(a, h, f, &mut vec![])) {
                campur(&mut p, &pose, u, None);
                pose = p;
            }
        }
        if let (Some((kini, lama, u)), Some(pinggang)) = (Self::saat(&a.atas, t, a.b.transisi), m.tulang("Spine")) {
            let cabang = m.cabang(pinggang);
            let bawah = pose.clone();
            let mut ambil = |h: &Tahap| self.tahap(a, h, f, &mut vec![]).unwrap_or_else(|| bawah.clone());
            let p = ambil(kini);
            // tahap pertama di t=0 langsung berlaku; selain itu beralih halus dari sebelumnya
            let q = lama.map_or_else(|| if kini.t > 0.0 { bawah.clone() } else { p.clone() }, &mut ambil);
            let mut hasil = q;
            campur(&mut hasil, &p, if t < kini.t { 0.0 } else { u }, None);
            campur(&mut pose, &hasil, 1.0, Some(&cabang));
        }
        let [kanan, naik] = a.jejak[f].tengok;
        if kanan != 0.0 || naik != 0.0 {
            for (nama, k) in [("Neck", 0.4), ("Head", 0.6)] {
                let Some(i) = m.tulang(nama) else { continue };
                let w = m.dunia(&pose);
                let rot = |m: &Mat4| m.to_scale_rotation_translation().1;
                let putar = Quat::from_rotation_y(kanan * k) * Quat::from_rotation_x(-naik * k);
                let induk = m.nodes[i].induk.map_or(Quat::IDENTITY, |p| rot(&w[p]));
                pose[i].r = (induk.inverse() * putar * rot(&w[i])).normalize();
            }
        }
        bobot.resize(m.morph_nama.len(), 0.0);
        if let Some(j) = a.wajah.iter().rposition(|w| w.0 <= t).or((!a.wajah.is_empty()).then_some(0)) {
            let (p, q) = (&a.wajah[j], a.wajah.get(j + 1).unwrap_or(&a.wajah[j]));
            let u = halus((t - p.0) / (q.0 - p.0).max(1e-4));
            for (i, b) in bobot.iter_mut().enumerate() {
                *b += p.1[i] * (1.0 - u) + q.1[i] * u;
            }
        }
        if let Some((x, y)) = a.kedip {
            // tiap ±3 detik, waktunya acak tapi tetap sama di setiap render
            let acak = |n: f32| ((n * 12.9898 + a.obj0 as f32 * 78.233).sin() * 43758.547).rem_euclid(1.0);
            let n = (t / 3.1).floor();
            let d = (t - (n + 0.15 + 0.7 * acak(n)) * 3.1).abs();
            let k = halus(1.0 - (d - 0.03) / 0.07);
            // mata yang sedang tertawa sudah menyipit; kedip di atasnya membuat kelopak kusut
            let tawa = m.morph_nama.iter().zip(&bobot).filter(|(n, _)| n.starts_with("mata_tawa")).fold(0f32, |a, (_, w)| a.max(*w));
            let k = k * (1.0 - tawa.clamp(0.0, 1.0));
            bobot[x] = bobot[x].max(k);
            bobot[y] = bobot[y].max(k);
        }
        (pose, bobot)
    }
    fn akar(&self, a: &Aktor, f: usize) -> Mat4 {
        let t = f as f32 / self.fps;
        if let (Some((i, tulang)), Some(p)) = (a.pemegang, &a.b.pegang) {
            if t >= p.mulai && t < p.selesai {
                return self.tempel(i, tulang, p, f) * Mat4::from_scale(Vec3::splat(a.b.skala));
            }
        }
        let j = a.jejak[f];
        Mat4::from_scale_rotation_translation(Vec3::splat(a.b.skala), Quat::from_rotation_y(j.putar), j.pos)
    }
    // kerangka acuan (tanpa skala) di badan atau tulang aktor `i`
    fn tempel(&self, i: usize, tulang: Option<usize>, p: &Tempel, f: usize) -> Mat4 {
        let a = &self.aktor[i];
        let mut w = self.akar(a, f);
        if let Some(n) = tulang {
            w *= self.models[a.model].dunia(&self.pose(a, f).0)[n];
        }
        let (_, r, t) = w.to_scale_rotation_translation();
        let [x, y, z] = p.putar.map(f32::to_radians);
        Mat4::from_rotation_translation(r, t) * Mat4::from_rotation_translation(Quat::from_euler(glam::EulerRot::YXZ, y, x, z), p.pos.into())
    }
    pub fn aktor_obj(&self, i: usize) -> usize {
        self.aktor.iter().rposition(|a| a.obj0 <= i).unwrap_or(0)
    }
    // nama yang dikenal pemakai: bagian untuk mesin, nama benda untuk tokoh
    pub fn nama_obj(&self, i: usize) -> String {
        let a = &self.aktor[self.aktor_obj(i)];
        let m = &self.models[a.model];
        let Some(p) = m.prims.get(i - a.obj0) else { return "the floor".into() };
        if m.skins.is_empty() && m.prims.len() > 1 {
            return m.nodes[p.node].nama.clone();
        }
        self.sebut(a)
    }
    fn sebut(&self, a: &Aktor) -> String {
        if a.b.nama.is_empty() { Path::new(&a.b.berkas).file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { a.b.nama.clone() }
    }
    // (nama, puncak kepala, pinggul) tokoh bertulang yang sedang tampil
    pub fn kepala(&self, f: usize) -> Vec<(String, Vec3, Vec3)> {
        let t = f as f32 / self.fps;
        let mut v = vec![];
        for a in self.aktor.iter().filter(|a| a.b.tampil.is_none_or(|w| t >= w[0] && t < w[1])) {
            let m = &self.models[a.model];
            let (Some(kp), Some(pg), false) = (m.tulang("Head"), m.tulang("Hips"), m.skins.is_empty()) else { continue };
            let (akar, w, diam) = (self.akar(a, f), m.dunia(&self.pose(a, f).0), m.dunia(&m.diam()));
            // tinggi kepala dari pose istirahat, dikurangi rambut dan topi
            let tinggi = (m.kotak.1.y - diam[kp].w_axis.y).max(0.0) * 0.7;
            let arah = w[kp].transform_vector3(diam[kp].inverse().transform_vector3(Vec3::Y));
            let p = |x: Vec3| akar.transform_point3(x);
            v.push((self.sebut(a), p(w[kp].w_axis.truncate() + arah * tinggi), p(w[pg].w_axis.truncate())));
        }
        v
    }
    pub fn alfa_di(&self, i: usize) -> f32 {
        self.alfa.get(i).copied().unwrap_or(1.0)
    }
    pub fn nyala_di(&self, i: usize) -> Option<[f32; 4]> {
        self.nyala.get(&i).copied()
    }
    // segi empat partikel pada frame f+u, dari yang terjauh. Setiap partikel dihitung langsung dari nomornya,
    // jadi hasil render selalu sama dan boleh mulai dari frame mana saja
    pub fn partikel(&self, f: usize, u: f32, kanan: Vec3, atas: Vec3, mata: Vec3) -> Vec<PVert> {
        let t = (f as f32 + u) / self.fps;
        let mut v: Vec<(f32, [PVert; 4])> = Vec::new();
        for (ei, e) in self.emiter.iter().enumerate() {
            let benih = |k: u32, n: u32| acak(k.wrapping_add(ei as u32 * 7919), n);
            let mut segi = |p: Vec3, x: Vec3, y: Vec3, warna: Vec3, alfa: f32, jenis: f32| {
                if alfa > 0.003 {
                    let c = [warna.x, warna.y, warna.z, alfa];
                    let q = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                        .map(|(a, b): (f32, f32)| PVert { pos: (p + x * a + y * b).to_array(), uv: [a, b], warna: c, jenis });
                    v.push((p.distance_squared(mata), q));
                }
            };
            // garis tipis sepanjang gerak, selalu menghadap kamera
            let sisi = |p: Vec3, arah: Vec3| arah.cross(mata - p).normalize_or(kanan);
            if matches!(e.jenis, Jenis::Hujan | Jenis::Salju | Jenis::Daun) {
                if t < e.mulai || t >= e.selesai {
                    continue;
                }
                let pusat = e.tempat[f];
                let tepi = halus((t - e.mulai) / 0.8).min(if e.selesai > 1e9 { 1.0 } else { halus((e.selesai - t) / 0.8) });
                for k in 0..e.banyak as u32 {
                    let b = [benih(k, 1), benih(k, 2), benih(k, 3), benih(k, 4)];
                    let tinggi = e.luas.y;
                    let laju = e.laju * (0.8 + 0.4 * b[3]);
                    let y = (b[1] * tinggi - laju * t).rem_euclid(tinggi);
                    let mut p = pusat + Vec3::new((b[0] - 0.5) * e.luas.x, y, (b[2] - 0.5) * e.luas.z);
                    let pudar = halus(y / 0.25).min(halus((tinggi - y) / 0.4)) * tepi;
                    match e.jenis {
                        Jenis::Hujan => {
                            let d = (Vec3::NEG_Y + e.arah * 0.15).normalize();
                            p += e.arah * 0.15 * (tinggi - y);
                            segi(p, sisi(p, d) * e.ukuran * 0.045, d * e.ukuran * 1.6, e.warna * self.sekitar, 0.5 * pudar, 1.0);
                        }
                        Jenis::Salju => {
                            p += Vec3::new((t * 0.9 + b[0] * 40.0).sin(), 0.0, (t * 0.7 + b[2] * 40.0).cos()) * 0.12;
                            let r = e.ukuran * (0.6 + 0.8 * b[3]);
                            segi(p, kanan * r, atas * r, e.warna * self.sekitar, 0.95 * pudar, 0.0);
                        }
                        _ => {
                            let s = t * (1.2 + b[3]) + b[0] * 40.0;
                            p += Vec3::new(s.sin() * 0.35, 0.0, (s * 0.8).cos() * 0.25) + e.arah * 0.2 * (tinggi - y);
                            let q = Quat::from_euler(glam::EulerRot::YXZ, s * 1.3, s.sin() * 1.1, (s * 0.7).cos() * 0.9);
                            let r = e.ukuran * (0.7 + 0.6 * b[3]);
                            let w = e.warna.lerp(Vec3::new(0.75, 0.42, 0.05), b[2] * 0.6) * self.sekitar * (0.75 + 0.35 * (q * Vec3::Y).y.abs());
                            segi(p, q * Vec3::X * r * 0.55, q * Vec3::Z * r, w, pudar, 2.0);
                        }
                    }
                }
                continue;
            }
            let akhir = t.min(e.selesai) - e.mulai;
            if akhir <= 0.0 {
                continue;
            }
            let (k0, k1) = ((((t - e.umur * 1.3) - e.mulai) * e.banyak).floor().max(0.0) as u32, (akhir * e.banyak) as u32);
            for k in k0..=k1 {
                let lahir = e.mulai + k as f32 / e.banyak;
                let umur = e.umur * (0.7 + 0.6 * benih(k, 1));
                let a = t - lahir;
                if a < 0.0 || a >= umur || lahir >= e.selesai {
                    continue;
                }
                let x = a / umur;
                // arah acak di dalam kerucut `sebar`
                let (c, h) = (1.0 - benih(k, 2) * (1.0 - e.sebar.to_radians().cos()), benih(k, 3) * std::f32::consts::TAU);
                let r = (1.0 - c * c).max(0.0).sqrt();
                let d = Quat::from_rotation_arc(Vec3::Y, e.arah) * Vec3::new(r * h.cos(), c, r * h.sin());
                let v0 = d * e.laju * (0.5 + 0.8 * benih(k, 4));
                let asal = e.tempat[((lahir * self.fps) as usize).min(e.tempat.len() - 1)];
                match e.jenis {
                    Jenis::Percikan => {
                        let g = 6.5;
                        let mut p = asal + v0 * a + Vec3::NEG_Y * 0.5 * g * a * a;
                        let mut arah = v0 + Vec3::NEG_Y * g * a;
                        if let Some(y) = self.lantai.filter(|y| p.y < *y) {
                            // memantul sekali di lantai
                            p.y = y + (y - p.y) * 0.35;
                            arah.y = arah.y.abs() * 0.35;
                        }
                        let l = arah * 0.028 * e.ukuran / 0.012;
                        let panas = (1.0 - x) * (1.0 - x);
                        let w = e.warna.lerp(Vec3::new(1.0, 0.62, 0.28), panas) * (1.1 + 1.6 * panas);
                        segi(p, sisi(p, arah) * e.ukuran * 0.55, l * 0.5, w, halus((1.0 - x) * 3.0), 1.0);
                    }
                    _ => {
                        let asap = e.jenis == Jenis::Asap;
                        let rem = (1.0 - (-2.2 * a).exp()) / 2.2; // gesekan udara
                        let naik = if asap { 0.22 * a } else { 0.05 * a };
                        let liuk = Vec3::new((a * 1.7 + benih(k, 5) * 6.0).sin(), 0.0, (a * 1.3 + benih(k, 6) * 6.0).cos()) * 0.06 * a;
                        let p = asal + v0 * rem * if asap { 1.0 } else { 1.6 } + Vec3::Y * naik * (e.laju + 0.3) + if asap { liuk } else { Vec3::ZERO };
                        let r = e.ukuran * (0.45 + if asap { 2.4 } else { 1.5 } * x.sqrt());
                        let q = benih(k, 7) * std::f32::consts::TAU + a * (benih(k, 8) - 0.5);
                        let (sn, cs) = q.sin_cos();
                        let alfa = halus(x / 0.12) * (1.0 - x) * if asap { 0.34 } else { 0.55 };
                        segi(p, (kanan * cs + atas * sn) * r, (atas * cs - kanan * sn) * r, e.warna * self.sekitar * (0.85 + 0.3 * benih(k, 9)), alfa, 0.0);
                    }
                }
            }
        }
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.iter().flat_map(|(_, q)| [q[0], q[1], q[2], q[2], q[1], q[3]]).collect()
    }
    // letak sendi semua tokoh, untuk mengukur gerakan di layar
    pub fn titik_tulang(&self, f: usize) -> Vec<Vec3> {
        let mut v = Vec::new();
        for a in &self.aktor {
            let m = &self.models[a.model];
            if m.skins.is_empty() {
                continue;
            }
            let (akar, w) = (self.akar(a, f), m.dunia(&self.pose(a, f).0));
            v.extend(m.skins[0].0.iter().map(|n| akar.transform_point3(w[*n].w_axis.truncate())));
        }
        v
    }
    // seperti frame(), di antara f dan f+1
    pub fn frame(&self, f: usize, u: f32) -> (Vec<Mat4>, Vec<f32>, HashMap<usize, (Vec3, Vec3)>) {
        let (mut j, mut b, mut k) = self.frame_utuh(f);
        if u > 0.0 && self.aktor.iter().all(|a| f + 1 < a.jejak.len()) {
            let (j1, b1, k1) = self.frame_utuh(f + 1);
            j.iter_mut().zip(j1).for_each(|(a, b)| *a = *a * (1.0 - u) + b * u);
            b.iter_mut().zip(b1).for_each(|(a, b)| *a += (b - *a) * u);
            for (i, q) in k1 {
                k.entry(i).and_modify(|p| *p = (p.0.min(q.0), p.1.max(q.1)));
            }
        }
        (j, b, k)
    }
    // matriks tulang + bobot ekspresi untuk satu frame
    // dan kotak batas dunia tiap objek bertulang (untuk membuang yang di luar layar)
    fn frame_utuh(&self, f: usize) -> (Vec<Mat4>, Vec<f32>, HashMap<usize, (Vec3, Vec3)>) {
        let mut joints = vec![Mat4::IDENTITY; self.n_joint.max(1)];
        let mut bobot = vec![0f32; self.n_bobot.max(1)];
        let mut kotak = HashMap::new();
        for a in &self.aktor {
            let m = &self.models[a.model];
            if !m.prims.iter().enumerate().any(|(i, _)| self.obj_anim.contains_key(&(a.obj0 + i))) {
                continue;
            }
            let (pose, b) = self.pose(a, f);
            let w = m.dunia(&pose);
            let akar = self.akar(a, f);
            for (i, p) in m.prims.iter().enumerate() {
                let Some(o) = self.obj_anim.get(&(a.obj0 + i)) else { continue };
                if let Some(s) = p.skin {
                    let (tulang, ibm) = &m.skins[s];
                    for (j, (n, inv)) in tulang.iter().zip(ibm).enumerate() {
                        joints[o.joint_base + j] = akar * w[*n] * *inv;
                        let p = akar.transform_point3(w[*n].w_axis.truncate());
                        let k = kotak.entry(a.obj0 + i).or_insert((p, p));
                        *k = (k.0.min(p), k.1.max(p));
                    }
                    // tulang ada di dalam badan: lebihkan seperempat tinggi modelnya
                    if let Some(k) = kotak.get_mut(&(a.obj0 + i)) {
                        let lebih = Vec3::splat((m.kotak.1 - m.kotak.0).max_element() * a.b.skala * 0.3);
                        *k = (k.0 - lebih, k.1 + lebih);
                    }
                }
                let n = self.geo_anim[&o.geo].n_morph as usize;
                bobot[o.bobot_base..o.bobot_base + n].copy_from_slice(&b[..n]);
            }
        }
        (joints, bobot, kotak)
    }
}

// ---------------------------------------------------------------- pemuat

#[derive(Default)]
struct Isi {
    geo_bin: Vec<u8>,
    geos: Vec<GeoDesc>,
    mats: Vec<MatDesc>,
    texs: Vec<TexDesc>,
    gambar: Vec<(Vec<u8>, bool)>, // berkas gambar mentah, didekode belakangan secara paralel
    skin_v: Vec<[u32; 8]>,
    morph: Vec<[f32; 4]>,
    geo_anim: HashMap<usize, GeoAnim>,
}

impl Isi {
    fn tulis<T: bytemuck::Pod>(&mut self, v: &[T]) -> (u64, u64) {
        let o = self.geo_bin.len() as u64;
        self.geo_bin.extend_from_slice(bytemuck::cast_slice(v));
        (o, (std::mem::size_of_val(v) / 4) as u64)
    }
    fn tekstur(&mut self, isi: Vec<u8>, srgb: bool) -> i32 {
        self.gambar.push((isi, srgb));
        self.texs.push(TexDesc { repeat: [1.0, 1.0] });
        self.texs.len() as i32 - 1
    }

    fn muat(&mut self, path: &Path) -> Model {
        let bytes = std::fs::read(path).unwrap_or_else(|e| gagal(&format!("cannot read {}: {e}", path.display())));
        let tolak = |e: gltf::Error| -> ! { gagal(&format!("cannot parse {}: {e}", path.display())) };
        let g = gltf::Gltf::from_slice(&bytes).unwrap_or_else(|e| tolak(e));
        let doc = g.document;
        let buf = gltf::import_buffers(&doc, path.parent(), g.blob).unwrap_or_else(|e| tolak(e));
        let gambar = |i: gltf::Image| -> Vec<u8> {
            match i.source() {
                gltf::image::Source::View { view, .. } => buf[view.buffer().index()][view.offset()..view.offset() + view.length()].to_vec(),
                gltf::image::Source::Uri { uri, .. } => {
                    let p = path.parent().unwrap_or(Path::new("")).join(uri);
                    std::fs::read(&p).unwrap_or_else(|e| gagal(&format!("cannot read {}: {e}", p.display())))
                }
            }
        };
        // material
        let mat0 = self.mats.len();
        let mut tek: HashMap<(usize, bool), i32> = HashMap::new();
        for m in doc.materials() {
            let p = m.pbr_metallic_roughness();
            let mut ambil = |t: Option<gltf::Texture>, srgb: bool| -> i32 {
                t.map_or(-1, |t| {
                    *tek.entry((t.source().index(), srgb)).or_insert_with(|| self.tekstur(gambar(t.source()), srgb))
                })
            };
            let map = ambil(p.base_color_texture().map(|t| t.texture()), true);
            let nmap = ambil(m.normal_texture().map(|t| t.texture()), false);
            let mrmap = ambil(p.metallic_roughness_texture().map(|t| t.texture()), false);
            let emap = ambil(m.emissive_texture().map(|t| t.texture()), true);
            let lapis = m.extension_value("KHR_materials_clearcoat");
            let lapis = |n: &str| lapis.and_then(|v| v.get(n)).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let c = p.base_color_factor();
            self.mats.push(MatDesc {
                typ: if m.unlit() { "MeshBasicMaterial" } else { "MeshStandardMaterial" }.into(),
                color: [c[0], c[1], c[2]],
                rough: p.roughness_factor(),
                metal: p.metallic_factor(),
                cc: lapis("clearcoatFactor"),
                ccr: lapis("clearcoatRoughnessFactor").max(0.03),
                emis: m.emissive_factor().map(|x| x * m.emissive_strength().unwrap_or(1.0)),
                opacity: c[3],
                transparent: m.alpha_mode() == gltf::material::AlphaMode::Blend || m.transmission().is_some_and(|t| t.transmission_factor() > 0.01),
                vcol: true,
                fog: true,
                envi: 1.0,
                role: "glb".into(),
                emap,
                kaca: m.transmission().map_or(0.0, |t| t.transmission_factor()),
                ior: m.ior().unwrap_or(1.5),
                map,
                nmap,
                mrmap,
                potong: m.alpha_mode() == gltf::material::AlphaMode::Mask,
            });
        }
        let polos = self.mats.len(); // untuk mesh tanpa material
        self.mats.push(MatDesc { role: "glb".into(), color: [0.8; 3], rough: 0.9, ..MatDesc::kosong() });

        // node
        let mut nodes: Vec<Node> = doc
            .nodes()
            .map(|n| {
                let (t, r, s) = n.transform().decomposed();
                Node {
                    nama: n.name().unwrap_or("").into(),
                    induk: None,
                    trs: Trs { t: t.into(), r: Quat::from_array(r), s: s.into() },
                }
            })
            .collect();
        for n in doc.nodes() {
            for c in n.children() {
                nodes[c.index()].induk = Some(n.index());
            }
        }
        let mut urut: Vec<usize> = (0..nodes.len()).filter(|i| nodes[*i].induk.is_none()).collect();
        let mut i = 0;
        while i < urut.len() {
            let n = doc.nodes().nth(urut[i]).unwrap();
            urut.extend(n.children().map(|c| c.index()));
            i += 1;
        }

        let skins: Vec<_> = doc
            .skins()
            .map(|s| {
                let j: Vec<usize> = s.joints().map(|n| n.index()).collect();
                let ibm = s
                    .reader(|b| Some(&buf[b.index()]))
                    .read_inverse_bind_matrices()
                    .map(|m| m.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                    .unwrap_or(vec![Mat4::IDENTITY; j.len()]);
                (j, ibm)
            })
            .collect();

        // mesh -> geo
        let mut geo_dari: HashMap<(usize, usize), usize> = HashMap::new();
        let mut m = Model {
            nodes,
            urut,
            klip: vec![],
            prims: vec![],
            skins,
            morph_nama: vec![],
            morph_node: None,
            kamera: None,
            kotak: (Vec3::MAX, Vec3::MIN),
            mats: doc.materials().enumerate().map(|(i, x)| (x.name().unwrap_or("").to_owned(), mat0 + i)).collect(),
        };
        let dunia = m.dunia(&m.diam());
        for n in doc.nodes() {
            if let Some(c) = n.camera() {
                if let gltf::camera::Projection::Perspective(p) = c.projection() {
                    m.kamera.get_or_insert((n.index(), p.yfov().to_degrees()));
                }
            }
            let Some(mesh) = n.mesh() else { continue };
            for (pi, p) in mesh.primitives().enumerate() {
                if p.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let geo = *geo_dari.entry((mesh.index(), pi)).or_insert_with(|| self.geo(&p, &buf, n.skin().is_some()));
                if self.geo_anim.get(&geo).is_some_and(|g| g.n_morph > 0) && m.morph_nama.is_empty() {
                    m.morph_node = Some(n.index());
                    let nama = mesh.extras().as_ref().and_then(|e| serde_json::from_str::<serde_json::Value>(e.get()).ok());
                    let n_morph = self.geo_anim[&geo].n_morph as usize;
                    m.morph_nama = (0..n_morph)
                        .map(|i| {
                            nama.as_ref()
                                .and_then(|v| v["targetNames"][i].as_str().map(str::to_owned))
                                .unwrap_or(format!("bentuk_{i}"))
                        })
                        .collect();
                }
                let b = p.bounding_box();
                for k in 0..8 {
                    let c = Vec3::new(
                        if k & 1 > 0 { b.max[0] } else { b.min[0] },
                        if k & 2 > 0 { b.max[1] } else { b.min[1] },
                        if k & 4 > 0 { b.max[2] } else { b.min[2] },
                    );
                    let c = if n.skin().is_some() { c } else { dunia[n.index()].transform_point3(c) };
                    m.kotak = (m.kotak.0.min(c), m.kotak.1.max(c));
                }
                m.prims.push(Prim {
                    node: n.index(),
                    geo,
                    mat: p.material().index().map_or(polos, |i| mat0 + i),
                    skin: n.skin().map(|s| s.index()),
                });
            }
        }

        for a in doc.animations() {
            let mut kanal = Vec::new();
            for c in a.channels() {
                let r = c.reader(|b| Some(&buf[b.index()]));
                let (Some(t), Some(o)) = (r.read_inputs(), r.read_outputs()) else { continue };
                let kubik = c.sampler().interpolation() == gltf::animation::Interpolation::CubicSpline;
                // cubic spline menyimpan (tangen masuk, nilai, tangen keluar); ambil nilainya saja
                fn tengah<T: Copy>(v: Vec<T>, kubik: bool, m: usize) -> Vec<T> {
                    if !kubik { return v }
                    v.chunks_exact(m * 3).flat_map(|c| c[m..2 * m].to_vec()).collect()
                }
                let waktu: Vec<f32> = t.collect();
                use gltf::animation::util::ReadOutputs as O;
                let nilai = match o {
                    O::Translations(v) => Nilai::T(tengah(v.map(Vec3::from).collect(), kubik, 1)),
                    O::Scales(v) => Nilai::S(tengah(v.map(Vec3::from).collect(), kubik, 1)),
                    O::Rotations(v) => Nilai::R(tengah(v.into_f32().map(Quat::from_array).collect(), kubik, 1)),
                    O::MorphTargetWeights(v) => {
                        let v: Vec<f32> = v.into_f32().collect();
                        let k = v.len() / waktu.len().max(1) / if kubik { 3 } else { 1 };
                        Nilai::W(tengah(v, kubik, k.max(1)))
                    }
                };
                kanal.push(Kanal {
                    node: c.target().node().index(),
                    waktu,
                    loncat: c.sampler().interpolation() == gltf::animation::Interpolation::Step,
                    nilai,
                });
            }
            let dur = kanal.iter().filter_map(|k| k.waktu.last()).fold(0f32, |a, b| a.max(*b));
            m.klip.push(Klip { nama: a.name().unwrap_or("").into(), dur, kanal, laju: 0.0, geser: Vec3::ZERO, ujung: [Vec3::ZERO; 2] });
        }
        for i in 0..m.klip.len() {
            (m.klip[i].laju, m.klip[i].geser, m.klip[i].ujung) = m.ukur_langkah(&m.klip[i]);
        }
        m
    }

    fn geo(&mut self, p: &gltf::Primitive, buf: &[gltf::buffer::Data], skin: bool) -> usize {
        let r = p.reader(|b| Some(&buf[b.index()]));
        let pos: Vec<[f32; 3]> = r.read_positions().expect("mesh without positions").collect();
        let n = pos.len();
        let idx: Vec<u32> = r.read_indices().map_or((0..n as u32).collect(), |i| i.into_u32().collect());
        let nor: Vec<[f32; 3]> = match r.read_normals() {
            Some(v) => v.collect(),
            None => {
                let mut v = vec![Vec3::ZERO; n];
                for t in idx.chunks_exact(3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(pos[i as usize]));
                    let f = (b - a).cross(c - a);
                    t.iter().for_each(|i| v[*i as usize] += f);
                }
                v.iter().map(|x| x.normalize_or(Vec3::Y).to_array()).collect()
            }
        };
        // renderer memakai v=0 di bawah gambar (kebiasaan three.js)
        let uv: Option<Vec<[f32; 2]>> = r.read_tex_coords(0).map(|t| t.into_f32().map(|t| [t[0], 1.0 - t[1]]).collect());
        let col: Option<Vec<[f32; 3]>> = r.read_colors(0).map(|c| c.into_rgb_f32().collect());
        let g = GeoDesc {
            pos: self.tulis(&pos),
            nor: Some(self.tulis(&nor)),
            uv: uv.map(|v| self.tulis(&v)),
            col: col.map(|v| self.tulis(&v)),
            idx: self.tulis(&idx),
        };
        self.geos.push(g);
        let gi = self.geos.len() - 1;
        let target: Vec<Vec<[f32; 3]>> =
            r.read_morph_targets().filter_map(|(p, _, _)| p.map(|p| p.collect())).collect();
        if skin || !target.is_empty() {
            let a = GeoAnim {
                vert_base: self.skin_v.len() as u32,
                morph_base: self.morph.len() as u32,
                n_morph: target.len() as u32,
                n_vert: n as u32,
            };
            let j: Vec<[u16; 4]> = r.read_joints(0).map_or(vec![[0; 4]; n], |j| j.into_u16().collect());
            let w: Vec<[f32; 4]> = r.read_weights(0).map_or(vec![[1.0, 0.0, 0.0, 0.0]; n], |w| w.into_f32().collect());
            for (j, w) in j.iter().zip(&w) {
                let s = w.iter().sum::<f32>().max(1e-6);
                let q = w.map(|x| (x / s).to_bits());
                self.skin_v.push([j[0] as u32, j[1] as u32, j[2] as u32, j[3] as u32, q[0], q[1], q[2], q[3]]);
            }
            for t in &target {
                self.morph.extend(t.iter().map(|d| [d[0], d[1], d[2], 0.0]));
            }
            self.geo_anim.insert(gi, a);
        }
        gi
    }
}

fn lin(h: u32) -> Vec3 {
    let c = |s: u32| {
        let v = ((h >> s) & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    Vec3::new(c(16), c(8), c(0))
}

fn heks(s: &str) -> Vec3 {
    let h = s.trim_start_matches('#');
    u32::from_str_radix(h, 16)
        .ok()
        .filter(|_| h.len() == 6)
        .map_or_else(|| gagal(&format!("bad color \"{s}\"; write it like \"#ffd9a0\"")), lin)
}

// ---------------------------------------------------------------- urai dan bagian

// gerakan tambahan tiap prim dalam ruang model: (pusat, geser, putar) dihitung per frame
struct Urutan {
    geser: Vec<Vec3>,  // per prim, saat terurai penuh
    tunda: Vec<f32>,   // 0..1, giliran bergerak
}

// susun letak terurai. arah "luar": menjauh dari tengah; "x|y|z": berjajar di sepanjang sumbu tanpa saling menutupi
fn susun_urai(m: &Model, u: &Urai, kotak: &[(Vec3, Vec3)], sebut: &str) -> Urutan {
    let n = m.prims.len();
    let nama = |i: usize| m.nodes[m.prims[i].node].nama.as_str();
    let mut geser = vec![Vec3::ZERO; n];
    let semua = kotak.iter().fold((Vec3::MAX, Vec3::MIN), |a, k| (a.0.min(k.0), a.1.max(k.1)));
    let tengah = (semua.0 + semua.1) * 0.5;
    let ikut = |i: usize| m.prims[i].skin.is_none() && !u.diam.iter().any(|p| cocok(p, nama(i)));
    for p in u.kelompok.iter().flatten().chain(&u.diam) {
        if !(0..n).any(|i| cocok(p, nama(i))) {
            gagal(&format!("explode {sebut}: no part named \"{p}\"; available: {}", ringkas((0..n).map(nama))));
        }
    }
    // kelompok: yang disebut pengguna, lalu anak mengikuti induk bermesh, lalu bagian kembar (Baut 01, Baut 02)
    let kunci = |i: usize| -> String {
        if let Some(g) = u.kelompok.iter().position(|g| g.iter().any(|p| cocok(p, nama(i)))) {
            return format!("#{g}");
        }
        let mut node = m.prims[i].node;
        while let Some(p) = m.nodes[node].induk {
            if !m.prims.iter().any(|q| q.node == p) {
                break;
            }
            node = p;
        }
        let akar = &m.nodes[node].nama;
        let dasar = akar.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '_' || c == ' ' || c == '-');
        if arti(&u.arah) == "luar" || dasar.is_empty() { akar.clone() } else { dasar.to_owned() }
    };
    let mut kel: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for i in (0..n).filter(|i| ikut(*i)) {
        kel.entry(kunci(i)).or_default().push(i);
    }
    let batas = |v: &[usize]| v.iter().fold((Vec3::MAX, Vec3::MIN), |a, i| (a.0.min(kotak[*i].0), a.1.max(kotak[*i].1)));
    let sumbu = match arti(&u.arah).as_str() {
        "luar" => None,
        "x" => Some(Vec3::X),
        "y" => Some(Vec3::Y),
        "z" => Some(Vec3::Z),
        x => gagal(&format!("explode {sebut}: unknown direction \"{x}\" (outward|x|y|z)")),
    };
    let besar = (semua.1 - semua.0).max_element().max(1e-4);
    match sumbu {
        None => {
            for v in kel.values() {
                let b = batas(v);
                let d = (b.0 + b.1) * 0.5 - tengah;
                v.iter().for_each(|i| geser[*i] = d * u.jarak);
            }
        }
        Some(s) => {
            // urut menurut letak; yang sepusat diurut dari yang terbesar, supaya isi keluar dari rumahnya
            let mut g: Vec<(f32, f32, (Vec3, Vec3), &Vec<usize>)> = kel
                .values()
                .map(|v| {
                    let b = batas(v);
                    let r = ((b.1 - b.0) * (Vec3::ONE - s)).length();
                    (((b.0 + b.1) * 0.5).dot(s), r, b, v)
                })
                .collect();
            let petak = (semua.1 - semua.0).dot(s) * 0.12;
            g.sort_by(|a, b| {
                let k = |x: f32| (x / petak.max(1e-5)).round() as i64;
                k(a.0).cmp(&k(b.0)).then(b.1.total_cmp(&a.1))
            });
            // urutan `kelompok` yang ditulis pengguna menang, kalau semua bagian sudah disebut di sana
            let urutan = |v: &Vec<usize>| u.kelompok.iter().position(|q| q.iter().any(|p| cocok(p, nama(v[0]))));
            if g.iter().all(|x| urutan(x.3).is_some()) {
                g.sort_by_key(|x| urutan(x.3));
            }
            let celah = besar * 0.09 * u.jarak;
            let mut x = 0.0;
            let mut taruh = Vec::new();
            for (_, _, b, _) in &g {
                let (lo, hi) = (b.0.dot(s), b.1.dot(s));
                taruh.push(x - lo);
                x += hi - lo + celah;
            }
            // ke atas: yang terbawah tetap di lantai. Mendatar: menyebar ke dua arah
            let pusat = if s == Vec3::Y { tengah.y - semua.0.y } else { (x - celah) * 0.5 };
            for ((_, _, _, v), d) in g.iter().zip(&taruh) {
                let d = d - pusat + tengah.dot(s);
                v.iter().for_each(|i| geser[*i] = s * d);
            }
        }
    }
    let jauh = geser.iter().map(|g| g.length()).fold(0f32, f32::max).max(1e-6);
    let tunda = geser.iter().map(|g| 1.0 - g.length() / jauh).collect();
    Urutan { geser, tunda }
}
// kemajuan urai 0..1 untuk bagian dengan giliran `tunda`; saat merakit gilirannya dibalik
fn maju_urai(u: &Urai, tunda: f32, t: f32) -> f32 {
    let Some(a) = u.kunci.first() else { return 0.0 };
    let mut v = a[1];
    for w in u.kunci.windows(2) {
        let (p, q) = (w[0], w[1]);
        let dur = q[0] - p[0];
        let susul = u.susul.min(dur * 0.8);
        let tunggu = if q[1] > p[1] { tunda } else { 1.0 - tunda } * susul;
        v += (q[1] - p[1]) * halus((t - p[0] - tunggu) / (dur - susul).max(1e-3));
    }
    v
}

struct Suasana {
    atas: Vec3,
    tengah: Vec3,
    ufuk: Vec3,
    sekitar: Vec3,
    tanah: Vec3,
    matahari: Vec3,
    kuat: f32,
    isi: f32,
    arah: Vec3,
}
fn suasana(n: &str) -> Suasana {
    let s = |a, b, c, h, k: f32, g, m, kuat, isi, arah: [f32; 3]| Suasana {
        atas: lin(a),
        tengah: lin(b),
        ufuk: lin(c),
        sekitar: lin(h) * k,
        // pantulan warna tanah dibuat setengah netral supaya kulit tidak kehijauan
        tanah: lin(g).lerp(Vec3::splat(lin(g).element_sum() / 3.0), 0.5) * k,
        matahari: lin(m),
        kuat,
        isi,
        arah: Vec3::from(arah).normalize(),
    };
    match n {
        "" | "siang" => s(0x4ea9e8, 0xc2e9fa, 0xdff4fb, 0xffffff, 0.62, 0x9db878, 0xfff1d6, 0.98, 0.24, [-2.4, 4.2, 3.4]),
        "sore" => s(0x6fa6d8, 0xffd7a0, 0xffc27e, 0xffeedd, 0.60, 0xc4a070, 0xffd2a0, 1.12, 0.26, [-3.6, 2.7, 3.3]),
        "malam" => s(0x101a40, 0x2a3a72, 0x42538f, 0x9fb2ff, 0.40, 0x38507a, 0xbfd0ff, 0.45, 0.12, [-2.4, 4.2, 3.4]),
        // cahaya studio datang dari lampu dan panel di sekeliling, bukan matahari
        "studio" | "studio-terang" => s(0x101215, 0x1a1d21, 0x1a1d21, 0xffffff, 0.1, 0x202020, 0xffffff, 0.0, 0.0, [-2.4, 4.2, 3.4]),
        x => gagal(&format!("unknown sky: {x} (day|evening|night|studio|studio-bright)")),
    }
}

fn peta_langit(w: u32, h: u32, warna: impl Fn(Vec3) -> Vec3) -> (u32, u32, Vec<f32>) {
    let mut d = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            // kebalikan equirect_uv() di shader
            let f = ((x as f32 + 0.5) / w as f32 - 0.5) * std::f32::consts::TAU;
            let l = ((y as f32 + 0.5) / h as f32 - 0.5) * std::f32::consts::PI;
            let c = warna(Vec3::new(-f.cos() * l.cos(), l.sin(), -f.sin() * l.cos()));
            d.extend_from_slice(&[c.x, c.y, c.z, 1.0]);
        }
    }
    (w, h, d)
}

// panel cahaya studio: arah, sisi atas, setengah lebar, setengah tinggi, terang
fn panel_studio(d: Vec3, terang: bool) -> Vec3 {
    let mut c = if terang { Vec3::splat(0.85) } else { Vec3::new(0.035, 0.037, 0.041).lerp(Vec3::new(0.13, 0.135, 0.145), d.y * 0.5 + 0.5) };
    let daftar = [
        (Vec3::new(0.0, 1.0, 0.12), Vec3::Z, 0.75, 0.42, 5.0, Vec3::new(1.0, 0.98, 0.95)),
        (Vec3::new(-1.0, 0.32, 0.45), Vec3::Y, 0.2, 0.75, 6.5, Vec3::new(1.0, 0.96, 0.9)),
        (Vec3::new(1.0, 0.35, 0.35), Vec3::Y, 0.3, 0.55, 2.6, Vec3::new(0.9, 0.95, 1.0)),
        (Vec3::new(0.35, 0.45, -1.0), Vec3::Y, 0.7, 0.14, 5.0, Vec3::new(0.92, 0.96, 1.0)),
        (Vec3::new(-0.7, 0.25, -1.0), Vec3::Y, 0.1, 0.6, 4.0, Vec3::new(1.0, 0.97, 0.93)),
    ];
    for (arah, atas, lebar, tinggi, kuat, warna) in daftar {
        let n = arah.normalize();
        let k = atas.cross(n).normalize();
        let a = n.cross(k);
        let z = d.dot(n);
        if z <= 0.05 {
            continue;
        }
        let (x, y) = ((d.dot(k) / z).abs(), (d.dot(a) / z).abs());
        let t = |v: f32, b: f32| 1.0 - halus((v - b * 0.92) / (b * 0.16));
        c += warna * kuat * t(x, lebar) * t(y, tinggi) * if terang { 0.35 } else { 1.0 };
    }
    c
}

// foto 360 (baris atas = langit) ke peta yang dipakai shader, lebar paling besar 2048
fn muat_hdri(p: &Path, putar: f32, kuat: f32) -> (u32, u32, Vec<f32>) {
    let g = image::open(p).unwrap_or_else(|e| gagal(&format!("hdri {}: {e}", p.display()))).to_rgb32f();
    let (gw, gh) = g.dimensions();
    let w = gw.min(2048);
    let h = w / 2;
    let geser = (putar / 360.0).rem_euclid(1.0);
    let mut d = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = ((x as f32 + 0.5) / w as f32 + geser).fract();
            let (sx, sy) = ((u * gw as f32) as u32 % gw, gh - 1 - ((y as f32 + 0.5) / h as f32 * gh as f32) as u32 % gh);
            let c = g.get_pixel(sx, sy).0;
            d.extend_from_slice(&[(c[0] * kuat).min(200.0), (c[1] * kuat).min(200.0), (c[2] * kuat).min(200.0), 1.0]);
        }
    }
    (w, h, d)
}

fn rujuk_akhir(p: &Tempel, aktor: &[Aktor], models: &[Model]) -> (usize, Option<usize>) {
    let i = aktor.iter().position(|a| a.b.nama == p.oleh && !p.oleh.is_empty()).unwrap_or_else(|| {
        let ada: Vec<_> = aktor.iter().filter(|a| !a.b.nama.is_empty()).map(|a| a.b.nama.as_str()).collect();
        gagal(&format!("no object named \"{}\"; named objects: {}", p.oleh, ada.join(", ")))
    });
    let m = &models[aktor[i].model];
    let n = p.tulang.as_ref().map(|t| {
        m.tulang(t).unwrap_or_else(|| {
            let ada: Vec<_> = m.nodes.iter().map(|n| nama_tulang(&n.nama)).filter(|n| !n.is_empty()).collect();
            gagal(&format!("no bone \"{t}\" in {}; available: {}", p.oleh, ada.join(", ")))
        })
    });
    (i, n)
}

// English spelling of scene values
fn arti(s: &str) -> String {
    match s {
        "day" => "siang",
        "evening" => "sore",
        "night" => "malam",
        "studio-bright" => "studio-terang",
        "toon" => "kartun",
        "realistic" => "nyata",
        "outward" => "luar",
        "sparks" => "percikan",
        "smoke" => "asap",
        "dust" => "debu",
        "rain" => "hujan",
        "snow" => "salju",
        "leaves" => "daun",
        x => x,
    }
    .to_owned()
}

pub fn muat(path: &Path) -> Scene {
    let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let folder = if json { path.parent().unwrap_or(Path::new("")).to_path_buf() } else { PathBuf::new() };
    let mut ad: Adegan = if json {
        let s = std::fs::read_to_string(path).unwrap_or_else(|e| gagal(&format!("cannot read {}: {e}", path.display())));
        serde_json::from_str(&s).unwrap_or_else(|e| gagal(&format!("invalid {}: {e}", path.display())))
    } else {
        let mut b: Benda = serde_json::from_str("{\"berkas\":\"\"}").unwrap();
        b.berkas = path.to_string_lossy().into_owned();
        Adegan { benda: vec![b], ..Default::default() }
    };
    ad.langit = arti(&ad.langit);
    ad.gaya = arti(&ad.gaya);
    if let serde_json::Value::Object(o) = &mut ad.lantai {
        for (en, id) in [("color", "warna"), ("roughness", "kasar"), ("gloss", "kilap")] {
            if let Some(v) = o.remove(en) {
                o.insert(id.into(), v);
            }
        }
    }
    let fps = ad.fps.unwrap_or(24.0);

    let mut isi = Isi::default();
    let mut models: Vec<Model> = Vec::new();
    let mut peta: HashMap<PathBuf, usize> = HashMap::new();
    let mut ambil = |f: &str, isi: &mut Isi, models: &mut Vec<Model>| -> usize {
        *peta.entry(folder.join(f)).or_insert_with_key(|p| {
            let m = isi.muat(p);
            println!(
                "glb {}: {} parts, animations [{}], {} expressions",
                p.file_name().unwrap_or_default().to_string_lossy(),
                m.prims.len(),
                m.klip.iter().map(|k| k.nama.as_str()).collect::<Vec<_>>().join(", "),
                m.morph_nama.len()
            );
            models.push(m);
            models.len() - 1
        })
    };

    let mut aktor = Vec::new();
    let mut objs = Vec::new();
    let mut obj_anim = HashMap::new();
    let (mut n_joint, mut n_bobot) = (0, 0);
    for b in std::mem::take(&mut ad.benda) {
        let model = ambil(&b.berkas, &mut isi, &mut models);
        let sebut = if b.nama.is_empty() { b.berkas.clone() } else { b.nama.clone() };
        let mut cari = |g: &str, dari: Option<&String>, isi: &mut Isi, models: &mut Vec<Model>| -> (usize, usize) {
            let s = dari.or(b.gerak_dari.as_ref()).map_or(model, |d| ambil(d, isi, models));
            let k = models[s].klip.iter().position(|k| k.nama == *g).unwrap_or_else(|| {
                let ada: Vec<_> = models[s].klip.iter().map(|k| k.nama.as_str()).collect();
                gagal(&format!("no animation \"{g}\" for {sebut}; available: {}", ada.join(", ")))
            });
            (s, k)
        };
        let mut susun = |v: &serde_json::Value, kolom: &str, isi: &mut Isi, models: &mut Vec<Model>| -> Vec<Tahap> {
            let l: Vec<Langkah> = match v {
                serde_json::Value::Null => vec![],
                serde_json::Value::String(g) => {
                    vec![Langkah { t: 0.0, gerak: g.clone(), dari: None, tempo: b.tempo, mulai: b.mulai, sekali: false }]
                }
                v => serde_json::from_value(v.clone()).unwrap_or_else(|e| {
                    gagal(&format!("invalid {kolom} for {sebut}: {e}. Use \"Walk\" or [{{\"t\": 0, \"animation\": \"Walk\"}}, ...]"))
                }),
            };
            l.iter()
                .map(|h| Tahap {
                    t: h.t,
                    klip: (!h.gerak.is_empty()).then(|| cari(&h.gerak, h.dari.as_ref(), isi, models)),
                    tempo: h.tempo.or(b.tempo),
                    mulai: h.mulai,
                    sekali: h.sekali,
                    geser: Vec3::ZERO,
                })
                .collect()
        };
        let mut tahap = susun(&b.gerak, "gerak", &mut isi, &mut models);
        let atas = susun(&b.gerak_atas, "gerak_atas", &mut isi, &mut models);
        let diam = b.gerak_diam.as_ref().map(|g| cari(g, None, &mut isi, &mut models));
        if tahap.is_empty() {
            let s = b.gerak_dari.as_ref().map_or(model, |d| ambil(d, &mut isi, &mut models));
            if !models[s].klip.is_empty() {
                tahap.push(Tahap { t: 0.0, klip: Some((s, 0)), tempo: b.tempo, mulai: b.mulai, sekali: false, geser: Vec3::ZERO });
            }
        }
        for i in 1..tahap.len() {
            let (p, q) = (&tahap[i - 1], &tahap[i]);
            let mut g = p.geser;
            if let (true, Some(a), Some(b)) = (p.sekali, p.klip, q.klip) {
                let ujung = |k: (usize, usize), i: usize| models[k.0].klip[k.1].ujung[i] * banding(&models, model, k.0);
                g += ujung(a, 1) - ujung(b, 0);
            }
            tahap[i].geser = g;
        }
        for v in [&tahap, &atas] {
            if v.windows(2).any(|w| w[1].t < w[0].t) {
                gagal(&format!("animation steps for {sebut} must be sorted by t"));
            }
        }
        if b.jalur.iter().any(|v| v.len() < 3 || v.len() > 4) || b.jalur.windows(2).any(|w| w[1][0] < w[0][0]) {
            gagal(&format!("path for {sebut} must hold [seconds, x, z] or [seconds, x, z, y] with increasing seconds"));
        }
        let m = &models[model];
        let wajah = b
            .wajah
            .iter()
            .map(|(t, w)| {
                let mut v = vec![0f32; m.morph_nama.len()];
                for (n, x) in w {
                    let i = m.morph_nama.iter().position(|q| q == n).unwrap_or_else(|| {
                        gagal(&format!("no expression \"{n}\" in {}; available: {}", b.berkas, m.morph_nama.join(", ")))
                    });
                    v[i] = *x;
                }
                (*t, v)
            })
            .collect();
        let cari_morph = |n: &str| m.morph_nama.iter().position(|q| q == n);
        let kedip = [("kedip_kiri", "kedip_kanan"), ("blink_left", "blink_right"), ("eyeBlinkLeft", "eyeBlinkRight")]
            .iter()
            .find_map(|(l, r)| cari_morph(l).zip(cari_morph(r))).filter(|_| b.kedip);
        // material yang dinyalakan disalin dulu, supaya benda lain dengan model sama tidak ikut menyala
        let mut ganti: HashMap<usize, usize> = HashMap::new();
        for (n, x) in &b.nyala {
            let i = m.mats.iter().find(|q| q.0 == *n).map(|q| q.1).unwrap_or_else(|| {
                let ada: Vec<_> = m.mats.iter().map(|q| q.0.as_str()).collect();
                gagal(&format!("no material \"{n}\" in {}; available: {}", b.berkas, ada.join(", ")))
            });
            let mut d = isi.mats[i].clone();
            d.emis = d.color.map(|c| c * x);
            isi.mats.push(d);
            ganti.insert(i, isi.mats.len() - 1);
        }
        let obj0 = objs.len();
        for p in &m.prims {
            if let Some(g) = isi.geo_anim.get(&p.geo) {
                obj_anim.insert(objs.len(), ObjAnim { joint_base: n_joint, geo: p.geo, bobot_base: n_bobot });
                n_joint += p.skin.map_or(0, |s| m.skins[s].0.len());
                n_bobot += g.n_morph as usize;
            }
            objs.push(ObjDesc { geo: p.geo, mat: ganti.get(&p.mat).copied().unwrap_or(p.mat), cast: true, scene: "G".into() });
        }
        aktor.push(Aktor { model, tahap, atas, diam, b, wajah, kedip, pemegang: None, jejak: vec![], obj0 });
    }
    // ubah bahan yang diminta
    for (n, b) in &ad.bahan {
        let kena: Vec<usize> = models.iter().flat_map(|m| m.mats.iter().filter(|q| cocok(n, &q.0)).map(|q| q.1)).collect();
        if kena.is_empty() {
            gagal(&format!("no material \"{n}\"; available: {}", ringkas(models.iter().flat_map(|m| m.mats.iter().map(|q| q.0.as_str())))));
        }
        for i in kena {
            let m = &mut isi.mats[i];
            if let Some(w) = &b.warna {
                m.color = heks(w).to_array();
            }
            m.rough = b.kasar.unwrap_or(m.rough);
            m.metal = b.logam.unwrap_or(m.metal);
            m.cc = b.lapis.unwrap_or(m.cc);
            m.ccr = m.ccr.max(0.03);
            m.kaca = b.kaca.unwrap_or(m.kaca);
            m.transparent |= m.kaca > 0.01;
            if let Some(c) = b.cahaya {
                m.emis = m.color.map(|x| x * c);
            }
        }
    }
    if objs.is_empty() {
        gagal(&format!("{} contains no objects", path.display()));
    }

    // rujukan antar benda
    let nama: Vec<String> = aktor.iter().map(|a: &Aktor| a.b.nama.clone()).collect();
    let siapa = |n: &str| -> usize {
        nama.iter().position(|x| x == n && !n.is_empty()).unwrap_or_else(|| {
            let ada: Vec<_> = nama.iter().filter(|x| !x.is_empty()).map(|x| x.as_str()).collect();
            gagal(&format!("no object named \"{n}\"; named objects: {}", ada.join(", ")))
        })
    };
    let rujuk = |p: &Tempel, aktor: &[Aktor]| rujuk_akhir(p, aktor, &models);
    for i in 0..aktor.len() {
        aktor[i].pemegang = aktor[i].b.pegang.clone().map(|p| rujuk(&p, &aktor));
    }
    for i in 0..aktor.len() {
        let (mut j, mut n) = (i, 0);
        while let Some((k, _)) = aktor[j].pemegang {
            (j, n) = (k, n + 1);
            if n > aktor.len() {
                gagal(&format!("circular attach: {} ends up attached to itself", aktor[i].b.nama));
            }
        }
    }
    let kam_ikut: Vec<Option<usize>> = ad.kamera.iter().map(|k| k.ikut.as_ref().map(|n| siapa(n))).collect();
    let lampu_ikut: Vec<_> = ad.lampu.iter().map(|l| l.ikut.as_ref().map(|p| rujuk(p, &aktor))).collect();

    let detik = ad.detik.unwrap_or_else(|| {
        let d = aktor
            .iter()
            .flat_map(|a| a.tahap.iter().filter_map(|h| h.klip.map(|k| h.t + models[k.0].klip[k.1].dur / h.tempo.unwrap_or(1.0))))
            .chain(ad.kamera.iter().map(|k| k.t))
            .fold(0f32, f32::max);
        if d > 0.0 { d } else { 4.0 }
    });
    let frames = ((detik * fps).round() as usize).max(1);

    let siap = super::paralel(aktor.len(), |i| aktor[i].b.jejak(frames, fps));
    for (a, j) in aktor.iter_mut().zip(siap) {
        a.jejak = j;
    }

    let nyata = match ad.gaya.as_str() {
        "nyata" => true,
        "" | "kartun" => ad.langit.starts_with("studio") || ad.hdri.is_some(),
        x => gagal(&format!("unknown style: {x} (toon|realistic)")),
    };
    if nyata && ad.langit.is_empty() && ad.hdri.is_none() {
        ad.langit = "studio".into();
    }
    let studio = ad.langit.starts_with("studio");
    let studio_terang = ad.langit == "studio-terang";
    let sn = suasana(&ad.langit);
    let sm = |a: f32, b: f32, x: f32| {
        let u = ((x - a) / (b - a)).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };
    let terlihat = |d: Vec3| sn.tengah.lerp(sn.atas, sm(0.0, 0.55, d.y)).lerp(sn.ufuk, sm(0.16, -0.02, d.y));
    let cahaya = |d: Vec3| sn.tanah.lerp(sn.sekitar, d.y * 0.5 + 0.5);
    let mut k = Kartun {
        models,
        aktor,
        skin_v: std::mem::take(&mut isi.skin_v),
        morph: std::mem::take(&mut isi.morph),
        geo_anim: std::mem::take(&mut isi.geo_anim),
        obj_anim,
        n_joint,
        n_bobot,
        gambar: super::paralel(isi.gambar.len(), |i| {
            let (b, srgb) = &isi.gambar[i];
            let g = image::load_from_memory(b).unwrap_or_else(|e| gagal(&format!("cannot decode an image inside the GLB: {e}")));
            (super::mipmap(g.to_rgba8(), *srgb), *srgb)
        }),
        langit: match &ad.hdri {
            Some(h) => {
                let e = muat_hdri(&folder.join(h), ad.hdri_putar, ad.hdri_kuat.unwrap_or(1.0));
                [e.clone(), e]
            }
            None if studio => [peta_langit(512, 256, |d| panel_studio(d, studio_terang)), peta_langit(4, 2, terlihat)],
            // gaya nyata di luar ruang: pantulan melihat langitnya, bukan hanya cahaya rata-rata
            None if nyata => [peta_langit(512, 256, |d| if d.y > 0.0 { terlihat(d) * 1.25 } else { sn.tanah * 0.8 }), peta_langit(1024, 512, terlihat)],
            None => [peta_langit(256, 128, cahaya), peta_langit(1024, 512, terlihat)],
        },
        kabut: (sn.ufuk.lerp(sn.tengah, 0.5).to_array(), 30.0, 150.0),
        nyata,
        latar: ad.latar.as_ref().map(|c| heks(c).to_array()).or(studio.then_some(if studio_terang { [0.62; 3] } else { [0.012, 0.013, 0.015] })),
        lantai: None,
        ukuran: 1.0,
        pajanan: ad.terang.unwrap_or(1.0) * if studio { 1.5 } else { 1.2 },
        blur_gerak: ad.blur_gerak.unwrap_or(if nyata { 0.5 } else { 0.0 }).clamp(0.0, 1.0),
        potong: vec![[0.0; 4]; frames],
        kena_potong: vec![],
        warna_potong: [0.0; 3],
        label: vec![],
        takarir: ad.takarir.as_ref().map(|c| c.siapkan(&folder, frames as f32 / fps)),
        emiter: vec![],
        sekitar: Vec3::ONE,
        alfa: vec![],
        nyala: HashMap::new(),
        radius: vec![],
        blur: vec![],
        jarak: vec![],
        dekat: vec![],
        fps,
    };

    // kamera: dari adegan.json, dari file GLB, atau otomatis mengelilingi benda
    let kam_glb = k.aktor.iter().find_map(|a| k.models[a.model].kamera.map(|c| (a.obj0, c)));
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for a in &k.aktor {
        let (m, w) = (&k.models[a.model], k.akar(a, 0));
        for c in [m.kotak.0, m.kotak.1] {
            let c = w.transform_point3(c);
            (lo, hi) = (lo.min(c), hi.max(c));
        }
    }
    let kamera = |k: &Kartun, f: usize| -> (Vec3, Vec3, f32, f32) {
        let t = f as f32 / fps;
        if !ad.kamera.is_empty() {
            let v = &ad.kamera;
            let j = v.iter().rposition(|x| x.t <= t).unwrap_or(0);
            let q = (j + 1).min(v.len() - 1);
            let u = halus((t - v[j].t) / (v[q].t - v[j].t).max(1e-4));
            let l = |i: usize, p: [f32; 3]| Vec3::from(p) + kam_ikut[i].map_or(Vec3::ZERO, |a| k.akar(&k.aktor[a], f).w_axis.truncate());
            let (a, b) = (&v[j], &v[q]);
            return (
                l(j, a.dari).lerp(l(q, b.dari), u),
                l(j, a.ke).lerp(l(q, b.ke), u),
                a.fov + (b.fov - a.fov) * u,
                a.blur + (b.blur - a.blur) * u,
            );
        }
        let (c, r) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
        (c + Vec3::new(0.45, 0.2, 1.0).normalize() * r * 3.6, c, 32.0, 0.0)
    };

    // tengok dan tatap: arah kepala per frame, dihaluskan supaya tidak menyentak
    let mut kepala: Vec<Vec<[f32; 2]>> = Vec::new();
    for a in &k.aktor {
        let mut v = vec![[0f32; 2]; frames];
        if !a.b.tengok.is_empty() || !a.b.tatap.is_empty() {
            let mata = |a: &Aktor, f: usize| {
                let m = &k.models[a.model];
                // kepala bertulang: mata ±88% tinggi badan; benda lain: tengahnya
                let y = if m.tulang("Head").is_some() { m.kotak.1.y * 0.88 } else { (m.kotak.0.y + m.kotak.1.y) * 0.5 };
                k.akar(a, f).transform_point3(Vec3::new(0.0, y, 0.0))
            };
            for (f, v) in v.iter_mut().enumerate() {
                let t = f as f32 / fps;
                let [_, x, y] = kunci(&a.b.tengok, t);
                *v = [x.to_radians(), y.to_radians()];
                let sasaran = a.b.tatap.iter().rev().find(|w| w.0 <= t).map_or("", |w| w.1.as_str());
                if !sasaran.is_empty() {
                    let p = if sasaran == "kamera" || sasaran == "camera" { kamera(&k, f).0 } else { mata(&k.aktor[siapa(sasaran)], f) };
                    let d = Quat::from_rotation_y(-a.jejak[f].putar) * (p - mata(a, f));
                    v[0] = (v[0] + d.x.atan2(d.z)).clamp(-1.2, 1.2);
                    v[1] = (v[1] + d.y.atan2(d.x.hypot(d.z))).clamp(-0.6, 0.6);
                }
            }
            let n = (fps * 0.22) as usize;
            let asli = v.clone();
            for (f, v) in v.iter_mut().enumerate() {
                let s = &asli[f.saturating_sub(n)..(f + n + 1).min(frames)];
                *v = std::array::from_fn(|i| s.iter().map(|x| x[i]).sum::<f32>() / s.len() as f32);
            }
        }
        kepala.push(v);
    }
    for (a, v) in k.aktor.iter_mut().zip(kepala) {
        for (j, v) in a.jejak.iter_mut().zip(v) {
            j.tengok = v;
        }
    }

    let no_benda = objs.len();
    let mau_lantai = match &ad.lantai {
        serde_json::Value::Null => studio,
        serde_json::Value::Bool(b) => *b && nyata,
        serde_json::Value::Object(o) => {
            if let Some(x) = o.keys().find(|x| !["y", "warna", "kasar", "kilap"].contains(&x.as_str())) {
                gagal(&format!("floor: unknown field \"{x}\" (y, color, roughness, gloss)"));
            }
            nyata
        }
        _ => gagal("floor must be true, false, or {\"y\", \"color\", \"roughness\", \"gloss\"}"),
    };
    if mau_lantai {
        let angka = |n: &str, d: f32| ad.lantai.get(n).and_then(|v| v.as_f64()).map_or(d, |v| v as f32);
        let warna = ad.lantai.get("warna").and_then(|v| v.as_str()).map_or(Vec3::splat(if studio_terang { 0.62 } else { 0.022 }), heks);
        let pos: [[f32; 3]; 4] = [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0]];
        let g = GeoDesc {
            pos: isi.tulis(&pos),
            nor: Some(isi.tulis(&[[0f32, 1.0, 0.0]; 4])),
            uv: None,
            col: None,
            idx: isi.tulis(&[0u32, 2, 1, 0, 3, 2]),
        };
        isi.geos.push(g);
        isi.mats.push(MatDesc {
            role: "lantai".into(),
            color: warna.to_array(),
            rough: angka("kasar", if studio_terang { 0.6 } else { 0.42 }),
            cc: angka("kilap", if studio_terang { 0.35 } else { 0.9 }),
            ccr: 0.12,
            fog: true,
            ..MatDesc::kosong()
        });
        objs.push(ObjDesc { geo: isi.geos.len() - 1, mat: isi.mats.len() - 1, cast: false, scene: "G".into() });
    }
    if nyata {
        isi.mats.iter_mut().filter(|m| m.role != "lantai").for_each(|m| m.fog = false);
    }
    let lampu_bawaan = studio && ad.lampu.is_empty();
    let mut k_potong = vec![[0f32; 4]; frames];
    let (no, nm) = (objs.len(), isi.mats.len());
    let mut s = Scene {
        dir: path.to_path_buf(),
        f_mat4: Vec::with_capacity(frames * no * 12),
        f_vis: Vec::with_capacity(frames * no),
        f_material: vec![0.0; frames * nm * 5],
        f_light: Vec::with_capacity(frames * 14),
        f_cam: Vec::with_capacity(frames * 16),
        f_spk: vec![],
        f_spkn: vec![],
        f_mist: vec![],
        f_focus: vec![],
        teks: std::mem::take(&mut ad.teks),
        geo_bin: isi.geo_bin,
        meta: Meta {
            fps,
            frames,
            geos: isi.geos,
            mats: isi.mats,
            texs: isi.texs,
            objs,
            lights: vec![
                LightDesc { typ: "DirectionalLight".into(), color: sn.matahari.to_array(), angle: 0.0, pen: 0.0, shadow: true, scene: "G".into(), lunak: 0.0 },
                LightDesc { typ: "DirectionalLight".into(), color: lin(0xcfe4ff).to_array(), angle: 0.0, pen: 0.0, shadow: false, scene: "G".into(), lunak: 0.0 },
            ]
            .into_iter()
            .chain(ad.lampu.iter().map(|l| LightDesc {
                typ: if l.ke.is_some() { "SpotLight" } else { "PointLight" }.into(),
                color: heks(&l.warna).to_array(),
                angle: l.sudut.to_radians(),
                pen: 0.4,
                shadow: false,
                scene: "G".into(),
                lunak: if l.ke.is_some() && l.bayangan.unwrap_or(true) { l.lunak.unwrap_or(0.12).max(1e-3) } else { 0.0 },
            }))
            .chain((0..if lampu_bawaan { 3 } else { 0 }).map(|i| LightDesc {
                typ: "SpotLight".into(),
                color: [[1.0, 0.96, 0.9], [0.86, 0.93, 1.0], [0.95, 0.97, 1.0]][i],
                angle: 0.55,
                pen: 0.6,
                shadow: false,
                scene: "G".into(),
                lunak: 1e-3, // diganti sesuai ukuran adegan
            }))
            .collect(),
            inst: vec![],
            mist: 0,
        },
        roads: HashMap::new(),
        kartun: None,
    };
    let baris = |out: &mut Vec<f32>, m: Mat4| {
        for r in 0..3 {
            out.extend_from_slice(&m.row(r).to_array());
        }
    };
    // matriks per frame; benda yang tidak bergerak cukup dihitung sekali
    let kotak_geo: Vec<(Vec3, Vec3)> = (0..s.meta.geos.len())
        .map(|g| {
            let g = &s.meta.geos[g].pos;
            let v: &[f32] = bytemuck::cast_slice(&s.geo_bin[g.0 as usize..g.0 as usize + g.1 as usize * 4]);
            v.chunks_exact(3).fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(Vec3::from_slice(p)), a.1.max(Vec3::from_slice(p))))
        })
        .collect();
    let kotak_dunia = |k: &(Vec3, Vec3), m: &Mat4| -> (Vec3, Vec3) {
        (0..8).fold((Vec3::MAX, Vec3::MIN), |a, i| {
            let c = Vec3::new(if i & 1 > 0 { k.1.x } else { k.0.x }, if i & 2 > 0 { k.1.y } else { k.0.y }, if i & 4 > 0 { k.1.z } else { k.0.z });
            let c = m.transform_point3(c);
            (a.0.min(c), a.1.max(c))
        })
    };
    // periksa nama bagian, lalu siapkan urai tiap benda
    let urai: Vec<Option<Urutan>> = k
        .aktor
        .iter()
        .map(|a| {
            let m = &k.models[a.model];
            let sebut = if a.b.nama.is_empty() { &a.b.berkas } else { &a.b.nama };
            for p in a.b.bagian.keys().chain(a.b.bagian.values().filter_map(|b| b.pusat.as_ref())) {
                if !m.prims.iter().any(|q| cocok(p, &m.nodes[q.node].nama)) {
                    gagal(&format!("no part \"{p}\" in {sebut}; available: {}", ringkas(m.prims.iter().map(|q| m.nodes[q.node].nama.as_str()))));
                }
            }
            a.b.urai.as_ref().map(|u| {
                let w = m.dunia(&m.diam());
                let ktk: Vec<_> = m.prims.iter().map(|p| kotak_dunia(&kotak_geo[p.geo], &w[p.node])).collect();
                susun_urai(m, u, &ktk, sebut)
            })
        })
        .collect();
    let hitung = |i: usize, f: usize| -> Vec<Mat4> {
        let a = &k.aktor[i];
        let m = &k.models[a.model];
        if m.prims.iter().all(|p| p.skin.is_some()) {
            return vec![Mat4::IDENTITY; m.prims.len()];
        }
        let t = f as f32 / fps;
        let (akar, w) = (k.akar(a, f), m.dunia(&k.pose(a, f).0));
        m.prims
            .iter()
            .enumerate()
            .map(|(j, p)| {
                if p.skin.is_some() {
                    return Mat4::IDENTITY;
                }
                let mut g = Vec3::ZERO;
                let mut q = Quat::IDENTITY;
                let mut poros = None;
                if let (Some(u), Some(r)) = (&a.b.urai, &urai[i]) {
                    g += r.geser[j] * maju_urai(u, r.tunda[j], t);
                }
                for (_, b) in a.b.bagian.iter().filter(|(n, _)| cocok(n, &m.nodes[p.node].nama)) {
                    let [_, x, y, z] = kunci(&b.geser, t);
                    g += Vec3::new(x, y, z);
                    let [_, x, y, z] = kunci(&b.putar, t).map(f32::to_radians);
                    let v = b.putaran.unwrap_or_default().map(|v| (v * t).fract() * std::f32::consts::TAU);
                    q = Quat::from_euler(glam::EulerRot::YXZ, y + v[1], x + v[0], z + v[2]) * q;
                    if let Some(p) = &b.pusat {
                        let k = m.prims.iter().filter(|q| cocok(p, &m.nodes[q.node].nama)).map(|q| kotak_dunia(&kotak_geo[q.geo], &w[q.node]));
                        let k = k.fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
                        poros = Some((k.0 + k.1) * 0.5);
                    }
                }
                if g == Vec3::ZERO && q == Quat::IDENTITY {
                    return akar * w[p.node];
                }
                let c = poros.unwrap_or_else(|| w[p.node].transform_point3((kotak_geo[p.geo].0 + kotak_geo[p.geo].1) * 0.5));
                akar * Mat4::from_translation(c + g) * Mat4::from_quat(q) * Mat4::from_translation(-c) * w[p.node]
            })
            .collect()
    };
    let tetap: Vec<Option<Vec<Mat4>>> = k
        .aktor
        .iter()
        .enumerate()
        .map(|(i, a)| (a.b.urai.is_none() && a.b.bagian.is_empty() && a.tahap.is_empty() && a.atas.is_empty() && a.pemegang.is_none() && a.b.jalur.is_empty() && a.b.hadap.is_empty() && a.b.laju == 0.0).then(|| hitung(i, 0)))
        .collect();
    let semua = super::paralel(frames, |f| -> Vec<Mat4> {
        tetap.iter().enumerate().flat_map(|(i, w)| w.clone().unwrap_or_else(|| hitung(i, f))).collect()
    });
    // ukuran adegan utuh, untuk lantai, lampu studio, dan jangkauan pantulan
    let utuh = {
        let mut b = (Vec3::MAX, Vec3::MIN);
        for a in &k.aktor {
            let (m, akar) = (&k.models[a.model], k.akar(a, 0));
            let w = m.dunia(&k.pose(a, 0).0);
            for p in &m.prims {
                let q = if p.skin.is_some() { kotak_dunia(&m.kotak, &akar) } else { kotak_dunia(&kotak_geo[p.geo], &(akar * w[p.node])) };
                b = (b.0.min(q.0), b.1.max(q.1));
            }
        }
        b
    };
    let (pusat_adegan, jari) = ((utuh.0 + utuh.1) * 0.5, (utuh.1 - utuh.0).length() * 0.5);
    let ada_lantai = no_benda != no;
    if ada_lantai {
        let y = ad.lantai.get("y").and_then(|v| v.as_f64()).map_or(utuh.0.y, |v| v as f32);
        k.lantai = Some(y);
    }
    // lampu studio bawaan kalau adegan tidak menulis lampu sendiri
    let bawaan: Vec<(Vec3, f32)> = if lampu_bawaan {
        [(Vec3::new(-1.5, 2.3, 1.9), 1.5), (Vec3::new(2.2, 1.2, 1.6), 0.35), (Vec3::new(1.2, 1.9, -2.2), 1.3)]
            .map(|(p, i)| (pusat_adegan + p * jari * 1.5, i * (p * jari * 1.5).length_squared()))
            .to_vec()
    } else {
        vec![]
    };
    // titik tengah dunia sebuah bagian atau benda
    let cari_bagian = |n: &str| -> Vec<usize> {
        let mut v = Vec::new();
        for a in &k.aktor {
            let m = &k.models[a.model];
            for (j, p) in m.prims.iter().enumerate() {
                let bg = &m.nodes[p.node].nama;
                if (!a.b.nama.is_empty() && a.b.nama == n) || cocok(n, bg) || n.split_once('/').is_some_and(|(x, y)| x == a.b.nama && cocok(y, bg)) {
                    v.push(a.obj0 + j);
                }
            }
        }
        if v.is_empty() {
            let ada = k.aktor.iter().flat_map(|a| k.models[a.model].prims.iter().map(|p| k.models[a.model].nodes[p.node].nama.as_str()));
            gagal(&format!("no part or object \"{n}\"; available parts: {}", ringkas(ada)));
        }
        v
    };
    if lampu_bawaan {
        let n = s.meta.lights.len();
        for (l, x) in s.meta.lights[n - 3..].iter_mut().zip([0.28, 0.5, 0.25]) {
            l.lunak = x * jari;
        }
    }
    let mut label = Vec::new();
    for l in &ad.label {
        let v = cari_bagian(&l.ke);
        let titik = semua
            .iter()
            .enumerate()
            .map(|(f, w)| {
                let b = v.iter().fold((Vec3::MAX, Vec3::MIN), |b, i| {
                    let a = k.aktor.iter().rfind(|a| a.obj0 <= *i).unwrap();
                    let p = &k.models[a.model].prims[i - a.obj0];
                    let q = if p.skin.is_some() { kotak_dunia(&k.models[a.model].kotak, &k.akar(a, f)) } else { kotak_dunia(&kotak_geo[p.geo], &w[*i]) };
                    (b.0.min(q.0), b.1.max(q.1))
                });
                (b.0 + b.1) * 0.5
            })
            .collect();
        label.push(Tulisan { teks: l.teks.clone(), sub: l.sub.clone(), mulai: l.mulai, selesai: l.selesai, geser: l.geser, titik, ke: l.ke.clone(), bagian: v });
    }
    let mut emiter = Vec::new();
    for p in &ad.partikel {
        // (jenis, banyak, laju, sebar, umur, ukuran, warna, arah)
        let (jenis, banyak, laju, sebar, umur, ukuran, warna) = match arti(&p.jenis).as_str() {
            "percikan" => (Jenis::Percikan, 160.0, 2.6, 55.0, 0.55, 0.012, "#ff8a2a"),
            "asap" => (Jenis::Asap, 16.0, 0.35, 18.0, 2.6, 0.11, "#c9ccd0"),
            "debu" => (Jenis::Debu, 26.0, 0.45, 85.0, 0.9, 0.09, "#cdb48c"),
            "hujan" => (Jenis::Hujan, 2600.0, 7.0, 0.0, 1.0, 0.11, "#cfe2f2"),
            "salju" => (Jenis::Salju, 700.0, 0.5, 0.0, 1.0, 0.022, "#ffffff"),
            "daun" => (Jenis::Daun, 90.0, 0.55, 0.0, 1.0, 0.075, "#5c9a2e"),
            x => gagal(&format!("unknown particle type \"{x}\" (sparks|smoke|dust|rain|snow|leaves)")),
        };
        let ikut = p.ikut.as_ref().map(|q| rujuk_akhir(q, &k.aktor, &k.models));
        let tempat = (0..frames)
            .map(|f| match (ikut, &p.ikut) {
                (Some((i, n)), Some(q)) => k.tempel(i, n, q, f).transform_point3(p.pos.into()),
                _ => Vec3::from(p.pos),
            })
            .collect();
        emiter.push(Emiter {
            jenis,
            mulai: p.mulai,
            selesai: p.selesai,
            banyak: p.banyak.unwrap_or(banyak).clamp(0.1, 20000.0),
            arah: p.arah.map_or(if matches!(jenis, Jenis::Hujan | Jenis::Daun) { Vec3::ZERO } else { Vec3::Y }, |a| Vec3::from(a).normalize_or_zero()),
            laju: p.laju.unwrap_or(laju),
            sebar: p.sebar.unwrap_or(sebar),
            umur: p.umur.unwrap_or(umur).max(0.05),
            ukuran: p.ukuran.unwrap_or(ukuran),
            warna: heks(p.warna.as_deref().unwrap_or(warna)),
            luas: p.luas.map_or(Vec3::new(9.0, 4.5, 9.0), Vec3::from).max(Vec3::splat(0.05)),
            tempat,
        });
    }
    let mut kena_potong = vec![false; no];
    if let Some(p) = &ad.potong {
        let kena: Vec<usize> = if p.benda.is_empty() { (0..no_benda).collect() } else { p.benda.iter().flat_map(|n| cari_bagian(n)).collect() };
        let kecuali: Vec<usize> = p.kecuali.iter().flat_map(|n| cari_bagian(n)).collect();
        kena.iter().filter(|i| !kecuali.contains(i)).for_each(|i| kena_potong[*i] = true);
        let n = Vec3::from(p.arah).try_normalize().unwrap_or_else(|| gagal("section: direction must not be zero"));
        let c = p.titik.map_or(pusat_adegan, Vec3::from);
        for (f, b) in k_potong.iter_mut().enumerate() {
            let g = if p.kunci.is_empty() { 0.0 } else { kunci(&p.kunci, f as f32 / fps)[1] };
            *b = n.extend(n.dot(c) + g).to_array();
        }
    }
    // tembus pandang dan sorotan per bagian
    let ada_alfa = k.aktor.iter().any(|a| !a.b.tembus.is_empty() || a.b.bagian.values().any(|b| !b.tembus.is_empty()));
    let mut alfa = vec![1f32; if ada_alfa { frames * no } else { 0 }];
    let mut nyala = HashMap::new();
    for a in &k.aktor {
        let m = &k.models[a.model];
        for (j, p) in m.prims.iter().enumerate() {
            let i = a.obj0 + j;
            let bg: Vec<&Bagian> = a.b.bagian.iter().filter(|(n, _)| cocok(n, &m.nodes[p.node].nama)).map(|(_, b)| b).collect();
            for f in 0..frames {
                let t = f as f32 / fps;
                if ada_alfa {
                    let mut x = if a.b.tembus.is_empty() { 1.0 } else { kunci(&a.b.tembus, t)[1] };
                    bg.iter().filter(|b| !b.tembus.is_empty()).for_each(|b| x *= kunci(&b.tembus, t)[1]);
                    alfa[f * no + i] = x;
                }
                for b in bg.iter().filter(|b| !b.nyala.is_empty()) {
                    let c = b.warna_nyala.as_ref().map_or(Vec3::new(1.0, 0.35, 0.08), |c| heks(c));
                    nyala.insert(f * no + i, (c * kunci(&b.nyala, t)[1]).extend(1.0).to_array());
                }
            }
        }
    }
    for (f, w) in semua.iter().enumerate() {
        let t = f as f32 / fps;
        w.iter().for_each(|m| baris(&mut s.f_mat4, *m));
        if ada_lantai {
            baris(&mut s.f_mat4, Mat4::from_translation(Vec3::new(pusat_adegan.x, k.lantai.unwrap(), pusat_adegan.z)) * Mat4::from_scale(Vec3::splat(jari * 14.0)));
        }
        for a in &k.aktor {
            let ada = a.b.tampil.is_none_or(|w| t >= w[0] && t < w[1]);
            for p in &k.models[a.model].prims {
                let nama = &k.models[a.model].nodes[p.node].nama;
                let bg = a.b.bagian.iter().filter(|(n, _)| cocok(n, nama)).filter_map(|(_, b)| b.tampil).all(|w| t >= w[0] && t < w[1]);
                s.f_vis.push((ada && bg) as u8);
            }
        }
        if ada_lantai {
            s.f_vis.push(1);
        }
        for (mi, m) in s.meta.mats.iter().enumerate() {
            let o = (f * nm + mi) * 5;
            s.f_material[o..o + 3].copy_from_slice(&m.color);
            s.f_material[o + 3] = 1.0;
            s.f_material[o + 4] = m.opacity;
        }
        let (cam, fov, jarak, blur) = match (&kam_glb, ad.kamera.is_empty()) {
            (Some((o, (n, fov))), true) => {
                let a = k.aktor.iter().find(|a| a.obj0 == *o).unwrap();
                let w = k.akar(a, f) * k.models[a.model].dunia(&k.pose(a, f).0)[*n];
                let (_, r, p) = w.to_scale_rotation_translation();
                (Mat4::from_rotation_translation(r, p), *fov, 6.0, 0.0)
            }
            _ => {
                let (d, ke, fov, blur) = kamera(&k, f);
                (glam::camera::rh::view::look_at_mat4(d, ke, Vec3::Y).inverse(), fov, d.distance(ke), blur)
            }
        };
        s.f_focus.push(if blur > 0.01 { jarak } else { 0.0 });
        k.blur.push(blur);
        k.jarak.push(jarak);
        k.dekat.push(ad.kamera.iter().rposition(|x| x.t <= t).is_some_and(|j| ad.kamera[j].dekat || ad.kamera.get(j + 1).is_some_and(|x| x.dekat)));
        baris(&mut s.f_cam, cam);
        s.f_cam.extend_from_slice(&[fov, 1.0, 0.0, 1.0]); // fov, kuat environment, sweep, luar ruang
        // peta bayangan menutup daerah yang dilihat kamera; ukurannya bertingkat dan posisinya
        // dikunci ke kisi texel supaya tepi bayangan tidak bergetar
        let r = 1.5f32.powf(((jarak * (fov.to_radians() * 0.5).tan() * 3.0 + 1.0).ln() / 1.5f32.ln()).ceil());
        k.radius.push(r);
        let pusat = cam.transform_point3(Vec3::new(0.0, 0.0, -jarak));
        let q = Quat::from_rotation_arc(Vec3::Z, sn.arah);
        let kisi = 2.0 * r / super::SHADOW_KARTUN as f32 * 8.0;
        let l = q.inverse() * pusat;
        let pusat = q * Vec3::new((l.x / kisi).round() * kisi, (l.y / kisi).round() * kisi, l.z);
        let mut lampu = |arah: Vec3, kuat: f32| {
            let p = pusat + arah * 40.0;
            s.f_light.extend_from_slice(&[p.x, p.y, p.z, pusat.x, pusat.y, pusat.z, kuat * std::f32::consts::PI]);
        };
        lampu(sn.arah, sn.kuat * if nyata { 2.6 } else { 1.0 });
        lampu(Vec3::new(5.0, 3.0, 4.0).normalize(), sn.isi);
        for (l, i) in ad.lampu.iter().zip(&lampu_ikut) {
            let w = match (i, &l.ikut) {
                (Some((i, n)), Some(p)) => k.tempel(*i, *n, p, f),
                _ => Mat4::IDENTITY,
            };
            let p = w.transform_point3(l.pos.into());
            let ke = l.ke.map_or(p - Vec3::Y, |q| w.transform_point3(q.into()));
            let redup = if l.redup.is_empty() { 1.0 } else { kunci(&l.redup, t)[1] };
            s.f_light.extend_from_slice(&[p.x, p.y, p.z, ke.x, ke.y, ke.z, l.kuat * redup * std::f32::consts::PI]);
        }
        for (p, i) in &bawaan {
            let c = pusat_adegan;
            s.f_light.extend_from_slice(&[p.x, p.y, p.z, c.x, c.y, c.z, i * std::f32::consts::PI]);
        }
    }
    let jauh = k.jarak.iter().copied().fold(f32::MAX, f32::min);
    k.ukuran = (jari * 2.0).min(jauh * 0.9).max(1e-3);
    k.kabut = if nyata { (k.latar.unwrap_or(k.kabut.0), 0.0, 1.0) } else { k.kabut };
    k.label = label;
    k.emiter = emiter;
    k.sekitar = if studio { Vec3::splat(0.9) } else { (sn.sekitar + sn.matahari * sn.kuat * 0.55).min(Vec3::splat(1.0)) };
    k.kena_potong = kena_potong;
    k.potong = k_potong;
    k.warna_potong = ad.potong.as_ref().map_or([0.0; 3], |p| heks(&p.warna).to_array());
    k.alfa = alfa;
    k.nyala = nyala;
    s.kartun = Some(k);
    s
}
