//! Draws Finale's app icon: `assets/finale.ico` (built into finale.exe) and
//! `assets/icon.png` (the window and taskbar icon).
//!
//! Colors come from the cover character: silver-blue hair with hot-magenta
//! streaks, a sparkly galaxy-blue dress, pink eyes and a holographic
//! cyan-to-violet instrument. A music note's flag flows like her hair over a
//! starry galaxy background.
//!
//! Run: `cargo run --example make_icon`

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

type V = (f32, f32);

const NIGHT: u32 = 0x100c24;
const INDIGO: u32 = 0x251f70;
const GALAXY: u32 = 0x3448bb;
const MAGENTA: u32 = 0xff3fb4;
const VIOLET: u32 = 0xa95cf2;
const CYAN: u32 = 0x6fd0f5;
const SILVER_TOP: u32 = 0xeef8fd;
const SILVER_MID: u32 = 0xb7dbef;
const SILVER_LOW: u32 = 0x8ea6e8;
const INK: u32 = 0x100d1c;
const EYE_PINK: u32 = 0xff7fb0;

fn rgb(h: u32) -> [f32; 3] {
    [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0]
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Three-stop gradient.
fn grad3(a: u32, b: u32, c: u32, t: f32) -> [f32; 3] {
    if t < 0.5 { mix3(rgb(a), rgb(b), t * 2.0) } else { mix3(rgb(b), rgb(c), (t - 0.5) * 2.0) }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn len(v: V) -> f32 {
    (v.0 * v.0 + v.1 * v.1).sqrt()
}

/// Premultiplied color being built up, layer over layer.
#[derive(Clone, Copy)]
struct Px([f32; 4]);

impl Px {
    fn over(&mut self, c: [f32; 3], a: f32) {
        let a = a.clamp(0.0, 1.0);
        for i in 0..3 {
            self.0[i] = c[i] * a + self.0[i] * (1.0 - a);
        }
        self.0[3] = a + self.0[3] * (1.0 - a);
    }
}

// ---- Shapes as signed distances (negative inside), in 0..1 icon units ----

fn round_box(p: V, c: V, half: V, r: f32) -> f32 {
    let q = ((p.0 - c.0).abs() - half.0 + r, (p.1 - c.1).abs() - half.1 + r);
    len((q.0.max(0.0), q.1.max(0.0))) + q.0.max(q.1).min(0.0) - r
}

fn ellipse(p: V, c: V, r: V, angle_deg: f32) -> f32 {
    let (s, co) = angle_deg.to_radians().sin_cos();
    let d = (p.0 - c.0, p.1 - c.1);
    let local = (d.0 * co + d.1 * s, -d.0 * s + d.1 * co);
    (len((local.0 / r.0, local.1 / r.1)) - 1.0) * r.0.min(r.1)
}

fn circle(p: V, c: V, r: f32) -> f32 {
    len((p.0 - c.0, p.1 - c.1)) - r
}

/// A four-point sparkle.
fn sparkle(p: V, c: V, s: f32) -> f32 {
    let q = ((p.0 - c.0).abs() / s, (p.1 - c.1).abs() / s);
    (q.0.sqrt() + q.1.sqrt() - 1.0) * s * 0.35
}

/// A ribbon along a cubic curve, thick at the start and thin at the end.
/// Returns the distance and how far along (0..1) the nearest point is.
struct Ribbon {
    pts: Vec<V>,
    r0: f32,
    r1: f32,
}

impl Ribbon {
    fn new(p0: V, p1: V, p2: V, p3: V, r0: f32, r1: f32) -> Self {
        let pts = (0..=48)
            .map(|i| {
                let t = i as f32 / 48.0;
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                (a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1)
            })
            .collect();
        Self { pts, r0, r1 }
    }

    fn radius(&self, t: f32) -> f32 {
        self.r0 + (self.r1 - self.r0) * t.powf(0.85)
    }

    fn dist(&self, p: V) -> (f32, f32) {
        let n = (self.pts.len() - 1) as f32;
        let mut best = (f32::MAX, 0.0);
        for i in 0..self.pts.len() - 1 {
            let (a, b) = (self.pts[i], self.pts[i + 1]);
            let ab = (b.0 - a.0, b.1 - a.1);
            let ap = (p.0 - a.0, p.1 - a.1);
            let h = ((ap.0 * ab.0 + ap.1 * ab.1) / (ab.0 * ab.0 + ab.1 * ab.1)).clamp(0.0, 1.0);
            let t = (i as f32 + h) / n;
            let d = len((ap.0 - ab.0 * h, ap.1 - ab.1 * h)) - self.radius(t);
            if d < best.0 {
                best = (d, t);
            }
        }
        best
    }
}

/// Small deterministic random numbers for the stars.
fn hash(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 0xFFFF) as f32 / 65535.0
}

struct Note {
    flag: Ribbon,
    strand: Ribbon,
}

const HEAD_C: V = (0.385, 0.715);
const HEAD_R: V = (0.150, 0.112);
const HEAD_ANGLE: f32 = -24.0;

impl Note {
    fn new() -> Self {
        Self {
            flag: Ribbon::new((0.505, 0.235), (0.64, 0.245), (0.82, 0.34), (0.745, 0.565), 0.052, 0.011),
            strand: Ribbon::new((0.52, 0.31), (0.66, 0.34), (0.83, 0.44), (0.775, 0.655), 0.020, 0.005),
        }
    }

    fn head(p: V) -> f32 {
        ellipse(p, HEAD_C, HEAD_R, HEAD_ANGLE)
    }

    fn stem(p: V) -> f32 {
        round_box(p, (0.5025, 0.455), (0.0275, 0.235), 0.022)
    }

    /// The whole note (for the outline and shadow).
    fn union(&self, p: V, detail: bool) -> f32 {
        let mut d = Self::head(p).min(Self::stem(p)).min(self.flag.dist(p).0);
        if detail {
            d = d.min(self.strand.dist(p).0);
        }
        d
    }
}

fn render(n: u32) -> RgbaImage {
    let detail = n > 32;
    let px = 1.0 / n as f32;
    // Anti-aliased coverage of a shape at distance `d`.
    let cov = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
    let note = Note::new();
    let outline = (0.017f32).max(1.1 * px);

    let stars: Vec<(V, f32, u32, f32)> = (0..70)
        .map(|i| {
            let pos = (0.07 + 0.86 * hash(i, 1), 0.07 + 0.86 * hash(i, 2));
            let r = 0.0018 + 0.0042 * hash(i, 3).powi(2);
            let color = [0xffffff, 0xbfe9ff, 0xffc4e4][(hash(i, 4) * 2.99) as usize];
            (pos, r, color, 0.35 + 0.6 * hash(i, 5))
        })
        .collect();
    let sparkles: [(V, f32, u32); 4] =
        [((0.805, 0.165), 0.058, 0xffffff), ((0.195, 0.255), 0.036, 0xffd6ec), ((0.865, 0.80), 0.042, 0xcdefff), ((0.62, 0.86), 0.022, EYE_PINK)];

    RgbaImage::from_fn(n, n, |x, y| {
        let p = ((x as f32 + 0.5) * px, (y as f32 + 0.5) * px);
        let mut c = Px([0.0; 4]);

        // Rounded-square galaxy background.
        let bg = round_box(p, (0.5, 0.5), (0.47, 0.47), 0.215);
        let bg_a = cov(bg);
        if bg_a <= 0.0 {
            return Rgba([0, 0, 0, 0]);
        }
        let t = ((p.0 * 0.35 + p.1 * 0.65 - 0.05) / 0.9).clamp(0.0, 1.0);
        let mut col = grad3(GALAXY, INDIGO, NIGHT, t);
        for (center, radius, color, strength) in [
            ((0.10, 1.02), 0.78, 0xd8349a, 0.62),
            ((0.97, -0.02), 0.62, 0x7fd0ef, 0.42),
            ((0.30, 0.38), 0.45, 0x7a4bd6, 0.28),
        ] {
            let f = (1.0 - len((p.0 - center.0, p.1 - center.1)) / radius).max(0.0);
            col = mix3(col, rgb(color), strength * f * f);
        }
        c.over(col, 1.0);

        if detail {
            for &(pos, r, color, a) in &stars {
                let d = circle(p, pos, r);
                if d < 0.02 {
                    c.over(rgb(color), a * cov(d));
                    // A faint glow around the bigger stars.
                    c.over(rgb(color), a * 0.25 * (1.0 - smoothstep(0.0, r * 3.0, d.max(0.0))) * (r / 0.006));
                }
            }
            for &(pos, s, color) in &sparkles {
                let d = sparkle(p, pos, s);
                c.over(rgb(color), cov(d));
                c.over(rgb(color), 0.35 * (1.0 - smoothstep(0.0, s * 0.5, circle(p, pos, 0.0))));
            }
        }

        // Soft shadow under the note.
        let shadow = note.union((p.0 - 0.012, p.1 - 0.022), detail);
        c.over(rgb(0x06040e), 0.5 * (1.0 - smoothstep(-0.01, 0.06, shadow)));

        // Dark outline, then the note itself.
        c.over(rgb(INK), cov(note.union(p, detail) - outline));

        if detail {
            let (d, t) = note.strand.dist(p);
            c.over(mix3(rgb(SILVER_MID), rgb(CYAN), t), cov(d));
        }
        let (d, t) = note.flag.dist(p);
        if d < 2.0 * px {
            let fill = grad3(MAGENTA, VIOLET, CYAN, t);
            c.over(fill, cov(d));
            // A lighter sheen along the ribbon's upper edge.
            let sheen = note.flag.dist((p.0 + 0.010, p.1 + 0.014)).0;
            c.over(mix3(fill, [1.0; 3], 0.45), 0.6 * cov(d) * (1.0 - cov(sheen)));
        }
        let body = Note::head(p).min(Note::stem(p));
        let vy = ((p.1 - 0.21) / 0.62).clamp(0.0, 1.0);
        c.over(grad3(SILVER_TOP, SILVER_MID, SILVER_LOW, vy), cov(body));
        if detail {
            // Glossy highlight on the note head.
            let gloss = ellipse(p, (HEAD_C.0 - 0.055, HEAD_C.1 - 0.045), (0.052, 0.022), HEAD_ANGLE);
            c.over([1.0; 3], 0.6 * cov(gloss));
            // Thin silver rim inside the edge.
            c.over(rgb(0xd9eefa), 0.35 * cov(-bg - 0.0035) * (1.0 - cov(bg + 0.0035 + 0.006)));
        }

        let a = c.0[3] * bg_a;
        if a <= 0.0 {
            return Rgba([0, 0, 0, 0]);
        }
        let un = |v: f32| ((v / c.0[3]).clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgba([un(c.0[0]), un(c.0[1]), un(c.0[2]), (a * 255.0).round() as u8])
    })
}

fn png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).expect("encode png");
    out.into_inner()
}

/// A Windows .ico holding PNG images of each size.
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in images {
        let s = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[s, s, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(data);
    }
    out
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&dir).expect("assets folder");
    let sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, png(&render(s)))).collect();
    std::fs::write(dir.join("finale.ico"), ico(&images)).expect("write ico");
    render(256).save(dir.join("icon.png")).expect("write icon.png");
    render(512).save(dir.join("icon-512.png")).expect("write icon-512.png");
    // A strip of the small sizes, enlarged, to check they still read well.
    let small = [16u32, 24, 32, 48];
    let mut strip = RgbaImage::from_pixel(small.iter().map(|s| s * 4 + 16).sum(), 48 * 4, Rgba([40, 40, 44, 255]));
    let mut x0 = 0;
    for s in small {
        let img = image::imageops::resize(&render(s), s * 4, s * 4, image::imageops::FilterType::Nearest);
        image::imageops::overlay(&mut strip, &img, x0 as i64 + 8, 0);
        x0 += s * 4 + 16;
    }
    let preview = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("icon-small-sizes.png");
    strip.save(&preview).expect("write preview");
    println!("Wrote assets/finale.ico, assets/icon.png and assets/icon-512.png (small sizes: target/icon-small-sizes.png)");
}
