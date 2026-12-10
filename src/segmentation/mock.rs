use crate::config::BackgroundConfig;
use crate::segmentation::refine::MaskRefiner;
use crate::segmentation::{AlphaMask, SegmentationBackend};
use crate::video::VideoFrame;

/// Deterministic animated person-like silhouette backend for `--demo` and automated tests.
/// Requires zero ONNX Runtime DLLs or GPU hardware.
pub struct MockSegmentationBackend {
    mask_w: u32,
    mask_h: u32,
    refiner: MaskRefiner,
}

impl Default for MockSegmentationBackend {
    fn default() -> Self {
        Self::new(320, 180)
    }
}

impl MockSegmentationBackend {
    pub fn new(mask_w: u32, mask_h: u32) -> Self {
        Self {
            mask_w: mask_w.max(32),
            mask_h: mask_h.max(32),
            refiner: MaskRefiner::new(),
        }
    }

    fn generate_raw_mask(&self, sequence: u64) -> Vec<f32> {
        let w = self.mask_w as usize;
        let h = self.mask_h as usize;
        let mut raw = vec![0.0f32; w * h];

        // Gentle horizontal sway across frames
        let sway = ((sequence as f32) * 0.06).sin() * 0.14;
        let cx = 0.5 + sway;

        let head_cy = 0.30;
        let head_rx = 0.105;
        let head_ry = 0.145;

        let torso_cy = 0.78;
        let torso_rx = 0.25;
        let torso_ry = 0.36;

        for y in 0..h {
            let ny = (y as f32 + 0.5) / h as f32;
            for x in 0..w {
                let nx = (x as f32 + 0.5) / w as f32;
                let dx = nx - cx;

                let head_d2 = (dx / head_rx).powi(2) + ((ny - head_cy) / head_ry).powi(2);
                let torso_d2 = (dx / torso_rx).powi(2) + ((ny - torso_cy) / torso_ry).powi(2);
                let d2 = head_d2.min(torso_d2);

                // Soft silhouette falloff near boundary so threshold/softness controls respond visibly
                let val = if d2 <= 0.85 {
                    1.0
                } else if d2 >= 1.25 {
                    0.0
                } else {
                    1.0 - (d2 - 0.85) / 0.40
                };
                raw[y * w + x] = val;
            }
        }
        raw
    }
}

impl SegmentationBackend for MockSegmentationBackend {
    fn name(&self) -> &str {
        "MockDemo"
    }

    fn reset_state(&mut self) {
        self.refiner.reset();
    }

    fn segment(&mut self, frame: &VideoFrame, cfg: &BackgroundConfig) -> Result<AlphaMask, String> {
        let raw = self.generate_raw_mask(frame.sequence);
        let data = self.refiner.refine(
            &raw,
            self.mask_w,
            self.mask_h,
            cfg.threshold,
            cfg.softness,
            cfg.edge_shift_px,
            cfg.temporal_smoothing,
            cfg.invert_mask,
        );
        Ok(AlphaMask {
            width: self.mask_w,
            height: self.mask_h,
            data,
            frame_sequence: frame.sequence,
            inference_ms: 0.1,
            provider_label: "MockDemo".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::PixelFormat;
    use crate::video::mock::generate_smpte_frame;

    #[test]
    fn mock_segmentation_produces_deterministic_person_silhouette() {
        let mut backend = MockSegmentationBackend::default();
        let cfg = BackgroundConfig::default();
        let frame1 = generate_smpte_frame(320, 180, PixelFormat::Nv12, 1, 0);
        let frame2 = generate_smpte_frame(320, 180, PixelFormat::Nv12, 20, 0);

        let mask1_a = backend.segment(&frame1, &cfg).expect("segment 1a");
        let mask1_b = backend.segment(&frame1, &cfg).expect("segment 1b");
        assert_eq!(mask1_a.data, mask1_b.data);

        let fg_count = mask1_a.data.iter().filter(|&&v| v > 200).count();
        let bg_count = mask1_a.data.iter().filter(|&&v| v < 50).count();
        assert!(fg_count > 1000, "expected foreground silhouette pixels");
        assert!(bg_count > 1000, "expected background pixels");

        let mask2 = backend.segment(&frame2, &cfg).expect("segment 2");
        assert_ne!(
            mask1_a.data, mask2.data,
            "silhouette should animate with sequence"
        );
    }
}
