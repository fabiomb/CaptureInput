pub mod meter;
pub mod mock;
pub mod wasapi_capture;
pub mod wasapi_enum;
pub mod wasapi_monitor;

use std::time::Instant;

#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub container_id: Option<String>,
    pub is_default: bool,
    pub is_mock: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone)]
pub struct AudioPacket {
    /// Interleaved normalized f32 samples (always 2 channels stereo, or 1 if mono)
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub captured_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioMatchKind {
    ContainerId,
    FriendlyNameHeuristic,
}

/// Finds the best matching WASAPI capture device for a given video device.
/// Priority 1: Non-null `DEVPKEY_Device_ContainerId` exact match (case-insensitive).
/// Priority 2: Significant friendly-name prefix / token overlap (e.g., composite USB device name).
pub fn find_paired_audio_device<'a>(
    video_name: &str,
    video_container_id: Option<&str>,
    audio_devices: &'a [AudioDeviceInfo],
) -> Option<(&'a AudioDeviceInfo, AudioMatchKind)> {
    if let Some(vcid) = video_container_id.filter(|s| !is_null_guid(s)) {
        for dev in audio_devices {
            if let Some(acid) = dev.container_id.as_deref() {
                if !is_null_guid(acid) && acid.eq_ignore_ascii_case(vcid) {
                    return Some((dev, AudioMatchKind::ContainerId));
                }
            }
        }
    }

    // Secondary heuristic: significant common prefix or shared multi-char device tokens
    let v_tokens = significant_tokens(video_name);
    if v_tokens.is_empty() {
        return None;
    }

    let mut best: Option<(&AudioDeviceInfo, usize)> = None;
    for dev in audio_devices {
        if dev.is_mock {
            continue;
        }
        let a_tokens = significant_tokens(&dev.name);
        let shared = v_tokens
            .iter()
            .filter(|vt| a_tokens.iter().any(|at| at == *vt))
            .count();
        if shared >= 2 || (shared == 1 && v_tokens.len() == 1 && v_tokens[0].len() >= 5) {
            if best.is_none_or(|(_, b_score)| shared > b_score) {
                best = Some((dev, shared));
            }
        }
    }

    best.map(|(dev, _)| (dev, AudioMatchKind::FriendlyNameHeuristic))
}

fn is_null_guid(guid: &str) -> bool {
    let stripped: String = guid.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    stripped.is_empty() || stripped.chars().all(|c| c == '0')
}

fn significant_tokens(name: &str) -> Vec<String> {
    const STOP_WORDS: &[&str] = &[
        "usb",
        "video",
        "audio",
        "capture",
        "device",
        "digital",
        "microphone",
        "line",
        "in",
        "hd",
        "hdmi",
        "camera",
        "webcam",
        "interface",
        "the",
        "and",
    ];
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| s.len() >= 3 && !STOP_WORDS.contains(&s.as_str()))
        .collect()
}

/// Linear + Hermite-friendly low-latency stereo/mono f32 resampler for arbitrary input rates to 44100/48000 Hz.
#[derive(Debug, Clone)]
pub struct AudioResampler {
    src_rate: u32,
    dst_rate: u32,
    channels: u16,
    phase: f64,
    last_frame: [f32; 2],
}

impl AudioResampler {
    pub fn new(src_rate: u32, dst_rate: u32, channels: u16) -> Self {
        Self {
            src_rate: src_rate.max(1),
            dst_rate: dst_rate.max(1),
            channels: channels.clamp(1, 2),
            phase: 0.0,
            last_frame: [0.0, 0.0],
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let ch = self.channels as usize;
        if input.is_empty() || ch == 0 {
            return Vec::new();
        }
        if self.src_rate == self.dst_rate {
            return input.to_vec();
        }

        let in_frames = input.len() / ch;
        if in_frames == 0 {
            return Vec::new();
        }

        let step = self.src_rate as f64 / self.dst_rate as f64;
        let est_out = ((in_frames as f64) / step).ceil() as usize + 4;
        let mut out = Vec::with_capacity(est_out * ch);

        let frame_at = |idx: isize, last: [f32; 2]| -> [f32; 2] {
            if idx < 0 {
                last
            } else {
                let u = idx as usize;
                if ch == 1 {
                    let s = input[u.min(in_frames - 1)];
                    [s, s]
                } else {
                    let base = u.min(in_frames - 1) * 2;
                    [input[base], input[base + 1]]
                }
            }
        };

        while self.phase < (in_frames as f64) {
            let idx0 = self.phase.floor() as isize;
            let frac = (self.phase - idx0 as f64) as f32;
            let f0 = frame_at(idx0 - 1, self.last_frame);
            let f1 = frame_at(idx0, self.last_frame);

            let l = f0[0] + (f1[0] - f0[0]) * frac;
            let r = f0[1] + (f1[1] - f0[1]) * frac;
            out.push(l);
            if ch == 2 {
                out.push(r);
            }
            self.phase += step;
        }

        self.phase -= in_frames as f64;
        self.last_frame = frame_at(in_frames as isize - 1, self.last_frame);
        out
    }
}

/// Converts interleaved normalized f32 stereo/mono samples to i16 PCM with target channels.
pub fn f32_to_i16_pcm(samples: &[f32], src_channels: u16, dst_channels: u16) -> Vec<i16> {
    let sc = src_channels.clamp(1, 2) as usize;
    let dc = dst_channels.clamp(1, 2) as usize;
    let frames = samples.len() / sc;
    let mut out = Vec::with_capacity(frames * dc);

    for i in 0..frames {
        let l = samples[i * sc];
        let r = if sc == 2 { samples[i * sc + 1] } else { l };
        if dc == 1 {
            let mono = ((l + r) * 0.5).clamp(-1.0, 1.0);
            out.push((mono * 32767.0).round() as i16);
        } else {
            out.push((l.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            out.push((r.clamp(-1.0, 1.0) * 32767.0).round() as i16);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_by_container_id_first_then_name_heuristic() {
        let devs = vec![
            AudioDeviceInfo {
                id: "aud-1".into(),
                name: "Realtek Microphone".into(),
                container_id: Some("{11111111-2222-3333-4444-555555555555}".into()),
                is_default: true,
                is_mock: false,
                sample_rate: 48000,
                channels: 2,
            },
            AudioDeviceInfo {
                id: "aud-2".into(),
                name: "Digital Audio Interface (Elgato Cam Link 4K)".into(),
                container_id: Some("{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}".into()),
                is_default: false,
                is_mock: false,
                sample_rate: 48000,
                channels: 2,
            },
        ];

        let matched = find_paired_audio_device(
            "Cam Link 4K",
            Some("{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}"),
            &devs,
        )
        .expect("should pair by container_id");
        assert_eq!(matched.0.id, "aud-2");
        assert_eq!(matched.1, AudioMatchKind::ContainerId);

        let heuristic = find_paired_audio_device("Elgato Cam Link 4K", None, &devs)
            .expect("should pair by name");
        assert_eq!(heuristic.0.id, "aud-2");
        assert_eq!(heuristic.1, AudioMatchKind::FriendlyNameHeuristic);
    }

    #[test]
    fn resampler_44100_to_48000_produces_expected_length() {
        let mut resampler = AudioResampler::new(44100, 48000, 2);
        let input = vec![0.25f32; 4410 * 2];
        let out = resampler.process(&input);
        let out_frames = out.len() / 2;
        assert!((out_frames as i32 - 4800).abs() <= 4);
    }
}
