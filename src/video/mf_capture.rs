use crate::config::{DeviceProfile, PreferredSubtype};
use crate::video::convert::rgb24_to_nv12;
use crate::video::mf_controls::{query_hardware_controls, set_hardware_control};
use crate::video::mf_enum::{
    create_media_source_by_id, pack_u64_pair, parse_video_mode, unpack_u64_pair,
};
use crate::video::{
    CaptureStatus, HardwareControlKind, HardwareControlState, LatestFrameSlot, PixelFormat,
    VideoFrame, VideoMode,
};
use crate::win_com::MfSessionGuard;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFAttributes, IMFMediaBuffer, IMFMediaSource, IMFMediaType, IMFSample,
    IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFMediaType_Video,
    MFVideoFormat_ARGB32, MFVideoFormat_I420, MFVideoFormat_IYUV, MFVideoFormat_MJPG,
    MFVideoFormat_NV12, MFVideoFormat_RGB24, MFVideoFormat_RGB32, MFVideoFormat_UYVY,
    MFVideoFormat_YUY2,
};
use windows::core::{GUID, Interface};

#[derive(Debug, Clone)]
pub struct CaptureOpenOptions {
    pub device_id: String,
    pub preferred_width: Option<u32>,
    pub preferred_height: Option<u32>,
    pub preferred_fps_num: Option<u32>,
    pub preferred_fps_den: Option<u32>,
    pub preferred_subtype: PreferredSubtype,
    pub mf_video_processing: bool,
    pub auto_reconnect: bool,
    pub reconnect_timeout_ms: u64,
    pub reconnect_interval_ms: u64,
    pub saved_profile: Option<DeviceProfile>,
}

pub enum CaptureCommand {
    SetHardwareControl {
        kind: HardwareControlKind,
        value: i32,
        auto: bool,
    },
    ResetAllHardwareControls,
    Stop,
}

pub struct MfVideoCapture {
    cmd_tx: Sender<CaptureCommand>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub captured_frames: Arc<AtomicU64>,
    pub dropped_frames: Arc<AtomicU64>,
    pub hardware_controls: Arc<Mutex<Vec<HardwareControlState>>>,
    pub active_mode: Arc<Mutex<Option<VideoMode>>>,
}

impl MfVideoCapture {
    pub fn start(
        opts: CaptureOpenOptions,
        slot: Arc<LatestFrameSlot>,
        status: Arc<Mutex<CaptureStatus>>,
        recorder_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    ) -> Self {
        let (cmd_tx, cmd_rx) = unbounded();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let captured_frames = Arc::new(AtomicU64::new(0));
        let cap_clone = Arc::clone(&captured_frames);
        let dropped_frames = Arc::new(AtomicU64::new(0));
        let drop_clone = Arc::clone(&dropped_frames);
        let hardware_controls = Arc::new(Mutex::new(Vec::new()));
        let hw_clone = Arc::clone(&hardware_controls);
        let active_mode = Arc::new(Mutex::new(None));
        let mode_clone = Arc::clone(&active_mode);

        let handle = thread::Builder::new()
            .name("mf-video-capture".into())
            .spawn(move || {
                capture_thread_main(
                    opts,
                    cmd_rx,
                    stop_clone,
                    slot,
                    status,
                    recorder_tx,
                    cap_clone,
                    drop_clone,
                    hw_clone,
                    mode_clone,
                );
            })
            .expect("spawn mf-video-capture thread");

        Self {
            cmd_tx,
            stop_flag,
            handle: Some(handle),
            captured_frames,
            dropped_frames,
            hardware_controls,
            active_mode,
        }
    }

    pub fn set_hardware_control(&self, kind: HardwareControlKind, value: i32, auto: bool) {
        let _ = self
            .cmd_tx
            .send(CaptureCommand::SetHardwareControl { kind, value, auto });
    }

    pub fn reset_hardware_controls(&self) {
        let _ = self.cmd_tx.send(CaptureCommand::ResetAllHardwareControls);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let _ = self.cmd_tx.send(CaptureCommand::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MfVideoCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn capture_thread_main(
    opts: CaptureOpenOptions,
    cmd_rx: Receiver<CaptureCommand>,
    stop_flag: Arc<AtomicBool>,
    slot: Arc<LatestFrameSlot>,
    status: Arc<Mutex<CaptureStatus>>,
    recorder_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    captured_frames: Arc<AtomicU64>,
    dropped_frames: Arc<AtomicU64>,
    hardware_controls: Arc<Mutex<Vec<HardwareControlState>>>,
    active_mode: Arc<Mutex<Option<VideoMode>>>,
) {
    let Ok(_mf) = MfSessionGuard::startup() else {
        set_status(&status, CaptureStatus::Error("MFStartup failed".into()));
        return;
    };

    let mut sequence: u64 = 1;

    'outer: while !stop_flag.load(Ordering::Relaxed) {
        let Ok((source, reader)) = open_source_and_reader(&opts) else {
            if !opts.auto_reconnect {
                set_status(
                    &status,
                    CaptureStatus::Error("Failed to open video source".into()),
                );
                break 'outer;
            }
            set_status(&status, CaptureStatus::Reconnecting);
            if sleep_or_stop(&stop_flag, &cmd_rx, opts.reconnect_interval_ms) {
                break 'outer;
            }
            continue;
        };

        // Query & apply saved hardware controls (only those previously modified by user, preserving auto flag)
        let mut ctrls = query_hardware_controls(&source);
        if let Some(profile) = &opts.saved_profile {
            for ctrl in &mut ctrls {
                let key = ctrl.kind.key_name();
                if let Some(saved) = profile.hw_controls.get(key) {
                    let clamped = saved.value.clamp(ctrl.min, ctrl.max);
                    let use_auto = saved.auto && ctrl.supports_auto;
                    if set_hardware_control(&source, ctrl.kind, clamped, use_auto).is_ok() {
                        ctrl.value = clamped;
                        ctrl.auto = use_auto;
                        ctrl.user_modified = true;
                    }
                }
            }
        }
        if let Ok(mut guard) = hardware_controls.lock() {
            *guard = ctrls;
        }

        let mut cur_format_info = read_current_format(&reader);
        if let Ok(mut m) = active_mode.lock() {
            *m = cur_format_info.as_ref().map(|i| i.mode.clone());
        }

        set_status(&status, CaptureStatus::Running);
        let mut last_valid_frame = Instant::now();

        loop {
            if stop_flag.load(Ordering::Relaxed) {
                unsafe {
                    let _ = source.Shutdown();
                }
                break 'outer;
            }

            // Drain pending UI commands
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    CaptureCommand::SetHardwareControl { kind, value, auto } => {
                        if set_hardware_control(&source, kind, value, auto).is_ok() {
                            if let Ok(mut guard) = hardware_controls.lock() {
                                if let Some(c) = guard.iter_mut().find(|c| c.kind == kind) {
                                    c.value = value;
                                    c.auto = auto;
                                    c.user_modified = true;
                                }
                            }
                        }
                    }
                    CaptureCommand::ResetAllHardwareControls => {
                        if let Ok(mut guard) = hardware_controls.lock() {
                            for c in guard.iter_mut() {
                                let auto = c.supports_auto;
                                if set_hardware_control(&source, c.kind, c.default, auto).is_ok() {
                                    c.value = c.default;
                                    c.auto = auto;
                                    c.user_modified = false;
                                }
                            }
                        }
                    }
                    CaptureCommand::Stop => {
                        unsafe {
                            let _ = source.Shutdown();
                        }
                        break 'outer;
                    }
                }
            }

            let mut stream_index = 0u32;
            let mut flags = 0u32;
            let mut timestamp_hns = 0i64;
            let mut sample_opt: Option<IMFSample> = None;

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
                tracing::warn!("MF ReadSample error: {err:?}");
                set_status(&status, CaptureStatus::SignalLost);
                break;
            }

            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                tracing::info!("MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED detected");
                cur_format_info = read_current_format(&reader);
                if let Ok(mut m) = active_mode.lock() {
                    *m = cur_format_info.as_ref().map(|i| i.mode.clone());
                }
            }

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                tracing::warn!("MF_SOURCE_READERF_ENDOFSTREAM detected");
                set_status(&status, CaptureStatus::SignalLost);
                break;
            }

            if let Some(sample) = sample_opt {
                if let Some(fmt_info) = cur_format_info.as_ref() {
                    if let Some(frame) =
                        extract_video_frame(&sample, fmt_info, timestamp_hns, sequence)
                    {
                        last_valid_frame = Instant::now();
                        sequence += 1;
                        let frame_arc = Arc::new(frame);
                        slot.store(Arc::clone(&frame_arc));
                        captured_frames.fetch_add(1, Ordering::Relaxed);

                        if let Ok(guard) = recorder_tx.lock() {
                            if let Some(tx) = guard.as_ref() {
                                if tx.try_send(frame_arc).is_err() {
                                    dropped_frames.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        continue;
                    }
                }
            }

            // Watchdog check when ReadSample produced no usable frame
            if last_valid_frame.elapsed() > Duration::from_millis(opts.reconnect_timeout_ms) {
                tracing::warn!("Video signal watchdog timeout");
                set_status(&status, CaptureStatus::SignalLost);
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }

        unsafe {
            let _ = source.Shutdown();
        }
        if !opts.auto_reconnect {
            break;
        }
        set_status(&status, CaptureStatus::Reconnecting);
        if sleep_or_stop(&stop_flag, &cmd_rx, opts.reconnect_interval_ms) {
            break;
        }
    }

    set_status(&status, CaptureStatus::Stopped);
}

fn sleep_or_stop(stop_flag: &AtomicBool, cmd_rx: &Receiver<CaptureCommand>, ms: u64) -> bool {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        if stop_flag.load(Ordering::Relaxed) {
            return true;
        }
        if let Ok(CaptureCommand::Stop) = cmd_rx.try_recv() {
            return true;
        }
        thread::sleep(Duration::from_millis(40));
    }
    stop_flag.load(Ordering::Relaxed)
}

fn set_status(status: &Arc<Mutex<CaptureStatus>>, new_status: CaptureStatus) {
    if let Ok(mut s) = status.lock() {
        *s = new_status;
    }
}

pub(crate) struct ReaderFormatInfo {
    pub(crate) mode: VideoMode,
    pub(crate) subtype_guid: GUID,
    pub(crate) default_stride: i32,
}

fn open_source_and_reader(
    opts: &CaptureOpenOptions,
) -> windows::core::Result<(IMFMediaSource, IMFSourceReader)> {
    let source = create_media_source_by_id(&opts.device_id)?;

    let attrs = unsafe {
        let mut a: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut a, 2)?;
        a.ok_or_else(windows::core::Error::empty)?
    };
    unsafe {
        attrs.SetUINT32(
            &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
            u32::from(opts.mf_video_processing),
        )?;
    }

    let reader = unsafe { MFCreateSourceReaderFromMediaSource(&source, &attrs)? };

    // Select best native media type if resolution/fps/subtype preference is specified
    select_native_media_type(&reader, opts);

    // Negotiate decoded/uncompressed output subtype (NV12 preferred, then YUY2, RGB32)
    negotiate_output_media_type(&reader, opts.preferred_subtype);

    Ok((source, reader))
}

fn subtype_pref_guid(sub: PreferredSubtype) -> Option<GUID> {
    match sub {
        PreferredSubtype::Auto => None,
        PreferredSubtype::Nv12 => Some(MFVideoFormat_NV12),
        PreferredSubtype::Yuy2 => Some(MFVideoFormat_YUY2),
        PreferredSubtype::Mjpg => Some(MFVideoFormat_MJPG),
        PreferredSubtype::Rgb24 => Some(MFVideoFormat_RGB24),
        PreferredSubtype::Rgb32 => Some(MFVideoFormat_RGB32),
        PreferredSubtype::Uyvy => Some(MFVideoFormat_UYVY),
        PreferredSubtype::I420 => Some(MFVideoFormat_I420),
    }
}

fn select_native_media_type(reader: &IMFSourceReader, opts: &CaptureOpenOptions) {
    let mut best_mt: Option<IMFMediaType> = None;
    let mut best_score: i64 = i64::MIN;
    let pref_guid = subtype_pref_guid(opts.preferred_subtype);

    let mut idx = 0u32;
    while let Ok(mt) =
        unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, idx) }
    {
        idx += 1;
        let Some(mode) = parse_video_mode(&mt) else {
            continue;
        };
        let guid = unsafe { mt.GetGUID(&MF_MT_SUBTYPE) }.unwrap_or_default();

        let mut score: i64 = 0;
        if let Some(pg) = pref_guid {
            if guid == pg {
                score += 100_000;
            }
        } else if guid == MFVideoFormat_NV12 {
            score += 5_000;
        } else if guid == MFVideoFormat_YUY2 {
            score += 4_000;
        } else if guid == MFVideoFormat_MJPG {
            score += 2_000;
        }

        if let (Some(pw), Some(ph)) = (opts.preferred_width, opts.preferred_height) {
            if mode.width == pw && mode.height == ph {
                score += 50_000;
            } else {
                let diff =
                    (mode.width as i64 - pw as i64).abs() + (mode.height as i64 - ph as i64).abs();
                score -= diff;
            }
        } else {
            // Prefer 1080p/720p reasonable high res
            score += ((mode.width * mode.height) / 1000).min(3000) as i64;
        }

        if let (Some(fn_), Some(fd_)) = (opts.preferred_fps_num, opts.preferred_fps_den) {
            let target_fps = fn_ as f32 / fd_.max(1) as f32;
            let diff = (mode.fps() - target_fps).abs();
            if diff < 0.5 {
                score += 10_000;
            } else {
                score -= (diff * 100.0) as i64;
            }
        } else {
            score += (mode.fps() * 10.0) as i64;
        }

        if score > best_score {
            best_score = score;
            best_mt = Some(mt);
        }
    }

    if let Some(mt) = best_mt {
        let _ = unsafe {
            reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &mt)
        };
    }
}

pub(crate) fn negotiate_output_media_type(
    reader: &IMFSourceReader,
    preferred_subtype: PreferredSubtype,
) {
    let cur = unsafe { reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32) };
    let cur_guid = cur
        .as_ref()
        .ok()
        .and_then(|mt| unsafe { mt.GetGUID(&MF_MT_SUBTYPE).ok() })
        .unwrap_or_default();

    // If user explicitly picked an uncompressed subtype (not MJPG) and MF processing is off, keep it if supported
    let mut candidates = vec![
        MFVideoFormat_NV12,
        MFVideoFormat_YUY2,
        MFVideoFormat_RGB32,
        MFVideoFormat_ARGB32,
    ];
    if let Some(pg) = subtype_pref_guid(preferred_subtype) {
        if pg != MFVideoFormat_MJPG {
            candidates.insert(0, pg);
        }
    }
    if cur_guid == MFVideoFormat_NV12 {
        return;
    }

    for sub in candidates {
        if let Ok(mt) = unsafe { MFCreateMediaType() } {
            let _ = unsafe { mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video) };
            let _ = unsafe { mt.SetGUID(&MF_MT_SUBTYPE, &sub) };
            if let Ok(ref c) = cur {
                if let Ok(sz) = unsafe { c.GetUINT64(&MF_MT_FRAME_SIZE) } {
                    let (w, h) = unpack_u64_pair(sz);
                    let _ = unsafe { mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64_pair(w, h)) };
                }
                if let Ok(fr) = unsafe { c.GetUINT64(&MF_MT_FRAME_RATE) } {
                    let _ = unsafe { mt.SetUINT64(&MF_MT_FRAME_RATE, fr) };
                }
            }
            if unsafe {
                reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &mt)
            }
            .is_ok()
            {
                return;
            }
        }
    }
}

pub(crate) fn read_current_format(reader: &IMFSourceReader) -> Option<ReaderFormatInfo> {
    let mt = unsafe {
        reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .ok()?
    };
    let mode = parse_video_mode(&mt)?;
    let subtype_guid = unsafe { mt.GetGUID(&MF_MT_SUBTYPE).ok()? };
    let default_stride = unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|u| u as i32)
        .unwrap_or_else(|_| default_stride_for(mode.width, &subtype_guid));

    Some(ReaderFormatInfo {
        mode,
        subtype_guid,
        default_stride,
    })
}

fn default_stride_for(width: u32, subtype: &GUID) -> i32 {
    if *subtype == MFVideoFormat_NV12
        || *subtype == MFVideoFormat_I420
        || *subtype == MFVideoFormat_IYUV
    {
        width as i32
    } else if *subtype == MFVideoFormat_YUY2 || *subtype == MFVideoFormat_UYVY {
        (width * 2) as i32
    } else if *subtype == MFVideoFormat_RGB24 {
        (width * 3) as i32
    } else {
        (width * 4) as i32
    }
}

pub(crate) fn extract_video_frame(
    sample: &IMFSample,
    info: &ReaderFormatInfo,
    timestamp_hns: i64,
    sequence: u64,
) -> Option<VideoFrame> {
    let buffer: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer().ok()? };
    let w = info.mode.width;
    let h = info.mode.height;

    let mut raw_bytes: Vec<u8> = Vec::new();
    let mut pitch: i32 = info.default_stride;

    if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
        let mut scanline0: *mut u8 = std::ptr::null_mut();
        let mut locked_pitch = 0i32;
        if unsafe { buf2d.Lock2D(&mut scanline0, &mut locked_pitch) }.is_ok() {
            pitch = locked_pitch;
            let abs_pitch = pitch.unsigned_abs() as usize;
            let rows = if info.subtype_guid == MFVideoFormat_NV12
                || info.subtype_guid == MFVideoFormat_I420
                || info.subtype_guid == MFVideoFormat_IYUV
            {
                (h as usize) + (h as usize).div_ceil(2)
            } else {
                h as usize
            };

            raw_bytes.resize(abs_pitch * rows, 0);
            unsafe {
                if pitch >= 0 {
                    std::ptr::copy_nonoverlapping(
                        scanline0,
                        raw_bytes.as_mut_ptr(),
                        abs_pitch * rows,
                    );
                } else {
                    // Bottom-up image (negative pitch): flip vertically into top-down buffer
                    for y in 0..rows {
                        let src = scanline0.offset((y as isize) * (pitch as isize));
                        let dst = raw_bytes.as_mut_ptr().add(y * abs_pitch);
                        std::ptr::copy_nonoverlapping(src, dst, abs_pitch);
                    }
                }
                let _ = buf2d.Unlock2D();
            }
        }
    }

    if raw_bytes.is_empty() {
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        unsafe {
            buffer.Lock(&mut ptr, None, Some(&mut cur_len)).ok()?;
            if !ptr.is_null() && cur_len > 0 {
                let slice = std::slice::from_raw_parts(ptr, cur_len as usize);
                if pitch < 0 {
                    let abs_pitch = pitch.unsigned_abs() as usize;
                    let rows = (h as usize).min(slice.len() / abs_pitch.max(1));
                    raw_bytes.resize(abs_pitch * rows, 0);
                    for y in 0..rows {
                        let src_row = &slice[(rows - 1 - y) * abs_pitch..(rows - y) * abs_pitch];
                        raw_bytes[y * abs_pitch..(y + 1) * abs_pitch].copy_from_slice(src_row);
                    }
                } else {
                    raw_bytes = slice.to_vec();
                }
            }
            let _ = buffer.Unlock();
        }
    }

    if raw_bytes.is_empty() {
        return None;
    }

    let stride = pitch.unsigned_abs() as usize;
    let guid = info.subtype_guid;

    let (format, final_stride, final_data) = if guid == MFVideoFormat_NV12 {
        (PixelFormat::Nv12, stride, raw_bytes)
    } else if guid == MFVideoFormat_YUY2 {
        (PixelFormat::Yuy2, stride, raw_bytes)
    } else if guid == MFVideoFormat_RGB32 || guid == MFVideoFormat_ARGB32 {
        (PixelFormat::Bgra, stride, raw_bytes)
    } else if guid == MFVideoFormat_RGB24 {
        let (nv12, s) = rgb24_to_nv12(&raw_bytes, w, h, stride, true);
        (PixelFormat::Nv12, s, nv12)
    } else if guid == MFVideoFormat_UYVY {
        let (nv12, s) = crate::video::convert::uyvy_to_nv12(&raw_bytes, w, h, stride);
        (PixelFormat::Nv12, s, nv12)
    } else {
        return None;
    };

    Some(VideoFrame {
        width: w,
        height: h,
        stride: final_stride,
        format,
        timestamp_hns,
        captured_at: Instant::now(),
        interlaced: info.mode.interlaced,
        sequence,
        data: final_data,
    })
}
