// caption per kata: baca waktu kata (beats.json, Whisper, ...), bagi jadi halaman, gambar kata aktif berwarna
use super::{draw_text, gagal, gauss_blur};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Takarir {
    #[serde(default, alias = "file")]
    berkas: Option<String>,
    #[serde(default, alias = "words")]
    kata: Option<Value>, // [["kata", mulai, selesai], ...] langsung di adegan
    #[serde(default)]
    y: Option<f32>, // tengah tulisan; satuan: piksel saat sisi pendek gambar 1080
    #[serde(default, alias = "size")]
    ukuran: Option<f32>,
    #[serde(default, alias = "color")]
    warna: Option<String>,
    #[serde(default, alias = "highlight")]
    sorot: Option<String>,
    #[serde(default, alias = "max_words")]
    maks: Option<usize>,
    #[serde(default, alias = "uppercase")]
    kapital: Option<bool>,
    #[serde(default, alias = "offset")]
    geser: f32, // detik
    #[serde(default, alias = "font")]
    huruf: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kata {
    pub teks: String,
    pub mulai: f32,
    pub selesai: f32,
    bagian: usize, // kalimat asalnya; halaman tidak melewati batas kalimat
}
pub struct Halaman {
    pub mulai: f32,
    pub selesai: f32,
    pub kata: Vec<Kata>,
}
pub struct Baris {
    pub halaman: Vec<Halaman>,
    pub y: Option<f32>,
    ukuran: f32,
    warna: [f32; 3],
    sorot: [f32; 3],
    huruf: Vec<u8>,
}

// ---------------------------------------------------------------- membaca waktu kata

const MULAI: [&str; 9] = ["start", "mulai", "begin", "from", "t", "time", "start_time", "startTime", "t0"];
const SELESAI: [&str; 8] = ["end", "selesai", "stop", "to", "end_time", "endTime", "t1", "finish"];
const LAMA: [&str; 4] = ["duration", "dur", "durasi", "lama"];
const TEKS: [&str; 8] = ["word", "kata", "text", "teks", "caption", "w", "punctuated_word", "content"];
const ISI: [&str; 13] = ["words", "kata", "beats", "segments", "segmen", "captions", "word_segments", "items", "lines", "scenes", "chunks", "data", "result"];

fn angka(v: &Value) -> Option<f32> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).map(|x| x as f32)
}
// nilai waktu dalam detik; kunci berakhiran _ms / Ms dibagi 1000
fn waktu(o: &serde_json::Map<String, Value>, nama: &[&str]) -> Option<f32> {
    nama.iter().find_map(|n| {
        let ms = |k: String| o.get(&k).and_then(angka).map(|x| x / 1000.0);
        o.get(*n).and_then(angka).or_else(|| ms(format!("{n}_ms"))).or_else(|| ms(format!("{n}Ms")))
    })
}

fn kumpul(v: &Value, bagian: &mut usize, out: &mut Vec<Kata>) {
    match v {
        Value::Array(a) => {
            // ["kata", mulai, selesai]
            if let (Some(Value::String(t)), Some(m)) = (a.first(), a.get(1).and_then(Value::as_f64)) {
                let s = a.get(2).and_then(angka).unwrap_or(f32::NAN);
                out.push(Kata { teks: t.trim().into(), mulai: m as f32, selesai: s, bagian: *bagian });
                return;
            }
            a.iter().for_each(|x| kumpul(x, bagian, out));
        }
        Value::Object(o) => {
            // satu file bisa memuat kalimat dan kata sekaligus; pakai daftar yang waktunya per kata
            let mut pilih: Option<(usize, Vec<Kata>)> = None;
            for k in ISI {
                if let Some(x @ (Value::Array(_) | Value::Object(_))) = o.get(k) {
                    let mut v = Vec::new();
                    *bagian += 1;
                    kumpul(x, bagian, &mut v);
                    *bagian += 1;
                    let tepat = v.iter().filter(|k| !k.teks.contains(char::is_whitespace)).count();
                    if !v.is_empty() && pilih.as_ref().is_none_or(|p| tepat > p.0) {
                        pilih = Some((tepat, v));
                    }
                }
            }
            if let Some((_, v)) = pilih {
                out.extend(v);
                return;
            }
            let teks = TEKS.iter().find_map(|k| o.get(*k)?.as_str()).map(str::to_owned).or_else(|| {
                // kata tanpa waktu sendiri: {"words": ["satu", "dua"], "start": 0, "end": 1}
                let a = ISI.iter().find_map(|k| o.get(*k)?.as_array())?;
                Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
            });
            let rentang = o.get("timestamp").and_then(Value::as_array);
            let di = |i: usize| rentang.and_then(|r| angka(r.get(i)?));
            let (Some(teks), Some(m)) = (teks, waktu(o, &MULAI).or(di(0))) else { return };
            let s = waktu(o, &SELESAI).or(di(1)).or_else(|| Some(m + waktu(o, &LAMA)?)).unwrap_or(f32::NAN);
            let kalimat = teks.split_whitespace().count() > 1;
            *bagian += kalimat as usize;
            out.push(Kata { teks: teks.trim().into(), mulai: m, selesai: s, bagian: *bagian });
            *bagian += kalimat as usize;
        }
        _ => {}
    }
}

fn baca(v: &Value, durasi: f32) -> Vec<Kata> {
    let mut mentah: Vec<Kata> = Vec::new();
    kumpul(v, &mut 0, &mut mentah);
    mentah.retain(|k| !k.teks.is_empty());
    mentah.sort_by(|a, b| a.mulai.total_cmp(&b.mulai));
    // milidetik tanpa keterangan: angkanya jauh melewati panjang video
    if mentah.last().is_some_and(|k| k.mulai > 1000.0 && k.mulai > durasi * 20.0) {
        for k in &mut mentah {
            (k.mulai, k.selesai) = (k.mulai / 1000.0, k.selesai / 1000.0);
        }
    }
    if mentah.iter().any(|k| k.teks.contains(char::is_whitespace)) {
        println!("WARNING: captions have times per sentence, not per word; the word times are estimated");
    }
    let mut kata = Vec::new();
    for i in 0..mentah.len() {
        let k = &mentah[i];
        let lanjut = mentah.get(i + 1).map_or(f32::MAX, |n| n.mulai);
        let panjang = k.teks.split_whitespace().count() as f32;
        let selesai = if k.selesai.is_nan() { lanjut.min(k.mulai + 0.6 * panjang) } else { k.selesai }.max(k.mulai);
        // kalimat tanpa waktu per kata dibagi menurut panjang hurufnya
        let total: f32 = k.teks.split_whitespace().map(|w| w.chars().count() as f32 + 1.0).sum();
        let mut m = k.mulai;
        for w in k.teks.split_whitespace() {
            let s = m + (selesai - k.mulai) * (w.chars().count() as f32 + 1.0) / total;
            kata.push(Kata { teks: w.into(), mulai: m, selesai: s, bagian: k.bagian });
            m = s;
        }
    }
    kata
}

fn bagi(kata: Vec<Kata>, maks: usize) -> Vec<Halaman> {
    let mut v: Vec<Halaman> = Vec::new();
    for k in kata {
        let baru = v.last().is_none_or(|h| {
            let a = h.kata.last().unwrap();
            h.kata.len() >= maks || a.bagian != k.bagian || k.mulai - a.selesai > 0.6 || a.teks.ends_with(['.', '!', '?', ':', ';', '…'])
                || (a.teks.ends_with(',') && h.kata.len() * 2 >= maks)
        });
        if baru {
            v.push(Halaman { mulai: k.mulai, selesai: 0.0, kata: vec![] });
        }
        v.last_mut().unwrap().kata.push(k);
    }
    for i in 0..v.len() {
        let lanjut = v.get(i + 1).map_or(f32::MAX, |n| n.mulai);
        v[i].selesai = (v[i].kata.last().unwrap().selesai + 0.35).min(lanjut);
    }
    v
}

fn heks(s: &str) -> [f32; 3] {
    let h = s.trim_start_matches('#');
    match u32::from_str_radix(h, 16) {
        Ok(v) if h.len() == 6 => [16, 8, 0].map(|b| (v >> b & 255) as f32 / 255.0),
        _ => gagal(&format!("bad color \"{s}\"; write it like \"#facc15\"")),
    }
}

impl Takarir {
    pub fn siapkan(&self, folder: &Path, durasi: f32) -> Baris {
        let v = match (&self.berkas, &self.kata) {
            (Some(b), None) => {
                let p = folder.join(b);
                let s = std::fs::read_to_string(&p).unwrap_or_else(|e| gagal(&format!("cannot read captions {}: {e}", p.display())));
                serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| gagal(&format!("invalid {}: {e}", p.display())))
            }
            (None, Some(k)) => k.clone(),
            _ => gagal("captions needs either \"file\" or \"words\""),
        };
        let mut kata = baca(&v, durasi);
        if kata.is_empty() {
            gagal("no timed words found in captions; expected for example [{\"word\": \"HELLO\", \"start\": 0.2, \"end\": 0.5}, ...], {\"segments\": [{\"words\": [...]}]} or [[\"HELLO\", 0.2, 0.5], ...], in seconds");
        }
        for k in &mut kata {
            (k.mulai, k.selesai) = (k.mulai + self.geser, k.selesai + self.geser);
            if self.kapital.unwrap_or(true) {
                k.teks = k.teks.to_uppercase();
            }
        }
        let akhir = kata.last().unwrap().selesai;
        let n = kata.len();
        let halaman = bagi(kata, self.maks.unwrap_or(4).max(1));
        println!("captions: {n} words in {} groups, {:.2}s to {akhir:.2}s", halaman.len(), halaman[0].mulai);
        if akhir > durasi + 0.05 {
            println!("WARNING: captions end at {akhir:.2}s but the scene lasts {durasi:.2}s; the rest is cut off");
        }
        let huruf = match &self.huruf {
            Some(f) => {
                let p = folder.join(f);
                let b = std::fs::read(&p).unwrap_or_else(|e| gagal(&format!("cannot read font {}: {e}", p.display())));
                if FontRef::try_from_slice(&b).is_err() {
                    gagal(&format!("{} is not a TTF or OTF font", p.display()));
                }
                b
            }
            None => include_bytes!("../assets/BarlowCondensed-SemiBold.ttf").to_vec(),
        };
        Baris {
            halaman,
            y: self.y,
            ukuran: self.ukuran.unwrap_or(100.0).clamp(8.0, 600.0),
            warna: heks(self.warna.as_deref().unwrap_or("#ffffff")),
            sorot: heks(self.sorot.as_deref().unwrap_or("#facc15")),
            huruf,
        }
    }
}

// ---------------------------------------------------------------- menggambar

// persegi siap tempel, RGBA premultiplied; x0, y0 piksel layar
pub struct Gambar {
    pub x0: f32,
    pub y0: f32,
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<[f32; 4]>,
}

// garis tepi: lebarkan huruf sejauh r piksel dengan sudut membulat
fn tebalkan(cov: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let mut out = cov.to_vec();
    let n = (r + 1.0).ceil() as i32;
    let cap: Vec<(i32, i32, f32)> = (-n..=n)
        .flat_map(|y| (-n..=n).map(move |x| (x, y, (r + 0.5 - ((x * x + y * y) as f32).sqrt()).clamp(0.0, 1.0))))
        .filter(|c| c.2 > 0.0)
        .collect();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = cov[y as usize * w + x as usize];
            // bagian dalam huruf tidak perlu dicap, cukup pinggirnya
            let penuh = |x: i32, y: i32| x >= 0 && y >= 0 && x < w as i32 && y < h as i32 && cov[y as usize * w + x as usize] >= 1.0;
            if c <= 0.0 || (penuh(x - 1, y) && penuh(x + 1, y) && penuh(x, y - 1) && penuh(x, y + 1)) {
                continue;
            }
            for (dx, dy, a) in &cap {
                let (sx, sy) = (x + dx, y + dy);
                if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                    let o = &mut out[sy as usize * w + sx as usize];
                    *o = o.max(c * a);
                }
            }
        }
    }
    out
}

fn tumpuk(rgba: &mut [[f32; 4]], cov: &[f32], c: [f32; 3], kuat: f32) {
    for (p, v) in rgba.iter_mut().zip(cov) {
        let a = v * kuat;
        for j in 0..3 {
            p[j] = p[j] * (1.0 - a) + c[j] * a;
        }
        p[3] = p[3] * (1.0 - a) + a;
    }
}

impl Baris {
    pub fn halaman_di(&self, t: f32) -> Option<usize> {
        self.halaman.iter().position(|h| t >= h.mulai && t < h.selesai)
    }
    // n kata berwarna biasa, lalu n kata yang sama dengan warna sorot
    pub fn gambar(&self, i: usize, w: u32, h: u32) -> Vec<Gambar> {
        let font = FontRef::try_from_slice(&self.huruf).unwrap();
        let kata = &self.halaman[i].kata;
        let k = w.min(h) as f32 / 1080.0;
        let lebar = |t: &str, px: f32| {
            let f = font.as_scaled(PxScale::from(px * font.height_unscaled() / font.units_per_em().unwrap_or(1000.0)));
            let mut a = (0.0, None);
            for c in t.chars() {
                let id = font.glyph_id(c);
                a = (a.0 + f.h_advance(id) + a.1.map_or(0.0, |p| f.kern(p, id)), Some(id));
            }
            a.0
        };
        // kata yang sangat panjang mengecilkan halamannya, supaya tidak keluar layar
        let maks = w as f32 * 0.86;
        let mut px = self.ukuran * k;
        let terlebar = kata.iter().map(|x| lebar(&x.teks, px)).fold(1.0, f32::max);
        px *= (maks / terlebar).min(1.0);
        let spasi = px * 0.3;
        let mut baris: Vec<(f32, Vec<(usize, f32)>)> = vec![(0.0, vec![])]; // (lebar, [(kata, x)])
        for (j, x) in kata.iter().enumerate() {
            let l = lebar(&x.teks, px);
            let b = baris.last_mut().unwrap();
            if !b.1.is_empty() && b.0 + spasi + l > maks {
                baris.push((l, vec![(j, 0.0)]));
            } else {
                let x0 = if b.1.is_empty() { 0.0 } else { b.0 + spasi };
                b.1.push((j, x0));
                b.0 = x0 + l;
            }
        }
        let garis = px * 0.085;
        let pad = (garis + px * 0.22).ceil();
        let tinggi = px * 1.12;
        let bawaan = if h > w { h as f32 * 1275.0 / 1920.0 } else { h as f32 * 0.88 };
        let tengah = self.y.map_or(bawaan, |y| y * k);
        let atas = tengah - tinggi * baris.len() as f32 * 0.5;
        let (gh, hitam) = ((tinggi + pad * 2.0).ceil() as usize, [0.0; 3]);
        let (mut biasa, mut sorot) = (vec![], vec![]);
        for (n, b) in baris.iter().enumerate() {
            for (j, x) in &b.1 {
                let kx = (w as f32 - b.0) * 0.5 + x;
                let (x0, y0) = ((kx - pad).floor(), (atas + tinggi * n as f32 - pad).floor());
                let gw = (lebar(&kata[*j].teks, px) + pad * 2.0).ceil() as usize + 1;
                // huruf besar setinggi 0,7 em ditaruh di tengah barisnya
                let dasar = atas + tinggi * (n as f32 + 0.5) + px * 0.35;
                let cov = draw_text(&font, &kata[*j].teks, px, kx - x0, dasar - y0, gw, gh);
                let tepi = tebalkan(&cov, gw, gh, garis);
                let mut alas = vec![[0f32; 4]; gw * gh];
                tumpuk(&mut alas, &gauss_blur(&tepi, gw, gh, px * 0.06), hitam, 0.55);
                tumpuk(&mut alas, &tepi, hitam, 1.0);
                for (v, c) in [(&mut biasa, self.warna), (&mut sorot, self.sorot)] {
                    let mut rgba = alas.clone();
                    tumpuk(&mut rgba, &cov, c, 1.0);
                    v.push(Gambar { x0, y0, w: gw, h: gh, rgba });
                }
            }
        }
        biasa.append(&mut sorot);
        biasa
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn uji(s: &str, durasi: f32) -> Vec<(String, f32, f32)> {
        baca(&serde_json::from_str(s).unwrap(), durasi)
            .into_iter()
            .map(|k| (k.teks, (k.mulai * 1000.0).round() / 1000.0, (k.selesai * 1000.0).round() / 1000.0))
            .collect()
    }
    #[test]
    fn bentuk_yang_dikenal() {
        let mau = vec![("Kipas".to_string(), 0.2, 0.5), ("angin".to_string(), 0.5, 1.0)];
        for s in [
            r#"[["Kipas", 0.2, 0.5], ["angin", 0.5, 1.0]]"#,
            r#"[{"word": " Kipas", "start": 0.2, "end": 0.5}, {"word": "angin", "start": 0.5, "end": 1.0}]"#,
            r#"{"text": "Kipas angin", "segments": [{"text": "Kipas angin", "start": 0.2, "end": 1.0, "words": [{"word": "Kipas", "start": 0.2, "end": 0.5}, {"word": "angin", "start": 0.5, "end": 1.0}]}]}"#,
            r#"{"beats": [{"id": 1, "text": "Kipas angin", "words": [{"w": "Kipas", "t0": 0.2, "t1": 0.5}, {"w": "angin", "t0": 0.5, "t1": 1.0}]}]}"#,
            r#"[{"text": "Kipas", "startMs": 200, "endMs": 500}, {"text": "angin", "startMs": 500, "endMs": 1000}]"#,
            r#"{"chunks": [{"text": " Kipas", "timestamp": [0.2, 0.5]}, {"text": " angin", "timestamp": [0.5, 1.0]}]}"#,
            r#"[{"kata": "Kipas", "mulai": "0.2", "durasi": 0.3}, {"kata": "angin", "mulai": 0.5, "selesai": 1.0}]"#,
        ] {
            assert_eq!(uji(s, 10.0), mau, "{s}");
        }
        // tanpa waktu per kata: dibagi menurut panjang huruf (6 : 6)
        assert_eq!(uji(r#"{"beats": [{"text": "Kipas angin", "start": 0, "end": 1}]}"#, 5.0), vec![("Kipas".into(), 0.0, 0.5), ("angin".into(), 0.5, 1.0)]);
        assert_eq!(uji(r#"[{"words": ["Kipas", "angin"], "start": 0, "end": 1}]"#, 5.0).len(), 2);
        // kalimat dan kata dalam satu file: waktu per kata yang dipakai
        for s in [
            r#"{"beats": [{"text": "Kipas angin", "start": 0, "end": 2}], "chunks": [{"start": 0.2, "end": 1.0, "words": [{"text": "Kipas", "start": 0.2, "end": 0.5}, {"text": "angin", "start": 0.5, "end": 1.0}]}]}"#,
            r#"{"chunks": [{"text": "Kipas angin", "start": 0, "end": 2}], "words": [["Kipas", 0.2, 0.5], ["angin", 0.5, 1.0]]}"#,
        ] {
            assert_eq!(uji(s, 10.0), mau, "{s}");
        }
        // milidetik tanpa keterangan
        assert_eq!(uji(r#"[["a", 0, 400], ["b", 4000, 4500]]"#, 5.0)[1], ("b".into(), 4.0, 4.5));
        assert!(uji(r#"{"judul": "kosong"}"#, 5.0).is_empty());
    }
    #[test]
    fn halaman_tidak_melewati_kalimat() {
        let k = baca(&serde_json::from_str(r#"{"beats":[{"text":"satu dua tiga empat lima","start":0,"end":2},{"text":"enam","start":2,"end":3}]}"#).unwrap(), 5.0);
        let h = bagi(k, 4);
        assert_eq!(h.iter().map(|h| h.kata.len()).collect::<Vec<_>>(), [4, 1, 1]);
        assert!(h.windows(2).all(|p| p[0].selesai <= p[1].mulai));
    }
}
