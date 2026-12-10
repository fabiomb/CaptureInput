pub mod filename;
pub mod mf_sink;
pub mod snapshot;

use crate::audio::{AudioPacket, AudioResampler, f32_to_i16_pcm};
use crate::config::RecordingConfig;
use crate::recorder::filename::{FilenameContext, resolve_unique_output_path};
use crate::recorder::mf_sink::{AudioSinkConfig, MfSinkWriter, VideoSinkConfig};
use crate::video::VideoFrame;
use crate::video::convert::frame_to_even_nv12;
use crate::win_com::MfSessionGuard;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct RecorderStats {
    pub is_recording: bool,
    pub output_path: Option<PathBuf>,
    pub elapsed: Duration,
    pub frames_written: u64,
    pub bytes_written: u64,
    pub using_hardware: bool,
    pub last_error: Option<String>,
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
        let w = width & !1;
        let h = height & !1;
        if w < 2 || h < 2 {
            return Err("Invalid video dimensions for recording".into());
        }

        if let Err(e) = fs::create_dir_all(&cfg.output_dir) {
            return Err(format!("Cannot create recording folder: {e}"));
        }

        let fps = (fps_num as f32 / fps_den.max(1) as f32).max(1.0);
        let ctx = FilenameContext {
            device_name,
            width: w,
            height: h,
            fps,
            now: None,
        };
        let out_path =
            resolve_unique_output_path(&cfg.output_dir, &cfg.filename_template, &ctx, "mp4");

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
            width: w,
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

#[allow(clippy::too_many_arguments)]
fn recorder_thread_main(
    out_path: PathBuf,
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

            let nv12 = frame_to_even_nv12(&frame, sink.width, sink.height);
            if let Err(e) = sink.write_video_nv12(&nv12, ts_hns, default_frame_dur_hns) {
                if let Ok(mut st) = stats.lock() {
                    st.last_error = Some(e.to_string());
                }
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
                    if let Ok(mut st) = stats.lock() {
                        st.last_error = Some(e.to_string());
                    }
                    break;
                }
            }
        }

        let elapsed = t0.map(|b| b.elapsed()).unwrap_or_default();
        let file_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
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
        if let Ok(mut st) = stats.lock() {
            st.last_error = Some(e.to_string());
        }
    }

    let final_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    if let Ok(mut st) = stats.lock() {
        st.is_recording = false;
        st.bytes_written = final_bytes;
        st.frames_written = frames_written;
    }
}

fn resampler_rate_check(_resampler: &AudioResampler, sr: u32) -> u32 {
    sr
}
