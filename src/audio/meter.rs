use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct MeterSettings {
    pub min_db: f32,
    pub yellow_db: f32,
    pub red_db: f32,
    pub clip_db: f32,
    pub peak_hold_ms: u32,
    pub peak_decay_db_s: f32,
}

impl Default for MeterSettings {
    fn default() -> Self {
        Self {
            min_db: -60.0,
            yellow_db: -12.0,
            red_db: -3.0,
            clip_db: -0.5,
            peak_hold_ms: 1000,
            peak_decay_db_s: 20.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelMeterSnapshot {
    pub rms_db: f32,
    pub peak_db: f32,
    pub peak_hold_db: f32,
    pub clipped: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StereoMeterSnapshot {
    pub left: ChannelMeterSnapshot,
    pub right: ChannelMeterSnapshot,
}

#[inline]
pub fn linear_to_dbfs(linear: f32, floor_db: f32) -> f32 {
    let clamped = linear.abs().max(1e-6);
    let db = 20.0 * clamped.log10();
    db.max(floor_db)
}

pub fn analyze_buffer_rms_peak(
    samples: &[f32],
    channels: u16,
    floor_db: f32,
) -> ([f32; 2], [f32; 2]) {
    if samples.is_empty() {
        return ([floor_db, floor_db], [floor_db, floor_db]);
    }

    let ch = channels.clamp(1, 2) as usize;
    let frames = samples.len() / ch;
    if frames == 0 {
        return ([floor_db, floor_db], [floor_db, floor_db]);
    }

    let mut sum_sq = [0.0f64; 2];
    let mut peak = [0.0f32; 2];

    for i in 0..frames {
        let l = samples[i * ch].abs();
        let r = if ch == 2 {
            samples[i * ch + 1].abs()
        } else {
            l
        };
        sum_sq[0] += (l as f64) * (l as f64);
        sum_sq[1] += (r as f64) * (r as f64);
        if l > peak[0] {
            peak[0] = l;
        }
        if r > peak[1] {
            peak[1] = r;
        }
    }

    let rms_l = (sum_sq[0] / frames as f64).sqrt() as f32;
    let rms_r = (sum_sq[1] / frames as f64).sqrt() as f32;

    (
        [
            linear_to_dbfs(rms_l, floor_db),
            linear_to_dbfs(rms_r, floor_db),
        ],
        [
            linear_to_dbfs(peak[0], floor_db),
            linear_to_dbfs(peak[1], floor_db),
        ],
    )
}

/// Lock-free atomics written by the audio capture thread and consumed at 60fps by the UI.
pub struct AudioMeterAtomics {
    rms_l_bits: AtomicU32,
    rms_r_bits: AtomicU32,
    peak_l_bits: AtomicU32,
    peak_r_bits: AtomicU32,
    clip_l: AtomicBool,
    clip_r: AtomicBool,
}

impl Default for AudioMeterAtomics {
    fn default() -> Self {
        Self::new(-60.0)
    }
}

impl AudioMeterAtomics {
    pub fn new(floor_db: f32) -> Self {
        let bits = floor_db.to_bits();
        Self {
            rms_l_bits: AtomicU32::new(bits),
            rms_r_bits: AtomicU32::new(bits),
            peak_l_bits: AtomicU32::new(bits),
            peak_r_bits: AtomicU32::new(bits),
            clip_l: AtomicBool::new(false),
            clip_r: AtomicBool::new(false),
        }
    }

    pub fn push_samples(&self, samples: &[f32], channels: u16, settings: MeterSettings) {
        let (rms, peak) = analyze_buffer_rms_peak(samples, channels, settings.min_db);
        self.rms_l_bits.store(rms[0].to_bits(), Ordering::Relaxed);
        self.rms_r_bits.store(rms[1].to_bits(), Ordering::Relaxed);

        // Preserve highest instantaneous peak between UI reads if needed?
        // Using simple store/max is great; UI samples at 60Hz. Let's use atomic max for peaks.
        atomic_max_f32(&self.peak_l_bits, peak[0]);
        atomic_max_f32(&self.peak_r_bits, peak[1]);

        if peak[0] >= settings.clip_db {
            self.clip_l.store(true, Ordering::Relaxed);
        }
        if peak[1] >= settings.clip_db {
            self.clip_r.store(true, Ordering::Relaxed);
        }
    }

    pub fn take_raw(&self, floor_db: f32) -> ([f32; 2], [f32; 2], [bool; 2]) {
        let rms = [
            f32::from_bits(self.rms_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.rms_r_bits.load(Ordering::Relaxed)),
        ];
        let floor_bits = floor_db.to_bits();
        let peak = [
            f32::from_bits(self.peak_l_bits.swap(floor_bits, Ordering::Relaxed)),
            f32::from_bits(self.peak_r_bits.swap(floor_bits, Ordering::Relaxed)),
        ];
        let clip = [
            self.clip_l.load(Ordering::Relaxed),
            self.clip_r.load(Ordering::Relaxed),
        ];
        (rms, peak, clip)
    }

    pub fn reset_silent(&self, floor_db: f32) {
        let bits = floor_db.to_bits();
        self.rms_l_bits.store(bits, Ordering::Relaxed);
        self.rms_r_bits.store(bits, Ordering::Relaxed);
        self.peak_l_bits.store(bits, Ordering::Relaxed);
        self.peak_r_bits.store(bits, Ordering::Relaxed);
    }

    pub fn clear_clip(&self) {
        self.clip_l.store(false, Ordering::Relaxed);
        self.clip_r.store(false, Ordering::Relaxed);
    }
}

fn atomic_max_f32(target: &AtomicU32, val: f32) {
    let mut cur = target.load(Ordering::Relaxed);
    loop {
        let cur_f = f32::from_bits(cur);
        if val <= cur_f {
            break;
        }
        match target.compare_exchange_weak(cur, val.to_bits(), Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => break,
            Err(actual) => cur = actual,
        }
    }
}

/// UI-side peak-hold and ballistic decay tracker per channel.
#[derive(Debug, Clone)]
pub struct ChannelBallistics {
    pub rms_db: f32,
    pub peak_db: f32,
    pub peak_hold_db: f32,
    pub hold_elapsed_ms: f32,
    pub clipped: bool,
}

impl ChannelBallistics {
    pub fn new(floor_db: f32) -> Self {
        Self {
            rms_db: floor_db,
            peak_db: floor_db,
            peak_hold_db: floor_db,
            hold_elapsed_ms: 0.0,
            clipped: false,
        }
    }

    pub fn step(
        &mut self,
        rms_db: f32,
        peak_db: f32,
        clip_flag: bool,
        dt_secs: f32,
        s: MeterSettings,
    ) {
        let rms_clamped = rms_db.max(s.min_db);
        let peak_clamped = peak_db.max(s.min_db);

        // Smooth RMS slightly for readability
        let alpha = (dt_secs * 18.0).clamp(0.1, 1.0);
        self.rms_db = (self.rms_db + (rms_clamped - self.rms_db) * alpha).max(s.min_db);
        self.peak_db = peak_clamped
            .max(self.peak_db - s.peak_decay_db_s * dt_secs)
            .max(s.min_db);

        if peak_clamped >= self.peak_hold_db {
            self.peak_hold_db = peak_clamped;
            self.hold_elapsed_ms = 0.0;
        } else {
            let prev_elapsed = self.hold_elapsed_ms;
            self.hold_elapsed_ms += dt_secs * 1000.0;
            if self.hold_elapsed_ms >= s.peak_hold_ms as f32 {
                let decay_ms = if prev_elapsed < s.peak_hold_ms as f32 {
                    self.hold_elapsed_ms - s.peak_hold_ms as f32
                } else {
                    dt_secs * 1000.0
                };
                let decay_dt = decay_ms / 1000.0;
                self.peak_hold_db = (self.peak_hold_db - s.peak_decay_db_s * decay_dt)
                    .max(self.peak_db)
                    .max(s.min_db);
            }
        }

        if clip_flag || peak_clamped >= s.clip_db {
            self.clipped = true;
        }
    }
}

#[derive(Debug, Clone)]
pub struct StereoMeterTracker {
    pub left: ChannelBallistics,
    pub right: ChannelBallistics,
    last_update: Instant,
}

impl Default for StereoMeterTracker {
    fn default() -> Self {
        Self::new(-60.0)
    }
}

impl StereoMeterTracker {
    pub fn new(floor_db: f32) -> Self {
        Self {
            left: ChannelBallistics::new(floor_db),
            right: ChannelBallistics::new(floor_db),
            last_update: Instant::now(),
        }
    }

    pub fn update_from_atomics(
        &mut self,
        atomics: &AudioMeterAtomics,
        s: MeterSettings,
    ) -> StereoMeterSnapshot {
        let now = Instant::now();
        let dt = (now - self.last_update).as_secs_f32().clamp(0.001, 0.25);
        self.last_update = now;

        let (rms, peak, clip) = atomics.take_raw(s.min_db);
        self.left.step(rms[0], peak[0], clip[0], dt, s);
        self.right.step(rms[1], peak[1], clip[1], dt, s);

        StereoMeterSnapshot {
            left: ChannelMeterSnapshot {
                rms_db: self.left.rms_db,
                peak_db: self.left.peak_db,
                peak_hold_db: self.left.peak_hold_db,
                clipped: self.left.clipped,
            },
            right: ChannelMeterSnapshot {
                rms_db: self.right.rms_db,
                peak_db: self.right.peak_db,
                peak_hold_db: self.right.peak_hold_db,
                clipped: self.right.clipped,
            },
        }
    }

    pub fn clear_clip(&mut self, atomics: &AudioMeterAtomics) {
        self.left.clipped = false;
        self.right.clipped = false;
        atomics.clear_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn full_scale_sine_wave_gives_0_peak_and_minus_3_01_rms() {
        let sr = 48000usize;
        let frames = 4800; // exact integer cycles at 1000 Hz
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (TAU * 1000.0 * (i as f32) / (sr as f32)).sin();
            samples.push(v);
            samples.push(v);
        }

        let (rms, peak) = analyze_buffer_rms_peak(&samples, 2, -60.0);
        assert!((peak[0] - 0.0).abs() <= 0.05, "peak={}", peak[0]);
        assert!((rms[0] - (-3.0103)).abs() <= 0.05, "rms={}", rms[0]);
        assert!((peak[1] - 0.0).abs() <= 0.05);
        assert!((rms[1] - (-3.0103)).abs() <= 0.05);
    }

    #[test]
    fn silence_clamps_to_meter_min_db() {
        let samples = vec![0.0f32; 960 * 2];
        let (rms, peak) = analyze_buffer_rms_peak(&samples, 2, -60.0);
        assert_eq!(rms, [-60.0, -60.0]);
        assert_eq!(peak, [-60.0, -60.0]);
    }

    #[test]
    fn clipping_detection_peak_hold_and_decay() {
        let s = MeterSettings {
            min_db: -60.0,
            yellow_db: -12.0,
            red_db: -3.0,
            clip_db: -0.5,
            peak_hold_ms: 500,
            peak_decay_db_s: 20.0,
        };
        let mut ch = ChannelBallistics::new(s.min_db);
        // Spike at -0.2 dBFS -> triggers clip and holds at -0.2
        ch.step(-3.0, -0.2, false, 0.016, s);
        assert!(ch.clipped);
        assert!((ch.peak_hold_db - (-0.2)).abs() < 1e-3);

        // Silence for 300ms -> still within 500ms hold window
        ch.step(-60.0, -60.0, false, 0.30, s);
        assert!((ch.peak_hold_db - (-0.2)).abs() < 1e-3);

        // Another 300ms (100ms past 500ms hold) + 500ms = 600ms decay @ 20 dB/s -> -0.2 - 12.0 = -12.2 dBFS
        ch.step(-60.0, -60.0, false, 0.30, s);
        ch.step(-60.0, -60.0, false, 0.50, s);
        assert!(
            (ch.peak_hold_db - (-12.2)).abs() < 0.05,
            "hold={}",
            ch.peak_hold_db
        );
    }
}
