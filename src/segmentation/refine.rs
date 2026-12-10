#[derive(Debug, Clone, Default)]
pub struct MaskRefiner {
    prev_mask: Vec<f32>,
    prev_w: u32,
    prev_h: u32,
    scratch_a: Vec<f32>,
    scratch_b: Vec<f32>,
}

impl MaskRefiner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.prev_mask.clear();
        self.prev_w = 0;
        self.prev_h = 0;
    }

    /// Applies deterministic mask refinement in order:
    /// 1. Temporal EMA smoothing
    /// 2. Separable 1D erosion/dilation (`edge_shift_px` in `-8..=8`)
    /// 3. Threshold & softness smoothstep
    /// 4. Optional inversion
    ///
    /// Returns quantized `0..=255` R8 bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn refine(
        &mut self,
        raw: &[f32],
        width: u32,
        height: u32,
        threshold: f32,
        softness: f32,
        edge_shift_px: i32,
        temporal_smoothing: f32,
        invert_mask: bool,
    ) -> Vec<u8> {
        let w = width as usize;
        let h = height as usize;
        let len = w.saturating_mul(h);
        if len == 0 || raw.len() < len {
            return Vec::new();
        }

        self.scratch_a.resize(len, 0.0);
        let smooth = temporal_smoothing.clamp(0.0, 0.95);
        if smooth > 0.0
            && self.prev_w == width
            && self.prev_h == height
            && self.prev_mask.len() == len
        {
            let inv_s = 1.0 - smooth;
            for i in 0..len {
                let val = raw[i].clamp(0.0, 1.0);
                let ema = self.prev_mask[i] * smooth + val * inv_s;
                self.scratch_a[i] = ema;
            }
        } else {
            for i in 0..len {
                self.scratch_a[i] = raw[i].clamp(0.0, 1.0);
            }
        }

        if smooth > 0.0 {
            self.prev_mask.resize(len, 0.0);
            self.prev_mask.copy_from_slice(&self.scratch_a[..len]);
            self.prev_w = width;
            self.prev_h = height;
        } else {
            self.prev_w = 0;
            self.prev_h = 0;
        }

        let shift = edge_shift_px.clamp(-8, 8);
        if shift != 0 {
            let radius = shift.unsigned_abs() as usize;
            let is_dilate = shift > 0;
            self.scratch_b.resize(len, 0.0);
            morph_1d_horizontal(
                &self.scratch_a[..len],
                &mut self.scratch_b[..len],
                w,
                h,
                radius,
                is_dilate,
            );
            morph_1d_vertical(
                &self.scratch_b[..len],
                &mut self.scratch_a[..len],
                w,
                h,
                radius,
                is_dilate,
            );
        }

        let thresh = threshold.clamp(0.0, 1.0);
        let soft = softness.clamp(0.0, 1.0);
        let low = (thresh - soft * 0.5).clamp(0.0, 1.0);
        let high = (thresh + soft * 0.5).clamp(0.0, 1.0);

        let mut out = vec![0u8; len];
        if high <= low + 1e-6 {
            for i in 0..len {
                let mut v: f32 = if self.scratch_a[i] >= thresh {
                    1.0
                } else {
                    0.0
                };
                if invert_mask {
                    v = 1.0 - v;
                }
                out[i] = (v * 255.0).round() as u8;
            }
        } else {
            let inv_span = 1.0 / (high - low);
            for i in 0..len {
                let t = ((self.scratch_a[i] - low) * inv_span).clamp(0.0, 1.0);
                let mut v = t * t * (3.0 - 2.0 * t);
                if invert_mask {
                    v = 1.0 - v;
                }
                out[i] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }

        out
    }
}

fn morph_1d_horizontal(
    src: &[f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    radius: usize,
    dilate: bool,
) {
    for y in 0..h {
        let row_off = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            let mut acc = src[row_off + x0];
            if dilate {
                for sx in (x0 + 1)..=x1 {
                    let v = src[row_off + sx];
                    if v > acc {
                        acc = v;
                    }
                }
            } else {
                for sx in (x0 + 1)..=x1 {
                    let v = src[row_off + sx];
                    if v < acc {
                        acc = v;
                    }
                }
            }
            dst[row_off + x] = acc;
        }
    }
}

fn morph_1d_vertical(
    src: &[f32],
    dst: &mut [f32],
    w: usize,
    h: usize,
    radius: usize,
    dilate: bool,
) {
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let mut acc = src[y0 * w + x];
            if dilate {
                for sy in (y0 + 1)..=y1 {
                    let v = src[sy * w + x];
                    if v > acc {
                        acc = v;
                    }
                }
            } else {
                for sy in (y0 + 1)..=y1 {
                    let v = src[sy * w + x];
                    if v < acc {
                        acc = v;
                    }
                }
            }
            dst[y * w + x] = acc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_softness_and_invert_behave_accurately() {
        let mut refiner = MaskRefiner::new();
        let raw = [0.0, 0.40, 0.50, 0.60, 1.0];

        // Binary step (softness = 0)
        let bin = refiner.refine(&raw, 5, 1, 0.5, 0.0, 0, 0.0, false);
        assert_eq!(bin, vec![0, 0, 255, 255, 255]);

        // Smoothstep (threshold 0.5, softness 0.4 -> low=0.3, high=0.7)
        let soft = refiner.refine(&raw, 5, 1, 0.5, 0.4, 0, 0.0, false);
        assert_eq!(soft[0], 0);
        assert!(soft[1] > 0 && soft[1] < 128);
        assert!((soft[2] as i32 - 128).abs() <= 1);
        assert!(soft[3] > 128 && soft[3] < 255);
        assert_eq!(soft[4], 255);

        // Inverted
        let inv = refiner.refine(&raw, 5, 1, 0.5, 0.0, 0, 0.0, true);
        assert_eq!(inv, vec![255, 255, 0, 0, 0]);
    }

    #[test]
    fn erosion_shrinks_and_dilation_expands_foreground() {
        let mut refiner = MaskRefiner::new();
        // 7x7 grid with 3x3 white square in center (x=2..=4, y=2..=4)
        let mut raw = vec![0.0f32; 49];
        for y in 2..=4 {
            for x in 2..=4 {
                raw[y * 7 + x] = 1.0;
            }
        }

        let eroded = refiner.refine(&raw, 7, 7, 0.5, 0.0, -1, 0.0, false);
        let eroded_count = eroded.iter().filter(|&&v| v > 127).count();
        assert_eq!(eroded_count, 1, "3x3 eroded by 1px must become 1x1");
        assert_eq!(eroded[3 * 7 + 3], 255);

        let dilated = refiner.refine(&raw, 7, 7, 0.5, 0.0, 1, 0.0, false);
        let dilated_count = dilated.iter().filter(|&&v| v > 127).count();
        assert_eq!(dilated_count, 25, "3x3 dilated by 1px must become 5x5");
    }

    #[test]
    fn temporal_ema_smooths_transitions_and_resets_on_resize() {
        let mut refiner = MaskRefiner::new();
        let f1 = vec![0.0f32; 4];
        let f2 = vec![1.0f32; 4];

        let out1 = refiner.refine(&f1, 2, 2, 0.5, 1.0, 0, 0.5, false);
        assert_eq!(out1, vec![0, 0, 0, 0]);

        // With smoothing=0.5, next raw=1.0 -> EMA=0.5 -> smoothstep(0..1, 0.5) = 0.5 -> ~128
        let out2 = refiner.refine(&f2, 2, 2, 0.5, 1.0, 0, 0.5, false);
        assert!((out2[0] as i32 - 128).abs() <= 1);

        // Resize resets EMA history cleanly
        let f3 = vec![1.0f32; 9];
        let out3 = refiner.refine(&f3, 3, 3, 0.5, 1.0, 0, 0.5, false);
        assert_eq!(out3, vec![255; 9]);
    }
}
