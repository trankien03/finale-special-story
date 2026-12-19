//! After a download: name the song, give it a square picture, write both into
//! the file, and move it to your music folder.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, GenericImageView};
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag};

use super::meta::{SongMeta, file_name, song_meta, unique_path};
use super::ytdlp::{Downloaded, raw_of};

/// Longest side of the picture saved in the file.
const COVER_PX: u32 = 800;

/// Names you typed in the download window (empty = use what the site says).
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub title: Option<String>,
    pub artist: Option<String>,
}

/// The song's details: the site's, cleaned, with your changes. No album is
/// made up when the site doesn't name one (there's no way to know it); the
/// library shows such a song as a single, with its own picture.
pub fn final_meta(info: &serde_json::Value, overrides: &Overrides) -> SongMeta {
    let mut m = song_meta(&raw_of(info));
    if let Some(t) = overrides.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        m.title = t.to_owned();
    }
    if let Some(a) = overrides.artist.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        m.artist = a.to_owned();
    }
    m
}

/// Cut a video thumbnail (16:9) to a centered square, like album art, and
/// keep it a sensible size. Square pictures are only resized.
pub fn square_cover(img: DynamicImage) -> DynamicImage {
    let (w, h) = img.dimensions();
    let img = if w == 0 || h == 0 || (w as f32 / h as f32 - 1.0).abs() < 0.03 {
        img
    } else {
        let s = w.min(h);
        img.crop_imm((w - s) / 2, (h - s) / 2, s, s)
    };
    if img.width() > COVER_PX || img.height() > COVER_PX {
        img.resize(COVER_PX, COVER_PX, image::imageops::FilterType::CatmullRom)
    } else {
        img
    }
}

/// The picture as JPEG bytes, ready to embed.
pub fn cover_jpeg(path: &Path) -> Option<Vec<u8>> {
    let img = image::open(path).ok()?;
    let img = square_cover(img).to_rgb8();
    let mut out = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).ok()?;
    Some(out.into_inner())
}

/// Write title, artist, album, picture and where it came from into `path`.
pub fn write_tags(path: &Path, meta: &SongMeta, cover: Option<Vec<u8>>, source_url: &str) -> Result<(), String> {
    let mut file = lofty::read_from_path(path).map_err(|e| format!("Couldn't read the downloaded file: {e}"))?;
    if file.primary_tag().is_none() {
        let kind = file.primary_tag_type();
        file.insert_tag(Tag::new(kind));
    }
    let tag = file.primary_tag_mut().ok_or("The downloaded file can't hold song details")?;
    tag.set_title(meta.title.clone());
    tag.set_artist(meta.artist.clone());
    if let Some(album) = &meta.album {
        tag.set_album(album.clone());
        tag.insert_text(ItemKey::AlbumArtist, meta.artist.clone());
    }
    tag.set_comment(format!("Downloaded with Finale from {source_url}"));
    if let Some(bytes) = cover {
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(Picture::unchecked(bytes).pic_type(PictureType::CoverFront).mime_type(MimeType::Jpeg).build());
    }
    file.save_to_path(path, WriteOptions::default()).map_err(|e| format!("Couldn't save the song details: {e}"))
}

/// Move `from` to `to`, also across drives.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)
}

/// Name, tag and move a finished download into `folder`. Returns where it went.
pub fn finish(d: &Downloaded, overrides: &Overrides, folder: &Path, source_url: &str) -> Result<(PathBuf, SongMeta), String> {
    let meta = final_meta(&d.info, overrides);
    let cover = d.thumbnail.as_deref().and_then(cover_jpeg);
    write_tags(&d.audio, &meta, cover, source_url)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("Couldn't use the folder {}: {e}", folder.display()))?;
    let ext = d.audio.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "m4a".to_owned());
    let dest = unique_path(folder, &file_name(&meta, &ext));
    move_file(&d.audio, &dest).map_err(|e| format!("Couldn't save the song to {}: {e}", folder.display()))?;
    Ok((dest, meta))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::testutil::write_wav;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finale-finish-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn video_thumbnails_become_square_covers() {
        let wide = DynamicImage::ImageRgb8(image::RgbImage::from_fn(1280, 720, |x, _| {
            // Black bars on the sides, the "album art" in the middle.
            if (280..1000).contains(&x) { image::Rgb([200, 40, 40]) } else { image::Rgb([0, 0, 0]) }
        }));
        let sq = square_cover(wide);
        assert_eq!(sq.dimensions(), (720, 720));
        assert_eq!(sq.get_pixel(5, 360).0[0], 200, "the bars were cut away");
        let big = DynamicImage::ImageRgb8(image::RgbImage::new(1500, 1500));
        assert_eq!(square_cover(big).dimensions(), (800, 800));
        let small = DynamicImage::ImageRgb8(image::RgbImage::new(300, 300));
        assert_eq!(square_cover(small).dimensions(), (300, 300));
    }

    #[test]
    fn no_album_is_made_up_and_your_names_win() {
        let info: serde_json::Value =
            serde_json::from_str(r#"{"title":"Band - Song (Official Video)","uploader":"Band"}"#).unwrap();
        let m = final_meta(&info, &Overrides::default());
        assert_eq!((m.artist.as_str(), m.title.as_str(), m.album.as_deref()), ("Band", "Song", None));
        let with_album: serde_json::Value =
            serde_json::from_str(r#"{"title":"x","track":"Song","artist":"Band","album":"Real Album"}"#).unwrap();
        assert_eq!(final_meta(&with_album, &Overrides::default()).album.as_deref(), Some("Real Album"));
        let m = final_meta(&info, &Overrides { title: Some("  My Name ".into()), artist: Some(String::new()) });
        assert_eq!((m.artist.as_str(), m.title.as_str()), ("Band", "My Name"));
    }

    #[test]
    fn finished_download_is_named_tagged_and_moved() {
        let work = temp_dir("work");
        let music = temp_dir("music").join("Downloads");
        let audio = work.join("media.wav");
        write_wav(&audio, 0.3, 8000);
        let thumb = work.join("media.png");
        DynamicImage::ImageRgb8(image::RgbImage::from_pixel(640, 360, image::Rgb([10, 200, 90]))).save(&thumb).unwrap();
        let info: serde_json::Value = serde_json::from_str(
            r#"{"title":"YOASOBI「アイドル」Official Music Video","uploader":"Ayase / YOASOBI","id":"x"}"#,
        )
        .unwrap();
        let d = Downloaded { audio: audio.clone(), thumbnail: Some(thumb), info };

        let (path, meta) = finish(&d, &Overrides::default(), &music, "https://example.com/x").unwrap();
        assert_eq!(path, music.join("YOASOBI - アイドル.wav"));
        assert_eq!(meta.album, None, "no album tag written");
        assert!(!audio.exists(), "moved out of the work folder");

        // The library reads back what was written, picture included.
        let t = crate::scan::read_track(&path, &mut HashSet::new());
        // The library shows it as a single with its own picture.
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("アイドル", "YOASOBI", "アイドル"));
        assert!(t.album_key.starts_with("single|"), "{}", t.album_key);
        let cover = t.cover.expect("cover embedded");
        let [w, h] = cover.resolution();
        assert_eq!(w, h);
        let px = cover.pixels()[w * h / 2];
        assert!(px.g() > 150 && px.r() < 60, "the thumbnail's color: {px:?}");

        // The same song again gets a new name instead of replacing the first.
        write_wav(&audio, 0.3, 8000);
        let d = Downloaded { audio, thumbnail: None, info: d.info };
        let (again, _) = finish(&d, &Overrides::default(), &music, "u").unwrap();
        assert_eq!(again.file_name().unwrap().to_string_lossy(), "YOASOBI - アイドル (2).wav");
        let _ = std::fs::remove_dir_all(work);
        let _ = std::fs::remove_dir_all(music.parent().unwrap());
    }
}
