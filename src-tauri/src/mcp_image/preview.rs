use std::io::Cursor;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageReader, Rgb, RgbImage};

pub const DEFAULT_PREVIEW_MAX_SIDE: u32 = 1024;
pub const MIN_PREVIEW_MAX_SIDE: u32 = 256;
pub const MAX_PREVIEW_MAX_SIDE: u32 = 1536;

pub const DEFAULT_PREVIEW_QUALITY: u8 = 78;
pub const MIN_PREVIEW_QUALITY: u8 = 40;
pub const MAX_PREVIEW_QUALITY: u8 = 90;

/// 单张回传给 Codex 上下文的轻量预览图体积上限（150 KB）。
pub const MAX_PREVIEW_BYTES: usize = 150 * 1024;

#[derive(Debug, Clone)]
pub struct EncodedPreview {
    pub jpeg_bytes: Vec<u8>,
    pub base64: String,
    pub mime_type: &'static str,
    pub original_width: u32,
    pub original_height: u32,
    pub preview_width: u32,
    pub preview_height: u32,
    pub quality_used: u8,
}

/// 仅解析文件头读取图片像素宽高；对截断测试样本或非标准文件头优雅返回 `None`。
pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// 将任意含 Alpha 的图像合成到纯白底色上，避免转 JPEG 时透明区域发黑。
fn flatten_to_rgb_white_bg(img: &DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = RgbImage::new(w, h);
    for (dst, src) in rgb.pixels_mut().zip(rgba.pixels()) {
        let a = src[3] as u32;
        let inv = 255u32.saturating_sub(a);
        let r = ((src[0] as u32 * a + 255 * inv) / 255) as u8;
        let g = ((src[1] as u32 * a + 255 * inv) / 255) as u8;
        let b = ((src[2] as u32 * a + 255 * inv) / 255) as u8;
        *dst = Rgb([r, g, b]);
    }
    rgb
}

fn encode_jpeg(rgb: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality);
    encoder
        .encode_image(rgb)
        .map_err(|e| format!("Failed to encode JPEG preview: {e}"))?;
    Ok(buf)
}

fn build_side_ladder(max_side: u32) -> Vec<u32> {
    let mut sides = vec![max_side];
    for candidate in [832u32, 704, 576, 448, 320] {
        if candidate < max_side && !sides.contains(&candidate) {
            sides.push(candidate);
        }
    }
    sides
}

fn build_quality_ladder(initial_quality: u8) -> Vec<u8> {
    let mut qualities = vec![initial_quality];
    for candidate in [72u8, 64, 56, 48, 40] {
        if candidate < initial_quality && !qualities.contains(&candidate) {
            qualities.push(candidate);
        }
    }
    qualities
}

/// 将原图字节解码、等比缩放并压缩为 JPEG 预览图（默认长边 `<= 1024px`、体积硬性 `<= max_bytes`）。
pub fn encode_lightweight_preview(
    bytes: &[u8],
    max_side: u32,
    quality: u8,
    max_bytes: usize,
) -> Result<EncodedPreview, String> {
    let clamped_max_side = max_side.clamp(MIN_PREVIEW_MAX_SIDE, MAX_PREVIEW_MAX_SIDE);
    let clamped_quality = quality.clamp(MIN_PREVIEW_QUALITY, MAX_PREVIEW_QUALITY);

    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Failed to decode image for preview: {e}"))?;
    let (original_width, original_height) = img.dimensions();

    let side_ladder = build_side_ladder(clamped_max_side);
    let quality_ladder = build_quality_ladder(clamped_quality);

    let mut last_attempt: Option<EncodedPreview> = None;

    for &target_side in &side_ladder {
        let resized = if original_width > target_side || original_height > target_side {
            img.resize(target_side, target_side, FilterType::Triangle)
        } else {
            img.clone()
        };
        let (preview_width, preview_height) = resized.dimensions();
        let rgb = flatten_to_rgb_white_bg(&resized);

        for &q in &quality_ladder {
            let jpeg_bytes = encode_jpeg(&rgb, q)?;
            let fits = jpeg_bytes.len() <= max_bytes;
            let preview = EncodedPreview {
                base64: if fits {
                    STANDARD.encode(&jpeg_bytes)
                } else {
                    String::new()
                },
                jpeg_bytes,
                mime_type: "image/jpeg",
                original_width,
                original_height,
                preview_width,
                preview_height,
                quality_used: q,
            };
            if fits {
                return Ok(preview);
            }
            last_attempt = Some(preview);
        }
    }

    let mut fallback = last_attempt
        .ok_or_else(|| "Failed to encode preview image: no attempts executed".to_string())?;
    fallback.base64 = STANDARD.encode(&fallback.jpeg_bytes);
    Ok(fallback)
}
