pub mod filename;
pub mod mf_sink;
pub mod snapshot;

use crate::audio::{AudioPacket, AudioResampler, f32_to_i16_pcm};
use crate::config::{
    BackgroundConfig, BackgroundEngine, BackgroundOutputMode, MaskSyncMode, RecordingConfig,
    VideoCodec,
};
use crate::recorder::filename::{FilenameContext, resolve_unique_output_path};
use crate::recorder::mf_sink::{AudioSinkConfig, MfSinkWriter, VideoSinkConfig};
use crate::segmentation::chroma_key::{apply_spill_reduction_nv12, classic_chroma_key_nv12};
use crate::segmentation::composite::{
    bg_image_to_nv12, compose_side_by_side_nv12, composite_nv12_blur, composite_nv12_image,
    composite_nv12_solid_color, mask_to_nv12,
};
use crate::segmentation::worker::SegmentationWorker;
use crate::segmentation::{AlphaMask, BackgroundImage};
use crate::video::VideoFrame;
use crate::video::convert::frame_to_even_nv12;
use crate::win_com::MfSessionGuard;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct RecorderStats {
    pub is_recording: bool,
    pub output_path: Option<PathBuf>,
    pub mask_output_path: Option<PathBuf>,
    pub elapsed: Duration,
    pub frames_written: u64,
    pub bytes_written: u64,
    pub using_hardware: bool,
    pub last_error: Option<String>,
}

#[derive(Clone)]
pub struct BackgroundRecorderContext {
    pub config: BackgroundConfig,
    pub worker: Option<Arc<SegmentationWorker>>,
    pub bg_image: Option<Arc<BackgroundImage>>,
}

pub fn derive_mask_mp4_path(main_mp4: &Path) -> PathBuf {
    let parent = main_mp4.parent().unwrap_or_else(|| Path::new(""));
    let stem = main_mp4
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Capture");
    let ext = main_mp4
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4");
    parent.join(format!("{stem}_mask.{ext}"))
}

pub struct RecorderController {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    video_slot: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    audio_slot: Arc<Mutex<Option<Sender<AudioPacket>>>>,
    pub stats: Arc<Mutex<RecorderStats>>,
}

impl RecorderController {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        cfg: &RecordingConfig,
        device_name: &str,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
        has_audio: bool,
        audio_input_rate: u32,
        av_sync_offset_ms: i32,
        video_slot: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
        audio_slot: Arc<Mutex<Option<Sender<AudioPacket>>>>,
    ) -> Result<Self, String> {
        Self::start_with_background(
            cfg,
            device_name,
            width,
            height,
            fps_num,
            fps_den,
            has_audio,
            audio_input_rate,
            av_sync_offset_ms,
            video_slot,
            audio_slot,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_with_background(
        cfg: &RecordingConfig,
        device_name: &str,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
        has_audio: bool,
        audio_input_rate: u32,
        av_sync_offset_ms: i32,
        video_slot: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
        audio_slot: Arc<Mutex<Option<Sender<AudioPacket>>>>,
        background: Option<BackgroundRecorderContext>,
    ) -> Result<Self, String> {
        let w = width & !1;
        let h = height & !1;
        if w < 2 || h < 2 {
            return Err("Invalid video dimensions for recording".into());
        }

        let active_bg = background.filter(|b| b.config.enabled && b.config.apply_to_recording);
        let is_sbs = active_bg
            .as_ref()
            .is_some_and(|b| b.config.output_mode == BackgroundOutputMode::SideBySideMatte);
        let is_dual_mask = active_bg
            .as_ref()
            .is_some_and(|b| b.config.output_mode == BackgroundOutputMode::DualMaskMp4);

        let sink_w = if is_sbs { w.saturating_mul(2) } else { w };
        if is_sbs && cfg.video_codec == VideoCodec::H264 && sink_w > 4096 {
            return Err(format!(
                "Side-by-Side Matte width ({sink_w} px) exceeds H.264 4096 px limit. Switch Video Codec to HEVC or use Dual MP4."
            ));
        }

        if let Err(e) = fs::create_dir_all(&cfg.output_dir) {
            return Err(format!("Cannot create recording folder: {e}"));
        }

        let fps = (fps_num as f32 / fps_den.max(1) as f32).max(1.0);
        let ctx = FilenameContext {
            device_name,
            width: sink_w,
            height: h,
            fps,
            now: None,
        };
        let out_path =
            resolve_unique_output_path(&cfg.output_dir, &cfg.filename_template, &ctx, "mp4");
        let mask_out_path = if is_dual_mask {
            Some(derive_mask_mp4_path(&out_path))
        } else {
            None
        };

        let cap = cfg.frame_queue_capacity.clamp(15, 240);
        let (v_tx, v_rx) = bounded::<Arc<VideoFrame>>(cap);
        let (a_tx, a_rx) = bounded::<AudioPacket>(cap * 4);

        let effective_fps_num = if let Some(max_f) = cfg.max_fps {
            let max_f = max_f.max(1);
            if fps > max_f as f32 { max_f } else { fps_num }
        } else {
            fps_num
        };
        let effective_fps_den = if cfg.max_fps.is_some_and(|m| fps > m as f32) {
            1
        } else {
            fps_den.max(1)
        };

        let video_cfg = VideoSinkConfig {
            width: sink_w,
            height: h,
            fps_num: effective_fps_num.max(1),
            fps_den: effective_fps_den.max(1),
            codec: cfg.video_codec,
            encoder_mode: cfg.encoder_mode,
            rate_control: cfg.rate_control,
            bitrate_kbps: cfg.video_bitrate_kbps,
            quality: cfg.video_quality,
            h264_profile: cfg.h264_profile,
            keyframe_interval_secs: cfg.keyframe_interval_secs,
        };

        let audio_cfg = if cfg.include_audio && has_audio {
            Some(
                AudioSinkConfig {
                    sample_rate: cfg.audio_sample_rate,
                    channels: cfg.audio_channels,
                    bitrate_kbps: cfg.audio_bitrate_kbps,
                }
                .normalized(),
            )
        } else {
            None
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let stats = Arc::new(Mutex::new(RecorderStats {
            is_recording: true,
            output_path: Some(out_path.clone()),
            mask_output_path: mask_out_path.clone(),
            ..Default::default()
        }));
        let stats_clone = Arc::clone(&stats);

        let max_duration = cfg
            .max_duration_mins
            .map(|m| Duration::from_secs(m as u64 * 60));
        let max_size_bytes = cfg.max_file_size_mb.map(|mb| mb * 1024 * 1024);
        let max_fps = cfg.max_fps;

        // Wire senders BEFORE thread waits so no frames are missed
        if let Ok(mut g) = video_slot.lock() {
            *g = Some(v_tx);
        }
        if audio_cfg.is_some() {
            if let Ok(mut g) = audio_slot.lock() {
                *g = Some(a_tx);
            }
        }

        let handle = thread::Builder::new()
            .name("mf-mp4-recorder".into())
            .spawn(move || {
                recorder_thread_main(
                    out_path,
                    mask_out_path,
                    w,
                    h,
                    video_cfg,
                    audio_cfg,
                    audio_input_rate,
                    av_sync_offset_ms,
                    max_fps,
                    max_duration,
                    max_size_bytes,
                    v_rx,
                    a_rx,
                    stop_clone,
                    stats_clone,
                    active_bg,
                );
            })
            .map_err(|e| format!("Failed to spawn recorder thread: {e}"))?;

        Ok(Self {
            stop_flag,
            handle: Some(handle),
            video_slot,
            audio_slot,
            stats,
        })
    }

    pub fn stop(&mut self) {
        if let Ok(mut g) = self.video_slot.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.audio_slot.lock() {
            *g = None;
        }
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if let Ok(mut s) = self.stats.lock() {
            s.is_recording = false;
        }
    }
}

impl Drop for RecorderController {
    fn drop(&mut self) {
        self.stop();
    }
}

struct RecordingSyncGuard {
    worker: Option<Arc<SegmentationWorker>>,
}

impl Drop for RecordingSyncGuard {
    fn drop(&mut self) {
        if let Some(ref w) = self.worker {
            w.set_recording_sync(false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn recorder_thread_main(
    out_path: PathBuf,
    mask_out_path: Option<PathBuf>,
    frame_w: u32,
    frame_h: u32,
    video_cfg: VideoSinkConfig,
    audio_cfg: Option<AudioSinkConfig>,
    audio_input_rate: u32,
    av_sync_offset_ms: i32,
    max_fps: Option<u32>,
    max_duration: Option<Duration>,
    max_size_bytes: Option<u64>,
    v_rx: Receiver<Arc<VideoFrame>>,
    a_rx: Receiver<AudioPacket>,
    stop_flag: Arc<AtomicBool>,
    stats: Arc<Mutex<RecorderStats>>,
    active_bg: Option<BackgroundRecorderContext>,
) {
    let Ok(_mf) = MfSessionGuard::startup() else {
        if let Ok(mut s) = stats.lock() {
            s.is_recording = false;
            s.last_error = Some("MFStartup failed".into());
        }
        return;
    };

    let mut sink = match MfSinkWriter::open(&out_path, &video_cfg, audio_cfg) {
        Ok(s) => s,
        Err(e) => {
            if let Ok(mut st) = stats.lock() {
                st.is_recording = false;
                st.last_error = Some(e.to_string());
            }
            return;
        }
    };

    let mut mask_sink = if let Some(ref mp) = mask_out_path {
        let mut mask_vcfg = video_cfg.clone();
        mask_vcfg.width = frame_w;
        mask_vcfg.height = frame_h;
        match MfSinkWriter::open(mp, &mask_vcfg, None) {
            Ok(ms) => Some(ms),
            Err(e) => {
                if let Ok(mut st) = stats.lock() {
                    st.is_recording = false;
                    st.last_error = Some(format!("Failed to open mask MP4 writer: {e}"));
                }
                let _ = sink.finalize();
                return;
            }
        }
    } else {
        None
    };

    let _sync_guard = if let Some(ref bg) = active_bg {
        if bg.config.recording_sync_mode == MaskSyncMode::SyncExact
            && bg.config.engine != BackgroundEngine::ClassicChromaKey
        {
            if let Some(ref w) = bg.worker {
                w.set_recording_sync(true);
                Some(RecordingSyncGuard {
                    worker: Some(Arc::clone(w)),
                })
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let preconverted_bg_nv12: Option<Vec<u8>> = active_bg.as_ref().and_then(|bg| {
        if bg.config.output_mode == BackgroundOutputMode::Image {
            bg.bg_image
                .as_ref()
                .map(|img| bg_image_to_nv12(img, frame_w, frame_h))
        } else {
            None
        }
    });

    let mut comp_nv12_buf = Vec::new();
    let mut mask_nv12_buf = Vec::new();
    let mut spill_nv12_buf = Vec::new();

    if let Ok(mut st) = stats.lock() {
        st.using_hardware = sink.using_hardware;
    }

    let default_frame_dur_hns =
        (10_000_000i64 * video_cfg.fps_den as i64) / video_cfg.fps_num.max(1) as i64;
    let min_frame_interval = max_fps.map(|f| Duration::from_secs_f64(1.0 / f.max(1) as f64));

    let mut t0: Option<Instant> = None;
    let mut last_video_hns: i64 = -1;
    let mut last_video_at: Option<Instant> = None;
    let mut last_audio_hns: i64 = -1;
    let mut frames_written: u64 = 0;

    let dst_sr = audio_cfg.map(|a| a.sample_rate).unwrap_or(48000);
    let dst_ch = audio_cfg.map(|a| a.channels).unwrap_or(2);
    let mut resampler = AudioResampler::new(audio_input_rate.max(8000), dst_sr, 2);

    loop {
        let should_stop = stop_flag.load(Ordering::Relaxed);

        let mut did_work = false;

        // Drain video frames
        while let Ok(frame) = v_rx.try_recv() {
            did_work = true;
            if let (Some(min_int), Some(prev)) = (min_frame_interval, last_video_at) {
                if frame.captured_at.saturating_duration_since(prev) < min_int {
                    continue;
                }
            }
            last_video_at = Some(frame.captured_at);

            let base = *t0.get_or_insert(frame.captured_at);
            let mut ts_hns =
                (frame.captured_at.saturating_duration_since(base).as_nanos() / 100) as i64;
            if ts_hns <= last_video_hns {
                ts_hns = last_video_hns + 1;
            }
            last_video_hns = ts_hns;

            let src_nv12 = frame_to_even_nv12(&frame, frame_w, frame_h);

            if let Some(ref bg) = active_bg {
                let mask = obtain_frame_mask(&frame, &src_nv12, frame_w, frame_h, bg);
                match bg.config.output_mode {
                    BackgroundOutputMode::SolidColor => {
                        let fg = prepare_spill_fg(
                            &src_nv12,
                            frame_w,
                            frame_h,
                            &bg.config,
                            &mut spill_nv12_buf,
                        );
                        composite_nv12_solid_color(
                            fg,
                            frame_w,
                            frame_h,
                            &mask,
                            bg.config.solid_color_rgb,
                            &mut comp_nv12_buf,
                        );
                        if let Err(e) =
                            sink.write_video_nv12(&comp_nv12_buf, ts_hns, default_frame_dur_hns)
                        {
                            record_error(&stats, e.to_string());
                            break;
                        }
                    }
                    BackgroundOutputMode::Image => {
                        if let Some(ref bg_nv12) = preconverted_bg_nv12 {
                            let fg = prepare_spill_fg(
                                &src_nv12,
                                frame_w,
                                frame_h,
                                &bg.config,
                                &mut spill_nv12_buf,
                            );
                            composite_nv12_image(
                                fg,
                                bg_nv12,
                                frame_w,
                                frame_h,
                                &mask,
                                &mut comp_nv12_buf,
                            );
                            if let Err(e) =
                                sink.write_video_nv12(&comp_nv12_buf, ts_hns, default_frame_dur_hns)
                            {
                                record_error(&stats, e.to_string());
                                break;
                            }
                        } else if let Err(e) =
                            sink.write_video_nv12(&src_nv12, ts_hns, default_frame_dur_hns)
                        {
                            record_error(&stats, e.to_string());
                            break;
                        }
                    }
                    BackgroundOutputMode::Blur => {
                        let fg = prepare_spill_fg(
                            &src_nv12,
                            frame_w,
                            frame_h,
                            &bg.config,
                            &mut spill_nv12_buf,
                        );
                        composite_nv12_blur(
                            fg,
                            frame_w,
                            frame_h,
                            &mask,
                            bg.config.blur_radius,
                            &mut comp_nv12_buf,
                        );
                        if let Err(e) =
                            sink.write_video_nv12(&comp_nv12_buf, ts_hns, default_frame_dur_hns)
                        {
                            record_error(&stats, e.to_string());
                            break;
                        }
                    }
                    BackgroundOutputMode::DualMaskMp4 => {
                        if let Err(e) =
                            sink.write_video_nv12(&src_nv12, ts_hns, default_frame_dur_hns)
                        {
                            record_error(&stats, e.to_string());
                            break;
                        }
                        if let Some(ref mut ms) = mask_sink {
                            mask_to_nv12(&mask, frame_w, frame_h, &mut mask_nv12_buf);
                            if let Err(e) =
                                ms.write_video_nv12(&mask_nv12_buf, ts_hns, default_frame_dur_hns)
                            {
                                record_error(&stats, format!("Mask MP4 write error: {e}"));
                                break;
                            }
                        }
                    }
                    BackgroundOutputMode::SideBySideMatte => {
                        compose_side_by_side_nv12(
                            &src_nv12,
                            frame_w,
                            frame_h,
                            &mask,
                            &mut comp_nv12_buf,
                        );
                        if let Err(e) =
                            sink.write_video_nv12(&comp_nv12_buf, ts_hns, default_frame_dur_hns)
                        {
                            record_error(&stats, e.to_string());
                            break;
                        }
                    }
                }
            } else if let Err(e) = sink.write_video_nv12(&src_nv12, ts_hns, default_frame_dur_hns) {
                record_error(&stats, e.to_string());
                break;
            }
            frames_written += 1;
        }

        // Drain audio packets (only after t0 is established by first video frame)
        if audio_cfg.is_some() {
            while let Ok(pkt) = a_rx.try_recv() {
                did_work = true;
                let Some(base) = t0 else {
                    continue;
                };
                if pkt.captured_at < base && av_sync_offset_ms <= 0 {
                    continue;
                }
                if pkt.sample_rate != resampler_rate_check(&resampler, pkt.sample_rate) {
                    resampler = AudioResampler::new(pkt.sample_rate.max(8000), dst_sr, 2);
                }

                let resampled = resampler.process(&pkt.samples);
                let pcm = f32_to_i16_pcm(&resampled, 2, dst_ch);
                if pcm.is_empty() {
                    continue;
                }
                let out_frames = pcm.len() / dst_ch as usize;
                let dur_hns = ((out_frames as i64) * 10_000_000i64) / dst_sr as i64;

                let rel_hns = if pkt.captured_at >= base {
                    (pkt.captured_at.duration_since(base).as_nanos() / 100) as i64
                } else {
                    -((base.duration_since(pkt.captured_at).as_nanos() / 100) as i64)
                };
                let mut ts_hns = (rel_hns + (av_sync_offset_ms as i64) * 10_000).max(0);
                if ts_hns <= last_audio_hns {
                    ts_hns = last_audio_hns + 1;
                }
                last_audio_hns = ts_hns;

                if let Err(e) = sink.write_audio_pcm_i16(&pcm, ts_hns, dur_hns) {
                    record_error(&stats, e.to_string());
                    break;
                }
            }
        }

        let elapsed = t0.map(|b| b.elapsed()).unwrap_or_default();
        let file_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0)
            + mask_out_path
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(0);
        if let Ok(mut st) = stats.lock() {
            st.elapsed = elapsed;
            st.frames_written = frames_written;
            st.bytes_written = file_bytes;
        }

        if let Some(max_d) = max_duration {
            if elapsed >= max_d {
                break;
            }
        }
        if let Some(max_b) = max_size_bytes {
            if file_bytes >= max_b {
                break;
            }
        }

        if should_stop && v_rx.is_empty() && a_rx.is_empty() {
            break;
        }
        if !did_work {
            thread::sleep(Duration::from_millis(5));
        }
    }

    if let Err(e) = sink.finalize() {
        record_error(&stats, e.to_string());
    }
    if let Some(ref mut ms) = mask_sink {
        if let Err(e) = ms.finalize() {
            record_error(&stats, format!("Mask MP4 finalize error: {e}"));
        }
    }

    let final_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0)
        + mask_out_path
            .as_ref()
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);
    if let Ok(mut st) = stats.lock() {
        st.is_recording = false;
        st.bytes_written = final_bytes;
        st.frames_written = frames_written;
    }
}

fn obtain_frame_mask(
    frame: &VideoFrame,
    src_nv12: &[u8],
    frame_w: u32,
    frame_h: u32,
    bg: &BackgroundRecorderContext,
) -> Arc<AlphaMask> {
    if bg.config.engine == BackgroundEngine::ClassicChromaKey {
        return Arc::new(classic_chroma_key_nv12(
            src_nv12,
            frame_w,
            frame_h,
            frame_w as usize,
            frame.sequence,
            &bg.config,
        ));
    }

    let Some(ref worker) = bg.worker else {
        return Arc::new(AlphaMask::empty(frame_w, frame_h, frame.sequence, "None"));
    };

    match bg.config.recording_sync_mode {
        MaskSyncMode::SyncExact => match worker.segment_sync_for_recording(frame, &bg.config) {
            Ok(mask) => mask,
            Err(err) => {
                tracing::warn!(
                    "SyncExact segmentation failed on frame {}: {err}",
                    frame.sequence
                );
                worker.latest_mask().unwrap_or_else(|| {
                    Arc::new(AlphaMask::empty(
                        frame_w,
                        frame_h,
                        frame.sequence,
                        "Fallback",
                    ))
                })
            }
        },
        MaskSyncMode::AsyncLatest => worker.latest_mask().unwrap_or_else(|| {
            Arc::new(AlphaMask::empty(frame_w, frame_h, frame.sequence, "Empty"))
        }),
    }
}

fn prepare_spill_fg<'a>(
    src_nv12: &'a [u8],
    w: u32,
    h: u32,
    cfg: &BackgroundConfig,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    if cfg.engine == BackgroundEngine::ClassicChromaKey && cfg.chroma_spill_reduction > 1e-4 {
        scratch.resize(src_nv12.len(), 0);
        scratch.copy_from_slice(src_nv12);
        apply_spill_reduction_nv12(
            scratch,
            w,
            h,
            cfg.chroma_key_rgb,
            cfg.chroma_spill_reduction,
        );
        scratch.as_slice()
    } else {
        src_nv12
    }
}

fn record_error(stats: &Arc<Mutex<RecorderStats>>, msg: String) {
    if let Ok(mut st) = stats.lock() {
        st.last_error = Some(msg);
    }
}

fn resampler_rate_check(_resampler: &AudioResampler, sr: u32) -> u32 {
    sr
}
