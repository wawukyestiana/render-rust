// pemeriksa adegan: menghitung di CPU apa yang terlihat kamera pada banyak saat, lalu melaporkan
// tulisan yang bertabrakan, bagian berlabel yang tidak kelihatan, dan benda yang tidak sengaja terpotong.
// Aturannya sengaja pelit: lebih baik diam saat ragu daripada memberi peringatan palsu.
use super::{Caption, Scene, letak_label, paralel, perspective_wgpu, skala_teks, susun_label};
use glam::{Vec3, Vec4};

const SISI: f32 = 160.0; // sisi pendek gambar kecil untuk menghitung apa yang terlihat
const TITIK: usize = 60; // titik contoh per benda

pub struct Masalah {
    pub mulai: f32,
    pub selesai: f32,
    pub frame: usize,
    pub parah: bool,
    pub pesan: String,
}

struct Temuan {
    kunci: String,
    nilai: f32, // saat dengan nilai tertinggi yang ditulis di laporan
    lama: f32,  // harus bertahan selama ini (detik) supaya dilaporkan
    parah: bool,
    pesan: String,
}

type Kotak = [f32; 4]; // x0, y0, x1, y1 piksel

fn luas(k: &Kotak) -> f32 {
    (k[2] - k[0]).max(0.0) * (k[3] - k[1]).max(0.0)
}
// bagian kotak yang lebih kecil yang tertimpa
fn timpa(a: &Kotak, b: &Kotak) -> f32 {
    let i = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    luas(&i) / luas(a).min(luas(b)).max(1.0)
}
fn di_dalam(k: &Kotak, p: (f32, f32)) -> bool {
    p.0 > k[0] && p.0 < k[2] && p.1 > k[1] && p.1 < k[3]
}
fn dilewati(k: &Kotak, a: (f32, f32), b: (f32, f32)) -> bool {
    (0..=48).any(|i| {
        let u = i as f32 / 48.0;
        di_dalam(k, (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u))
    })
}

struct Geo {
    pos: Vec<Vec3>,
    idx: Vec<u32>,
    contoh: Vec<(u32, u32, u32)>, // segitiga yang titik tengahnya dipakai sebagai contoh
}

// gambar kecil: nomor benda + 1 dan kebalikan jarak tiap piksel
struct Layar {
    w: usize,
    h: usize,
    id: Vec<u32>,
    dekat: Vec<f32>,
    balik: Vec<bool>, // yang terlihat sisi dalam permukaannya
}
impl Layar {
    // sudut dalam ruang klip
    fn segitiga(&mut self, id: u32, t: [Vec4; 3]) {
        const MIN: f32 = 1e-3;
        let depan = t.iter().filter(|p| p.w > MIN).count();
        if depan == 0 {
            return;
        }
        if depan < 3 {
            // potong yang melewati belakang kamera
            let mut v: Vec<Vec4> = Vec::with_capacity(4);
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                if a.w > MIN {
                    v.push(a);
                }
                if (a.w > MIN) != (b.w > MIN) {
                    let u = (MIN * 1.01 - a.w) / (b.w - a.w);
                    v.push(a + (b - a) * u);
                }
            }
            for i in 1..v.len().saturating_sub(1) {
                self.isi(id, [v[0], v[i], v[i + 1]]);
            }
            return;
        }
        self.isi(id, t);
    }
    fn isi(&mut self, id: u32, t: [Vec4; 3]) {
        let (w, h) = (self.w as f32, self.h as f32);
        let p = t.map(|q| ((q.x / q.w * 0.5 + 0.5) * w, (0.5 - q.y / q.w * 0.5) * h, 1.0 / q.w));
        let (x0, x1) = (p[0].0.min(p[1].0).min(p[2].0), p[0].0.max(p[1].0).max(p[2].0));
        let (y0, y1) = (p[0].1.min(p[1].1).min(p[2].1), p[0].1.max(p[1].1).max(p[2].1));
        if !(x1 >= 0.0 && y1 >= 0.0 && x0 < w && y0 < h) {
            return;
        }
        let d = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if d.abs() < 1e-9 {
            return;
        }
        let (xa, xb) = ((x0 - 0.5).ceil().max(0.0) as usize, (x1 - 0.5).floor().min(w - 1.0));
        let (ya, yb) = ((y0 - 0.5).ceil().max(0.0) as usize, (y1 - 0.5).floor().min(h - 1.0));
        if xb < 0.0 || yb < 0.0 {
            return;
        }
        for y in ya..=yb as usize {
            for x in xa..=xb as usize {
                let (cx, cy) = (x as f32 + 0.5 - p[0].0, y as f32 + 0.5 - p[0].1);
                let b = (cx * (p[2].1 - p[0].1) - cy * (p[2].0 - p[0].0)) / d;
                let c = (cy * (p[1].0 - p[0].0) - cx * (p[1].1 - p[0].1)) / d;
                if b < 0.0 || c < 0.0 || b + c > 1.0 {
                    continue;
                }
                let z = p[0].2 + (p[1].2 - p[0].2) * b + (p[2].2 - p[0].2) * c;
                let i = y * self.w + x;
                if z > self.dekat[i] {
                    (self.dekat[i], self.id[i], self.balik[i]) = (z, id, d > 0.0);
                }
            }
        }
    }
    // piksel kecil di dalam kotak (koordinat kotak: gambar penuh)
    fn kotak(&self, k: &Kotak, skala: f32) -> impl Iterator<Item = u32> + '_ {
        let b = |v: f32, m: usize| ((v / skala).round().max(0.0) as usize).min(m);
        let (x0, y0, x1, y1) = (b(k[0], self.w), b(k[1], self.h), b(k[2], self.w), b(k[3], self.h));
        (y0..y1).flat_map(move |y| (x0..x1).map(move |x| self.id[y * self.w + x]))
    }
}

// nama benda terbanyak dalam daftar nomor; bagian kembar (Bolt_01, Bolt_02) dianggap satu
fn terbanyak(nama: &[String], id: impl Iterator<Item = u32>) -> Option<(String, usize)> {
    let mut n = vec![0usize; nama.len()];
    id.filter(|i| *i > 0).for_each(|i| n[i as usize - 1] += 1);
    n.iter().enumerate().max_by_key(|x| x.1).filter(|x| *x.1 > 0).map(|(i, k)| (nama[i].clone(), *k))
}

pub fn periksa(sc: &Scene, a: usize, b: usize, w: u32, h: u32, post: bool) -> Vec<Masalah> {
    let Some(k) = &sc.kartun else { return vec![] };
    let (m, no) = (&sc.meta, sc.meta.objs.len());
    let (fps, b) = (m.fps, b.min(m.frames));
    let lantai = m.objs.iter().position(|o| m.mats[o.mat].role == "lantai");
    let nama: Vec<String> = (0..no).map(|i| k.nama_obj(i)).collect();
    let aktor: Vec<usize> = (0..no).map(|i| k.aktor_obj(i)).collect();

    let geos: Vec<Geo> = paralel(m.geos.len(), |g| {
        let (p, _, _, _, idx) = sc.raw_geo(g);
        let pos: Vec<Vec3> = p.chunks_exact(3).map(Vec3::from_slice).collect();
        // contoh tersebar rata menurut luas permukaan
        let mut jumlah = 0.0;
        let kum: Vec<f32> = idx
            .chunks_exact(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|j| pos[t[j] as usize]);
                jumlah += (b - a).cross(c - a).length();
                jumlah
            })
            .collect();
        let contoh = (0..TITIK.min(kum.len()))
            .map(|i| {
                let t = kum.partition_point(|v| *v < jumlah * (i as f32 + 0.5) / TITIK as f32).min(kum.len() - 1) * 3;
                (idx[t], idx[t + 1], idx[t + 2])
            })
            .collect();
        Geo { pos, idx, contoh }
    });
    // warna rata-rata tiap bahan (linier), untuk menilai tulisan putih di atas benda terang
    let terang_bahan: Vec<f32> = m
        .mats
        .iter()
        .map(|x| {
            let mut c = Vec3::from(x.color);
            if let Some(p) = (x.map >= 0).then(|| k.gambar[x.map as usize].0.last().unwrap().get_pixel(0, 0).0) {
                c *= Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32).map(|v| (v / 255.0).powf(2.2));
            }
            c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
        })
        .collect();

    let daftar = susun_label(sc, w, h);
    let ukuran: Vec<(f32, f32, bool)> = daftar.iter().map(|(c, r)| (c.w as f32, c.h as f32, *r)).collect();
    let s = skala_teks(w, h);
    let latar_terang = k.latar.is_some_and(|c| c.iter().sum::<f32>() > 0.9);
    // letak halaman caption tidak tergantung ukuran gambar, jadi dihitung pada gambar kecil
    let kecil = (w.min(h) / 160).max(1);
    let halaman: Vec<Kotak> = k.takarir.as_ref().map_or(vec![], |b| {
        paralel(b.halaman.len(), |i| {
            let v = b.gambar(i, w / kecil, h / kecil);
            let q = v.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, g| {
                let p = 0.22 * (g.h as f32); // bayangan di sekeliling huruf tidak dihitung
                [a[0].min(g.x0 + p), a[1].min(g.y0 + p), a[2].max(g.x0 + g.w as f32 - p), a[3].max(g.y0 + g.h as f32 - p)]
            });
            q.map(|v| v * kecil as f32)
        })
    });
    let judul: Vec<(Caption, Kotak)> = if !post { vec![] } else {
        sc.teks.label.iter().map(|(n, j, a, b)| {
            let c = Caption::new(n, j, *a, *b, w, h);
            let mut q = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for (i, p) in c.rgba.iter().enumerate().filter(|(_, p)| p[0] > 0.4) {
                let (x, y) = ((c.x0 + (i % c.w) as i32) as f32, (c.y0 + (i / c.w) as i32) as f32);
                q = [q[0].min(x), q[1].min(y), q[2].max(x), q[3].max(y)];
                let _ = p;
            }
            (c, q)
        }).collect()
    };

    let satu = b - a <= 2;
    let langkah = if satu { 1 } else { (((b - a) as f32 / fps / 180.0).max(0.25) * fps).round().max(1.0) as usize };
    let saat: Vec<usize> = if satu { vec![a] } else { (a..b).step_by(langkah).collect() };
    let skala = w.min(h) as f32 / SISI;
    let (lw, lh) = ((w as f32 / skala).round() as usize, (h as f32 / skala).round() as usize);

    let hasil: Vec<Vec<Temuan>> = paralel(saat.len(), |n| {
        let f = saat[n];
        let t = f as f32 / fps;
        let mut v: Vec<Temuan> = vec![];
        let mut lapor = |kunci: String, nilai: f32, lama: f32, parah: bool, pesan: String| v.push(Temuan { kunci, nilai, lama, parah, pesan });
        let kam = sc.mat4_at(&sc.f_cam, f * 16);
        let vp = perspective_wgpu(sc.f_cam[f * 16 + 12].to_radians(), w as f32 / h as f32, 0.01, 900.0) * kam.inverse();
        let (tulang, _, _) = k.frame(f, 0.0);
        let potong = Vec4::from(k.potong[f]);

        let tampil: Vec<bool> = (0..no).map(|i| sc.f_vis[f * no + i] > 0 && k.alfa_di(f * no + i) > 0.05).collect();
        // titik dunia tiap benda
        let dunia: Vec<Vec<Vec3>> = (0..no)
            .map(|i| {
                if !tampil[i] {
                    return vec![];
                }
                let (g, mo) = (&geos[m.objs[i].geo], sc.mat4_at(&sc.f_mat4, (f * no + i) * 12));
                match k.obj_anim.get(&i) {
                    Some(o) => {
                        let dasar = k.geo_anim[&o.geo].vert_base as usize;
                        g.pos.iter().enumerate().map(|(j, p)| {
                            let s = &k.skin_v[dasar + j];
                            let q = (0..4).fold(Vec4::ZERO, |q, c| {
                                let b = f32::from_bits(s[4 + c]);
                                if b > 0.0 { q + tulang[o.joint_base + s[c] as usize] * p.extend(1.0) * b } else { q }
                            });
                            mo.transform_point3(q.truncate())
                        }).collect()
                    }
                    None => g.pos.iter().map(|p| mo.transform_point3(*p)).collect(),
                }
            })
            .collect();
        let dibuang = |i: usize, p: Vec3| k.kena_potong[i] && potong.truncate().dot(p) > potong.w;

        let mut l = Layar { w: lw, h: lh, id: vec![0; lw * lh], dekat: vec![0.0; lw * lh], balik: vec![false; lw * lh] };
        // letak di layar (-1..1) dan kotak dunia tiap benda; None = sebagian di belakang kamera
        let mut di_layar: Vec<Option<[f32; 4]>> = vec![None; no];
        let mut kotak_dunia = vec![(Vec3::MAX, Vec3::MIN); no];
        for i in 0..no {
            if dunia[i].is_empty() {
                continue;
            }
            let klip: Vec<Vec4> = dunia[i].iter().map(|p| vp * p.extend(1.0)).collect();
            let mut q = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for (p, d) in klip.iter().zip(&dunia[i]) {
                kotak_dunia[i] = (kotak_dunia[i].0.min(*d), kotak_dunia[i].1.max(*d));
                if p.w > 1e-3 {
                    let (x, y) = (p.x / p.w, p.y / p.w);
                    q = [q[0].min(x), q[1].min(y), q[2].max(x), q[3].max(y)];
                }
            }
            if klip.iter().all(|p| p.w > 1e-3) {
                di_layar[i] = Some(q);
            }
            // yang tembus pandang tidak menutupi apa pun
            let mt = &m.mats[m.objs[i].mat];
            if k.alfa_di(f * no + i) * mt.opacity < 0.65 || mt.kaca > 0.3 {
                continue;
            }
            for t in geos[m.objs[i].geo].idx.chunks_exact(3) {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                if k.kena_potong[i] && dibuang(i, (dunia[i][a] + dunia[i][b] + dunia[i][c]) / 3.0) {
                    continue;
                }
                l.segitiga(i as u32 + 1, [klip[a], klip[b], klip[c]]);
            }
        }
        // benda datar di dasar adegan (jalan, meja, garis) diperlakukan sebagai lantai
        let bawah = kotak_dunia.iter().map(|q| q.0.y).fold(f32::MAX, f32::min);
        let atas = kotak_dunia.iter().map(|q| q.1.y).fold(f32::MIN, f32::max);
        let alas: Vec<bool> = (0..no)
            .map(|i| {
                let u = kotak_dunia[i].1 - kotak_dunia[i].0;
                Some(i) == lantai || (!dunia[i].is_empty() && u.y < 0.05 * u.x.max(u.z) && kotak_dunia[i].1.y < bawah + (atas - bawah) * 0.12)
            })
            .collect();
        let isi = |id: &u32| *id > 0 && !alas[*id as usize - 1];

        // ---- tulisan
        let letak = letak_label(sc, &ukuran, f, w, h);
        let pad = 12.0 * s;
        let tulisan: Vec<(usize, Kotak)> = letak
            .iter()
            .filter(|d| d.op > 0.75)
            .map(|d| {
                let (tw, th, _) = ukuran[d.i];
                (d.i, [d.x0 + pad, d.y0 + pad, d.x0 + tw - pad, d.y0 + th - pad])
            })
            .collect();
        let sebut = |i: usize| format!("label \"{}\"", k.label[i].teks);
        let cap = k.takarir.as_ref().and_then(|b| b.halaman_di(t + 1e-4)).map(|i| halaman[i]);
        let jd: Vec<&Kotak> = judul.iter().filter(|(c, _)| t > c.start + 0.3 && t < c.end - 0.2).map(|x| &x.1).collect();
        let layar = |q: &Kotak| q[0] >= -2.0 && q[1] >= -2.0 && q[2] <= w as f32 + 2.0 && q[3] <= h as f32 + 2.0;
        if let Some(q) = &cap {
            if !layar(q) {
                lapor("cap-luar".into(), 1.0, 0.3, true, "the captions run outside the picture. Change captions \"y\" or \"size\"".into());
            }
        }
        for q in &jd {
            if !layar(q) {
                lapor("judul-luar".into(), 1.0, 0.3, true, "the chapter title is wider than the picture. Shorten it".into());
            }
            if cap.is_some_and(|c| timpa(q, &c) > 0.05) {
                lapor("judul-cap".into(), 1.0, 0.3, true, "the chapter title and the captions overlap. Move captions with \"y\"".into());
            }
        }
        for (n, (i, q)) in tulisan.iter().enumerate() {
            if !layar(q) {
                lapor(format!("luar{i}"), 1.0, 0.3, true, format!("{} does not fit in the picture. Shorten its text", sebut(*i)));
            }
            for (j, r) in &tulisan[n + 1..] {
                let x = timpa(q, r);
                if x > 0.05 {
                    lapor(format!("tl{i}-{j}"), x, 0.3, true, format!("{} and {} overlap. Move one with \"offset\" or show them one after the other", sebut(*i), sebut(*j)));
                }
            }
            if let Some(x) = cap.map(|c| timpa(q, &c)).filter(|x| *x > 0.05) {
                lapor(format!("tc{i}"), x, 0.3, true, format!("{} and the captions overlap. Move the label with \"offset\" or the captions with \"y\"", sebut(*i)));
            }
            if let Some(x) = jd.iter().map(|c| timpa(q, c)).find(|x| *x > 0.05) {
                lapor(format!("tj{i}"), x, 0.3, true, format!("{} and the chapter title overlap. Move the label with \"offset\"", sebut(*i)));
            }
            for d in letak.iter().filter(|d| d.i != *i && d.op > 0.75) {
                let r = [q[0] + 4.0 * s, q[1] + 4.0 * s, q[2] - 4.0 * s, q[3] - 4.0 * s];
                if dilewati(&r, d.titik, d.siku) {
                    lapor(format!("garis{}-{i}", d.i), 1.0, 0.6, false, format!("the line of {} runs through the text of {}", sebut(d.i), sebut(*i)));
                }
            }
            // tulisan di atas benda: susah dibaca kalau hanya sebagian, atau kalau sama terangnya
            let id: Vec<u32> = l.kotak(q, skala).collect();
            let semua = id.len().max(1) as f32;
            let kena = id.iter().filter(|x| isi(x)).count() as f32 / semua;
            let samar = id.iter().filter(|x| isi(x)).filter(|x| {
                let c = terang_bahan[m.objs[**x as usize - 1].mat];
                if latar_terang { c < 0.05 } else { c > 0.45 }
            });
            let samar = samar.count() as f32 / semua;
            if let Some((n, _)) = terbanyak(&nama, id.iter().copied().filter(isi)) {
                if samar > 0.3 {
                    lapor(format!("baca{i}"), samar, 0.6, true, format!("{} is hard to read on top of {n}, which has about the same brightness. Move it with \"offset\"", sebut(*i)));
                } else if k.nyata && kena > 0.2 && kena < 0.85 {
                    lapor(format!("baca{i}"), kena, 0.6, true, format!("{} lies partly over {n} ({:.0}% of the text). Move it with \"offset\"", sebut(*i), kena * 100.0));
                }
            }
        }

        // ---- bagian yang sedang ditunjuk label
        for d in letak.iter().filter(|d| d.op > 0.9) {
            let lb = &k.label[d.i];
            let nm = sebut(d.i);
            if d.titik.0 < 0.0 || d.titik.1 < 0.0 || d.titik.0 > w as f32 || d.titik.1 > h as f32 {
                lapor(format!("tunjuk{}", d.i), 1.0, 0.7, true, format!("{nm} points at \"{}\", which is outside the picture. Move the camera or change when the label shows", lb.ke));
                continue;
            }
            let (mut ada, mut lihat, mut ketutup) = (0, 0, vec![]);
            let mut di_cap = 0;
            for &i in lb.bagian.iter().filter(|i| tampil[**i]) {
                for &(a, b, c) in &geos[m.objs[i].geo].contoh {
                    let p = (dunia[i][a as usize] + dunia[i][b as usize] + dunia[i][c as usize]) / 3.0;
                    let q = vp * p.extend(1.0);
                    if q.w < 1e-3 || dibuang(i, p) {
                        continue;
                    }
                    let (x, y) = ((q.x / q.w * 0.5 + 0.5) * lw as f32, (0.5 - q.y / q.w * 0.5) * lh as f32);
                    if x < 0.0 || y < 0.0 || x >= lw as f32 || y >= lh as f32 {
                        continue;
                    }
                    ada += 1;
                    let (x, y) = (x as usize, y as usize);
                    // longgar satu piksel ke segala arah, supaya bagian kecil dan tepi tidak salah hitung
                    let kelihatan = (y.saturating_sub(1)..=(y + 1).min(lh - 1)).any(|y| {
                        (x.saturating_sub(1)..=(x + 1).min(lw - 1)).any(|x| {
                            let j = y * lw + x;
                            1.0 / q.w >= l.dekat[j] * 0.97 || lb.bagian.contains(&(l.id[j] as usize).wrapping_sub(1))
                        })
                    });
                    if kelihatan {
                        lihat += 1;
                        di_cap += cap.is_some_and(|c| di_dalam(&c, ((x as f32 + 0.5) * skala, (y as f32 + 0.5) * skala))) as usize;
                    } else {
                        ketutup.push(l.id[y * lw + x]);
                    }
                }
            }
            // sebagian kecil boleh kelihatan (misalnya ujung poros), asal titik labelnya sendiri tidak tertutup benda lain
            let tengah = l.id[((d.titik.1 / skala) as usize).min(lh - 1) * lw + ((d.titik.0 / skala) as usize).min(lw - 1)] as usize;
            let titik_tertutup = tengah > 0 && !lb.bagian.contains(&(tengah - 1)) && {
                let q = vp * lb.titik[f].extend(1.0);
                1.0 / q.w < l.dekat[((d.titik.1 / skala) as usize).min(lh - 1) * lw + ((d.titik.0 / skala) as usize).min(lw - 1)] * 0.97
            };
            if ada >= 8 && (lihat as f32) < ada as f32 * if titik_tertutup { 0.2 } else { 0.05 } {
                let oleh = terbanyak(&nama, ketutup.into_iter()).map_or(String::new(), |n| format!(" behind {}", n.0));
                lapor(format!("tutup{}", d.i), 1.0, 0.7, true, format!("{nm} points at \"{}\", which is hidden{oleh}. Turn the camera, or make the cover see-through with \"opacity\"", lb.ke));
            } else if lihat >= 6 && di_cap as f32 > lihat as f32 * 0.6 {
                lapor(format!("capt{}", d.i), 1.0, 0.7, true, format!("the captions cover \"{}\" while {nm} is talking about it. Raise the subject or move captions \"y\"", lb.ke));
            }
        }

        // ---- bingkai
        let penuh = (lw * lh) as f32;
        if l.id.iter().filter(|x| isi(x)).count() as f32 / penuh < 0.0015 {
            lapor("kosong".into(), 1.0, 1.0, false, "nothing but floor and background is in the picture".into());
        }
        let batas = 1.0 / (0.04 * k.jarak[f]);
        let di_dalam_benda = |i: usize| k.nyata && l.balik[i] && l.id[i] > 0 && Some(l.id[i] as usize - 1) != lantai;
        let rapat: Vec<u32> = (0..l.id.len()).filter(|i| l.dekat[*i] > batas || di_dalam_benda(*i)).map(|i| l.id[i]).collect();
        if rapat.len() as f32 > penuh * 0.5 {
            let n = terbanyak(&nama, rapat.into_iter()).unwrap().0;
            lapor("rapat".into(), 1.0, 0.3, true, format!("the camera is inside {n} or almost touching it"));
        }
        if k.dekat[f] {
            return v;
        }
        for (n, puncak, badan) in k.kepala(f) {
            let ke = |p: Vec3| {
                let q = vp * p.extend(1.0);
                (q.w > 1e-3).then(|| (q.x / q.w, q.y / q.w))
            };
            if let (Some(p), Some(q)) = (ke(puncak), ke(badan)) {
                if q.0.abs() < 0.9 && q.1.abs() < 0.95 && p.0.abs() < 1.0 && p.1 > 1.03 {
                    lapor(format!("kepala{n}"), p.1, 0.7, true, format!("the head of {n} is cut off at the top. Aim the camera higher or move it back"));
                }
            }
        }
        // benda terpotong sedikit di tepi padahal kamera diam dan memperlihatkan hampir semuanya.
        // Terpotong banyak, atau kamera sedang mendekat = memang zoom
        if !k.nyata {
            return v;
        }
        let besar = |f: usize| k.jarak[f] * (sc.f_cam[f * 16 + 12].to_radians() * 0.5).tan();
        let d = (fps * 0.5) as usize;
        let (sblm, ssdh) = (besar(f.saturating_sub(d)), besar((f + d).min(m.frames - 1)));
        if (sblm / ssdh - 1.0).abs() > 0.1 {
            return v;
        }
        let sasaran = kam.transform_point3(Vec3::new(0.0, 0.0, -k.jarak[f]));
        for ak in 0..=aktor.iter().copied().max().unwrap_or(0) {
            let bg: Vec<usize> = (0..no).filter(|i| aktor[*i] == ak && Some(*i) != lantai && !alas[*i] && !dunia[*i].is_empty()).collect();
            // hanya benda yang sedang dituju kamera; rumah atau pohon di sekitarnya memang boleh terpotong
            let (lo, hi) = bg.iter().fold((Vec3::MAX, Vec3::MIN), |a, i| (a.0.min(kotak_dunia[*i].0), a.1.max(kotak_dunia[*i].1)));
            let lega = (hi - lo) * 0.05;
            if sasaran.cmplt(lo - lega).any() || sasaran.cmpgt(hi + lega).any() {
                continue;
            }
            if bg.is_empty() || bg.iter().any(|i| di_layar[*i].is_none()) {
                continue;
            }
            let q = bg.iter().map(|i| di_layar[*i].unwrap()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
            let lebih = [-1.0 - q[0], -1.0 - q[1], q[2] - 1.0, q[3] - 1.0].map(|x| x.max(0.0));
            let (lx, ly) = ((lebih[0] + lebih[2]) / (q[2] - q[0]).max(1e-6), (lebih[1] + lebih[3]) / (q[3] - q[1]).max(1e-6));
            if lx.max(ly) < 0.03 || lx.max(ly) > 0.25 {
                continue;
            }
            let (sisi, sisi_nama) = (0..4).map(|j| (j, ["left", "bottom", "right", "top"][j])).max_by(|a, b| lebih[a.0].total_cmp(&lebih[b.0])).unwrap();
            let luar = |i: &&usize| {
                let r = di_layar[**i].unwrap();
                [-1.0 - r[0], -1.0 - r[1], r[2] - 1.0, r[3] - 1.0][sisi]
            };
            let b = bg.iter().max_by(|a, b| luar(a).total_cmp(&luar(b))).unwrap();
            lapor(format!("tepi{ak}-{sisi}"), lx.max(ly), 1.2, false, format!("{} is cut off at the {sisi_nama} edge ({:.0}% of the subject) while the camera shows nearly all of it. If that is intended, set \"closeup\": true on the camera key", nama[*b], lx.max(ly) * 100.0));
        }
        v
    });

    // gabungkan masalah yang sama menjadi satu rentang waktu
    let mut kelompok: Vec<(String, Vec<(usize, &Temuan)>)> = Vec::new();
    for (n, v) in hasil.iter().enumerate() {
        for x in v {
            match kelompok.iter_mut().rev().find(|g| g.0 == x.kunci && n - g.1.last().unwrap().0 <= 3) {
                Some(g) => g.1.push((n, x)),
                None => kelompok.push((x.kunci.clone(), vec![(n, x)])),
            }
        }
    }
    let dt = langkah as f32 / fps;
    let mut out: Vec<Masalah> = kelompok
        .iter()
        .filter(|(_, g)| satu || (g.last().unwrap().0 - g[0].0) as f32 * dt + dt >= g[0].1.lama + dt * 0.5)
        .map(|(_, g)| {
            let p = g.iter().max_by(|a, b| a.1.nilai.total_cmp(&b.1.nilai).then((g.len() / 2).abs_diff(b.0 - g[0].0).cmp(&(g.len() / 2).abs_diff(a.0 - g[0].0)))).unwrap();
            Masalah {
                mulai: saat[g[0].0] as f32 / fps,
                selesai: saat[g.last().unwrap().0] as f32 / fps,
                frame: saat[p.0],
                parah: p.1.parah,
                pesan: p.1.pesan.clone(),
            }
        })
        .collect();
    // label yang terlalu singkat untuk dibaca
    if !satu {
        for x in &k.label {
            let (mulai, selesai) = (x.mulai.max(a as f32 / fps), x.selesai.min(b as f32 / fps));
            let (lama, huruf) = (selesai - mulai - 0.5, x.teks.chars().count() + x.sub.chars().count());
            if lama > -0.5 && lama < huruf as f32 / 30.0 && x.mulai >= a as f32 / fps && x.selesai <= b as f32 / fps {
                out.push(Masalah {
                    mulai,
                    selesai,
                    frame: ((mulai + selesai) * 0.5 * fps) as usize,
                    parah: false,
                    pesan: format!("label \"{}\" shows for only {:.1} s, too short to read {huruf} characters", x.teks, selesai - mulai),
                });
            }
        }
    }
    out.sort_by(|a, b| b.parah.cmp(&a.parah).then(a.mulai.total_cmp(&b.mulai)));
    out
}

pub fn laporkan(v: &[Masalah], a: usize, b: usize, fps: f32, (w, h): (u32, u32), lama: f32) {
    let apa = if b - a <= 2 { format!("frame {a} at {w}x{h}") } else { format!("{:.1} s of video at {w}x{h}", (b - a) as f32 / fps) };
    if v.is_empty() {
        println!("check: no layout problems found in {apa} ({lama:.1}s)");
        return;
    }
    let parah = v.iter().filter(|x| x.parah).count();
    println!("check: {parah} problem(s), {} note(s) in {apa} ({lama:.1}s)", v.len() - parah);
    for x in v.iter().take(20) {
        let jenis = if x.parah { "PROBLEM" } else { "NOTE" };
        let kapan = if b - a <= 2 { String::new() } else { format!(" {:.1}-{:.1}s (frame {})", x.mulai, x.selesai, x.frame) };
        println!("  {jenis}{kapan}: {}", x.pesan);
    }
    if v.len() > 20 {
        println!("  ... and {} more", v.len() - 20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segitiga_dekat_menang_dan_potongan_belakang_aman() {
        let mut l = Layar { w: 20, h: 20, id: vec![0; 400], dekat: vec![0.0; 400], balik: vec![false; 400] };
        let s = |x: f32, y: f32, w: f32| Vec4::new(x * w, y * w, 0.0, w);
        l.segitiga(1, [s(-3.0, -3.0, 5.0), s(3.0, -3.0, 5.0), s(0.0, 5.0, 5.0)]);
        assert!(l.id.iter().all(|i| *i == 1));
        l.segitiga(2, [s(-0.5, -0.5, 2.0), s(0.5, -0.5, 2.0), s(0.0, 0.5, 2.0)]);
        l.segitiga(3, [s(-0.5, -0.5, 9.0), s(0.5, -0.5, 9.0), s(0.0, 0.5, 9.0)]);
        assert_eq!(l.id[10 * 20 + 10], 2);
        assert!(!l.id.contains(&3));
        l.segitiga(4, [Vec4::new(0.0, 0.0, 0.0, -1.0), Vec4::new(1.0, 0.0, 0.0, -1.0), Vec4::new(0.0, 1.0, 0.0, -2.0)]);
        assert!(!l.id.contains(&4));
    }
    #[test]
    fn kotak_bertumpuk() {
        assert_eq!(timpa(&[0.0, 0.0, 10.0, 10.0], &[20.0, 0.0, 30.0, 10.0]), 0.0);
        assert_eq!(timpa(&[0.0, 0.0, 10.0, 10.0], &[5.0, 0.0, 100.0, 100.0]), 0.5);
        assert!(dilewati(&[4.0, 4.0, 6.0, 6.0], (0.0, 0.0), (10.0, 10.0)));
        assert!(!dilewati(&[4.0, 4.0, 6.0, 6.0], (0.0, 0.0), (10.0, 0.0)));
    }
}

