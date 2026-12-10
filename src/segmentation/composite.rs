use crate::segmentation::{AlphaMask, BackgroundImage};
use crate::video::convert::rgb_to_yuv_bt709_limited;

#[inline]
fn sample_mask_bilinear(mask: &AlphaMask, x: usize, y: usize, dst_w: usize, dst_h: usize) -> u8 {
    let mw = mask.width as usize;
    let mh = mask.height as usize;
    if mw == 0 || mh == 0 || mask.data.len() < mw * mh {
        return 255;
    }
    if mw == dst_w && mh == dst_h {
        return mask.data[y * mw + x];
    }

    let fx =
        ((x as f32 + 0.5) * (mw as f32 / dst_w.max(1) as f32) - 0.5).clamp(0.0, (mw - 1) as f32);
    let fy =
        ((y as f32 + 0.5) * (mh as f32 / dst_h.max(1) as f32) - 0.5).clamp(0.0, (mh - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(mw - 1);
    let y1 = (y0 + 1).min(mh - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let v00 = mask.data[y0 * mw + x0] as f32;
    let v10 = mask.data[y0 * mw + x1] as f32;
    let v01 = mask.data[y1 * mw + x0] as f32;
    let v11 = mask.data[y1 * mw + x1] as f32;

    let top = v00 + (v10 - v00) * tx;
    let bot = v01 + (v11 - v01) * tx;
    (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn blend_u8(bg: u8, fg: u8, alpha_u8: u8) -> u8 {
    let a = alpha_u8 as u32;
    let inv = 255 - a;
    ((fg as u32 * a + bg as u32 * inv + 127) / 255) as u8
}

/// Pre-scales a `BackgroundImage` (RGBA) to tightly packed even `(target_w, target_h)` `NV12`.
pub fn bg_image_to_nv12(img: &BackgroundImage, target_w: u32, target_h: u32) -> Vec<u8> {
    let w = (target_w & !1).max(2) as usize;
    let h = (target_h & !1).max(2) as usize;
    let y_size = w * h;
    let uv_size = w * (h / 2);
    let mut out = vec![128u8; y_size + uv_size];

    let sw = img.width as usize;
    let sh = img.height as usize;
    if sw == 0 || sh == 0 || img.rgba.len() < sw * sh * 4 {
        return out;
    }

    let (y_plane, uv_plane) = out.split_at_mut(y_size);
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * (sh as f32 / h as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = fy - y0 as f32;
        let y_row = &mut y_plane[y * w..(y + 1) * w];
        let write_uv = (y & 1) == 0;

        for x in 0..w {
            let fx = ((x as f32 + 0.5) * (sw as f32 / w as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = fx - x0 as f32;

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;

            let interp = |ch: usize| -> u8 {
                let c00 = img.rgba[i00 + ch] as f32;
                let c10 = img.rgba[i10 + ch] as f32;
                let c01 = img.rgba[i01 + ch] as f32;
                let c11 = img.rgba[i11 + ch] as f32;
                let top = c00 + (c10 - c00) * tx;
                let bot = c01 + (c11 - c01) * tx;
                (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8
            };

            let (yv, u, v) = rgb_to_yuv_bt709_limited(interp(0), interp(1), interp(2));
            y_row[x] = yv;
            if write_uv && (x & 1) == 0 {
                let uv_row = &mut uv_plane[(y / 2) * w..];
                uv_row[x] = u;
                uv_row[x + 1] = v;
            }
        }
    }

    out
}

/// Composites `src_nv12` over a solid RGB background color into tightly packed `out_nv12`.
pub fn composite_nv12_solid_color(
    src_nv12: &[u8],
    width: u32,
    height: u32,
    mask: &AlphaMask,
    solid_rgb: [u8; 3],
    out_nv12: &mut Vec<u8>,
) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let y_size = w * h;
    let uv_size = w * (h / 2);
    let total = y_size + uv_size;
    out_nv12.resize(total, 128);
    if w == 0 || h == 0 || src_nv12.len() < total {
        return;
    }

    let (bg_y, bg_u, bg_v) = rgb_to_yuv_bt709_limited(solid_rgb[0], solid_rgb[1], solid_rgb[2]);
    let same_dims =
        mask.width as usize == w && mask.height as usize == h && mask.data.len() >= y_size;

    if same_dims {
        for i in 0..y_size {
            out_nv12[i] = blend_u8(bg_y, src_nv12[i], mask.data[i]);
        }
        let uv_h = h / 2;
        for uy in 0..uv_h {
            let y0 = uy * 2;
            let uv_off = y_size + uy * w;
            for ux in 0..(w / 2) {
                let x0 = ux * 2;
                let a = ((mask.data[y0 * w + x0] as u16
                    + mask.data[y0 * w + x0 + 1] as u16
                    + mask.data[(y0 + 1) * w + x0] as u16
                    + mask.data[(y0 + 1) * w + x0 + 1] as u16)
                    / 4) as u8;
                let idx = uv_off + ux * 2;
                out_nv12[idx] = blend_u8(bg_u, src_nv12[idx], a);
                out_nv12[idx + 1] = blend_u8(bg_v, src_nv12[idx + 1], a);
            }
        }
    } else {
        for y in 0..h {
            let row_off = y * w;
            for x in 0..w {
                let a = sample_mask_bilinear(mask, x, y, w, h);
                out_nv12[row_off + x] = blend_u8(bg_y, src_nv12[row_off + x], a);
            }
        }
        let uv_h = h / 2;
        for uy in 0..uv_h {
            let uv_off = y_size + uy * w;
            let sy = uy * 2;
            for ux in 0..(w / 2) {
                let sx = ux * 2;
                let a = sample_mask_bilinear(mask, sx, sy, w, h);
                let idx = uv_off + ux * 2;
                out_nv12[idx] = blend_u8(bg_u, src_nv12[idx], a);
                out_nv12[idx + 1] = blend_u8(bg_v, src_nv12[idx + 1], a);
            }
        }
    }
}

/// Composites `src_nv12` over pre-converted `bg_nv12` (same dimensions) into `out_nv12`.
pub fn composite_nv12_image(
    src_nv12: &[u8],
    bg_nv12: &[u8],
    width: u32,
    height: u32,
    mask: &AlphaMask,
    out_nv12: &mut Vec<u8>,
) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let y_size = w * h;
    let uv_size = w * (h / 2);
    let total = y_size + uv_size;
    out_nv12.resize(total, 128);
    if w == 0 || h == 0 || src_nv12.len() < total || bg_nv12.len() < total {
        return;
    }

    let same_dims =
        mask.width as usize == w && mask.height as usize == h && mask.data.len() >= y_size;
    if same_dims {
        for i in 0..y_size {
            out_nv12[i] = blend_u8(bg_nv12[i], src_nv12[i], mask.data[i]);
        }
        let uv_h = h / 2;
        for uy in 0..uv_h {
            let y0 = uy * 2;
            let uv_off = y_size + uy * w;
            for ux in 0..(w / 2) {
                let x0 = ux * 2;
                let a = ((mask.data[y0 * w + x0] as u16
                    + mask.data[y0 * w + x0 + 1] as u16
                    + mask.data[(y0 + 1) * w + x0] as u16
                    + mask.data[(y0 + 1) * w + x0 + 1] as u16)
                    / 4) as u8;
                let idx = uv_off + ux * 2;
                out_nv12[idx] = blend_u8(bg_nv12[idx], src_nv12[idx], a);
                out_nv12[idx + 1] = blend_u8(bg_nv12[idx + 1], src_nv12[idx + 1], a);
            }
        }
    } else {
        for y in 0..h {
            let row_off = y * w;
            for x in 0..w {
                let a = sample_mask_bilinear(mask, x, y, w, h);
                out_nv12[row_off + x] = blend_u8(bg_nv12[row_off + x], src_nv12[row_off + x], a);
            }
        }
        let uv_h = h / 2;
        for uy in 0..uv_h {
            let uv_off = y_size + uy * w;
            let sy = uy * 2;
            for ux in 0..(w / 2) {
                let sx = ux * 2;
                let a = sample_mask_bilinear(mask, sx, sy, w, h);
                let idx = uv_off + ux * 2;
                out_nv12[idx] = blend_u8(bg_nv12[idx], src_nv12[idx], a);
                out_nv12[idx + 1] = blend_u8(bg_nv12[idx + 1], src_nv12[idx + 1], a);
            }
        }
    }
}

/// Composites `src_nv12` over a blurred version of itself (4x downscale + separable box blur + bilinear upscale).
pub fn composite_nv12_blur(
    src_nv12: &[u8],
    width: u32,
    height: u32,
    mask: &AlphaMask,
    blur_radius: u32,
    out_nv12: &mut Vec<u8>,
) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let y_size = w * h;
    let uv_size = w * (h / 2);
    let total = y_size + uv_size;
    out_nv12.resize(total, 128);
    if w == 0 || h == 0 || src_nv12.len() < total {
        return;
    }

    let ds_w = (w / 4).max(2);
    let ds_h = (h / 4).max(2);
    let mut ds_y = vec![0u8; ds_w * ds_h];
    let mut ds_u = vec![128u8; ds_w * ds_h];
    let mut ds_v = vec![128u8; ds_w * ds_h];

    for dy in 0..ds_h {
        let sy = (dy * h / ds_h).min(h - 1);
        let suv_y = (sy / 2).min(h / 2 - 1);
        for dx in 0..ds_w {
            let sx = (dx * w / ds_w).min(w - 1);
            let suv_x = (sx / 2) * 2;
            ds_y[dy * ds_w + dx] = src_nv12[sy * w + sx];
            ds_u[dy * ds_w + dx] = src_nv12[y_size + suv_y * w + suv_x];
            ds_v[dy * ds_w + dx] = src_nv12[y_size + suv_y * w + suv_x + 1];
        }
    }

    let r = (blur_radius / 4).clamp(1, 12) as usize;
    let blur_y = box_blur_2d(&ds_y, ds_w, ds_h, r);
    let blur_u = box_blur_2d(&ds_u, ds_w, ds_h, r);
    let blur_v = box_blur_2d(&ds_v, ds_w, ds_h, r);

    for y in 0..h {
        let row_off = y * w;
        for x in 0..w {
            let a = sample_mask_bilinear(mask, x, y, w, h);
            if a == 255 {
                out_nv12[row_off + x] = src_nv12[row_off + x];
            } else {
                let by = sample_u8_bilinear(&blur_y, ds_w, ds_h, x, y, w, h);
                out_nv12[row_off + x] = blend_u8(by, src_nv12[row_off + x], a);
            }
        }
    }

    let uv_h = h / 2;
    for uy in 0..uv_h {
        let uv_off = y_size + uy * w;
        let sy = uy * 2;
        for ux in 0..(w / 2) {
            let sx = ux * 2;
            let a = sample_mask_bilinear(mask, sx, sy, w, h);
            let idx = uv_off + ux * 2;
            if a == 255 {
                out_nv12[idx] = src_nv12[idx];
                out_nv12[idx + 1] = src_nv12[idx + 1];
            } else {
                let bu = sample_u8_bilinear(&blur_u, ds_w, ds_h, sx, sy, w, h);
                let bv = sample_u8_bilinear(&blur_v, ds_w, ds_h, sx, sy, w, h);
                out_nv12[idx] = blend_u8(bu, src_nv12[idx], a);
                out_nv12[idx + 1] = blend_u8(bv, src_nv12[idx + 1], a);
            }
        }
    }
}

fn box_blur_2d(src: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h];
    let mut dst = vec![0u8; w * h];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out_row = &mut tmp[y * w..(y + 1) * w];
        for (x, out) in out_row.iter_mut().enumerate() {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r).min(w - 1);
            let sum: u32 = row[x0..=x1].iter().map(|&v| v as u32).sum();
            *out = (sum / (x1 - x0 + 1) as u32) as u8;
        }
    }
    for y in 0..h {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r).min(h - 1);
        let cnt = (y1 - y0 + 1) as u32;
        for x in 0..w {
            let mut sum = 0u32;
            for sy in y0..=y1 {
                sum += tmp[sy * w + x] as u32;
            }
            dst[y * w + x] = (sum / cnt) as u8;
        }
    }
    dst
}

#[inline]
fn sample_u8_bilinear(
    buf: &[u8],
    sw: usize,
    sh: usize,
    x: usize,
    y: usize,
    dst_w: usize,
    dst_h: usize,
) -> u8 {
    let fx =
        ((x as f32 + 0.5) * (sw as f32 / dst_w.max(1) as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
    let fy =
        ((y as f32 + 0.5) * (sh as f32 / dst_h.max(1) as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(sw - 1);
    let y1 = (y0 + 1).min(sh - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let v00 = buf[y0 * sw + x0] as f32;
    let v10 = buf[y0 * sw + x1] as f32;
    let v01 = buf[y1 * sw + x0] as f32;
    let v11 = buf[y1 * sw + x1] as f32;
    let top = v00 + (v10 - v00) * tx;
    let bot = v01 + (v11 - v01) * tx;
    (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8
}

/// Writes an `AlphaMask` as a grayscale `NV12` frame (Y = scaled mask `0..=255`, UV = `128`).
pub fn mask_to_nv12(mask: &AlphaMask, width: u32, height: u32, out_nv12: &mut Vec<u8>) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let y_size = w * h;
    let uv_size = w * (h / 2);
    let total = y_size + uv_size;
    out_nv12.resize(total, 128);
    if w == 0 || h == 0 {
        return;
    }

    if mask.width as usize == w && mask.height as usize == h && mask.data.len() >= y_size {
        out_nv12[..y_size].copy_from_slice(&mask.data[..y_size]);
    } else {
        for y in 0..h {
            let row_off = y * w;
            for x in 0..w {
                out_nv12[row_off + x] = sample_mask_bilinear(mask, x, y, w, h);
            }
        }
    }
    out_nv12[y_size..total].fill(128);
}

/// Composes a `2*W x H` tightly packed NV12 Side-by-Side Matte frame:
/// Left half `[0..W]` = clean `src_nv12`, Right half `[W..2*W]` = grayscale `mask`.
pub fn compose_side_by_side_nv12(
    src_nv12: &[u8],
    width: u32,
    height: u32,
    mask: &AlphaMask,
    out_nv12_2w: &mut Vec<u8>,
) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let out_w = w * 2;
    let y_size_src = w * h;
    let uv_size_src = w * (h / 2);
    let y_size_out = out_w * h;
    let uv_size_out = out_w * (h / 2);
    let total_out = y_size_out + uv_size_out;
    out_nv12_2w.resize(total_out, 128);

    if w == 0 || h == 0 || src_nv12.len() < y_size_src + uv_size_src {
        return;
    }

    let same_dims =
        mask.width as usize == w && mask.height as usize == h && mask.data.len() >= y_size_src;
    for y in 0..h {
        let src_row = &src_nv12[y * w..(y + 1) * w];
        let dst_row = &mut out_nv12_2w[y * out_w..(y + 1) * out_w];
        dst_row[..w].copy_from_slice(src_row);
        if same_dims {
            dst_row[w..out_w].copy_from_slice(&mask.data[y * w..(y + 1) * w]);
        } else {
            for x in 0..w {
                dst_row[w + x] = sample_mask_bilinear(mask, x, y, w, h);
            }
        }
    }

    let uv_h = h / 2;
    for uy in 0..uv_h {
        let src_uv = &src_nv12[y_size_src + uy * w..y_size_src + (uy + 1) * w];
        let dst_uv = &mut out_nv12_2w[y_size_out + uy * out_w..y_size_out + (uy + 1) * out_w];
        dst_uv[..w].copy_from_slice(src_uv);
        dst_uv[w..out_w].fill(128);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::convert::rgba_to_nv12;

    fn solid_rgba_nv12(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut raw = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            raw.extend_from_slice(&rgba);
        }
        rgba_to_nv12(&raw, w, h, w as usize * 4).0
    }

    fn split_half_mask(w: u32, h: u32) -> AlphaMask {
        let mut data = vec![0u8; (w * h) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                data[y * w as usize + x] = if x < (w as usize / 2) { 255 } else { 0 };
            }
        }
        AlphaMask {
            width: w,
            height: h,
            data,
            frame_sequence: 1,
            inference_ms: 0.0,
            provider_label: "Test".into(),
        }
    }

    #[test]
    fn composite_solid_color_green_and_magenta_exact_yuv() {
        let w = 8u32;
        let h = 8u32;
        let src = solid_rgba_nv12(w, h, [200, 120, 80, 255]);
        let mask = split_half_mask(w, h);

        let mut out_green = Vec::new();
        composite_nv12_solid_color(&src, w, h, &mask, [0, 255, 0], &mut out_green);
        let (gy, gu, gv) = rgb_to_yuv_bt709_limited(0, 255, 0);
        // Left side (mask=255) preserves source; right side (mask=0) has green
        assert_eq!(out_green[0], src[0]);
        assert_eq!(out_green[6], gy);
        let uv_base = (w * h) as usize;
        assert_eq!(out_green[uv_base + 6], gu);
        assert_eq!(out_green[uv_base + 7], gv);

        let mut out_magenta = Vec::new();
        composite_nv12_solid_color(&src, w, h, &mask, [255, 0, 255], &mut out_magenta);
        let (my, mu, mv) = rgb_to_yuv_bt709_limited(255, 0, 255);
        assert_eq!(out_magenta[6], my);
        assert_eq!(out_magenta[uv_base + 6], mu);
        assert_eq!(out_magenta[uv_base + 7], mv);
    }

    #[test]
    fn composite_image_and_blur_preserve_foreground_and_replace_background() {
        let w = 16u32;
        let h = 16u32;
        // Checkerboard source so blur differs from crisp pixels
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let off = (y * w as usize + x) * 4;
                let v = if ((x + y) & 1) == 0 { 220 } else { 30 };
                rgba[off] = v;
                rgba[off + 1] = v;
                rgba[off + 2] = v;
                rgba[off + 3] = 255;
            }
        }
        let src = rgba_to_nv12(&rgba, w, h, w as usize * 4).0;
        let mask = split_half_mask(w, h);

        // Image mode
        let bg_img = BackgroundImage {
            width: 4,
            height: 4,
            rgba: [10u8, 40, 200, 255].repeat(16),
            path: "bg.png".into(),
        };
        let bg_nv12 = bg_image_to_nv12(&bg_img, w, h);
        let mut out_img = Vec::new();
        composite_nv12_image(&src, &bg_nv12, w, h, &mask, &mut out_img);
        assert_eq!(out_img[2], src[2]);
        assert_eq!(out_img[12], bg_nv12[12]);

        // Blur mode
        let mut out_blur = Vec::new();
        composite_nv12_blur(&src, w, h, &mask, 16, &mut out_blur);
        assert_eq!(out_blur[2], src[2]);
        // Background checkerboard gets averaged toward mid-gray (~120)
        assert!((out_blur[12] as i32 - out_blur[13] as i32).abs() < 30);
    }

    #[test]
    fn mask_to_nv12_and_side_by_side_nv12_produce_expected_planes() {
        let w = 8u32;
        let h = 6u32;
        let src = solid_rgba_nv12(w, h, [180, 90, 40, 255]);
        let mask = split_half_mask(w, h);

        let mut matte = Vec::new();
        mask_to_nv12(&mask, w, h, &mut matte);
        assert_eq!(matte.len(), (w * h + w * (h / 2)) as usize);
        assert_eq!(matte[0], 255);
        assert_eq!(matte[6], 0);
        assert!(matte[(w * h) as usize..].iter().all(|&b| b == 128));

        let mut sbs = Vec::new();
        compose_side_by_side_nv12(&src, w, h, &mask, &mut sbs);
        let out_w = (w * 2) as usize;
        assert_eq!(sbs.len(), out_w * h as usize + out_w * (h as usize / 2));
        // Left half row 0 = src row 0
        assert_eq!(&sbs[0..w as usize], &src[0..w as usize]);
        // Right half row 0 = mask row 0 (left 255, right 0)
        assert_eq!(sbs[w as usize], 255);
        assert_eq!(sbs[w as usize + 6], 0);
        // Right half UV is neutral 128
        let uv_base = out_w * h as usize;
        assert!(
            sbs[uv_base + w as usize..uv_base + out_w]
                .iter()
                .all(|&b| b == 128)
        );
    }
}
