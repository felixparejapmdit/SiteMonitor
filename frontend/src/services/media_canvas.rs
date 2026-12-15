//! Client-side 16:9 auto-cropper & compressor.
//!
//! Every site photo is centre-cropped to exactly 16:9 (max 1920×1080) and
//! compressed (WebP, or JPEG where WebP isn't supported, quality 0.82)
//! before upload, so a call-out pin at (x%, y%) points at the same physical
//! spot on an iPhone, iPad, Mac or Windows screen.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement, HtmlInputElement, Url};

pub const MAX_WIDTH: f64 = 1920.0;
pub const QUALITY: f64 = 0.82;

/// The centre-crop rectangle (sx, sy, sw, sh) for a strict 16:9 frame.
pub fn crop_rect(width: f64, height: f64) -> (f64, f64, f64, f64) {
    let target = 16.0 / 9.0;
    if width / height > target {
        let sw = height * target;
        ((width - sw) / 2.0, 0.0, sw, height)
    } else {
        let sh = width / target;
        (0.0, (height - sh) / 2.0, width, sh)
    }
}

/// Output size: as large as the crop allows, capped at 1920×1080.
pub fn output_size(crop_w: f64) -> (u32, u32) {
    let w = crop_w.min(MAX_WIDTH).max(16.0).round();
    let h = (w * 9.0 / 16.0).round();
    (w as u32, h as u32)
}

fn load_image(src: &str) -> Result<(HtmlImageElement, JsFuture), String> {
    let img = HtmlImageElement::new().map_err(|_| "Could not read the photo.".to_string())?;
    let target = img.clone();
    let promise = js_sys::Promise::new(&mut |resolve: js_sys::Function, reject: js_sys::Function| {
        let on_load = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_error = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("load failed"));
        });
        target.set_onload(Some(on_load.unchecked_ref()));
        target.set_onerror(Some(on_error.unchecked_ref()));
    });
    img.set_src(src);
    Ok((img, JsFuture::from(promise)))
}

/// Reads the file chosen in `<input id=input_id type=file>`, crops it to
/// 16:9 and returns a compressed data URL ready for the API or the queue.
pub async fn crop_from_input(input_id: &str) -> Result<Option<String>, String> {
    let input: HtmlInputElement = crate::util::document()
        .get_element_by_id(input_id)
        .and_then(|e| e.dyn_into().ok())
        .ok_or("The camera input is missing.")?;
    let Some(file) = input.files().and_then(|f| f.get(0)) else {
        return Ok(None);
    };
    // Allow choosing the same file again later.
    input.set_value("");
    crop_file(&file).await.map(Some)
}

/// Most photos one multi-photo picker holds before it is saved; each photo is still sent as its own upload.
pub const MAX_PHOTOS: usize = 10;

/// The files chosen in the file input `id`, then the input is emptied so the same files can be chosen again.
pub fn picked(id: &str) -> Vec<web_sys::File> {
    let Some(input) = crate::util::document().get_element_by_id(id).and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) else { return vec![] };
    let files = input.files().map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default();
    input.set_value("");
    files
}

/// Crops up to `room` of the pictures chosen in `<input id=input_id multiple>` to 16:9. Returns the photos
/// and one message per picture that was unreadable or did not fit, so one bad file never drops the rest.
pub async fn crop_all_from_input(input_id: &str, room: usize) -> (Vec<String>, Vec<String>) {
    let files = picked(input_id);
    let (mut done, mut problems) = (vec![], vec![]);
    if files.len() > room {
        problems.push(left_out(files.len() - room, room));
    }
    for file in files.into_iter().take(room) {
        match crop_file(&file).await {
            Ok(d) => done.push(d),
            Err(e) => problems.push(format!("{}: {e}", file.name())),
        }
    }
    (done, problems)
}

fn left_out(extra: usize, room: usize) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!("Up to {MAX_PHOTOS} photos at a time: {extra} photo{} left out (room for {room} more).", s(extra))
}

async fn crop_file(file: &web_sys::File) -> Result<String, String> {
    let url = Url::create_object_url_with_blob(file).map_err(|_| "Could not read the photo.".to_string())?;
    let result = crop_url(&url).await;
    let _ = Url::revoke_object_url(&url);
    result
}

/// Reads the chosen map picture exactly as it is (no shrinking): the server
/// cuts big pictures into zoom tiles, so full sharpness is kept.
pub async fn file_as_data_url(input_id: &str, max_bytes: f64) -> Result<Option<String>, String> {
    let input: HtmlInputElement = crate::util::document()
        .get_element_by_id(input_id)
        .and_then(|e| e.dyn_into().ok())
        .ok_or("The file input is missing.")?;
    let Some(file) = input.files().and_then(|f| f.get(0)) else {
        return Ok(None);
    };
    input.set_value("");
    if !matches!(file.type_().as_str(), "image/jpeg" | "image/png" | "image/webp") {
        return Err("Please choose a JPEG, PNG or WebP picture.".into());
    }
    if file.size() > max_bytes {
        return Err(format!("That picture is larger than {} MB. Please save a smaller copy and try again.", (max_bytes / 1_048_576.0).round()));
    }
    read_data_url(&file).await.map(Some).map_err(|_| "Could not read the picture.".to_string())
}

/// The chosen file (a backup), up to `max_bytes`; it is uploaded as-is.
pub fn backup_file(input_id: &str, max_bytes: f64) -> Result<Option<web_sys::File>, String> {
    let input: HtmlInputElement = crate::util::document()
        .get_element_by_id(input_id)
        .and_then(|e| e.dyn_into().ok())
        .ok_or("The file input is missing.")?;
    let Some(file) = input.files().and_then(|f| f.get(0)) else {
        return Ok(None);
    };
    input.set_value("");
    if file.size() > max_bytes {
        return Err(format!("That file is larger than {} MB.", (max_bytes / 1_048_576.0).round()));
    }
    Ok(Some(file))
}

async fn read_data_url(file: &web_sys::File) -> Result<String, ()> {
    let reader = web_sys::FileReader::new().map_err(|_| ())?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        reader.set_onload(Some(&resolve));
        reader.set_onerror(Some(&reject));
    });
    reader.read_as_data_url(file).map_err(|_| ())?;
    JsFuture::from(promise).await.map_err(|_| ())?;
    reader.result().ok().and_then(|v| v.as_string()).ok_or(())
}

/// A Financial receipt's longest side after shrinking (D-85).
pub const RECEIPT_SIDE: f64 = 1400.0;
pub const RECEIPT_QUALITY: f64 = 0.72;

/// The size a receipt is drawn at: the longest side at most 1400 px, the shape kept, never enlarged.
pub fn shrink_size(width: f64, height: f64) -> (u32, u32) {
    let longest = width.max(height);
    let scale = if longest > RECEIPT_SIDE { RECEIPT_SIDE / longest } else { 1.0 };
    ((width * scale).round().max(1.0) as u32, (height * scale).round().max(1.0) as u32)
}

/// Shrinks a picked, dropped or pasted picture for a receipt: no crop, WebP 0.72 with a JPEG fallback.
/// The browser applies the photo's orientation when it draws.
pub async fn shrink_image(file: &web_sys::File) -> Result<String, String> {
    if !file.type_().starts_with("image/") {
        return Err("That isn't a picture. Choose a JPEG, PNG or WebP file.".into());
    }
    let url = Url::create_object_url_with_blob(file).map_err(|_| "Could not read the picture.".to_string())?;
    let result = shrink_url(&url).await;
    let _ = Url::revoke_object_url(&url);
    result
}

async fn shrink_url(url: &str) -> Result<String, String> {
    let (img, loaded) = load_image(url)?;
    loaded.await.map_err(|_| "That file doesn't look like a picture. Choose a JPEG, PNG or WebP file.".to_string())?;
    let (w, h) = (img.natural_width() as f64, img.natural_height() as f64);
    if w < 1.0 || h < 1.0 {
        return Err("That picture is too small.".into());
    }
    let (ow, oh) = shrink_size(w, h);
    let canvas: HtmlCanvasElement = crate::util::document()
        .create_element("canvas")
        .map_err(|_| "Canvas unavailable".to_string())?
        .dyn_into()
        .map_err(|_| "Canvas unavailable".to_string())?;
    canvas.set_width(ow);
    canvas.set_height(oh);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into().ok()).ok_or("Canvas unavailable")?;
    ctx.set_image_smoothing_enabled(true);
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img, 0.0, 0.0, ow as f64, oh as f64).map_err(|_| "Could not process the picture.".to_string())?;
    let quality = JsValue::from_f64(RECEIPT_QUALITY);
    let webp = canvas.to_data_url_with_type_and_encoder_options("image/webp", &quality).unwrap_or_default();
    if webp.starts_with("data:image/webp") {
        return Ok(webp);
    }
    canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &quality).map_err(|_| "Could not compress the picture.".to_string())
}

/// What a receipt turned `quarter_turns` times is drawn as: the canvas size, and the size the picture is drawn at before the
/// turn. The longest side is still at most 1400 px and the shape is kept.
pub fn rotated_size(width: f64, height: f64, quarter_turns: u32) -> ((u32, u32), (u32, u32)) {
    let (dw, dh) = shrink_size(width, height);
    if quarter_turns % 2 == 1 {
        ((dh, dw), (dw, dh))
    } else {
        ((dw, dh), (dw, dh))
    }
}

/// Bakes a quarter-turn rotation (clockwise) into a receipt picture: JPEG at 0.75, white behind transparent pixels.
pub async fn rotate_data_url(src: &str, quarter_turns: u32) -> Result<String, String> {
    let turns = quarter_turns % 4;
    let (img, loaded) = load_image(src)?;
    loaded.await.map_err(|_| "Could not read the picture to turn it.".to_string())?;
    let ((cw, ch), (dw, dh)) = rotated_size(img.natural_width() as f64, img.natural_height() as f64, turns);
    let canvas: HtmlCanvasElement = crate::util::document()
        .create_element("canvas")
        .map_err(|_| "Canvas unavailable".to_string())?
        .dyn_into()
        .map_err(|_| "Canvas unavailable".to_string())?;
    canvas.set_width(cw);
    canvas.set_height(ch);
    let ctx: CanvasRenderingContext2d = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into().ok()).ok_or("Canvas unavailable")?;
    ctx.set_image_smoothing_enabled(true);
    ctx.set_fill_style_str("#ffffff");
    ctx.fill_rect(0.0, 0.0, cw as f64, ch as f64);
    ctx.translate(cw as f64 / 2.0, ch as f64 / 2.0).map_err(|_| "Could not turn the picture.".to_string())?;
    ctx.rotate(turns as f64 * std::f64::consts::FRAC_PI_2).map_err(|_| "Could not turn the picture.".to_string())?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img, -(dw as f64) / 2.0, -(dh as f64) / 2.0, dw as f64, dh as f64)
        .map_err(|_| "Could not turn the picture.".to_string())?;
    canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &JsValue::from_f64(0.75)).map_err(|_| "Could not compress the picture.".to_string())
}

/// Crops any image URL to a 16:9 data URL.
pub async fn crop_url(url: &str) -> Result<String, String> {
    let (img, loaded) = load_image(url)?;
    loaded.await.map_err(|_| "That file doesn't look like a photo. Please choose a JPEG or PNG.".to_string())?;
    let (w, h) = (img.natural_width() as f64, img.natural_height() as f64);
    if w < 2.0 || h < 2.0 {
        return Err("That photo is too small.".into());
    }
    let (sx, sy, sw, sh) = crop_rect(w, h);
    let (ow, oh) = output_size(sw);

    let canvas: HtmlCanvasElement = crate::util::document()
        .create_element("canvas")
        .map_err(|_| "Canvas unavailable".to_string())?
        .dyn_into()
        .map_err(|_| "Canvas unavailable".to_string())?;
    canvas.set_width(ow);
    canvas.set_height(oh);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into().ok())
        .ok_or("Canvas unavailable")?;
    ctx.set_image_smoothing_enabled(true);
    ctx.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        &img, sx, sy, sw, sh, 0.0, 0.0, ow as f64, oh as f64,
    )
    .map_err(|_| "Could not process the photo.".to_string())?;

    let quality = JsValue::from_f64(QUALITY);
    let webp = canvas.to_data_url_with_type_and_encoder_options("image/webp", &quality).unwrap_or_default();
    if webp.starts_with("data:image/webp") {
        return Ok(webp);
    }
    canvas
        .to_data_url_with_type_and_encoder_options("image/jpeg", &quality)
        .map_err(|_| "Could not compress the photo.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_photos_are_trimmed_left_and_right() {
        let (sx, sy, sw, sh) = crop_rect(4000.0, 1500.0);
        assert_eq!(sy, 0.0);
        assert!((sw / sh - 16.0 / 9.0).abs() < 1e-9);
        assert!((sx - (4000.0 - sw) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn tall_photos_are_trimmed_top_and_bottom() {
        let (sx, _sy, sw, sh) = crop_rect(3024.0, 4032.0);
        assert_eq!(sx, 0.0);
        assert!((sw / sh - 16.0 / 9.0).abs() < 1e-9);
    }

    #[test]
    fn a_receipt_keeps_its_shape_and_is_never_enlarged() {
        assert_eq!(shrink_size(4000.0, 3000.0), (1400, 1050), "landscape: the width is the longest side");
        assert_eq!(shrink_size(3000.0, 4000.0), (1050, 1400), "portrait: the height is the longest side");
        assert_eq!(shrink_size(800.0, 600.0), (800, 600), "already small stays as it is");
        assert_eq!(shrink_size(1400.0, 1400.0), (1400, 1400), "exactly at the limit");
        assert_eq!(shrink_size(14000.0, 1.0), (1400, 1), "a thin strip keeps at least one pixel");
    }

    #[test]
    fn a_turned_receipt_swaps_its_sides_on_an_odd_turn_and_stays_within_1400() {
        assert_eq!(rotated_size(800.0, 600.0, 0), ((800, 600), (800, 600)));
        assert_eq!(rotated_size(800.0, 600.0, 1), ((600, 800), (800, 600)), "the canvas is portrait, the picture is drawn landscape then turned");
        assert_eq!(rotated_size(800.0, 600.0, 2), ((800, 600), (800, 600)));
        assert_eq!(rotated_size(800.0, 600.0, 3), ((600, 800), (800, 600)));
        assert_eq!(rotated_size(4000.0, 3000.0, 1), ((1050, 1400), (1400, 1050)), "shrunk first, then turned");
    }

    #[test]
    fn photos_that_do_not_fit_are_named() {
        assert_eq!(left_out(1, 0), "Up to 10 photos at a time: 1 photo left out (room for 0 more).");
        assert_eq!(left_out(3, 2), "Up to 10 photos at a time: 3 photos left out (room for 2 more).");
    }

    #[test]
    fn output_is_capped_at_1080p() {
        assert_eq!(output_size(4000.0), (1920, 1080));
        assert_eq!(output_size(1280.0), (1280, 720));
    }
}
