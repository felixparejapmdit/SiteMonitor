//! Stores 16:9 photos and base-map renders sent as data URLs, and cuts big
//! map pictures into zoom tiles.

use std::path::Path;

use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ImageFormat, RgbImage};
use shared::MapTiles;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

/// Room for a full-resolution drone or render export (photos arrive already compressed).
const MAX_BYTES: usize = 60 * 1024 * 1024;
/// Bigger pictures would need gigabytes of memory to cut into tiles.
const MAX_MAP_PIXELS: u64 = 120_000_000;
/// Photos arrive cropped to 1920 × 1080; this is room for any camera, and far
/// below what would choke a browser showing it.
const MAX_PHOTO_PIXELS: u64 = 40_000_000;
const TILE: u32 = 512;

/// A picture that passed every check: its bytes, the file extension and the content type.
pub struct Picture {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub mime: &'static str,
}

/// Decodes `data:image/...;base64,...` and checks it is really a JPEG, WebP or PNG of at most
/// `max_bytes` and `max_pixels` (read from the header, so a small file can't claim gigabytes).
pub fn decode_data_url(data_url: &str, max_bytes: usize, max_pixels: u64) -> AppResult<Picture> {
    let (header, payload) = data_url
        .split_once(',')
        .ok_or_else(|| AppError::bad("The photo could not be read. Please take it again."))?;
    let (ext, mime) = match header {
        h if h.starts_with("data:image/jpeg") => ("jpg", "image/jpeg"),
        h if h.starts_with("data:image/webp") => ("webp", "image/webp"),
        h if h.starts_with("data:image/png") => ("png", "image/png"),
        _ => return Err(AppError::bad("Only JPEG, WebP or PNG images can be uploaded.")),
    };
    if !header.ends_with(";base64") {
        return Err(AppError::bad("The photo could not be read. Please take it again."));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .map_err(|_| AppError::bad("The photo could not be read. Please take it again."))?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(AppError::bad(format!("That picture is too large. Please use one under {} MB.", max_bytes / (1024 * 1024))));
    }
    // The bytes must really be that kind of picture with a readable header (the label can claim anything).
    let real = image::guess_format(&bytes).ok();
    let same = matches!((real, ext), (Some(ImageFormat::Jpeg), "jpg") | (Some(ImageFormat::Png), "png") | (Some(ImageFormat::WebP), "webp"));
    let readable = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
    let Some((w, h)) = readable.filter(|_| same) else {
        return Err(AppError::bad("That file isn't a readable JPEG, WebP or PNG picture."));
    };
    if w as u64 * h as u64 > max_pixels {
        return Err(AppError::bad(format!("That picture is too big ({w} × {h} pixels). Please use one of up to {} megapixels.", max_pixels / 1_000_000)));
    }
    Ok(Picture { bytes, ext, mime })
}

/// Decodes `data:image/...;base64,...`, writes it under `upload_dir/<folder>`
/// and returns the public URL (`/uploads/<folder>/<uuid>.<ext>`).
pub async fn save_data_url(upload_dir: &Path, folder: &str, data_url: &str) -> AppResult<String> {
    let max = if folder == "maps" { MAX_MAP_PIXELS } else { MAX_PHOTO_PIXELS };
    let Picture { bytes, ext, .. } = decode_data_url(data_url, MAX_BYTES, max)?;
    let dir = upload_dir.join(folder);
    tokio::fs::create_dir_all(&dir).await.map_err(anyhow::Error::from)?;
    let name = format!("{}.{ext}", Uuid::new_v4());
    tokio::fs::write(dir.join(&name), bytes).await.map_err(anyhow::Error::from)?;
    Ok(format!("/uploads/{folder}/{name}"))
}

fn save_jpeg(img: &RgbImage, path: &Path) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    JpegEncoder::new_with_quality(file, 82).encode_image(img)?;
    Ok(())
}

/// Cuts the map picture at `src` into 512 px JPEG tiles for every zoom level
/// (full size, then halved until one tile holds it all), plus a light overview.
/// Blocking and CPU-heavy: call it from `spawn_blocking`.
pub fn make_tiles(src: &Path, out_dir: &Path, base_url: &str) -> anyhow::Result<MapTiles> {
    let (w, h) = image::image_dimensions(src)?;
    if w as u64 * h as u64 > MAX_MAP_PIXELS {
        anyhow::bail!("That picture is too big to prepare ({w} × {h}). Please export it at up to about 12,000 pixels wide.");
    }
    let tiles = MapTiles { width: w, height: h, tile_size: TILE, max_level: MapTiles::levels_for(w, h, TILE), base_url: base_url.to_string() };
    let mut current = image::open(src)?.to_rgb8();
    let mut preview_saved = false;
    for level in (0..=tiles.max_level).rev() {
        let (lw, lh) = tiles.level_size(level);
        if current.dimensions() != (lw, lh) {
            current = imageops::resize(&current, lw, lh, FilterType::Triangle);
        }
        if !preview_saved && lw <= MapTiles::PREVIEW_WIDTH {
            std::fs::create_dir_all(out_dir)?;
            save_jpeg(&current, &out_dir.join("preview.jpg"))?;
            preview_saved = true;
        }
        let dir = out_dir.join(level.to_string());
        std::fs::create_dir_all(&dir)?;
        let (cols, rows) = tiles.grid(level);
        for y in 0..rows {
            for x in 0..cols {
                let (tx, ty) = (x * TILE, y * TILE);
                let tile = imageops::crop_imm(&current, tx, ty, TILE.min(lw - tx), TILE.min(lh - ty)).to_image();
                save_jpeg(&tile, &dir.join(format!("{x}_{y}.jpg")))?;
            }
        }
    }
    Ok(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_every_level_into_tiles() {
        let dir = std::env::temp_dir().join(format!("sm-tiles-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("map.png");
        RgbImage::from_fn(1300, 700, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])).save(&src).unwrap();
        let t = make_tiles(&src, &dir.join("tiles"), "/uploads/maps/tiles/x").unwrap();
        assert_eq!((t.width, t.height, t.max_level), (1300, 700, 2));
        for level in 0..=2 {
            let (cols, rows) = t.grid(level);
            for (x, y) in [(0, 0), (cols - 1, rows - 1)] {
                assert!(dir.join(format!("tiles/{level}/{x}_{y}.jpg")).exists(), "level {level} tile {x},{y}");
            }
        }
        // Edge tiles are trimmed to the picture, not padded.
        assert_eq!(image::image_dimensions(dir.join("tiles/2/2_1.jpg")).unwrap(), (1300 - 1024, 700 - 512));
        assert!(dir.join("tiles/preview.jpg").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn rejects_non_images() {
        let dir = std::env::temp_dir();
        let err = save_data_url(&dir, "t", "data:text/html;base64,PGgxPg==").await;
        assert!(err.is_err());
        // A page labelled as a picture, and a PNG labelled as a JPEG.
        assert!(save_data_url(&dir, "t", "data:image/png;base64,PGh0bWw+PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==").await.is_err());
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
        assert!(save_data_url(&dir, "t", &format!("data:image/jpeg;base64,{png}")).await.is_err());
        // Only the signature, no readable header.
        assert!(save_data_url(&dir, "t", "data:image/png;base64,iVBORw0KGgo=").await.is_err());
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in bytes {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    /// A valid PNG whose header claims `w` × `h` pixels, with almost no data.
    fn claimed_png(w: u32, h: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let ihdr = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
        for (kind, data) in [(&b"IHDR"[..], &ihdr[..]), (b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]), (b"IEND", &[])] {
            let body = [kind, data].concat();
            png.extend((data.len() as u32).to_be_bytes());
            png.extend(&body);
            png.extend(crc32(&body).to_be_bytes());
        }
        png
    }

    #[tokio::test]
    async fn refuses_pictures_too_big_to_show() {
        let dir = std::env::temp_dir().join(format!("sm-test-{}", Uuid::new_v4()));
        let url = |png: &[u8]| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png));
        // 54 bytes claiming 10 gigapixels: the header reads fine, so only the size check stops it.
        let bomb = claimed_png(100_000, 100_000);
        let dims = image::ImageReader::new(std::io::Cursor::new(&bomb)).with_guessed_format().unwrap().into_dimensions().unwrap();
        assert_eq!(dims, (100_000, 100_000));
        for folder in ["photos", "maps"] {
            let err = save_data_url(&dir, folder, &url(&bomb)).await.unwrap_err().to_string();
            assert!(err.contains("too big"), "{folder}: {err}");
        }
        // 48 megapixels: too many for a photo, fine for a base map.
        let big = url(&claimed_png(8_000, 6_000));
        assert!(save_data_url(&dir, "photos", &big).await.unwrap_err().to_string().contains("too big"));
        assert!(save_data_url(&dir, "maps", &big).await.unwrap().starts_with("/uploads/maps/"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn saves_png() {
        let dir = std::env::temp_dir().join(format!("sm-test-{}", Uuid::new_v4()));
        // 1x1 transparent PNG
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
        let url = save_data_url(&dir, "photos", png).await.unwrap();
        assert!(url.starts_with("/uploads/photos/") && url.ends_with(".png"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
