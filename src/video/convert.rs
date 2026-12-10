use crate::video::{PixelFormat, VideoFrame};

#[inline]
pub fn nv12_stride(width: u32) -> usize {
    (width as usize).div_ceil(2) * 2
}

#[inline]
pub fn rgb_to_yuv_bt709_limited(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let y = (16.0 + 0.1826 * rf + 0.6142 * gf + 0.0620 * bf).clamp(16.0, 235.0);
    let u = (128.0 - 0.1006 * rf - 0.3386 * gf + 0.4392 * bf).clamp(16.0, 240.0);
    let v = (128.0 + 0.4392 * rf - 0.3989 * gf - 0.0403 * bf).clamp(16.0, 240.0);
    (y as u8, u as u8, v as u8)
}

#[inline]
fn yuv_bt709_limited_to_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    let yf = (y as f32 - 16.0) * (255.0 / 219.0);
    let cb = (u as f32 - 128.0) * (255.0 / 224.0);
    let cr = (v as f32 - 128.0) * (255.0 / 224.0);
    let r = (yf + 1.5748 * cr).clamp(0.0, 255.0) as u8;
    let g = (yf - 0.187324 * cb - 0.468124 * cr).clamp(0.0, 255.0) as u8;
    let b = (yf + 1.8556 * cb).clamp(0.0, 255.0) as u8;
    [r, g, b]
}

fn alloc_nv12(width: u32, height: u32) -> (Vec<u8>, usize, usize) {
    let stride = nv12_stride(width);
    let h = height as usize;
    let uv_h = h.div_ceil(2);
    let buf = vec![128u8; stride * (h + uv_h)];
    (buf, stride, h * stride)
}

pub fn yuy2_to_nv12(src: &[u8], width: u32, height: u32, src_stride: usize) -> (Vec<u8>, usize) {
    let w = width as usize;
    let h = height as usize;
    let (mut dst, dst_stride, uv_offset) = alloc_nv12(width, height);
    if w == 0 || h == 0 {
        return (dst, dst_stride);
    }

    let (y_plane, uv_plane) = dst.split_at_mut(uv_offset);
    for y in 0..h {
        let src_row = &src[y * src_stride..];
        let y_row = &mut y_plane[y * dst_stride..(y + 1) * dst_stride];
        let write_uv = (y & 1) == 0;
        let next_src_row = if write_uv && y + 1 < h {
            Some(&src[(y + 1) * src_stride..])
        } else {
            None
        };

        let pairs = w / 2;
        for p in 0..pairs {
            let off = p * 4;
            let y0 = src_row[off];
            let u0 = src_row[off + 1];
            let y1 = src_row[off + 2];
            let v0 = src_row[off + 3];
            y_row[p * 2] = y0;
            y_row[p * 2 + 1] = y1;

            if write_uv {
                let (u, v) = if let Some(nr) = next_src_row {
                    (
                        ((u0 as u16 + nr[off + 1] as u16) / 2) as u8,
                        ((v0 as u16 + nr[off + 3] as u16) / 2) as u8,
                    )
                } else {
                    (u0, v0)
                };
                let uv_row = &mut uv_plane[(y / 2) * dst_stride..];
                uv_row[p * 2] = u;
                uv_row[p * 2 + 1] = v;
            }
        }

        // Handle trailing odd pixel column if width is odd
        if (w & 1) == 1 {
            let p = pairs;
            let off = p * 4;
            if off + 3 < src_row.len() {
                y_row[w - 1] = src_row[off];
                if write_uv {
                    let uv_row = &mut uv_plane[(y / 2) * dst_stride..];
                    uv_row[p * 2] = src_row[off + 1];
                    uv_row[p * 2 + 1] = src_row[off + 3];
                }
            }
        }
    }

    (dst, dst_stride)
}

pub fn uyvy_to_nv12(src: &[u8], width: u32, height: u32, src_stride: usize) -> (Vec<u8>, usize) {
    let w = width as usize;
    let h = height as usize;
    let (mut dst, dst_stride, uv_offset) = alloc_nv12(width, height);
    if w == 0 || h == 0 {
        return (dst, dst_stride);
    }

    let (y_plane, uv_plane) = dst.split_at_mut(uv_offset);
    for y in 0..h {
        let src_row = &src[y * src_stride..];
        let y_row = &mut y_plane[y * dst_stride..(y + 1) * dst_stride];
        let write_uv = (y & 1) == 0;
        let next_src_row = if write_uv && y + 1 < h {
            Some(&src[(y + 1) * src_stride..])
        } else {
            None
        };

        let pairs = w / 2;
        for p in 0..pairs {
            let off = p * 4;
            let u0 = src_row[off];
            let y0 = src_row[off + 1];
            let v0 = src_row[off + 2];
            let y1 = src_row[off + 3];
            y_row[p * 2] = y0;
            y_row[p * 2 + 1] = y1;

            if write_uv {
                let (u, v) = if let Some(nr) = next_src_row {
                    (
                        ((u0 as u16 + nr[off] as u16) / 2) as u8,
                        ((v0 as u16 + nr[off + 2] as u16) / 2) as u8,
                    )
                } else {
                    (u0, v0)
                };
                let uv_row = &mut uv_plane[(y / 2) * dst_stride..];
                uv_row[p * 2] = u;
                uv_row[p * 2 + 1] = v;
            }
        }
    }

    (dst, dst_stride)
}

pub fn bgra_to_nv12(src: &[u8], width: u32, height: u32, src_stride: usize) -> (Vec<u8>, usize) {
    rgba_or_bgra_to_nv12(src, width, height, src_stride, true)
}

pub fn rgba_to_nv12(src: &[u8], width: u32, height: u32, src_stride: usize) -> (Vec<u8>, usize) {
    rgba_or_bgra_to_nv12(src, width, height, src_stride, false)
}

fn rgba_or_bgra_to_nv12(
    src: &[u8],
    width: u32,
    height: u32,
    src_stride: usize,
    is_bgra: bool,
) -> (Vec<u8>, usize) {
    let w = width as usize;
    let h = height as usize;
    let (mut dst, dst_stride, uv_offset) = alloc_nv12(width, height);
    if w == 0 || h == 0 {
        return (dst, dst_stride);
    }

    let (y_plane, uv_plane) = dst.split_at_mut(uv_offset);
    for y in 0..h {
        let src_row = &src[y * src_stride..];
        let y_row = &mut y_plane[y * dst_stride..(y + 1) * dst_stride];
        for x in 0..w {
            let off = x * 4;
            let (r, g, b) = if is_bgra {
                (src_row[off + 2], src_row[off + 1], src_row[off])
            } else {
                (src_row[off], src_row[off + 1], src_row[off + 2])
            };
            let (yv, u, v) = rgb_to_yuv_bt709_limited(r, g, b);
            y_row[x] = yv;
            if (y & 1) == 0 && (x & 1) == 0 {
                let uv_row = &mut uv_plane[(y / 2) * dst_stride..];
                uv_row[x] = u;
                uv_row[x + 1] = v;
            }
        }
    }
    (dst, dst_stride)
}

pub fn rgb24_to_nv12(
    src: &[u8],
    width: u32,
    height: u32,
    src_stride: usize,
    is_bgr: bool,
) -> (Vec<u8>, usize) {
    let w = width as usize;
    let h = height as usize;
    let (mut dst, dst_stride, uv_offset) = alloc_nv12(width, height);
    if w == 0 || h == 0 {
        return (dst, dst_stride);
    }

    let (y_plane, uv_plane) = dst.split_at_mut(uv_offset);
    for y in 0..h {
        let src_row = &src[y * src_stride..];
        let y_row = &mut y_plane[y * dst_stride..(y + 1) * dst_stride];
        for x in 0..w {
            let off = x * 3;
            let (r, g, b) = if is_bgr {
                (src_row[off + 2], src_row[off + 1], src_row[off])
            } else {
                (src_row[off], src_row[off + 1], src_row[off + 2])
            };
            let (yv, u, v) = rgb_to_yuv_bt709_limited(r, g, b);
            y_row[x] = yv;
            if (y & 1) == 0 && (x & 1) == 0 {
                let uv_row = &mut uv_plane[(y / 2) * dst_stride..];
                uv_row[x] = u;
                uv_row[x + 1] = v;
            }
        }
    }
    (dst, dst_stride)
}

pub fn nv12_to_rgb24(src: &[u8], width: u32, height: u32, src_stride: usize) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    if w == 0 || h == 0 {
        return rgb;
    }
    let uv_base = h * src_stride;
    for y in 0..h {
        let y_row = &src[y * src_stride..];
        let uv_row = &src[uv_base + (y / 2) * src_stride..];
        let out_row = &mut rgb[y * w * 3..(y + 1) * w * 3];
        for (x, &y_cell) in y_row.iter().enumerate().take(w) {
            let uv_idx = (x / 2) * 2;
            let u = uv_row.get(uv_idx).copied().unwrap_or(128);
            let v = uv_row.get(uv_idx + 1).copied().unwrap_or(128);
            let [r, g, b] = yuv_bt709_limited_to_rgb(y_cell, u, v);
            let o = x * 3;
            out_row[o] = r;
            out_row[o + 1] = g;
            out_row[o + 2] = b;
        }
    }
    rgb
}

pub fn yuy2_to_rgb24(src: &[u8], width: u32, height: u32, src_stride: usize) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        let row = &src[y * src_stride..];
        let out = &mut rgb[y * w * 3..(y + 1) * w * 3];
        for x in 0..w {
            let pair = (x / 2) * 4;
            let y_val = if (x & 1) == 0 {
                row[pair]
            } else {
                row[pair + 2]
            };
            let u = row[pair + 1];
            let v = row[pair + 3];
            let [r, g, b] = yuv_bt709_limited_to_rgb(y_val, u, v);
            let o = x * 3;
            out[o] = r;
            out[o + 1] = g;
            out[o + 2] = b;
        }
    }
    rgb
}

pub fn frame_to_rgb24(frame: &VideoFrame) -> Vec<u8> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    match frame.format {
        PixelFormat::Nv12 => nv12_to_rgb24(&frame.data, frame.width, frame.height, frame.stride),
        PixelFormat::Yuy2 => yuy2_to_rgb24(&frame.data, frame.width, frame.height, frame.stride),
        PixelFormat::Rgba => {
            let mut out = vec![0u8; w * h * 3];
            for y in 0..h {
                let row = &frame.data[y * frame.stride..];
                let dst = &mut out[y * w * 3..(y + 1) * w * 3];
                for x in 0..w {
                    dst[x * 3] = row[x * 4];
                    dst[x * 3 + 1] = row[x * 4 + 1];
                    dst[x * 3 + 2] = row[x * 4 + 2];
                }
            }
            out
        }
        PixelFormat::Bgra => {
            let mut out = vec![0u8; w * h * 3];
            for y in 0..h {
                let row = &frame.data[y * frame.stride..];
                let dst = &mut out[y * w * 3..(y + 1) * w * 3];
                for x in 0..w {
                    dst[x * 3] = row[x * 4 + 2];
                    dst[x * 3 + 1] = row[x * 4 + 1];
                    dst[x * 3 + 2] = row[x * 4];
                }
            }
            out
        }
    }
}

/// Converts any `VideoFrame` into tightly packed `NV12` cropped to even dimensions `(target_w, target_h)`.
pub fn frame_to_even_nv12(frame: &VideoFrame, target_w: u32, target_h: u32) -> Vec<u8> {
    let w = (target_w & !1).min(frame.width & !1).max(2) as usize;
    let h = (target_h & !1).min(frame.height & !1).max(2) as usize;

    if frame.format == PixelFormat::Nv12
        && frame.width as usize == w
        && frame.height as usize == h
        && frame.stride == w
    {
        return frame.data[..w * h + w * (h / 2)].to_vec();
    }

    match frame.format {
        PixelFormat::Nv12 => {
            let mut out = vec![0u8; w * h + w * (h / 2)];
            for y in 0..h {
                let src_off = y * frame.stride;
                out[y * w..(y + 1) * w].copy_from_slice(&frame.data[src_off..src_off + w]);
            }
            let src_uv_base = frame.height as usize * frame.stride;
            let dst_uv_base = w * h;
            for y in 0..(h / 2) {
                let src_off = src_uv_base + y * frame.stride;
                out[dst_uv_base + y * w..dst_uv_base + (y + 1) * w]
                    .copy_from_slice(&frame.data[src_off..src_off + w]);
            }
            out
        }
        PixelFormat::Yuy2 => yuy2_to_nv12(&frame.data, w as u32, h as u32, frame.stride).0,
        PixelFormat::Bgra => bgra_to_nv12(&frame.data, w as u32, h as u32, frame.stride).0,
        PixelFormat::Rgba => rgba_to_nv12(&frame.data, w as u32, h as u32, frame.stride).0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuy2_and_bgra_and_rgb24_to_nv12_with_padding_and_odd_dims() {
        // Odd dimensions 17x13 with padded stride
        let w = 17u32;
        let h = 13u32;

        // BGRA padded stride (e.g. 17*4 + 12 = 80)
        let bgra_stride = 80;
        let mut bgra = vec![0u8; bgra_stride * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let o = y * bgra_stride + x * 4;
                bgra[o] = 200; // B
                bgra[o + 1] = 100; // G
                bgra[o + 2] = 50; // R
                bgra[o + 3] = 255;
            }
        }
        let (nv12_b, stride_b) = bgra_to_nv12(&bgra, w, h, bgra_stride);
        assert_eq!(stride_b, 18);
        let rgb_b = nv12_to_rgb24(&nv12_b, w, h, stride_b);
        assert_eq!(rgb_b.len(), (w * h * 3) as usize);
        // Check interior pixel color fidelity
        let idx = (5 * w as usize + 6) * 3;
        assert!((rgb_b[idx] as i32 - 50).abs() <= 6);
        assert!((rgb_b[idx + 1] as i32 - 100).abs() <= 6);
        assert!((rgb_b[idx + 2] as i32 - 200).abs() <= 6);

        // RGB24 padded stride
        let rgb_stride = 64;
        let mut rgb24 = vec![0u8; rgb_stride * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let o = y * rgb_stride + x * 3;
                rgb24[o] = 220;
                rgb24[o + 1] = 40;
                rgb24[o + 2] = 60;
            }
        }
        let (nv12_r, stride_r) = rgb24_to_nv12(&rgb24, w, h, rgb_stride, false);
        let rgb_out = nv12_to_rgb24(&nv12_r, w, h, stride_r);
        assert!((rgb_out[idx] as i32 - 220).abs() <= 6);
        assert!((rgb_out[idx + 1] as i32 - 40).abs() <= 6);

        // YUY2 even 16x12 with padded stride (40 bytes instead of 32)
        let yuy2_stride = 40;
        let mut yuy2 = vec![0u8; yuy2_stride * 12];
        for y in 0..12 {
            for p in 0..8 {
                let o = y * yuy2_stride + p * 4;
                yuy2[o] = 180;
                yuy2[o + 1] = 90;
                yuy2[o + 2] = 180;
                yuy2[o + 3] = 200;
            }
        }
        let (nv12_y, stride_y) = yuy2_to_nv12(&yuy2, 16, 12, yuy2_stride);
        assert_eq!(stride_y, 16);
        assert_eq!(nv12_y[0], 180);
        assert_eq!(nv12_y[16 * 12], 90);
        assert_eq!(nv12_y[16 * 12 + 1], 200);
    }
}
