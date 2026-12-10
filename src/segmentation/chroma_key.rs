use crate::config::BackgroundConfig;
use crate::segmentation::AlphaMask;
use crate::video::{PixelFormat, VideoFrame};

#[inline]
pub fn rgb_to_bt709_cbcr(r: f32, g: f32, b: f32) -> (f32, f32) {
    let cb = -0.1146 * r - 0.3854 * g + 0.5000 * b;
    let cr = 0.5000 * r - 0.4542 * g - 0.0458 * b;
    (cb, cr)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 + 1e-5 {
        if x >= edge0 { 1.0 } else { 0.0 }
    } else {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

#[inline]
pub fn chroma_alpha_from_cbcr(
    cb: f32,
    cr: f32,
    key_cb: f32,
    key_cr: f32,
    similarity: f32,
    smoothness: f32,
) -> f32 {
    let dcb = cb - key_cb;
    let dcr = cr - key_cr;
    let dist = (dcb * dcb + dcr * dcr).sqrt();
    smoothstep(
        similarity.clamp(0.01, 1.0),
        similarity.clamp(0.01, 1.0) + smoothness.max(0.0),
        dist,
    )
}

/// Computes an `AlphaMask` from tightly packed or strided `NV12` bytes using classic YCbCr chroma keying.
pub fn classic_chroma_key_nv12(
    nv12: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    sequence: u64,
    cfg: &BackgroundConfig,
) -> AlphaMask {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || nv12.len() < h * stride {
        return AlphaMask::empty(width, height, sequence, "ChromaKey");
    }

    let (key_cb, key_cr) = rgb_to_bt709_cbcr(
        cfg.chroma_key_rgb[0] as f32 / 255.0,
        cfg.chroma_key_rgb[1] as f32 / 255.0,
        cfg.chroma_key_rgb[2] as f32 / 255.0,
    );

    let uv_base = h * stride;
    let uv_h = h / 2;
    let mut out = vec![255u8; w * h];

    for y in 0..h {
        let uv_y = (y / 2).min(uv_h.saturating_sub(1));
        let uv_row_off = uv_base + uv_y * stride;
        let out_row = &mut out[y * w..(y + 1) * w];
        for (x, dst) in out_row.iter_mut().enumerate() {
            let uv_idx = uv_row_off + (x / 2) * 2;
            let u = nv12.get(uv_idx).copied().unwrap_or(128);
            let v = nv12.get(uv_idx + 1).copied().unwrap_or(128);
            let cb = (u as f32 - 128.0) / 224.0;
            let cr = (v as f32 - 128.0) / 224.0;
            let mut a = chroma_alpha_from_cbcr(
                cb,
                cr,
                key_cb,
                key_cr,
                cfg.chroma_similarity,
                cfg.chroma_smoothness,
            );
            if cfg.invert_mask {
                a = 1.0 - a;
            }
            *dst = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    AlphaMask {
        width,
        height,
        data: out,
        frame_sequence: sequence,
        inference_ms: 0.0,
        provider_label: "ChromaKey".to_string(),
    }
}

/// Computes an `AlphaMask` from any `VideoFrame` pixel format using classic YCbCr chroma keying.
pub fn classic_chroma_key_frame(frame: &VideoFrame, cfg: &BackgroundConfig) -> AlphaMask {
    if frame.format == PixelFormat::Nv12 {
        return classic_chroma_key_nv12(
            &frame.data,
            frame.width,
            frame.height,
            frame.stride,
            frame.sequence,
            cfg,
        );
    }

    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 {
        return AlphaMask::empty(frame.width, frame.height, frame.sequence, "ChromaKey");
    }

    let (key_cb, key_cr) = rgb_to_bt709_cbcr(
        cfg.chroma_key_rgb[0] as f32 / 255.0,
        cfg.chroma_key_rgb[1] as f32 / 255.0,
        cfg.chroma_key_rgb[2] as f32 / 255.0,
    );

    let mut out = vec![255u8; w * h];
    match frame.format {
        PixelFormat::Yuy2 => {
            for y in 0..h {
                let row = &frame.data[y * frame.stride..];
                let out_row = &mut out[y * w..(y + 1) * w];
                for (x, dst) in out_row.iter_mut().enumerate() {
                    let pair = (x / 2) * 4;
                    let u = row.get(pair + 1).copied().unwrap_or(128);
                    let v = row.get(pair + 3).copied().unwrap_or(128);
                    let cb = (u as f32 - 128.0) / 224.0;
                    let cr = (v as f32 - 128.0) / 224.0;
                    let mut a = chroma_alpha_from_cbcr(
                        cb,
                        cr,
                        key_cb,
                        key_cr,
                        cfg.chroma_similarity,
                        cfg.chroma_smoothness,
                    );
                    if cfg.invert_mask {
                        a = 1.0 - a;
                    }
                    *dst = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        PixelFormat::Bgra | PixelFormat::Rgba => {
            let is_bgra = frame.format == PixelFormat::Bgra;
            for y in 0..h {
                let row = &frame.data[y * frame.stride..];
                let out_row = &mut out[y * w..(y + 1) * w];
                for (x, dst) in out_row.iter_mut().enumerate() {
                    let o = x * 4;
                    let (r, g, b) = if is_bgra {
                        (
                            row.get(o + 2).copied().unwrap_or(0),
                            row.get(o + 1).copied().unwrap_or(0),
                            row.get(o).copied().unwrap_or(0),
                        )
                    } else {
                        (
                            row.get(o).copied().unwrap_or(0),
                            row.get(o + 1).copied().unwrap_or(0),
                            row.get(o + 2).copied().unwrap_or(0),
                        )
                    };
                    let (cb, cr) =
                        rgb_to_bt709_cbcr(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                    let mut a = chroma_alpha_from_cbcr(
                        cb,
                        cr,
                        key_cb,
                        key_cr,
                        cfg.chroma_similarity,
                        cfg.chroma_smoothness,
                    );
                    if cfg.invert_mask {
                        a = 1.0 - a;
                    }
                    *dst = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        PixelFormat::Nv12 => unreachable!(),
    }

    AlphaMask {
        width: frame.width,
        height: frame.height,
        data: out,
        frame_sequence: frame.sequence,
        inference_ms: 0.0,
        provider_label: "ChromaKey".to_string(),
    }
}

/// Applies directional chroma spill suppression in-place on a tightly packed NV12 buffer.
pub fn apply_spill_reduction_nv12(
    nv12: &mut [u8],
    width: u32,
    height: u32,
    key_rgb: [u8; 3],
    spill_reduction: f32,
) {
    let spill = spill_reduction.clamp(0.0, 1.0);
    if spill <= 1e-4 {
        return;
    }
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    if w == 0 || h == 0 || nv12.len() < w * h + w * (h / 2) {
        return;
    }

    let (key_cb, key_cr) = rgb_to_bt709_cbcr(
        key_rgb[0] as f32 / 255.0,
        key_rgb[1] as f32 / 255.0,
        key_rgb[2] as f32 / 255.0,
    );
    let key_len = (key_cb * key_cb + key_cr * key_cr).sqrt();
    if key_len < 1e-4 {
        return;
    }
    let k_nx = key_cb / key_len;
    let k_ny = key_cr / key_len;

    let uv_base = w * h;
    let uv_h = h / 2;
    for uy in 0..uv_h {
        let row = &mut nv12[uv_base + uy * w..uv_base + (uy + 1) * w];
        for pair in row.as_chunks_mut::<2>().0 {
            let cb = (pair[0] as f32 - 128.0) / 224.0;
            let cr = (pair[1] as f32 - 128.0) / 224.0;
            let proj = cb * k_nx + cr * k_ny;
            if proj > 0.0 {
                let remove = proj * spill;
                let new_cb = cb - k_nx * remove;
                let new_cr = cr - k_ny * remove;
                pair[0] = (new_cb * 224.0 + 128.0).round().clamp(16.0, 240.0) as u8;
                pair[1] = (new_cr * 224.0 + 128.0).round().clamp(16.0, 240.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::convert::rgba_to_nv12;
    use std::time::Instant;

    #[test]
    fn classic_chroma_key_keys_green_and_preserves_skin_tone() {
        let cfg = BackgroundConfig {
            chroma_key_rgb: [0, 177, 64],
            chroma_similarity: 0.22,
            chroma_smoothness: 0.08,
            ..Default::default()
        };

        // 4x4 RGBA image: left 2 cols = green screen [0, 177, 64], right 2 cols = warm skin [220, 160, 130]
        let mut rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 0..4 {
                let off = (y * 4 + x) * 4;
                if x < 2 {
                    rgba[off] = 0;
                    rgba[off + 1] = 177;
                    rgba[off + 2] = 64;
                } else {
                    rgba[off] = 220;
                    rgba[off + 1] = 160;
                    rgba[off + 2] = 130;
                }
                rgba[off + 3] = 255;
            }
        }

        let frame_rgba = VideoFrame {
            width: 4,
            height: 4,
            stride: 16,
            format: PixelFormat::Rgba,
            timestamp_hns: 0,
            captured_at: Instant::now(),
            interlaced: false,
            sequence: 1,
            data: rgba.clone(),
        };
        let mask_rgba = classic_chroma_key_frame(&frame_rgba, &cfg);
        assert_eq!(mask_rgba.data[0], 0);
        assert_eq!(mask_rgba.data[3], 255);

        let (nv12, stride) = rgba_to_nv12(&rgba, 4, 4, 16);
        let mask_nv12 = classic_chroma_key_nv12(&nv12, 4, 4, stride, 1, &cfg);
        assert!(mask_nv12.data[0] < 10);
        assert!(mask_nv12.data[3] > 245);
    }
}
