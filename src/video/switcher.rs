use crate::config::{PreferredSubtype, SwitcherCaptureMode, SwitcherConfig};
use crate::video::mf_capture::{
    ReaderFormatInfo, extract_video_frame, negotiate_output_media_type, read_current_format,
};
use crate::video::mf_enum::{create_media_source_by_id, parse_video_mode};
use crate::video::mock::{DemoPattern, demo_pattern_for_id, generate_demo_frame};
use crate::video::{PixelFormat, VideoDeviceInfo, VideoFrame, VideoMode};
use crate::win_com::MfSessionGuard;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaSource, IMFMediaType, IMFSourceReader, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM, MFCreateAttributes,
    MFCreateSourceReaderFromMediaSource, MFVideoFormat_MJPG, MFVideoFormat_NV12,
    MFVideoFormat_YUY2,
};
use windows::core::GUID;

const MF_E_HW_MFT_FAILED_START_STREAMING_CODE: i32 = 0xC00D3704_u32 as i32;
const MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED_CODE: i32 = 0xC00D3EA2_u32 as i32;
const ERROR_SHARING_VIOLATION_HRESULT: i32 = 0x80070020_u32 as i32;
const BUSY_BACKOFF: Duration = Duration::from_secs(10);
const DEFAULT_THUMB_MAX_W: u32 = 320;
const DEFAULT_THUMB_MAX_H: u32 = 180;

#[derive(Debug, Clone)]
pub struct ThumbnailFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub sequence: u64,
    pub captured_at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TileStatus {
    #[default]
    Idle,
    Scanning,
    Live,
    Ready,
    NoSignal,
    Busy,
    PausedRecording,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct TileSnapshot {
    pub device_id: String,
    pub device_name: String,
    pub status: TileStatus,
    pub thumbnail: Option<ThumbnailFrame>,
    pub resolution_label: Option<String>,
    pub last_updated: Option<Instant>,
    pub is_active: bool,
    pub is_scanning: bool,
}

#[derive(Debug, Clone)]
pub struct SwitcherStateSnapshot {
    pub tiles: Vec<TileSnapshot>,
    pub capture_mode: SwitcherCaptureMode,
    pub scanning_index: Option<usize>,
    pub total_scannable: usize,
    pub paused_for_recording: bool,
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

/// Downscales any `VideoFrame` (`NV12`, `YUY2`, `BGRA`, `RGBA`) directly into a compact
/// `RGBA8` thumbnail buffer while preserving source aspect ratio and avoiding any
/// intermediate full-frame RGBA allocation.
pub fn downscale_frame_to_thumbnail(frame: &VideoFrame, max_w: u32, max_h: u32) -> ThumbnailFrame {
    if frame.width == 0 || frame.height == 0 || max_w == 0 || max_h == 0 || frame.data.is_empty() {
        return ThumbnailFrame {
            width: 2,
            height: 2,
            rgba: vec![0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255],
            sequence: frame.sequence,
            captured_at: frame.captured_at,
        };
    }

    let scale = (max_w as f32 / frame.width as f32)
        .min(max_h as f32 / frame.height as f32)
        .min(1.0);
    let dst_w = ((frame.width as f32 * scale).round() as u32).clamp(1, max_w);
    let dst_h = ((frame.height as f32 * scale).round() as u32).clamp(1, max_h);

    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    let stride = frame.stride;
    let data = &frame.data;

    let mut rgba = vec![0u8; dw * dh * 4];

    match frame.format {
        PixelFormat::Rgba | PixelFormat::Bgra => {
            let is_bgra = frame.format == PixelFormat::Bgra;
            for dy in 0..dh {
                let sy = ((dy as u64 * sh as u64) / dh as u64) as usize;
                let row_base = sy * stride;
                let dst_row = &mut rgba[dy * dw * 4..(dy + 1) * dw * 4];
                for dx in 0..dw {
                    let sx = ((dx as u64 * sw as u64) / dw as u64) as usize;
                    let off = row_base + sx * 4;
                    let doff = dx * 4;
                    if off + 3 < data.len() {
                        if is_bgra {
                            dst_row[doff] = data[off + 2];
                            dst_row[doff + 1] = data[off + 1];
                            dst_row[doff + 2] = data[off];
                        } else {
                            dst_row[doff] = data[off];
                            dst_row[doff + 1] = data[off + 1];
                            dst_row[doff + 2] = data[off + 2];
                        }
                        dst_row[doff + 3] = 255;
                    }
                }
            }
        }
        PixelFormat::Yuy2 => {
            for dy in 0..dh {
                let sy = ((dy as u64 * sh as u64) / dh as u64) as usize;
                let row_base = sy * stride;
                let dst_row = &mut rgba[dy * dw * 4..(dy + 1) * dw * 4];
                for dx in 0..dw {
                    let sx = ((dx as u64 * sw as u64) / dw as u64) as usize;
                    let pair = row_base + (sx / 2) * 4;
                    let doff = dx * 4;
                    if pair + 3 < data.len() {
                        let y_val = if (sx & 1) == 0 {
                            data[pair]
                        } else {
                            data[pair + 2]
                        };
                        let u = data[pair + 1];
                        let v = data[pair + 3];
                        let [r, g, b] = yuv_bt709_limited_to_rgb(y_val, u, v);
                        dst_row[doff] = r;
                        dst_row[doff + 1] = g;
                        dst_row[doff + 2] = b;
                        dst_row[doff + 3] = 255;
                    }
                }
            }
        }
        PixelFormat::Nv12 => {
            let uv_base = sh * stride;
            for dy in 0..dh {
                let sy = ((dy as u64 * sh as u64) / dh as u64) as usize;
                let y_row_base = sy * stride;
                let uv_row_base = uv_base + (sy / 2) * stride;
                let dst_row = &mut rgba[dy * dw * 4..(dy + 1) * dw * 4];
                for dx in 0..dw {
                    let sx = ((dx as u64 * sw as u64) / dw as u64) as usize;
                    let y_off = y_row_base + sx;
                    let uv_off = uv_row_base + (sx / 2) * 2;
                    let doff = dx * 4;
                    let y_val = data.get(y_off).copied().unwrap_or(16);
                    let u = data.get(uv_off).copied().unwrap_or(128);
                    let v = data.get(uv_off + 1).copied().unwrap_or(128);
                    let [r, g, b] = yuv_bt709_limited_to_rgb(y_val, u, v);
                    dst_row[doff] = r;
                    dst_row[doff + 1] = g;
                    dst_row[doff + 2] = b;
                    dst_row[doff + 3] = 255;
                }
            }
        }
    }

    ThumbnailFrame {
        width: dst_w,
        height: dst_h,
        rgba,
        sequence: frame.sequence,
        captured_at: frame.captured_at,
    }
}

/// Computes an approximate mean luminance (0..=255) across a subsampled 16x16 grid
/// to detect black/unexposed warmup frames cheaply.
pub fn mean_frame_luminance(frame: &VideoFrame) -> u8 {
    if frame.width == 0 || frame.height == 0 || frame.data.is_empty() {
        return 0;
    }
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    let cols = 16usize.min(sw);
    let rows = 16usize.min(sh);
    let mut sum: u64 = 0;
    let mut count: u64 = 0;

    for gy in 0..rows {
        let y = (gy * sh) / rows;
        let row_base = y * frame.stride;
        for gx in 0..cols {
            let x = (gx * sw) / cols;
            let luma = match frame.format {
                PixelFormat::Nv12 => frame.data.get(row_base + x).copied().unwrap_or(0) as u64,
                PixelFormat::Yuy2 => {
                    let pair = row_base + (x / 2) * 4;
                    let off = if (x & 1) == 0 { pair } else { pair + 2 };
                    frame.data.get(off).copied().unwrap_or(0) as u64
                }
                PixelFormat::Rgba => {
                    let off = row_base + x * 4;
                    if off + 2 < frame.data.len() {
                        let r = frame.data[off] as u64;
                        let g = frame.data[off + 1] as u64;
                        let b = frame.data[off + 2] as u64;
                        (2126 * r + 7152 * g + 722 * b) / 10000
                    } else {
                        0
                    }
                }
                PixelFormat::Bgra => {
                    let off = row_base + x * 4;
                    if off + 2 < frame.data.len() {
                        let b = frame.data[off] as u64;
                        let g = frame.data[off + 1] as u64;
                        let r = frame.data[off + 2] as u64;
                        (2126 * r + 7152 * g + 722 * b) / 10000
                    } else {
                        0
                    }
                }
            };
            sum += luma;
            count += 1;
        }
    }

    sum.checked_div(count).unwrap_or(0) as u8
}

fn subtype_priority(subtype: &str) -> u32 {
    match subtype.to_ascii_uppercase().as_str() {
        "MJPG" => 3,
        "NV12" => 2,
        "YUY2" => 1,
        _ => 0,
    }
}

/// Selects the lightest native mode for thumbnail probing:
/// filters `width <= max_probe_width` if available, otherwise chooses the smallest resolution.
pub fn select_lightest_probe_mode(modes: &[VideoMode], max_probe_width: u32) -> Option<VideoMode> {
    if modes.is_empty() {
        return None;
    }
    let filtered: Vec<&VideoMode> = modes
        .iter()
        .filter(|m| m.width <= max_probe_width)
        .collect();
    let pool: Vec<&VideoMode> = if filtered.is_empty() {
        modes.iter().collect()
    } else {
        filtered
    };

    pool.into_iter()
        .min_by(|a, b| {
            let area_a = (a.width as u64) * (a.height as u64);
            let area_b = (b.width as u64) * (b.height as u64);
            area_a
                .cmp(&area_b)
                .then_with(|| subtype_priority(&b.subtype).cmp(&subtype_priority(&a.subtype)))
                .then_with(|| {
                    let da = (a.fps() - 30.0).abs();
                    let db = (b.fps() - 30.0).abs();
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
        })
        .cloned()
}

fn format_mode_label(mode: &VideoMode) -> String {
    let fps = mode.fps().round() as u32;
    if fps > 0 {
        format!("{}x{}@{fps}", mode.width, mode.height)
    } else {
        format!("{}x{}", mode.width, mode.height)
    }
}

fn is_busy_hresult(err: &windows::core::Error) -> bool {
    let code = err.code().0;
    code == E_ACCESSDENIED.0
        || code == MF_E_HW_MFT_FAILED_START_STREAMING_CODE
        || code == MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED_CODE
        || code == ERROR_SHARING_VIOLATION_HRESULT
}

/// Guarantees exact Media Foundation release order on every exit path:
/// 1. `drop(reader)`
/// 2. `media_source.Shutdown()`
/// 3. `drop(media_source)`
struct MfProbeHandle {
    reader: Option<IMFSourceReader>,
    source: Option<IMFMediaSource>,
}

impl Drop for MfProbeHandle {
    fn drop(&mut self) {
        drop(self.reader.take());
        if let Some(src) = self.source.take() {
            unsafe {
                let _ = src.Shutdown();
            }
            drop(src);
        }
    }
}

fn select_probe_native_media_type(reader: &IMFSourceReader, max_probe_width: u32) {
    let mut candidates: Vec<(VideoMode, GUID, IMFMediaType)> = Vec::new();
    let mut idx = 0u32;
    while let Ok(mt) =
        unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, idx) }
    {
        idx += 1;
        if let Some(mode) = parse_video_mode(&mt) {
            let guid = unsafe { mt.GetGUID(&MF_MT_SUBTYPE) }.unwrap_or_default();
            candidates.push((mode, guid, mt));
        }
    }
    if candidates.is_empty() {
        return;
    }

    let modes: Vec<VideoMode> = candidates.iter().map(|(m, _, _)| m.clone()).collect();
    if let Some(target) = select_lightest_probe_mode(&modes, max_probe_width) {
        if let Some((_, _, mt)) = candidates.into_iter().find(|(m, guid, _)| {
            m.width == target.width
                && m.height == target.height
                && m.subtype == target.subtype
                && (*guid == MFVideoFormat_MJPG
                    || *guid == MFVideoFormat_NV12
                    || *guid == MFVideoFormat_YUY2
                    || m == &target)
        }) {
            let _ = unsafe {
                reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &mt)
            };
        }
    }
}

fn open_probe_handle(
    device_id: &str,
    max_probe_width: u32,
) -> Result<(MfProbeHandle, Option<ReaderFormatInfo>), ProbeOpenError> {
    let source = create_media_source_by_id(device_id).map_err(ProbeOpenError::from_mf)?;

    let attrs = unsafe {
        let mut a: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut a, 2)
            .map_err(ProbeOpenError::from_mf)
            .and_then(|()| {
                a.ok_or_else(|| ProbeOpenError::Other("MFCreateAttributes null".into()))
            })?
    };
    if let Err(e) = unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) } {
        unsafe {
            let _ = source.Shutdown();
        }
        return Err(ProbeOpenError::from_mf(e));
    }

    let reader = match unsafe { MFCreateSourceReaderFromMediaSource(&source, &attrs) } {
        Ok(r) => r,
        Err(e) => {
            unsafe {
                let _ = source.Shutdown();
            }
            return Err(ProbeOpenError::from_mf(e));
        }
    };

    select_probe_native_media_type(&reader, max_probe_width);
    negotiate_output_media_type(&reader, PreferredSubtype::Auto);
    let fmt_info = read_current_format(&reader);

    Ok((
        MfProbeHandle {
            reader: Some(reader),
            source: Some(source),
        },
        fmt_info,
    ))
}

enum ProbeOpenError {
    Busy,
    Other(String),
}

impl ProbeOpenError {
    fn from_mf(err: windows::core::Error) -> Self {
        if is_busy_hresult(&err) {
            Self::Busy
        } else {
            Self::Other(format!("{err:?}"))
        }
    }
}

#[derive(Debug, Clone, Default)]
struct TileData {
    status: TileStatus,
    thumbnail: Option<ThumbnailFrame>,
    resolution_label: Option<String>,
    last_updated: Option<Instant>,
    busy_until: Option<Instant>,
}

struct SharedState {
    config: SwitcherConfig,
    visible: bool,
    paused_for_recording: bool,
    active_video_id: Option<String>,
    devices: Vec<VideoDeviceInfo>,
    tiles: HashMap<String, TileData>,
    currently_probing_id: Option<String>,
    scanning_index: Option<usize>,
    open_live_devices: HashSet<String>,
    interrupt_device_id: Option<String>,
    suppressed_device: Option<(String, Instant)>,
    refresh_epoch: u64,
    next_thumb_seq: u64,
}

impl SharedState {
    fn is_scanning_enabled(&self) -> bool {
        self.visible && !(self.paused_for_recording && self.config.pause_while_recording)
    }

    fn is_device_blocked(&self, id: &str, now: Instant) -> bool {
        if self.active_video_id.as_deref() == Some(id) {
            return true;
        }
        if self.interrupt_device_id.as_deref() == Some(id) {
            return true;
        }
        if let Some((ref sup_id, until)) = self.suppressed_device {
            if sup_id == id && now < until {
                return true;
            }
        }
        false
    }

    fn alloc_seq(&mut self) -> u64 {
        self.next_thumb_seq += 1;
        self.next_thumb_seq
    }
}

struct LiveWorkerEntry {
    stop_flag: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

pub struct SwitcherManager {
    state: Arc<Mutex<SharedState>>,
    cvar: Arc<Condvar>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SwitcherManager {
    pub fn new(config: SwitcherConfig) -> Self {
        let state = Arc::new(Mutex::new(SharedState {
            config,
            visible: false,
            paused_for_recording: false,
            active_video_id: None,
            devices: Vec::new(),
            tiles: HashMap::new(),
            currently_probing_id: None,
            scanning_index: None,
            open_live_devices: HashSet::new(),
            interrupt_device_id: None,
            suppressed_device: None,
            refresh_epoch: 0,
            next_thumb_seq: 1,
        }));
        let cvar = Arc::new(Condvar::new());
        let stop_flag = Arc::new(AtomicBool::new(false));

        let state_c = Arc::clone(&state);
        let cvar_c = Arc::clone(&cvar);
        let stop_c = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("video-switcher-worker".into())
            .spawn(move || {
                switcher_worker_main(state_c, cvar_c, stop_c);
            })
            .expect("spawn video-switcher-worker thread");

        Self {
            state,
            cvar,
            stop_flag,
            handle: Some(handle),
        }
    }

    pub fn update_config(&self, config: SwitcherConfig) {
        if let Ok(mut st) = self.state.lock() {
            let mode_changed = st.config.capture_mode != config.capture_mode;
            st.config = config;
            if mode_changed {
                st.refresh_epoch += 1;
            }
        }
        self.cvar.notify_all();
    }

    pub fn set_visible(&self, visible: bool) {
        if let Ok(mut st) = self.state.lock() {
            if st.visible != visible {
                st.visible = visible;
                if visible {
                    st.refresh_epoch += 1;
                }
            }
        }
        self.cvar.notify_all();
    }

    pub fn is_visible(&self) -> bool {
        self.state.lock().map(|st| st.visible).unwrap_or(false)
    }

    pub fn set_paused_for_recording(&self, paused: bool) {
        if let Ok(mut st) = self.state.lock() {
            if st.paused_for_recording != paused {
                st.paused_for_recording = paused;
                if !paused && st.visible {
                    st.refresh_epoch += 1;
                }
            }
        }
        self.cvar.notify_all();
    }

    pub fn set_active_device(&self, device_id: Option<String>) {
        if let Ok(mut st) = self.state.lock() {
            if st.active_video_id != device_id {
                st.active_video_id = device_id.clone();
            }
            if let Some(ref sup_id) = device_id {
                if st
                    .suppressed_device
                    .as_ref()
                    .is_some_and(|(s, _)| s == sup_id)
                {
                    st.suppressed_device = None;
                }
            }
            if st.interrupt_device_id == device_id {
                st.interrupt_device_id = None;
            }
        }
        self.cvar.notify_all();
    }

    pub fn update_devices(&self, devices: Vec<VideoDeviceInfo>) {
        if let Ok(mut st) = self.state.lock() {
            let valid_ids: HashSet<String> = devices.iter().map(|d| d.id.clone()).collect();
            st.tiles.retain(|id, _| valid_ids.contains(id));
            for dev in &devices {
                let entry = st.tiles.entry(dev.id.clone()).or_default();
                if entry.resolution_label.is_none() {
                    if let Some(m) = dev.modes.first() {
                        entry.resolution_label = Some(format_mode_label(m));
                    }
                }
            }
            st.devices = devices;
            if st.visible {
                st.refresh_epoch += 1;
            }
        }
        self.cvar.notify_all();
    }

    /// Updates the tile of the currently active video source directly from `frame_slot`
    /// without ever opening the active device a second time.
    pub fn update_active_thumbnail(&self, frame: &VideoFrame) {
        let mut thumb =
            downscale_frame_to_thumbnail(frame, DEFAULT_THUMB_MAX_W, DEFAULT_THUMB_MAX_H);
        if let Ok(mut st) = self.state.lock() {
            let Some(active_id) = st.active_video_id.clone() else {
                return;
            };
            thumb.sequence = st.alloc_seq();
            let res_lbl = format!("{}x{}", frame.width, frame.height);
            let entry = st.tiles.entry(active_id).or_default();
            entry.thumbnail = Some(thumb);
            entry.status = TileStatus::Live;
            entry.last_updated = Some(Instant::now());
            entry.resolution_label.get_or_insert(res_lbl);
        }
    }

    pub fn trigger_refresh(&self) {
        if let Ok(mut st) = self.state.lock() {
            for tile in st.tiles.values_mut() {
                tile.busy_until = None;
            }
            st.refresh_epoch += 1;
        }
        self.cvar.notify_all();
    }

    /// Signals the switcher worker to immediately release `device_id` (if open)
    /// and blocks until the handle is closed + `IMFMediaSource::Shutdown()` completes,
    /// or `timeout` elapses. Returns `true` if the device is free.
    pub fn release_device_and_wait(&self, device_id: &str, timeout: Duration) -> bool {
        let Ok(mut st) = self.state.lock() else {
            return false;
        };

        st.interrupt_device_id = Some(device_id.to_string());
        st.suppressed_device = Some((
            device_id.to_string(),
            Instant::now() + Duration::from_secs(2),
        ));
        self.cvar.notify_all();

        let is_open = |s: &SharedState| {
            s.currently_probing_id.as_deref() == Some(device_id)
                || s.open_live_devices.contains(device_id)
        };

        if !is_open(&st) {
            if st.interrupt_device_id.as_deref() == Some(device_id) {
                st.interrupt_device_id = None;
            }
            return true;
        }

        let deadline = Instant::now() + timeout;
        while is_open(&st) {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, wait_res) = self
                .cvar
                .wait_timeout(st, rem)
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
            if wait_res.timed_out() && is_open(&st) {
                break;
            }
        }

        let released = !is_open(&st);
        if st.interrupt_device_id.as_deref() == Some(device_id) {
            st.interrupt_device_id = None;
        }
        released
    }

    pub fn snapshot(&self) -> SwitcherStateSnapshot {
        let Ok(st) = self.state.lock() else {
            return SwitcherStateSnapshot {
                tiles: Vec::new(),
                capture_mode: SwitcherCaptureMode::RoundRobin,
                scanning_index: None,
                total_scannable: 0,
                paused_for_recording: false,
            };
        };

        let paused = st.paused_for_recording && st.config.pause_while_recording;
        let total_scannable = st
            .devices
            .iter()
            .filter(|d| st.active_video_id.as_deref() != Some(d.id.as_str()))
            .count();

        let tiles = st
            .devices
            .iter()
            .map(|dev| {
                let is_active = st.active_video_id.as_deref() == Some(dev.id.as_str());
                let is_scanning = !paused && st.currently_probing_id.as_deref() == Some(&dev.id);
                let data = st.tiles.get(&dev.id);
                let mut status = data.map(|d| d.status.clone()).unwrap_or(TileStatus::Idle);
                if is_active {
                    if status == TileStatus::Idle {
                        status = TileStatus::Live;
                    }
                } else if paused {
                    status = TileStatus::PausedRecording;
                } else if is_scanning {
                    status = TileStatus::Scanning;
                }

                TileSnapshot {
                    device_id: dev.id.clone(),
                    device_name: dev.name.clone(),
                    status,
                    thumbnail: data.and_then(|d| d.thumbnail.clone()),
                    resolution_label: data
                        .and_then(|d| d.resolution_label.clone())
                        .or_else(|| dev.modes.first().map(format_mode_label)),
                    last_updated: data.and_then(|d| d.last_updated),
                    is_active,
                    is_scanning,
                }
            })
            .collect();

        SwitcherStateSnapshot {
            tiles,
            capture_mode: st.config.capture_mode,
            scanning_index: if paused { None } else { st.scanning_index },
            total_scannable,
            paused_for_recording: paused,
        }
    }

    pub fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.cvar.notify_all();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for SwitcherManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn switcher_worker_main(
    state: Arc<Mutex<SharedState>>,
    cvar: Arc<Condvar>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut mf_session: Option<MfSessionGuard> = None;
    let mut rr_cursor: usize = 0;
    let mut rr_fast_pass_remaining: usize = 0;
    let mut last_epoch_seen: u64 = 0;
    let mut on_demand_done_epoch: u64 = 0;
    let mut live_workers: HashMap<String, LiveWorkerEntry> = HashMap::new();
    let mut mock_seq: u64 = 1;

    while !stop_flag.load(Ordering::Acquire) {
        let (enabled, mode, cfg, devices, active_id, epoch, interrupted) = {
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                if st.is_scanning_enabled() {
                    break;
                }
                // Stop any open live workers immediately while hidden or paused
                if !live_workers.is_empty() {
                    drop(st);
                    stop_all_live_workers(&mut live_workers);
                    st = state.lock().unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                st.currently_probing_id = None;
                st.scanning_index = None;
                st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            if st.refresh_epoch != last_epoch_seen {
                last_epoch_seen = st.refresh_epoch;
                rr_fast_pass_remaining = st.devices.len();
            }
            (
                st.is_scanning_enabled(),
                st.config.capture_mode,
                st.config.clone(),
                st.devices.clone(),
                st.active_video_id.clone(),
                st.refresh_epoch,
                st.interrupt_device_id.clone(),
            )
        };

        if !enabled {
            continue;
        }

        if mode != SwitcherCaptureMode::Live && !live_workers.is_empty() {
            stop_all_live_workers(&mut live_workers);
        }

        match mode {
            SwitcherCaptureMode::RoundRobin | SwitcherCaptureMode::OnDemand => {
                if mode == SwitcherCaptureMode::OnDemand && on_demand_done_epoch == epoch {
                    let st = state.lock().unwrap_or_else(|e| e.into_inner());
                    if !stop_flag.load(Ordering::Acquire)
                        && st.refresh_epoch == epoch
                        && st.config.capture_mode == SwitcherCaptureMode::OnDemand
                        && st.is_scanning_enabled()
                    {
                        let _ = cvar.wait_timeout(st, Duration::from_millis(250));
                    }
                    continue;
                }

                let scannable: Vec<(usize, VideoDeviceInfo)> = devices
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| active_id.as_deref() != Some(d.id.as_str()))
                    .map(|(i, d)| (i, d.clone()))
                    .collect();

                if scannable.is_empty() {
                    if mode == SwitcherCaptureMode::OnDemand {
                        on_demand_done_epoch = epoch;
                    }
                    let st = state.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = cvar.wait_timeout(st, Duration::from_millis(250));
                    continue;
                }

                if mode == SwitcherCaptureMode::OnDemand {
                    for (scan_pos, (_, dev)) in scannable.iter().enumerate() {
                        if stop_flag.load(Ordering::Acquire) {
                            break;
                        }
                        {
                            let st = state.lock().unwrap_or_else(|e| e.into_inner());
                            if !st.is_scanning_enabled()
                                || st.config.capture_mode != SwitcherCaptureMode::OnDemand
                                || st.refresh_epoch != epoch
                            {
                                break;
                            }
                        }
                        probe_single_device(
                            &state,
                            &cvar,
                            &stop_flag,
                            &mut mf_session,
                            dev,
                            &cfg,
                            scan_pos + 1,
                            &mut mock_seq,
                        );
                    }
                    if let Ok(mut st) = state.lock() {
                        st.scanning_index = None;
                        if st.refresh_epoch == epoch && st.is_scanning_enabled() {
                            on_demand_done_epoch = epoch;
                        }
                    }
                    continue;
                }

                // RoundRobin: pick next eligible device starting from rr_cursor
                let now = Instant::now();
                let mut picked: Option<(usize, VideoDeviceInfo)> = None;
                for offset in 0..scannable.len() {
                    let idx = (rr_cursor + offset) % scannable.len();
                    let (_, ref dev) = scannable[idx];
                    let eligible = {
                        let st = state.lock().unwrap_or_else(|e| e.into_inner());
                        let busy_skip = st
                            .tiles
                            .get(&dev.id)
                            .and_then(|t| t.busy_until)
                            .is_some_and(|until| now < until);
                        !st.is_device_blocked(&dev.id, now) && !busy_skip
                    };
                    if eligible {
                        picked = Some((idx, dev.clone()));
                        rr_cursor = (idx + 1) % scannable.len();
                        break;
                    }
                }

                if let Some((scan_pos, dev)) = picked {
                    let is_mock = dev.is_mock;
                    probe_single_device(
                        &state,
                        &cvar,
                        &stop_flag,
                        &mut mf_session,
                        &dev,
                        &cfg,
                        scan_pos + 1,
                        &mut mock_seq,
                    );
                    rr_fast_pass_remaining = rr_fast_pass_remaining.saturating_sub(1);
                    let wait_ms = if rr_fast_pass_remaining > 0 {
                        if is_mock { 5 } else { 20 }
                    } else {
                        cfg.round_robin_interval_ms
                    };
                    wait_interruptible(
                        &state,
                        &cvar,
                        &stop_flag,
                        epoch,
                        Duration::from_millis(wait_ms),
                    );
                } else {
                    if let Ok(mut st) = state.lock() {
                        st.scanning_index = None;
                    }
                    wait_interruptible(
                        &state,
                        &cvar,
                        &stop_flag,
                        epoch,
                        Duration::from_millis(200),
                    );
                }
            }
            SwitcherCaptureMode::Live => {
                // Prune live workers for devices removed, active, busy, interrupted, or above limit
                let now = Instant::now();
                let desired_ids: Vec<VideoDeviceInfo> = {
                    let st = state.lock().unwrap_or_else(|e| e.into_inner());
                    devices
                        .iter()
                        .filter(|d| !d.is_mock)
                        .filter(|d| {
                            let busy_skip = st
                                .tiles
                                .get(&d.id)
                                .and_then(|t| t.busy_until)
                                .is_some_and(|u| now < u);
                            !st.is_device_blocked(&d.id, now) && !busy_skip
                        })
                        .take(cfg.max_live_streams)
                        .cloned()
                        .collect()
                };
                let desired_set: HashSet<String> =
                    desired_ids.iter().map(|d| d.id.clone()).collect();

                let to_stop: Vec<String> = live_workers
                    .keys()
                    .filter(|id| {
                        !desired_set.contains(*id) || interrupted.as_deref() == Some(id.as_str())
                    })
                    .cloned()
                    .collect();
                for id in to_stop {
                    if let Some(entry) = live_workers.remove(&id) {
                        entry.stop_flag.store(true, Ordering::Release);
                        let _ = entry.handle.join();
                    }
                }

                // Spawn live workers for real MF devices not yet running
                for dev in desired_ids {
                    if live_workers.contains_key(&dev.id) {
                        continue;
                    }
                    let worker_stop = Arc::new(AtomicBool::new(false));
                    let ws_c = Arc::clone(&worker_stop);
                    let gs_c = Arc::clone(&stop_flag);
                    let st_c = Arc::clone(&state);
                    let cv_c = Arc::clone(&cvar);
                    let dev_c = dev.clone();
                    let cfg_c = cfg.clone();

                    if let Ok(mut st) = state.lock() {
                        if st.is_device_blocked(&dev.id, Instant::now()) {
                            continue;
                        }
                        st.open_live_devices.insert(dev.id.clone());
                    }

                    if let Ok(h) = thread::Builder::new()
                        .name("switcher-live-stream".into())
                        .spawn(move || {
                            live_stream_worker(st_c, cv_c, gs_c, ws_c, dev_c, cfg_c);
                        })
                    {
                        live_workers.insert(
                            dev.id.clone(),
                            LiveWorkerEntry {
                                stop_flag: worker_stop,
                                handle: h,
                            },
                        );
                    } else if let Ok(mut st) = state.lock() {
                        st.open_live_devices.remove(&dev.id);
                    }
                }

                // Update mock devices inline in Live mode at live_preview_fps
                let mock_devs: Vec<VideoDeviceInfo> = {
                    let st = state.lock().unwrap_or_else(|e| e.into_inner());
                    devices
                        .iter()
                        .filter(|d| d.is_mock && !st.is_device_blocked(&d.id, now))
                        .take(cfg.max_live_streams)
                        .cloned()
                        .collect()
                };
                for dev in &mock_devs {
                    probe_mock_device(&state, dev, &mut mock_seq, true);
                }

                let interval = Duration::from_millis((1000 / cfg.live_preview_fps.max(1)) as u64);
                wait_interruptible(&state, &cvar, &stop_flag, epoch, interval);
            }
        }
    }

    stop_all_live_workers(&mut live_workers);
    drop(mf_session.take());
}

fn stop_all_live_workers(workers: &mut HashMap<String, LiveWorkerEntry>) {
    let entries: Vec<LiveWorkerEntry> = workers.drain().map(|(_, v)| v).collect();
    for e in &entries {
        e.stop_flag.store(true, Ordering::Release);
    }
    for e in entries {
        let _ = e.handle.join();
    }
}

fn wait_interruptible(
    state: &Arc<Mutex<SharedState>>,
    cvar: &Arc<Condvar>,
    stop_flag: &AtomicBool,
    epoch: u64,
    dur: Duration,
) {
    let deadline = Instant::now() + dur;
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    while !stop_flag.load(Ordering::Acquire)
        && st.is_scanning_enabled()
        && st.refresh_epoch == epoch
        && st.interrupt_device_id.is_none()
    {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (guard, res) = cvar
            .wait_timeout(st, rem)
            .unwrap_or_else(|e| e.into_inner());
        st = guard;
        if res.timed_out() {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn probe_single_device(
    state: &Arc<Mutex<SharedState>>,
    cvar: &Arc<Condvar>,
    stop_flag: &AtomicBool,
    mf_session: &mut Option<MfSessionGuard>,
    dev: &VideoDeviceInfo,
    cfg: &SwitcherConfig,
    scan_index_1based: usize,
    mock_seq: &mut u64,
) {
    {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if stop_flag.load(Ordering::Acquire)
            || !st.is_scanning_enabled()
            || st.is_device_blocked(&dev.id, Instant::now())
        {
            return;
        }
        st.currently_probing_id = Some(dev.id.clone());
        st.scanning_index = Some(scan_index_1based);
    }

    if dev.is_mock {
        probe_mock_device(state, dev, mock_seq, false);
    } else {
        if mf_session.is_none() {
            match MfSessionGuard::startup() {
                Ok(g) => *mf_session = Some(g),
                Err(e) => {
                    if let Ok(mut st) = state.lock() {
                        let entry = st.tiles.entry(dev.id.clone()).or_default();
                        entry.status = TileStatus::Error(format!("MFStartup: {e}"));
                    }
                    clear_probing(state, cvar);
                    return;
                }
            }
        }
        probe_mf_device(state, stop_flag, dev, cfg);
    }

    clear_probing(state, cvar);
}

fn clear_probing(state: &Arc<Mutex<SharedState>>, cvar: &Arc<Condvar>) {
    if let Ok(mut st) = state.lock() {
        st.currently_probing_id = None;
    }
    cvar.notify_all();
}

fn probe_mock_device(
    state: &Arc<Mutex<SharedState>>,
    dev: &VideoDeviceInfo,
    mock_seq: &mut u64,
    is_live: bool,
) {
    let pattern = demo_pattern_for_id(&dev.id).unwrap_or(DemoPattern::Smpte);
    *mock_seq += 1;
    let seq = *mock_seq;
    let frame_opt = generate_demo_frame(pattern, 320, 180, PixelFormat::Nv12, seq, 0);

    if let Ok(mut st) = state.lock() {
        if st.is_device_blocked(&dev.id, Instant::now()) {
            return;
        }
        let thumb_seq = st.alloc_seq();
        let entry = st.tiles.entry(dev.id.clone()).or_default();
        if let Some(frame) = frame_opt {
            let mut thumb =
                downscale_frame_to_thumbnail(&frame, DEFAULT_THUMB_MAX_W, DEFAULT_THUMB_MAX_H);
            thumb.sequence = thumb_seq;
            entry.thumbnail = Some(thumb);
            entry.status = if is_live {
                TileStatus::Live
            } else {
                TileStatus::Ready
            };
            entry.last_updated = Some(Instant::now());
        } else {
            entry.status = TileStatus::NoSignal;
            entry.last_updated = Some(Instant::now());
        }
        if entry.resolution_label.is_none() {
            if let Some(m) = dev.modes.first() {
                entry.resolution_label = Some(format_mode_label(m));
            }
        }
    }
}

fn should_abort_probe(
    state: &Arc<Mutex<SharedState>>,
    stop_flag: &AtomicBool,
    dev_id: &str,
) -> bool {
    if stop_flag.load(Ordering::Acquire) {
        return true;
    }
    let Ok(st) = state.lock() else {
        return true;
    };
    !st.is_scanning_enabled() || st.is_device_blocked(dev_id, Instant::now())
}

fn probe_mf_device(
    state: &Arc<Mutex<SharedState>>,
    stop_flag: &AtomicBool,
    dev: &VideoDeviceInfo,
    cfg: &SwitcherConfig,
) {
    let (handle, mut fmt_info) = match open_probe_handle(&dev.id, cfg.max_probe_width) {
        Ok(res) => res,
        Err(ProbeOpenError::Busy) => {
            if let Ok(mut st) = state.lock() {
                let entry = st.tiles.entry(dev.id.clone()).or_default();
                entry.status = TileStatus::Busy;
                entry.busy_until = Some(Instant::now() + BUSY_BACKOFF);
            }
            return;
        }
        Err(ProbeOpenError::Other(msg)) => {
            if let Ok(mut st) = state.lock() {
                let entry = st.tiles.entry(dev.id.clone()).or_default();
                entry.status = TileStatus::Error(msg);
            }
            return;
        }
    };

    let Some(reader) = handle.reader.as_ref() else {
        return;
    };

    let deadline = Instant::now() + Duration::from_millis(cfg.probe_timeout_ms);
    let warmup_target = cfg.warmup_frames.max(1);
    let mut frames_read: u32 = 0;
    let mut best_frame: Option<VideoFrame> = None;
    let mut saw_busy = false;

    while Instant::now() < deadline {
        if should_abort_probe(state, stop_flag, &dev.id) {
            return;
        }

        let mut stream_index = 0u32;
        let mut flags = 0u32;
        let mut timestamp_hns = 0i64;
        let mut sample_opt = None;

        let read_res = unsafe {
            reader.ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                Some(&mut stream_index),
                Some(&mut flags),
                Some(&mut timestamp_hns),
                Some(&mut sample_opt),
            )
        };

        if let Err(err) = read_res {
            if is_busy_hresult(&err) {
                saw_busy = true;
            }
            break;
        }

        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
            fmt_info = read_current_format(reader);
        }

        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            break;
        }

        if let Some(sample) = sample_opt {
            if let Some(ref info) = fmt_info {
                if let Some(frame) =
                    extract_video_frame(&sample, info, timestamp_hns, (frames_read + 1) as u64)
                {
                    frames_read += 1;
                    let luma = mean_frame_luminance(&frame);
                    best_frame = Some(frame);
                    if frames_read >= warmup_target && luma > 8 {
                        break;
                    }
                    continue;
                }
            }
        }

        thread::sleep(Duration::from_millis(5));
    }

    // Explicitly drop handle before recording snapshot (ensures drop(reader) -> source.Shutdown() -> drop(source))
    drop(handle);

    if should_abort_probe(state, stop_flag, &dev.id) {
        return;
    }

    if let Some(frame) = best_frame {
        let mut thumb =
            downscale_frame_to_thumbnail(&frame, DEFAULT_THUMB_MAX_W, DEFAULT_THUMB_MAX_H);
        let res_lbl = fmt_info
            .as_ref()
            .map(|i| format_mode_label(&i.mode))
            .unwrap_or_else(|| format!("{}x{}", frame.width, frame.height));

        if let Ok(mut st) = state.lock() {
            thumb.sequence = st.alloc_seq();
            let entry = st.tiles.entry(dev.id.clone()).or_default();
            entry.thumbnail = Some(thumb);
            entry.status = TileStatus::Ready;
            entry.last_updated = Some(Instant::now());
            entry.busy_until = None;
            entry.resolution_label = Some(res_lbl);
        }
    } else if let Ok(mut st) = state.lock() {
        let entry = st.tiles.entry(dev.id.clone()).or_default();
        if saw_busy {
            entry.status = TileStatus::Busy;
            entry.busy_until = Some(Instant::now() + BUSY_BACKOFF);
        } else {
            entry.status = TileStatus::NoSignal;
            entry.last_updated = Some(Instant::now());
        }
    }
}

fn live_stream_worker(
    state: Arc<Mutex<SharedState>>,
    cvar: Arc<Condvar>,
    global_stop: Arc<AtomicBool>,
    worker_stop: Arc<AtomicBool>,
    dev: VideoDeviceInfo,
    cfg: SwitcherConfig,
) {
    let mf_res = MfSessionGuard::startup();
    if mf_res.is_err()
        || worker_stop.load(Ordering::Acquire)
        || should_abort_probe(&state, &global_stop, &dev.id)
    {
        if let Ok(mut st) = state.lock() {
            st.open_live_devices.remove(&dev.id);
        }
        cvar.notify_all();
        return;
    }

    let handle_res = open_probe_handle(&dev.id, cfg.max_probe_width);
    match handle_res {
        Ok((handle, mut fmt_info)) => {
            if let Some(reader) = handle.reader.as_ref() {
                let frame_interval =
                    Duration::from_millis((1000 / cfg.live_preview_fps.max(1)) as u64);
                let mut last_emit = Instant::now() - frame_interval;
                let mut seq = 1u64;

                while !global_stop.load(Ordering::Acquire) && !worker_stop.load(Ordering::Acquire) {
                    if should_abort_probe(&state, &global_stop, &dev.id) {
                        break;
                    }

                    let mut stream_index = 0u32;
                    let mut flags = 0u32;
                    let mut timestamp_hns = 0i64;
                    let mut sample_opt = None;

                    let read_res = unsafe {
                        reader.ReadSample(
                            MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                            0,
                            Some(&mut stream_index),
                            Some(&mut flags),
                            Some(&mut timestamp_hns),
                            Some(&mut sample_opt),
                        )
                    };

                    if let Err(err) = read_res {
                        if is_busy_hresult(&err) {
                            if let Ok(mut st) = state.lock() {
                                let entry = st.tiles.entry(dev.id.clone()).or_default();
                                entry.status = TileStatus::Busy;
                                entry.busy_until = Some(Instant::now() + BUSY_BACKOFF);
                            }
                        }
                        break;
                    }

                    if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                        fmt_info = read_current_format(reader);
                    }
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        break;
                    }

                    if let Some(sample) = sample_opt {
                        if last_emit.elapsed() >= frame_interval {
                            if let Some(ref info) = fmt_info {
                                if let Some(frame) =
                                    extract_video_frame(&sample, info, timestamp_hns, seq)
                                {
                                    seq += 1;
                                    last_emit = Instant::now();
                                    let mut thumb = downscale_frame_to_thumbnail(
                                        &frame,
                                        DEFAULT_THUMB_MAX_W,
                                        DEFAULT_THUMB_MAX_H,
                                    );
                                    let res_lbl = format_mode_label(&info.mode);
                                    if let Ok(mut st) = state.lock() {
                                        if st.is_device_blocked(&dev.id, Instant::now()) {
                                            break;
                                        }
                                        thumb.sequence = st.alloc_seq();
                                        let entry = st.tiles.entry(dev.id.clone()).or_default();
                                        entry.thumbnail = Some(thumb);
                                        entry.status = TileStatus::Live;
                                        entry.last_updated = Some(Instant::now());
                                        entry.resolution_label = Some(res_lbl);
                                    }
                                }
                            }
                        }
                    } else {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            drop(handle);
        }
        Err(ProbeOpenError::Busy) => {
            if let Ok(mut st) = state.lock() {
                let entry = st.tiles.entry(dev.id.clone()).or_default();
                entry.status = TileStatus::Busy;
                entry.busy_until = Some(Instant::now() + BUSY_BACKOFF);
            }
        }
        Err(ProbeOpenError::Other(msg)) => {
            if let Ok(mut st) = state.lock() {
                let entry = st.tiles.entry(dev.id.clone()).or_default();
                entry.status = TileStatus::Error(msg);
            }
        }
    }

    if let Ok(mut st) = state.lock() {
        st.open_live_devices.remove(&dev.id);
    }
    cvar.notify_all();
}
