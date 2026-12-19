//! Animated pictures (GIF, animated WebP) and still pictures for the
//! "Now playing" display and the background.
//!
//! Decoding runs on its own thread. Frames are shrunk so even a long GIF
//! stays within a fixed memory budget.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use egui::{ColorImage, TextureHandle};
use image::{AnimationDecoder, RgbaImage};

/// Largest side of an animation frame, in pixels.
const MAX_SIDE: u32 = 480;
/// At most this many frames are kept.
const MAX_FRAMES: usize = 600;
/// Pixels kept over all frames (~160 MB of RGBA).
const PIXEL_BUDGET: u64 = 40_000_000;

/// Decoded frames with how long each is shown (seconds).
pub type Decoded = Vec<(ColorImage, f32)>;

/// Frames on the GPU, ready to draw.
pub struct Animation {
    pub frames: Vec<(TextureHandle, f32)>,
    pub total: f32,
    /// Width / height.
    pub aspect: f32,
}

impl Animation {
    pub fn upload(ctx: &egui::Context, name: &str, decoded: Decoded) -> Option<Self> {
        let first = decoded.first()?;
        let [w, h] = first.0.resolution();
        let aspect = w as f32 / h.max(1) as f32;
        let mut total = 0.0;
        let frames = decoded
            .into_iter()
            .enumerate()
            .map(|(i, (img, d))| {
                total += d;
                (ctx.load_texture(format!("{name}-{i}"), img, egui::TextureOptions::LINEAR), d)
            })
            .collect();
        Some(Self { frames, total, aspect })
    }

    /// The frame to show `t` seconds into the animation (it loops).
    pub fn frame_at(&self, t: f64) -> &TextureHandle {
        if self.frames.len() == 1 || self.total <= 0.0 {
            return &self.frames[0].0;
        }
        let mut t = t.rem_euclid(self.total as f64) as f32;
        for (tex, d) in &self.frames {
            if t < *d {
                return tex;
            }
            t -= d;
        }
        &self.frames[self.frames.len() - 1].0
    }
}

fn to_color_image(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

fn fit(img: RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= max_side && h <= max_side {
        return img;
    }
    let s = max_side as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
}

/// Frame delays below 20 ms are treated as 100 ms, as web browsers do.
fn delay_secs(d: image::Delay) -> f32 {
    let (n, dd) = d.numer_denom_ms();
    let ms = n as f32 / dd.max(1) as f32;
    if ms < 20.0 { 0.1 } else { ms / 1000.0 }
}

fn decode_frames<'a>(dec: impl AnimationDecoder<'a>) -> Result<Decoded, String> {
    let mut raw: Vec<(RgbaImage, f32)> = Vec::new();
    for f in dec.into_frames().take(MAX_FRAMES) {
        let f = f.map_err(|e| format!("the animation is damaged ({e})"))?;
        let d = delay_secs(f.delay());
        // Shrink early so a huge GIF never sits in memory at full size.
        raw.push((fit(f.into_buffer(), MAX_SIDE), d));
    }
    if raw.is_empty() {
        return Err("the animation has no frames".into());
    }
    // Fit all frames into the memory budget.
    let (w, h) = raw[0].0.dimensions();
    let per_frame = PIXEL_BUDGET / raw.len() as u64;
    let side = if (w as u64 * h as u64) > per_frame {
        let s = (per_frame as f64 / (w as f64 * h as f64)).sqrt();
        ((w.max(h) as f64 * s) as u32).max(32)
    } else {
        MAX_SIDE
    };
    Ok(raw.into_iter().map(|(img, d)| (to_color_image(&fit(img, side)), d)).collect())
}

/// Read a GIF, animated WebP or still picture. Stills give one frame.
pub fn decode(path: &Path, max_still: u32) -> Result<Decoded, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let open = || File::open(path).map(BufReader::new).map_err(|e| format!("can't open the file ({e})"));
    match ext.as_str() {
        "gif" => {
            let dec = image::codecs::gif::GifDecoder::new(open()?).map_err(|e| format!("not a GIF ({e})"))?;
            decode_frames(dec)
        }
        "webp" => {
            let dec = image::codecs::webp::WebPDecoder::new(open()?).map_err(|e| format!("not a WebP ({e})"))?;
            if dec.has_animation() {
                decode_frames(dec)
            } else {
                let img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
                Ok(vec![(to_color_image(&fit(img.to_rgba8(), max_still)), 1.0)])
            }
        }
        _ => {
            let img = image::open(path).map_err(|e| format!("not a picture this app can read ({e})"))?;
            Ok(vec![(to_color_image(&fit(img.to_rgba8(), max_still)), 1.0)])
        }
    }
}

/// Decode on a background thread; the window is woken when it's done.
pub fn decode_async(path: PathBuf, max_still: u32, ctx: egui::Context) -> Receiver<Result<Decoded, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(decode(&path, max_still));
        ctx.request_repaint();
    });
    rx
}

/// Copy a chosen file into `dir` under a fresh name; returns the new name.
pub fn keep_copy(src: &Path, dir: &Path, prefix: &str) -> Option<String> {
    std::fs::create_dir_all(dir).ok()?;
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_ascii_lowercase();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    let name = format!("{prefix}-{stamp}.{ext}");
    std::fs::copy(src, dir.join(&name)).ok()?;
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finale-anim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn gif_frames_and_delays_are_read_and_big_frames_shrunk() {
        let p = temp("a.gif");
        {
            let mut enc = GifEncoder::new(File::create(&p).unwrap());
            for (i, ms) in [(0u8, 50u32), (120, 200), (240, 0)] {
                let img = RgbaImage::from_pixel(800, 400, Rgba([i, 0, 255 - i, 255]));
                enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1))).unwrap();
            }
        }
        let frames = decode(&p, 1024).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].0.resolution(), [480, 240], "shrunk to fit, keeping the shape");
        assert!((frames[0].1 - 0.05).abs() < 1e-3);
        assert!((frames[1].1 - 0.2).abs() < 1e-3);
        assert!((frames[2].1 - 0.1).abs() < 1e-3, "a zero delay plays at 100 ms");
    }

    #[test]
    fn frame_timing_loops() {
        let ctx = egui::Context::default();
        let img = || ColorImage::filled([2, 2], egui::Color32::RED);
        let a = Animation::upload(&ctx, "t", vec![(img(), 0.1), (img(), 0.3)]).unwrap();
        assert!((a.total - 0.4).abs() < 1e-6);
        assert_eq!(a.frame_at(0.05).id(), a.frames[0].0.id());
        assert_eq!(a.frame_at(0.2).id(), a.frames[1].0.id());
        assert_eq!(a.frame_at(0.45).id(), a.frames[0].0.id(), "loops back to the start");
    }

    #[test]
    fn still_pictures_are_one_frame() {
        let p = temp("still.png");
        RgbaImage::from_pixel(3000, 1000, Rgba([1, 2, 3, 255])).save(&p).unwrap();
        let frames = decode(&p, 1500).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0.resolution(), [1500, 500]);
        assert!(decode(&temp("missing.gif"), 100).is_err());
    }
}
