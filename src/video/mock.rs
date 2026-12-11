use crate::video::{
    CaptureStatus, LatestFrameSlot, PixelFormat, VideoDeviceInfo, VideoFrame, VideoMode,
};
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEMO_DEVICE_ID: &str = "demo://smpte";
pub const DEMO_GRID_DEVICE_ID: &str = "demo://grid";
pub const DEMO_PULSE_DEVICE_ID: &str = "demo://pulse";
pub const DEMO_NOSIGNAL_DEVICE_ID: &str = "demo://nosignal";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoPattern {
    Smpte,
    Grid,
    Pulse,
    NoSignal,
}

pub fn demo_pattern_for_id(id: &str) -> Option<DemoPattern> {
    match id {
        DEMO_DEVICE_ID => Some(DemoPattern::Smpte),
        DEMO_GRID_DEVICE_ID => Some(DemoPattern::Grid),
        DEMO_PULSE_DEVICE_ID => Some(DemoPattern::Pulse),
        DEMO_NOSIGNAL_DEVICE_ID => Some(DemoPattern::NoSignal),
        _ => None,
    }
}

pub fn is_demo_device_id(id: &str) -> bool {
    demo_pattern_for_id(id).is_some()
}

fn demo_modes_standard() -> Vec<VideoMode> {
    vec![
        VideoMode {
            width: 1280,
            height: 720,
            fps_num: 60,
            fps_den: 1,
            subtype: "NV12".to_string(),
            interlaced: false,
        },
        VideoMode {
            width: 1280,
            height: 720,
            fps_num: 60,
            fps_den: 1,
            subtype: "YUY2".to_string(),
            interlaced: false,
        },
        VideoMode {
            width: 1280,
            height: 720,
            fps_num: 60,
            fps_den: 1,
            subtype: "RGBA".to_string(),
            interlaced: false,
        },
        VideoMode {
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            subtype: "NV12".to_string(),
            interlaced: false,
        },
    ]
}

pub fn demo_device_info() -> VideoDeviceInfo {
    VideoDeviceInfo {
        id: DEMO_DEVICE_ID.to_string(),
        name: "Demo 1: SMPTE Bars (1280x720@60)".to_string(),
        container_id: None,
        is_mock: true,
        modes: demo_modes_standard(),
    }
}

pub fn demo_devices_info() -> Vec<VideoDeviceInfo> {
    vec![
        demo_device_info(),
        VideoDeviceInfo {
            id: DEMO_GRID_DEVICE_ID.to_string(),
            name: "Demo 2: Color Grid".to_string(),
            container_id: None,
            is_mock: true,
            modes: vec![
                VideoMode {
                    width: 640,
                    height: 360,
                    fps_num: 30,
                    fps_den: 1,
                    subtype: "NV12".to_string(),
                    interlaced: false,
                },
                VideoMode {
                    width: 1280,
                    height: 720,
                    fps_num: 60,
                    fps_den: 1,
                    subtype: "NV12".to_string(),
                    interlaced: false,
                },
            ],
        },
        VideoDeviceInfo {
            id: DEMO_PULSE_DEVICE_ID.to_string(),
            name: "Demo 3: Radar Sweep".to_string(),
            container_id: None,
            is_mock: true,
            modes: vec![
                VideoMode {
                    width: 640,
                    height: 360,
                    fps_num: 30,
                    fps_den: 1,
                    subtype: "YUY2".to_string(),
                    interlaced: false,
                },
                VideoMode {
                    width: 1280,
                    height: 720,
                    fps_num: 60,
                    fps_den: 1,
                    subtype: "NV12".to_string(),
                    interlaced: false,
                },
            ],
        },
        VideoDeviceInfo {
            id: DEMO_NOSIGNAL_DEVICE_ID.to_string(),
            name: "Demo 4: No Signal".to_string(),
            container_id: None,
            is_mock: true,
            modes: vec![VideoMode {
                width: 1280,
                height: 720,
                fps_num: 60,
                fps_den: 1,
                subtype: "NV12".to_string(),
                interlaced: false,
            }],
        },
    ]
}

/// SMPTE-like 7 color bars (RGB)
const SMPTE_BARS: [[u8; 3]; 7] = [
    [192, 192, 192], // Gray/White 75%
    [192, 192, 0],   // Yellow
    [0, 192, 192],   // Cyan
    [0, 192, 0],     // Green
    [192, 0, 192],   // Magenta
    [192, 0, 0],     // Red
    [0, 0, 192],     // Blue
];

#[inline]
fn rgb_to_yuv_limited(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    // BT.709 limited range (Y: 16..235, UV: 16..240)
    let y = (16.0 + 0.1826 * rf + 0.6142 * gf + 0.0620 * bf).clamp(16.0, 235.0);
    let u = (128.0 - 0.1006 * rf - 0.3386 * gf + 0.4392 * bf).clamp(16.0, 240.0);
    let v = (128.0 + 0.4392 * rf - 0.3989 * gf - 0.0403 * bf).clamp(16.0, 240.0);
    (y as u8, u as u8, v as u8)
}

fn encode_pattern_frame<F>(
    width: u32,
    height: u32,
    format: PixelFormat,
    sequence: u64,
    timestamp_hns: i64,
    pixel_rgb: F,
) -> VideoFrame
where
    F: Fn(usize, usize) -> [u8; 3],
{
    let w = (width.max(16)) & !1;
    let h = (height.max(16)) & !1;
    let wu = w as usize;
    let hu = h as usize;

    match format {
        PixelFormat::Rgba | PixelFormat::Bgra => {
            let stride = wu * 4;
            let mut data = vec![0u8; stride * hu];
            let is_bgra = format == PixelFormat::Bgra;
            for y in 0..hu {
                let row = &mut data[y * stride..(y + 1) * stride];
                for x in 0..wu {
                    let [r, g, b] = pixel_rgb(x, y);
                    let off = x * 4;
                    if is_bgra {
                        row[off] = b;
                        row[off + 1] = g;
                        row[off + 2] = r;
                    } else {
                        row[off] = r;
                        row[off + 1] = g;
                        row[off + 2] = b;
                    }
                    row[off + 3] = 255;
                }
            }
            VideoFrame {
                width: w,
                height: h,
                stride,
                format,
                timestamp_hns,
                captured_at: Instant::now(),
                interlaced: false,
                sequence,
                data,
            }
        }
        PixelFormat::Yuy2 => {
            let stride = wu * 2;
            let mut data = vec![0u8; stride * hu];
            for y in 0..hu {
                let row = &mut data[y * stride..(y + 1) * stride];
                for pair in 0..(wu / 2) {
                    let x0 = pair * 2;
                    let x1 = x0 + 1;
                    let [r0, g0, b0] = pixel_rgb(x0, y);
                    let [r1, g1, b1] = pixel_rgb(x1, y);
                    let (y0, u0, v0) = rgb_to_yuv_limited(r0, g0, b0);
                    let (y1, u1, v1) = rgb_to_yuv_limited(r1, g1, b1);
                    let off = pair * 4;
                    row[off] = y0;
                    row[off + 1] = ((u0 as u16 + u1 as u16) / 2) as u8;
                    row[off + 2] = y1;
                    row[off + 3] = ((v0 as u16 + v1 as u16) / 2) as u8;
                }
            }
            VideoFrame {
                width: w,
                height: h,
                stride,
                format: PixelFormat::Yuy2,
                timestamp_hns,
                captured_at: Instant::now(),
                interlaced: false,
                sequence,
                data,
            }
        }
        PixelFormat::Nv12 => {
            let y_size = wu * hu;
            let uv_size = wu * (hu / 2);
            let mut data = vec![0u8; y_size + uv_size];
            let (y_plane, uv_plane) = data.split_at_mut(y_size);
            for y in 0..hu {
                let y_row = &mut y_plane[y * wu..(y + 1) * wu];
                let write_uv = (y & 1) == 0;
                let uv_row = if write_uv {
                    Some(&mut uv_plane[(y / 2) * wu..(y / 2 + 1) * wu])
                } else {
                    None
                };
                if let Some(uv_r) = uv_row {
                    for x in (0..wu).step_by(2) {
                        let [r0, g0, b0] = pixel_rgb(x, y);
                        let [r1, g1, b1] = pixel_rgb(x + 1, y);
                        let (yv0, u0, v0) = rgb_to_yuv_limited(r0, g0, b0);
                        let (yv1, _, _) = rgb_to_yuv_limited(r1, g1, b1);
                        y_row[x] = yv0;
                        y_row[x + 1] = yv1;
                        uv_r[x] = u0;
                        uv_r[x + 1] = v0;
                    }
                } else {
                    for (x, y_cell) in y_row.iter_mut().enumerate().take(wu) {
                        let [r, g, b] = pixel_rgb(x, y);
                        let (yv, _, _) = rgb_to_yuv_limited(r, g, b);
                        *y_cell = yv;
                    }
                }
            }
            VideoFrame {
                width: w,
                height: h,
                stride: wu,
                format: PixelFormat::Nv12,
                timestamp_hns,
                captured_at: Instant::now(),
                interlaced: false,
                sequence,
                data,
            }
        }
    }
}

pub fn generate_smpte_frame(
    width: u32,
    height: u32,
    format: PixelFormat,
    sequence: u64,
    timestamp_hns: i64,
) -> VideoFrame {
    let w = (width.max(16)) & !1;
    let h = (height.max(16)) & !1;
    let wu = w as usize;
    let hu = h as usize;

    // Moving horizontal sweep indicator position
    let sweep_x = ((sequence * 6) as usize) % wu;
    let ball_y =
        (hu / 2) as isize + ((((sequence as f32) * 0.08).sin()) * (hu as f32 * 0.25)) as isize;
    let ball_x = (((sequence * 5) as usize) % wu) as isize;

    encode_pattern_frame(width, height, format, sequence, timestamp_hns, |x, y| {
        if x.abs_diff(sweep_x) <= 2 && y < hu / 8 {
            return [255, 255, 255];
        }
        let dx = x as isize - ball_x;
        let dy = y as isize - ball_y;
        if dx * dx + dy * dy <= 22 * 22 {
            return [255, 255, 255];
        }
        if y < (hu * 2) / 3 {
            let idx = (x * 7) / wu;
            SMPTE_BARS[idx.min(6)]
        } else if y < (hu * 3) / 4 {
            let rev = [6, 7, 4, 7, 2, 7, 0];
            let idx = (x * 7) / wu;
            let bar = rev[idx.min(6)];
            if bar == 7 {
                [16, 16, 16]
            } else {
                SMPTE_BARS[bar]
            }
        } else {
            let lum = ((x * 255) / wu) as u8;
            [lum, lum, lum]
        }
    })
}

const GRID_COLORS: [[u8; 3]; 12] = [
    [220, 68, 55],   // Coral Red
    [244, 180, 0],   // Amber Gold
    [15, 157, 88],   // Emerald
    [66, 133, 244],  // Royal Blue
    [171, 71, 188],  // Violet
    [0, 172, 193],   // Teal
    [255, 112, 67],  // Tangerine
    [124, 179, 66],  // Lime
    [63, 81, 181],   // Indigo
    [236, 64, 122],  // Rose
    [38, 166, 154],  // Seafoam
    [120, 144, 156], // Slate
];

pub fn generate_grid_frame(
    width: u32,
    height: u32,
    format: PixelFormat,
    sequence: u64,
    timestamp_hns: i64,
) -> VideoFrame {
    let w = (width.max(16)) & !1;
    let h = (height.max(16)) & !1;
    let wu = w as usize;
    let hu = h as usize;
    let active_tile = ((sequence / 10) % 12) as usize;

    encode_pattern_frame(width, height, format, sequence, timestamp_hns, |x, y| {
        let col = ((x * 4) / wu).min(3);
        let row = ((y * 3) / hu).min(2);
        let tile_idx = row * 4 + col;

        // Cell local coordinates normalized roughly to 0..100
        let cell_w = (wu / 4).max(1);
        let cell_h = (hu / 3).max(1);
        let lx = x % cell_w;
        let ly = y % cell_h;
        if lx < 3 || ly < 3 || lx + 3 >= cell_w || ly + 3 >= cell_h {
            return if tile_idx == active_tile {
                [255, 255, 255]
            } else {
                [24, 28, 36]
            };
        }

        // Large centered diamond emblem to distinguish Demo 2 visually
        let cx = wu / 2;
        let cy = hu / 2;
        let dx = x.abs_diff(cx);
        let dy = y.abs_diff(cy);
        let radius = hu / 4;
        if dx + dy <= radius && dx + dy >= radius.saturating_sub(10) {
            return [255, 255, 255];
        }

        let base = GRID_COLORS[tile_idx];
        if tile_idx == active_tile {
            [
                base[0].saturating_add(40),
                base[1].saturating_add(40),
                base[2].saturating_add(40),
            ]
        } else {
            base
        }
    })
}

pub fn generate_pulse_frame(
    width: u32,
    height: u32,
    format: PixelFormat,
    sequence: u64,
    timestamp_hns: i64,
) -> VideoFrame {
    let w = (width.max(16)) & !1;
    let h = (height.max(16)) & !1;
    let wu = w as usize;
    let hu = h as usize;
    let cx = wu as f32 * 0.5;
    let cy = hu as f32 * 0.5;
    let max_r = (hu as f32 * 0.44).max(8.0);
    let sweep_angle = ((sequence as f32) * 0.09) % std::f32::consts::TAU;

    encode_pattern_frame(width, height, format, sequence, timestamp_hns, |x, y| {
        let dx = x as f32 - cx;
        let dy = y as f32 - cy;
        let dist = (dx * dx + dy * dy).sqrt();

        // Crosshairs
        if dx.abs() < 1.2 || dy.abs() < 1.2 {
            return [24, 72, 68];
        }

        // Concentric radar rings
        let r_norm = dist / max_r;
        for ring in [0.33f32, 0.66, 1.0] {
            if (r_norm - ring).abs() < 0.018 {
                return [48, 195, 165];
            }
        }

        if dist <= max_r {
            let mut angle = dy.atan2(dx);
            if angle < 0.0 {
                angle += std::f32::consts::TAU;
            }
            let mut diff = sweep_angle - angle;
            if diff < 0.0 {
                diff += std::f32::consts::TAU;
            }
            if diff < 0.08 {
                return [120, 255, 220];
            }
            if diff < 0.75 {
                let fade = 1.0 - (diff / 0.75);
                return [
                    (18.0 + 40.0 * fade) as u8,
                    (50.0 + 185.0 * fade) as u8,
                    (46.0 + 140.0 * fade) as u8,
                ];
            }
        }

        [10, 24, 30]
    })
}

pub fn generate_demo_frame(
    pattern: DemoPattern,
    width: u32,
    height: u32,
    format: PixelFormat,
    sequence: u64,
    timestamp_hns: i64,
) -> Option<VideoFrame> {
    match pattern {
        DemoPattern::Smpte => Some(generate_smpte_frame(
            width,
            height,
            format,
            sequence,
            timestamp_hns,
        )),
        DemoPattern::Grid => Some(generate_grid_frame(
            width,
            height,
            format,
            sequence,
            timestamp_hns,
        )),
        DemoPattern::Pulse => Some(generate_pulse_frame(
            width,
            height,
            format,
            sequence,
            timestamp_hns,
        )),
        DemoPattern::NoSignal => None,
    }
}

pub struct MockVideoCapture {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub captured_frames: Arc<AtomicU64>,
    pub dropped_frames: Arc<AtomicU64>,
}

impl MockVideoCapture {
    pub fn start(
        width: u32,
        height: u32,
        fps: u32,
        format: PixelFormat,
        slot: Arc<LatestFrameSlot>,
        status: Arc<Mutex<CaptureStatus>>,
        recorder_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    ) -> Self {
        Self::start_for_device(
            DEMO_DEVICE_ID,
            width,
            height,
            fps,
            format,
            slot,
            status,
            recorder_tx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_for_device(
        device_id: &str,
        width: u32,
        height: u32,
        fps: u32,
        format: PixelFormat,
        slot: Arc<LatestFrameSlot>,
        status: Arc<Mutex<CaptureStatus>>,
        recorder_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    ) -> Self {
        let pattern = demo_pattern_for_id(device_id).unwrap_or(DemoPattern::Smpte);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let captured_frames = Arc::new(AtomicU64::new(0));
        let cap_clone = Arc::clone(&captured_frames);
        let dropped_frames = Arc::new(AtomicU64::new(0));
        let drop_clone = Arc::clone(&dropped_frames);

        let fps = fps.clamp(1, 120);
        let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);

        if let Ok(mut s) = status.lock() {
            *s = if pattern == DemoPattern::NoSignal {
                CaptureStatus::SignalLost
            } else {
                CaptureStatus::Running
            };
        }

        let handle = thread::Builder::new()
            .name("mock-video-capture".into())
            .spawn(move || {
                let start = Instant::now();
                let mut seq: u64 = 1;
                while !stop_clone.load(Ordering::Relaxed) {
                    let target_time = start + frame_interval.saturating_mul(seq as u32);
                    let hns = ((seq - 1) as i64) * (10_000_000i64 / fps as i64);
                    if let Some(raw_frame) =
                        generate_demo_frame(pattern, width, height, format, seq, hns)
                    {
                        let frame = Arc::new(raw_frame);
                        slot.store(Arc::clone(&frame));
                        cap_clone.fetch_add(1, Ordering::Relaxed);

                        if let Ok(guard) = recorder_tx.lock() {
                            if let Some(tx) = guard.as_ref() {
                                if tx.try_send(frame).is_err() {
                                    drop_clone.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }

                    seq += 1;
                    let now = Instant::now();
                    if target_time > now {
                        thread::sleep(target_time - now);
                    }
                }
            })
            .expect("spawn mock video thread");

        Self {
            stop_flag,
            handle: Some(handle),
            captured_frames,
            dropped_frames,
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MockVideoCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_devices_generate_distinct_patterns_and_nosignal() {
        let devs = demo_devices_info();
        assert_eq!(devs.len(), 4);
        assert_eq!(devs[0].id, DEMO_DEVICE_ID);
        assert_eq!(devs[1].id, DEMO_GRID_DEVICE_ID);
        assert_eq!(devs[2].id, DEMO_PULSE_DEVICE_ID);
        assert_eq!(devs[3].id, DEMO_NOSIGNAL_DEVICE_ID);

        let f_smpte = generate_demo_frame(DemoPattern::Smpte, 320, 180, PixelFormat::Rgba, 1, 0)
            .expect("smpte frame");
        let f_grid = generate_demo_frame(DemoPattern::Grid, 320, 180, PixelFormat::Rgba, 1, 0)
            .expect("grid frame");
        let f_pulse = generate_demo_frame(DemoPattern::Pulse, 320, 180, PixelFormat::Rgba, 1, 0)
            .expect("pulse frame");
        assert!(
            generate_demo_frame(DemoPattern::NoSignal, 320, 180, PixelFormat::Rgba, 1, 0).is_none()
        );

        assert_ne!(f_smpte.data, f_grid.data);
        assert_ne!(f_grid.data, f_pulse.data);
        assert_ne!(f_smpte.data, f_pulse.data);
    }
}
