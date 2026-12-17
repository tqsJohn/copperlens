//! 叠层 PNG。所有者：TASK-015
//!
//! 白底 (255, 255, 255) 上按叠层顺序逐层合成：每层的覆盖掩膜（raster）给出覆盖度 m（0 或 255），
//! 有效 alpha a = (alpha · m + 127) / 255，逐通道 `out = (src·a + dst·(255 − a) + 127) / 255`，
//! 只用 u32 整数。最后由 tiny-skia 的 encode_png 输出（RGBA 8 位，不写 tEXt / tIME 块）。

use tiny_skia::Pixmap;

use super::palette::Style;
use super::raster::rasterize_layer;
use super::transform::CanvasTransform;
use super::DrawLayer;

/// 合成全部层并编码为 PNG；Pixmap 无法分配或编码失败时返回原因。
pub(crate) fn compose_png(
    layers: &[DrawLayer<'_>],
    canvas: &CanvasTransform,
    tol_nm: i64,
) -> Result<Vec<u8>, String> {
    let mut image =
        Pixmap::new(canvas.width_px(), canvas.height_px()).ok_or_else(|| pixmap_error(canvas))?;
    // 不透明白色：alpha = 255 时预乘与非预乘相同
    image.data_mut().fill(u8::MAX);
    for layer in layers.iter().filter(|layer| !layer.items.is_empty()) {
        let mask =
            rasterize_layer(&layer.items, canvas, tol_nm).ok_or_else(|| pixmap_error(canvas))?;
        blend(image.data_mut(), mask.data(), layer.style);
    }
    image
        .encode_png()
        .map_err(|e| format!("PNG encoding failed: {e}"))
}

fn pixmap_error(canvas: &CanvasTransform) -> String {
    format!(
        "cannot allocate a {}x{} pixel image",
        canvas.width_px(),
        canvas.height_px()
    )
}

/// 把一层按固定 alpha 合到图像上（RGBA 字节，图像 alpha 恒为 255）。
fn blend(image: &mut [u8], mask: &[u8], style: Style) {
    let src = style.rgb_array();
    let alpha = u32::from(style.alpha);
    let (pixels, _) = image.as_chunks_mut::<4>();
    let (covers, _) = mask.as_chunks::<4>();
    for (dst, cover) in pixels.iter_mut().zip(covers) {
        let coverage = u32::from(cover[3]);
        if coverage == 0 {
            continue;
        }
        let a = (alpha * coverage + 127) / 255;
        for (d, s) in dst.iter_mut().zip(src) {
            let mixed = (u32::from(s) * a + u32::from(*d) * (255 - a) + 127) / 255;
            *d = u8::try_from(mixed).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::palette::Rgb;

    #[test]
    fn blend_is_integer_alpha_over_white() {
        let mut image = vec![255u8; 8];
        let mask = [0, 0, 0, 0, 255, 255, 255, 255];
        let style = Style {
            rgb: Rgb(241, 145, 86),
            alpha: 220,
        };
        blend(&mut image, &mask, style);
        // 未覆盖的像素不变；覆盖的像素 (c·220 + 255·35 + 127) / 255
        assert_eq!(image, [255, 255, 255, 255, 243, 160, 109, 255]);
    }
}
