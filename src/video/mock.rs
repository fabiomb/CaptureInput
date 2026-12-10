use crate::video::{
    CaptureStatus, LatestFrameSlot, PixelFormat, VideoDeviceInfo, VideoFrame, VideoMode,
};
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEMO_DEVICE_ID: &str = "demo://smpte";

pub fn demo_device_info() -> VideoDeviceInfo {
    VideoDeviceInfo {
        id: DEMO_DEVICE_ID.to_string(),
        name: "Demo Pattern (SMPTE 1280x720@60)".to_string(),
        container_id: None,
        is_mock: true,
        modes: vec![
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
        ],
    }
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

    // Build small RGB row template + overlay moving elements
    let bar_rgb_at = |x: usize, y: usize| -> [u8; 3] {
        // Moving sweep line
        if x.abs_diff(sweep_x) <= 2 && y < hu / 8 {
            return [255, 255, 255];
        }
        // Moving circle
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
            // Bottom gradient / PLUGE
            let lum = ((x * 255) / wu) as u8;
            [lum, lum, lum]
        }
    };

    match format {
        PixelFormat::Rgba | PixelFormat::Bgra => {
            let stride = wu * 4;
            let mut data = vec![0u8; stride * hu];
            let is_bgra = format == PixelFormat::Bgra;
            for y in 0..hu {
                let row = &mut data[y * stride..(y + 1) * stride];
                for x in 0..wu {
                    let [r, g, b] = bar_rgb_at(x, y);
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
                    let [r0, g0, b0] = bar_rgb_at(x0, y);
                    let [r1, g1, b1] = bar_rgb_at(x1, y);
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
                        let [r0, g0, b0] = bar_rgb_at(x, y);
                        let [r1, g1, b1] = bar_rgb_at(x + 1, y);
                        let (yv0, u0, v0) = rgb_to_yuv_limited(r0, g0, b0);
                        let (yv1, _, _) = rgb_to_yuv_limited(r1, g1, b1);
                        y_row[x] = yv0;
                        y_row[x + 1] = yv1;
                        uv_r[x] = u0;
                        uv_r[x + 1] = v0;
                    }
                } else {
                    for (x, y_cell) in y_row.iter_mut().enumerate().take(wu) {
                        let [r, g, b] = bar_rgb_at(x, y);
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
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let captured_frames = Arc::new(AtomicU64::new(0));
        let cap_clone = Arc::clone(&captured_frames);
        let dropped_frames = Arc::new(AtomicU64::new(0));
        let drop_clone = Arc::clone(&dropped_frames);

        let fps = fps.clamp(1, 120);
        let frame_interval = Duration::from_secs_f64(1.0 / fps as f64);

        if let Ok(mut s) = status.lock() {
            *s = CaptureStatus::Running;
        }

        let handle = thread::Builder::new()
            .name("mock-video-capture".into())
            .spawn(move || {
                let start = Instant::now();
                let mut seq: u64 = 1;
                while !stop_clone.load(Ordering::Relaxed) {
                    let target_time = start + frame_interval.saturating_mul(seq as u32);
                    let hns = ((seq - 1) as i64) * (10_000_000i64 / fps as i64);
                    let frame = Arc::new(generate_smpte_frame(width, height, format, seq, hns));
                    slot.store(Arc::clone(&frame));
                    cap_clone.fetch_add(1, Ordering::Relaxed);

                    if let Ok(guard) = recorder_tx.lock() {
                        if let Some(tx) = guard.as_ref() {
                            if tx.try_send(frame).is_err() {
                                drop_clone.fetch_add(1, Ordering::Relaxed);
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
