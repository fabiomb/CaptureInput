use crate::audio::meter::{AudioMeterAtomics, MeterSettings, StereoMeterTracker};
use crate::audio::mock::{DEMO_AUDIO_ID, MockAudioCapture, demo_audio_device_info};
use crate::audio::wasapi_capture::WasapiAudioCapture;
use crate::audio::wasapi_enum::{enumerate_capture_devices, enumerate_render_devices};
use crate::audio::wasapi_monitor::WasapiMonitor;
use crate::audio::{AudioDeviceInfo, AudioPacket, find_paired_audio_device};
use crate::config::hotkeys::HotkeyCombo;
use crate::config::{
    AppConfig, AudioInputMode, BackgroundEngine, BackgroundOutputMode, DoubleClickAction,
    MeterPlacement, OsdPosition, PreferredSubtype, SourceChangeRecordingAction, SwitcherConfig,
    SwitcherDockPosition, ThemeMode,
};
use crate::hotplug::UsbHotplugWatcher;
use crate::recorder::snapshot::save_snapshot;
use crate::recorder::{BackgroundRecorderContext, RecorderController, RecorderStats};
use crate::render::viewport::{
    CropPixels, ViewportCamera, ViewportParams, ViewportRect, compute_layout, zoom_at_cursor,
};
use crate::render::{build_video_uniforms, create_paint_callback};
use crate::segmentation::ort_backend::run_benchmark;
use crate::segmentation::probe::probe_capabilities;
use crate::segmentation::worker::SegmentationWorker;
use crate::segmentation::{
    AlphaMask, BackgroundCapabilities, BackgroundEngineState, BackgroundImage, BenchmarkResult,
};
use crate::ui::UiActions;
use crate::ui::i18n::tr;
use crate::ui::settings_panel::{SettingsPanelState, draw_settings_panel};
use crate::ui::statusbar::draw_statusbar;
use crate::ui::switcher::{SwitcherUiState, draw_switcher_dock, draw_switcher_popup};
use crate::ui::toolbar::draw_toolbar;
use crate::ui::vu_meter::draw_vu_meter;
use crate::video::mf_capture::{CaptureOpenOptions, MfVideoCapture};
use crate::video::mf_enum::enumerate_video_devices;
use crate::video::mock::{DEMO_DEVICE_ID, MockVideoCapture, demo_devices_info, is_demo_device_id};
use crate::video::switcher::SwitcherManager;
use crate::video::{
    CaptureStatus, HardwareControlState, LatestFrameSlot, PixelFormat, VideoDeviceInfo, VideoFrame,
    VideoMode,
};
use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use ringbuf::HeapRb;
use ringbuf::traits::Split;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

enum ActiveVideoSource {
    None,
    Mock(MockVideoCapture),
    MediaFoundation(MfVideoCapture),
}

enum ActiveAudioSource {
    None,
    Mock(MockAudioCapture),
    Wasapi(WasapiAudioCapture),
}

struct ToastBadge {
    text: String,
    expires_at: Instant,
    is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BgWorkerKey {
    engine: BackgroundEngine,
    directml_device_id: i32,
    ai_dir: Option<PathBuf>,
    model_filename: Option<String>,
    demo_mode: bool,
}

pub struct CaptureInputApp {
    pub cfg: AppConfig,
    pub config_path: PathBuf,
    pub demo_mode: bool,

    video_devices: Vec<VideoDeviceInfo>,
    audio_input_devices: Vec<AudioDeviceInfo>,
    audio_output_devices: Vec<AudioDeviceInfo>,
    active_video_id: Option<String>,
    active_audio_id: Option<String>,
    paired_audio_id: Option<String>,

    video_source: ActiveVideoSource,
    audio_source: ActiveAudioSource,
    audio_monitor: Option<WasapiMonitor>,
    recorder: Option<RecorderController>,
    hotplug: Option<UsbHotplugWatcher>,
    last_hotplug_refresh: Instant,

    frame_slot: Arc<LatestFrameSlot>,
    video_status: Arc<Mutex<CaptureStatus>>,
    rec_video_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>>,
    rec_audio_tx: Arc<Mutex<Option<Sender<AudioPacket>>>>,
    monitor_prod: Arc<Mutex<Option<ringbuf::HeapProd<f32>>>>,

    meter_atomics: Arc<AudioMeterAtomics>,
    meter_settings: Arc<Mutex<MeterSettings>>,
    meter_tracker: StereoMeterTracker,

    audio_gain_db: Arc<Mutex<f32>>,
    audio_muted: Arc<AtomicBool>,
    audio_force_mono: Arc<AtomicBool>,
    monitor_volume: Arc<Mutex<f32>>,
    monitor_muted: Arc<AtomicBool>,
    active_audio_sr: Arc<Mutex<u32>>,

    camera: ViewportCamera,
    settings_open: bool,
    settings_state: SettingsPanelState,
    clean_ui: bool,
    is_fullscreen: bool,
    last_pointer_move: Instant,
    last_pointer_pos: Option<Pos2>,
    toast: Option<ToastBadge>,

    cap_timestamps: VecDeque<Instant>,
    last_cap_seq: u64,
    ui_timestamps: VecDeque<Instant>,
    last_applied_theme: Option<ThemeMode>,
    last_applied_ui_scale: f32,

    bg_caps: BackgroundCapabilities,
    bg_worker: Option<Arc<SegmentationWorker>>,
    bg_worker_key: Option<BgWorkerKey>,
    bg_worker_error: Option<String>,
    bg_image_cache: Option<Arc<BackgroundImage>>,
    bg_image_loaded_path: Option<PathBuf>,
    bg_benchmark_rx: Option<Receiver<Result<BenchmarkResult, String>>>,
    bg_benchmark_result: Option<Result<BenchmarkResult, String>>,

    switcher: SwitcherManager,
    switcher_ui: SwitcherUiState,
    last_active_thumb_push: Instant,
    last_switcher_cfg: SwitcherConfig,
}

impl CaptureInputApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut cfg: AppConfig,
        config_path: PathBuf,
        demo_mode: bool,
    ) -> Self {
        if let Some(rs) = cc.wgpu_render_state.as_ref() {
            crate::render::init_video_renderer(rs);
        }

        cfg.validate_and_clamp();
        apply_theme(&cc.egui_ctx, cfg.general.theme);
        cc.egui_ctx.set_zoom_factor(cfg.general.ui_scale);
        if cfg.view.always_on_top {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
        }

        let meter_settings_val = meter_settings_from_cfg(&cfg);
        let meter_atomics = Arc::new(AudioMeterAtomics::new(meter_settings_val.min_db));
        let meter_tracker = StereoMeterTracker::new(meter_settings_val.min_db);
        let audio_gain_db = Arc::new(Mutex::new(cfg.audio.input_gain_db));
        let audio_muted = Arc::new(AtomicBool::new(cfg.audio.input_muted));
        let audio_force_mono = Arc::new(AtomicBool::new(cfg.audio.force_mono));
        let monitor_volume = Arc::new(Mutex::new(cfg.audio.monitor_volume));
        let monitor_muted = Arc::new(AtomicBool::new(cfg.audio.monitor_muted));
        let bg_caps = probe_capabilities(&cfg.background);
        let switcher = SwitcherManager::new(cfg.switcher.clone());
        let last_switcher_cfg = cfg.switcher.clone();

        let mut app = Self {
            last_applied_theme: Some(cfg.general.theme),
            last_applied_ui_scale: cfg.general.ui_scale,
            cfg,
            config_path,
            demo_mode,
            video_devices: Vec::new(),
            audio_input_devices: Vec::new(),
            audio_output_devices: Vec::new(),
            active_video_id: None,
            active_audio_id: None,
            paired_audio_id: None,
            video_source: ActiveVideoSource::None,
            audio_source: ActiveAudioSource::None,
            audio_monitor: None,
            recorder: None,
            hotplug: UsbHotplugWatcher::start(),
            last_hotplug_refresh: Instant::now(),
            frame_slot: Arc::new(LatestFrameSlot::new()),
            video_status: Arc::new(Mutex::new(CaptureStatus::Stopped)),
            rec_video_tx: Arc::new(Mutex::new(None)),
            rec_audio_tx: Arc::new(Mutex::new(None)),
            monitor_prod: Arc::new(Mutex::new(None)),
            meter_atomics,
            meter_settings: Arc::new(Mutex::new(meter_settings_val)),
            meter_tracker,
            audio_gain_db,
            audio_muted,
            audio_force_mono,
            monitor_volume,
            monitor_muted,
            active_audio_sr: Arc::new(Mutex::new(48000)),
            camera: ViewportCamera::default(),
            settings_open: false,
            settings_state: SettingsPanelState::default(),
            clean_ui: false,
            is_fullscreen: false,
            last_pointer_move: Instant::now(),
            last_pointer_pos: None,
            toast: None,
            cap_timestamps: VecDeque::with_capacity(120),
            last_cap_seq: 0,
            ui_timestamps: VecDeque::with_capacity(120),
            bg_caps,
            bg_worker: None,
            bg_worker_key: None,
            bg_worker_error: None,
            bg_image_cache: None,
            bg_image_loaded_path: None,
            bg_benchmark_rx: None,
            bg_benchmark_result: None,
            switcher,
            switcher_ui: SwitcherUiState::default(),
            last_active_thumb_push: Instant::now() - Duration::from_secs(1),
            last_switcher_cfg,
        };

        app.refresh_devices();
        app.sync_background_worker();
        app.sync_background_image();

        if demo_mode {
            app.select_video_device(Some(DEMO_DEVICE_ID.to_string()));
        } else if app.cfg.general.auto_start_last_device {
            if let Some(last) = app.cfg.video.last_device_id.clone() {
                if app.video_devices.iter().any(|d| d.id == last) {
                    app.select_video_device(Some(last));
                }
            } else if let Some(first) = app.video_devices.first().map(|d| d.id.clone()) {
                app.select_video_device(Some(first));
            }
        }

        if app.cfg.audio.monitor_enabled {
            app.restart_audio_monitor();
        }

        app
    }

    fn refresh_devices(&mut self) {
        let mut v_devs = enumerate_video_devices();
        let mut a_in = enumerate_capture_devices();
        let a_out = enumerate_render_devices();

        if self.demo_mode {
            v_devs.splice(0..0, demo_devices_info());
            a_in.insert(0, demo_audio_device_info());
        }

        self.video_devices = v_devs;
        self.audio_input_devices = a_in;
        self.audio_output_devices = a_out;
        self.switcher.update_devices(self.video_devices.clone());
        self.update_paired_audio();
    }

    fn update_paired_audio(&mut self) {
        self.paired_audio_id = None;
        let Some(vid) = self.active_video_id.as_deref() else {
            return;
        };
        if is_demo_device_id(vid) {
            if self
                .audio_input_devices
                .iter()
                .any(|d| d.id == DEMO_AUDIO_ID)
            {
                self.paired_audio_id = Some(DEMO_AUDIO_ID.to_string());
            }
            return;
        }
        if let Some(vdev) = self.video_devices.iter().find(|d| d.id == vid) {
            if let Some((adev, _)) = find_paired_audio_device(
                &vdev.name,
                vdev.container_id.as_deref(),
                &self.audio_input_devices,
            ) {
                self.paired_audio_id = Some(adev.id.clone());
            }
        }
    }

    fn stop_video_source(&mut self) {
        match std::mem::replace(&mut self.video_source, ActiveVideoSource::None) {
            ActiveVideoSource::None => {}
            ActiveVideoSource::Mock(mut m) => m.stop(),
            ActiveVideoSource::MediaFoundation(mut mf) => mf.stop(),
        }
        self.frame_slot.clear();
        if let Ok(mut s) = self.video_status.lock() {
            *s = CaptureStatus::Stopped;
        }
    }

    fn stop_audio_source(&mut self) {
        match std::mem::replace(&mut self.audio_source, ActiveAudioSource::None) {
            ActiveAudioSource::None => {}
            ActiveAudioSource::Mock(mut m) => m.stop(),
            ActiveAudioSource::Wasapi(mut w) => w.stop(),
        }
        self.active_audio_id = None;
        self.meter_atomics.reset_silent(self.cfg.audio.meter_min_db);
    }

    fn select_video_device(&mut self, device_id: Option<String>) {
        if self.active_video_id == device_id
            && !matches!(self.video_source, ActiveVideoSource::None)
        {
            return;
        }

        if self
            .recorder
            .as_ref()
            .is_some_and(|r| r.stats.lock().map(|s| s.is_recording).unwrap_or(false))
        {
            match self.cfg.recording.on_source_change_while_recording {
                SourceChangeRecordingAction::BlockSwitch => {
                    self.show_toast("Recording active — source switch blocked", true);
                    return;
                }
                SourceChangeRecordingAction::StopAndSave => {
                    self.stop_recording();
                }
            }
        }

        // Mandatory 1-click release protocol before opening the target device:
        // 1. Wait until the switcher releases target_id (if currently probing/streaming it)
        // 2. Close current video source (A)
        // 3. Open new primary source target_id (B)
        // 4. Notify switcher of active device so A can be sampled on next cycle
        if let Some(ref target_id) = device_id {
            self.switcher
                .release_device_and_wait(target_id, Duration::from_millis(1500));
        }

        // Persist previous device profile before switching
        if let Some(prev_id) = self.active_video_id.clone() {
            self.save_hw_controls_into_profile(&prev_id);
            self.cfg.capture_device_profile(&prev_id);
        }

        self.stop_video_source();
        self.active_video_id = device_id.clone();

        if let Some(ref id) = device_id {
            if !self.demo_mode || !is_demo_device_id(id) {
                self.cfg.video.last_device_id = Some(id.clone());
            }
            self.cfg.apply_device_profile(id);
        }

        self.update_paired_audio();
        self.start_video_source();
        self.switcher.set_active_device(device_id);
        self.restart_audio_source();
        if let Some(ref w) = self.bg_worker {
            w.reset_state();
        }
        let _ = self.cfg.save_to_path(&self.config_path);
    }

    fn start_video_source(&mut self) {
        self.stop_video_source();
        let Some(dev_id) = self.active_video_id.clone() else {
            return;
        };

        if is_demo_device_id(&dev_id) {
            let w = self.cfg.video.preferred_width.unwrap_or(1280);
            let h = self.cfg.video.preferred_height.unwrap_or(720);
            let fps = match (
                self.cfg.video.preferred_fps_num,
                self.cfg.video.preferred_fps_den,
            ) {
                (Some(n), Some(d)) if d > 0 => (n / d).clamp(1, 120),
                _ => 60,
            };
            let fmt = match self.cfg.video.preferred_subtype {
                PreferredSubtype::Yuy2 => PixelFormat::Yuy2,
                PreferredSubtype::Rgb32 => PixelFormat::Rgba,
                _ => PixelFormat::Nv12,
            };
            let mock = MockVideoCapture::start_for_device(
                &dev_id,
                w,
                h,
                fps,
                fmt,
                Arc::clone(&self.frame_slot),
                Arc::clone(&self.video_status),
                Arc::clone(&self.rec_video_tx),
            );
            self.video_source = ActiveVideoSource::Mock(mock);
        } else {
            let profile = if self.cfg.video.save_per_device_profiles {
                self.cfg.video.device_profiles.get(&dev_id).cloned()
            } else {
                None
            };
            let opts = CaptureOpenOptions {
                device_id: dev_id,
                preferred_width: self.cfg.video.preferred_width,
                preferred_height: self.cfg.video.preferred_height,
                preferred_fps_num: self.cfg.video.preferred_fps_num,
                preferred_fps_den: self.cfg.video.preferred_fps_den,
                preferred_subtype: self.cfg.video.preferred_subtype,
                mf_video_processing: self.cfg.video.mf_video_processing,
                auto_reconnect: self.cfg.video.auto_reconnect,
                reconnect_timeout_ms: self.cfg.video.reconnect_timeout_ms,
                reconnect_interval_ms: self.cfg.video.reconnect_interval_ms,
                saved_profile: profile,
            };
            let mf = MfVideoCapture::start(
                opts,
                Arc::clone(&self.frame_slot),
                Arc::clone(&self.video_status),
                Arc::clone(&self.rec_video_tx),
            );
            self.video_source = ActiveVideoSource::MediaFoundation(mf);
        }
    }

    fn restart_audio_source(&mut self) {
        self.stop_audio_source();

        let target_id: Option<String> = match self.cfg.audio.input_mode {
            AudioInputMode::Disabled => return,
            AudioInputMode::AutoPaired => self.paired_audio_id.clone().or_else(|| {
                if self.demo_mode {
                    Some(DEMO_AUDIO_ID.to_string())
                } else {
                    self.audio_input_devices
                        .iter()
                        .find(|d| d.is_default)
                        .or_else(|| self.audio_input_devices.first())
                        .map(|d| d.id.clone())
                }
            }),
            AudioInputMode::Manual => self.cfg.audio.manual_input_device_id.clone(),
        };

        let Some(aid) = target_id else {
            return;
        };

        if aid == DEMO_AUDIO_ID {
            if let Ok(mut sr) = self.active_audio_sr.lock() {
                *sr = 48000;
            }
            let mock = MockAudioCapture::start(
                48000,
                Arc::clone(&self.meter_atomics),
                Arc::clone(&self.meter_settings),
                Arc::clone(&self.audio_gain_db),
                Arc::clone(&self.audio_muted),
                Arc::clone(&self.audio_force_mono),
                Arc::clone(&self.rec_audio_tx),
                Arc::clone(&self.monitor_prod),
            );
            self.active_audio_id = Some(aid);
            self.audio_source = ActiveAudioSource::Mock(mock);
        } else {
            let cap = WasapiAudioCapture::start(
                Some(aid.clone()),
                Arc::clone(&self.meter_atomics),
                Arc::clone(&self.meter_settings),
                Arc::clone(&self.audio_gain_db),
                Arc::clone(&self.audio_muted),
                Arc::clone(&self.audio_force_mono),
                Arc::clone(&self.rec_audio_tx),
                Arc::clone(&self.monitor_prod),
            );
            self.active_audio_sr = Arc::clone(&cap.native_sample_rate);
            self.active_audio_id = Some(aid);
            self.audio_source = ActiveAudioSource::Wasapi(cap);
        }

        if self.cfg.audio.monitor_enabled {
            self.restart_audio_monitor();
        }
    }

    fn restart_audio_monitor(&mut self) {
        if let Ok(mut prod_g) = self.monitor_prod.lock() {
            *prod_g = None;
        }
        if let Some(mut old) = self.audio_monitor.take() {
            old.stop();
        }

        if !self.cfg.audio.monitor_enabled {
            return;
        }

        let sr = self.active_audio_sr.lock().map(|s| *s).unwrap_or(48000);
        let rb_cap = (sr as usize * 2).max(16384);
        let rb = HeapRb::<f32>::new(rb_cap);
        let (prod, cons) = rb.split();
        if let Ok(mut prod_g) = self.monitor_prod.lock() {
            *prod_g = Some(prod);
        }

        let mon = WasapiMonitor::start(
            self.cfg.audio.monitor_output_device_id.clone(),
            sr,
            self.cfg.audio.monitor_buffer_ms,
            Arc::clone(&self.monitor_volume),
            Arc::clone(&self.monitor_muted),
            cons,
        );
        self.audio_monitor = Some(mon);
    }

    fn start_recording(&mut self) {
        let Some(frame) = self.frame_slot.load() else {
            self.show_toast("Cannot record: no video frame", true);
            return;
        };

        let mode = self.active_video_mode();
        let (fps_num, fps_den) = mode
            .as_ref()
            .map(|m| (m.fps_num, m.fps_den))
            .unwrap_or((60, 1));
        let dev_name = self.active_device_name();
        let has_audio =
            self.active_audio_id.is_some() && self.cfg.audio.input_mode != AudioInputMode::Disabled;
        let audio_sr = self.active_audio_sr.lock().map(|s| *s).unwrap_or(48000);
        self.sync_background_worker();
        self.sync_background_image();

        let bg_ctx = if self.cfg.background.enabled && self.cfg.background.apply_to_recording {
            Some(BackgroundRecorderContext {
                config: self.cfg.background.clone(),
                worker: self.bg_worker.clone(),
                bg_image: self.bg_image_cache.clone(),
            })
        } else {
            None
        };

        match RecorderController::start_with_background(
            &self.cfg.recording,
            &dev_name,
            frame.width,
            frame.height,
            fps_num,
            fps_den,
            has_audio,
            audio_sr,
            self.cfg.audio.av_sync_offset_ms,
            Arc::clone(&self.rec_video_tx),
            Arc::clone(&self.rec_audio_tx),
            bg_ctx,
        ) {
            Ok(ctrl) => {
                self.recorder = Some(ctrl);
            }
            Err(e) => {
                self.show_toast(e, true);
            }
        }
    }

    fn stop_recording(&mut self) {
        if let Some(mut rec) = self.recorder.take() {
            rec.stop();
            if let Ok(st) = rec.stats.lock() {
                if let Some(err) = &st.last_error {
                    self.show_toast(format!("Recording error: {err}"), true);
                } else if let Some(p) = &st.output_path {
                    let fname = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("video.mp4");
                    let s = tr(self.cfg.general.language);
                    if let Some(mp) = &st.mask_output_path {
                        let mname = mp
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("mask.mp4");
                        self.show_toast(format!("{} {fname} + {mname}", s.snapshot_saved), false);
                    } else {
                        self.show_toast(format!("{} {fname}", s.snapshot_saved), false);
                    }
                }
            }
        }
    }

    fn take_snapshot(&mut self) {
        let Some(frame) = self.frame_slot.load() else {
            self.show_toast("No video frame for snapshot", true);
            return;
        };
        let dev_name = self.active_device_name();
        let fps = self.current_capture_fps();
        match save_snapshot(&frame, &dev_name, fps, &self.cfg.snapshot) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("snapshot");
                let s = tr(self.cfg.general.language);
                self.show_toast(format!("{} {name}", s.snapshot_saved), false);
            }
            Err(e) => {
                self.show_toast(format!("Snapshot error: {e}"), true);
            }
        }
    }

    fn active_device_name(&self) -> String {
        self.active_video_id
            .as_deref()
            .and_then(|id| self.video_devices.iter().find(|d| d.id == id))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Capture".into())
    }

    fn active_video_mode(&self) -> Option<VideoMode> {
        match &self.video_source {
            ActiveVideoSource::MediaFoundation(mf) => mf.active_mode.lock().ok()?.clone(),
            ActiveVideoSource::Mock(_) => Some(VideoMode {
                width: self.cfg.video.preferred_width.unwrap_or(1280),
                height: self.cfg.video.preferred_height.unwrap_or(720),
                fps_num: self.cfg.video.preferred_fps_num.unwrap_or(60),
                fps_den: self.cfg.video.preferred_fps_den.unwrap_or(1),
                subtype: self.cfg.video.preferred_subtype.label().to_string(),
                interlaced: false,
            }),
            ActiveVideoSource::None => None,
        }
    }

    fn hw_controls_snapshot(&self) -> Vec<HardwareControlState> {
        match &self.video_source {
            ActiveVideoSource::MediaFoundation(mf) => mf
                .hardware_controls
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn save_hw_controls_into_profile(&mut self, device_id: &str) {
        if !self.cfg.video.save_per_device_profiles {
            return;
        }
        let ctrls = self.hw_controls_snapshot();
        if ctrls.is_empty() {
            return;
        }
        let entry = self
            .cfg
            .video
            .device_profiles
            .entry(device_id.to_string())
            .or_default();
        for c in ctrls {
            let key = c.kind.key_name().to_string();
            if c.user_modified {
                entry.hw_controls.insert(
                    key,
                    crate::config::SavedHwControl {
                        value: c.value,
                        auto: c.auto,
                    },
                );
            } else {
                entry.hw_controls.remove(&key);
            }
        }
    }

    fn video_dropped_frames(&self) -> u64 {
        match &self.video_source {
            ActiveVideoSource::Mock(m) => m.dropped_frames.load(Ordering::Relaxed),
            ActiveVideoSource::MediaFoundation(mf) => mf.dropped_frames.load(Ordering::Relaxed),
            ActiveVideoSource::None => 0,
        }
    }

    fn show_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastBadge {
            text: text.into(),
            expires_at: Instant::now() + Duration::from_millis(1400),
            is_error,
        });
    }

    fn current_capture_fps(&self) -> f32 {
        if self.cap_timestamps.len() < 2 {
            return 0.0;
        }
        let span = self
            .cap_timestamps
            .back()
            .unwrap()
            .duration_since(*self.cap_timestamps.front().unwrap())
            .as_secs_f32();
        if span > 0.01 {
            (self.cap_timestamps.len() - 1) as f32 / span
        } else {
            0.0
        }
    }

    fn current_ui_fps(&self) -> f32 {
        if self.ui_timestamps.len() < 2 {
            return 0.0;
        }
        let span = self
            .ui_timestamps
            .back()
            .unwrap()
            .duration_since(*self.ui_timestamps.front().unwrap())
            .as_secs_f32();
        if span > 0.01 {
            (self.ui_timestamps.len() - 1) as f32 / span
        } else {
            0.0
        }
    }

    fn sync_audio_runtime_params(&self) {
        if let Ok(mut g) = self.audio_gain_db.lock() {
            *g = self.cfg.audio.input_gain_db;
        }
        self.audio_muted
            .store(self.cfg.audio.input_muted, Ordering::Relaxed);
        self.audio_force_mono
            .store(self.cfg.audio.force_mono, Ordering::Relaxed);
        if let Ok(mut v) = self.monitor_volume.lock() {
            *v = self.cfg.audio.monitor_volume;
        }
        self.monitor_muted
            .store(self.cfg.audio.monitor_muted, Ordering::Relaxed);
        if let Ok(mut ms) = self.meter_settings.lock() {
            *ms = meter_settings_from_cfg(&self.cfg);
        }
    }

    fn process_hotkeys(&mut self, ctx: &egui::Context, actions: &mut UiActions) {
        if self.settings_state.capturing_hotkey_id.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let hk = self.cfg.hotkeys.clone();
        ctx.input(|input| {
            let match_str =
                |s: &str| -> bool { HotkeyCombo::parse(s).is_some_and(|c| c.matches_input(input)) };
            if match_str(&hk.toggle_fullscreen) {
                actions.toggle_fullscreen = true;
            }
            if match_str(&hk.toggle_clean_ui) {
                actions.toggle_clean_ui = true;
            }
            if match_str(&hk.toggle_recording) {
                actions.toggle_recording = true;
            }
            if match_str(&hk.take_snapshot) {
                actions.take_snapshot = true;
            }
            if match_str(&hk.toggle_monitor_mute) {
                actions.toggle_monitor_mute = true;
            }
            if match_str(&hk.zoom_in) {
                actions.zoom_in = true;
            }
            if match_str(&hk.zoom_out) {
                actions.zoom_out = true;
            }
            if match_str(&hk.zoom_reset) {
                actions.zoom_reset = true;
            }
            if match_str(&hk.toggle_always_on_top) {
                actions.toggle_always_on_top = true;
            }
            if match_str(&hk.toggle_settings) {
                actions.toggle_settings = true;
            }
            if match_str(&hk.toggle_osd) {
                self.cfg.view.show_osd_stats = !self.cfg.view.show_osd_stats;
                actions.save_config_now = true;
            }
            if match_str(&hk.toggle_background_mask) {
                actions.toggle_background_mask = true;
            }
            if match_str(&hk.toggle_switcher) {
                actions.toggle_switcher_popup = true;
            }
            if match_str(&hk.toggle_switcher_dock) {
                actions.toggle_switcher_dock = true;
            }
            for (idx, binding) in hk.quick_switch_bindings().iter().enumerate() {
                if match_str(binding) {
                    if let Some(dev) = self.video_devices.get(idx) {
                        actions.select_video_device = Some(Some(dev.id.clone()));
                    }
                }
            }
        });
    }

    fn apply_actions(&mut self, ctx: &egui::Context, actions: UiActions) {
        if actions.refresh_devices {
            self.refresh_devices();
        }
        if let Some(dev_opt) = actions.select_video_device {
            self.select_video_device(dev_opt);
        }
        if let Some(mode) = actions.select_video_mode {
            self.cfg.video.preferred_width = Some(mode.width);
            self.cfg.video.preferred_height = Some(mode.height);
            self.cfg.video.preferred_fps_num = Some(mode.fps_num);
            self.cfg.video.preferred_fps_den = Some(mode.fps_den);
            self.start_video_source();
            let _ = self.cfg.save_to_path(&self.config_path);
        }
        if actions.restart_video_source {
            self.start_video_source();
        }
        if actions.restart_audio_source {
            self.restart_audio_source();
        }
        if actions.restart_audio_monitor {
            self.restart_audio_monitor();
        }
        if actions.toggle_monitor {
            self.cfg.audio.monitor_enabled = !self.cfg.audio.monitor_enabled;
            self.restart_audio_monitor();
            let _ = self.cfg.save_to_path(&self.config_path);
        }
        if actions.toggle_monitor_mute {
            self.cfg.audio.monitor_muted = !self.cfg.audio.monitor_muted;
            let _ = self.cfg.save_to_path(&self.config_path);
        }
        if actions.toggle_recording {
            let currently_rec = self
                .recorder
                .as_ref()
                .and_then(|r| r.stats.lock().ok().map(|s| s.is_recording))
                .unwrap_or(false);
            if currently_rec {
                self.stop_recording();
            } else {
                self.start_recording();
            }
        }
        if actions.take_snapshot {
            self.take_snapshot();
        }
        if actions.toggle_fullscreen {
            self.is_fullscreen = !self.is_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
        }
        if actions.toggle_always_on_top {
            self.cfg.view.always_on_top = !self.cfg.view.always_on_top;
            let level = if self.cfg.view.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            let _ = self.cfg.save_to_path(&self.config_path);
        }
        if actions.toggle_clean_ui {
            self.clean_ui = !self.clean_ui;
        }
        if actions.toggle_settings {
            self.settings_open = !self.settings_open;
        }
        if actions.toggle_background_mask {
            self.cfg.background.enabled = !self.cfg.background.enabled;
            self.sync_background_worker();
            self.sync_background_image();
            let _ = self.cfg.save_to_path(&self.config_path);
            let label = if self.cfg.background.enabled {
                "Background Mask: ON"
            } else {
                "Background Mask: OFF"
            };
            self.show_toast(label, false);
        }
        if actions.toggle_switcher_popup {
            self.switcher_ui.popup_open = !self.switcher_ui.popup_open;
            let vis = self.switcher_ui.popup_open
                || (!self.clean_ui
                    && self.cfg.switcher.dock_position != SwitcherDockPosition::Hidden);
            self.switcher.set_visible(vis);
            ctx.request_repaint();
        }
        if actions.toggle_switcher_dock {
            self.cfg.switcher.dock_position = match self.cfg.switcher.dock_position {
                SwitcherDockPosition::Hidden => SwitcherDockPosition::Bottom,
                SwitcherDockPosition::Bottom => SwitcherDockPosition::Left,
                SwitcherDockPosition::Left => SwitcherDockPosition::Hidden,
            };
            let _ = self.cfg.save_to_path(&self.config_path);
            let vis = self.switcher_ui.popup_open
                || (!self.clean_ui
                    && self.cfg.switcher.dock_position != SwitcherDockPosition::Hidden);
            self.switcher.set_visible(vis);
            ctx.request_repaint();
        }
        if actions.refresh_switcher_previews {
            self.switcher.trigger_refresh();
        }
        if actions.refresh_background_caps {
            self.bg_caps = probe_capabilities(&self.cfg.background);
            self.sync_background_worker();
        }
        if actions.open_ai_folder {
            let dir = &self.bg_caps.ai_dir;
            let _ = std::fs::create_dir_all(dir.join("models"));
            let _ = std::process::Command::new("explorer").arg(dir).spawn();
        }
        if let Some(url) = actions.open_url {
            open_external_url(&url);
        }
        if actions.run_background_benchmark && self.bg_benchmark_rx.is_none() {
            let (tx, rx) = crossbeam_channel::bounded(1);
            let cfg_clone = self.cfg.background.clone();
            self.bg_benchmark_rx = Some(rx);
            std::thread::Builder::new()
                .name("bg-benchmark".into())
                .spawn(move || {
                    let res = run_benchmark(&cfg_clone, 20);
                    let _ = tx.send(res);
                })
                .ok();
        }
        if actions.reload_background_worker {
            self.bg_worker = None;
            self.bg_worker_key = None;
            self.sync_background_worker();
        }
        if actions.reload_background_image {
            self.bg_image_cache = None;
            self.bg_image_loaded_path = None;
            self.sync_background_image();
        }
        if actions.zoom_in {
            self.camera.zoom = (self.camera.zoom * self.cfg.view.zoom_step)
                .clamp(self.cfg.view.zoom_min, self.cfg.view.zoom_max);
            self.show_toast(format!("{:.0}%", self.camera.zoom * 100.0), false);
        }
        if actions.zoom_out {
            self.camera.zoom = (self.camera.zoom / self.cfg.view.zoom_step)
                .clamp(self.cfg.view.zoom_min, self.cfg.view.zoom_max);
            self.show_toast(format!("{:.0}%", self.camera.zoom * 100.0), false);
        }
        if actions.zoom_reset {
            self.camera = ViewportCamera::default();
            self.show_toast("100%", false);
        }
        if actions.clear_clip {
            self.meter_tracker.clear_clip(&self.meter_atomics);
        }
        if let Some((kind, val, auto)) = actions.set_hw_control {
            if let ActiveVideoSource::MediaFoundation(ref mf) = self.video_source {
                mf.set_hardware_control(kind, val, auto);
            }
        }
        if actions.reset_hw_controls {
            if let ActiveVideoSource::MediaFoundation(ref mf) = self.video_source {
                mf.reset_hardware_controls();
            }
            if let Some(ref dev_id) = self.active_video_id {
                if let Some(profile) = self.cfg.video.device_profiles.get_mut(dev_id) {
                    profile.hw_controls.clear();
                    let _ = self.cfg.save_to_path(&self.config_path);
                }
            }
        }
        if let Some(import_path) = actions.import_config_path {
            match AppConfig::load_or_default(&import_path) {
                Ok(new_cfg) => {
                    self.cfg = new_cfg;
                    self.switcher.update_config(self.cfg.switcher.clone());
                    self.last_switcher_cfg = self.cfg.switcher.clone();
                    self.restart_audio_source();
                    self.restart_audio_monitor();
                    self.start_video_source();
                    let _ = self.cfg.save_to_path(&self.config_path);
                    self.show_toast("Imported TOML config", false);
                }
                Err(e) => self.show_toast(format!("Import error: {e}"), true),
            }
        }
        if let Some(export_path) = actions.export_config_path {
            match self.cfg.save_to_path(&export_path) {
                Ok(()) => self.show_toast("Exported TOML config", false),
                Err(e) => self.show_toast(format!("Export error: {e}"), true),
            }
        }
        if actions.factory_reset {
            self.cfg = AppConfig::default();
            self.camera = ViewportCamera::default();
            self.restart_audio_source();
            self.restart_audio_monitor();
            self.start_video_source();
            self.bg_worker = None;
            self.bg_worker_key = None;
            self.bg_image_cache = None;
            self.bg_image_loaded_path = None;
            self.bg_caps = probe_capabilities(&self.cfg.background);
            self.switcher.update_config(self.cfg.switcher.clone());
            self.last_switcher_cfg = self.cfg.switcher.clone();
            let _ = self.cfg.save_to_path(&self.config_path);
            self.show_toast("Factory reset complete", false);
        }
        if actions.save_config_now {
            self.cfg.validate_and_clamp();
            let _ = self.cfg.save_to_path(&self.config_path);
        }
    }

    fn sync_background_worker(&mut self) {
        if !self.cfg.background.enabled
            || self.cfg.background.engine == BackgroundEngine::ClassicChromaKey
        {
            self.bg_worker = None;
            self.bg_worker_key = None;
            self.bg_worker_error = None;
            return;
        }

        let desired_key = BgWorkerKey {
            engine: self.cfg.background.engine,
            directml_device_id: self.cfg.background.directml_device_id,
            ai_dir: self.cfg.background.ai_dir.clone(),
            model_filename: self.cfg.background.model_filename.clone(),
            demo_mode: self.demo_mode,
        };

        if self.bg_worker.is_some() && self.bg_worker_key.as_ref() == Some(&desired_key) {
            return;
        }

        self.bg_worker = None;
        self.bg_worker_key = Some(desired_key);
        match SegmentationWorker::start_from_config(&self.cfg.background, self.demo_mode) {
            Ok(worker) => {
                self.bg_worker = Some(Arc::new(worker));
                self.bg_worker_error = None;
            }
            Err(err) => {
                self.bg_worker = None;
                self.bg_worker_error = Some(err.clone());
                self.show_toast(err, true);
            }
        }
    }

    fn sync_background_image(&mut self) {
        if !self.cfg.background.enabled
            || self.cfg.background.output_mode != BackgroundOutputMode::Image
        {
            self.bg_image_cache = None;
            self.bg_image_loaded_path = None;
            return;
        }

        let Some(ref path) = self.cfg.background.background_image_path else {
            self.bg_image_cache = None;
            self.bg_image_loaded_path = None;
            return;
        };

        if self.bg_image_loaded_path.as_ref() == Some(path) && self.bg_image_cache.is_some() {
            return;
        }

        self.bg_image_loaded_path = Some(path.clone());
        match BackgroundImage::load_from_path(path) {
            Ok(img) => {
                self.bg_image_cache = Some(Arc::new(img));
            }
            Err(err) => {
                self.bg_image_cache = None;
                self.show_toast(err, true);
            }
        }
    }

    fn current_bg_engine_state(&self) -> BackgroundEngineState {
        if !self.cfg.background.enabled {
            return BackgroundEngineState::default();
        }
        if self.cfg.background.engine == BackgroundEngine::ClassicChromaKey {
            return BackgroundEngineState {
                active: true,
                active_label: "Chroma Key".to_string(),
                last_inference_ms: 0.0,
                using_gpu: true,
                error: None,
            };
        }
        if let Some(ref w) = self.bg_worker {
            return w.engine_state();
        }
        BackgroundEngineState {
            active: false,
            active_label: "Inactive".to_string(),
            last_inference_ms: 0.0,
            using_gpu: false,
            error: self.bg_worker_error.clone(),
        }
    }
}

impl eframe::App for CaptureInputApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        self.ui_timestamps.push_back(now);
        while self
            .ui_timestamps
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
        {
            self.ui_timestamps.pop_front();
        }

        // Check USB hotplug flag with 300ms debounce
        if let Some(ref watcher) = self.hotplug {
            if watcher.dirty.load(Ordering::Acquire)
                && self.last_hotplug_refresh.elapsed() > Duration::from_millis(300)
            {
                watcher.dirty.store(false, Ordering::Release);
                self.last_hotplug_refresh = now;
                self.refresh_devices();
            }
        }

        // Apply dynamic theme / ui_scale changes
        if self.last_applied_theme != Some(self.cfg.general.theme) {
            apply_theme(&ctx, self.cfg.general.theme);
            self.last_applied_theme = Some(self.cfg.general.theme);
        }
        if (self.last_applied_ui_scale - self.cfg.general.ui_scale).abs() > 0.005 {
            ctx.set_zoom_factor(self.cfg.general.ui_scale);
            self.last_applied_ui_scale = self.cfg.general.ui_scale;
        }

        // Poll async background benchmark completion
        if let Some(ref rx) = self.bg_benchmark_rx {
            if let Ok(res) = rx.try_recv() {
                self.bg_benchmark_result = Some(res);
                self.bg_benchmark_rx = None;
            }
        }

        // Check recorder finished asynchronously (e.g. max duration / max file size)
        if let Some(ref rec) = self.recorder {
            let finished = rec.stats.lock().map(|s| !s.is_recording).unwrap_or(false);
            if finished {
                self.stop_recording();
            }
        }

        // Sync live audio params & sample VU meter
        self.sync_audio_runtime_params();
        let meter_s = meter_settings_from_cfg(&self.cfg);
        let meter_snap = self
            .meter_tracker
            .update_from_atomics(&self.meter_atomics, meter_s);

        // Track pointer movement for fullscreen UI auto-hide
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if self.last_pointer_pos != Some(pos) {
                self.last_pointer_pos = Some(pos);
                self.last_pointer_move = now;
            }
        }
        let fs_hide = self.is_fullscreen
            && self.cfg.view.auto_hide_ui_in_fullscreen
            && self.last_pointer_move.elapsed()
                > Duration::from_millis(self.cfg.view.auto_hide_delay_ms);
        let show_chrome = !self.clean_ui && !fs_hide;

        // Read latest video frame & update capture FPS tracker
        let latest_frame = self.frame_slot.load();
        if let Some(ref f) = latest_frame {
            if f.sequence != self.last_cap_seq {
                self.last_cap_seq = f.sequence;
                self.cap_timestamps.push_back(now);
                while self
                    .cap_timestamps
                    .front()
                    .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
                {
                    self.cap_timestamps.pop_front();
                }
            }
            if self.cfg.background.enabled && self.cfg.background.apply_to_preview {
                self.sync_background_worker();
                self.sync_background_image();
                if let Some(ref w) = self.bg_worker {
                    w.submit_preview(Arc::clone(f), self.cfg.background.clone());
                }
            }
        }
        let bg_state = self.current_bg_engine_state();
        let active_mask: Option<Arc<AlphaMask>> = if self.cfg.background.enabled
            && self.cfg.background.apply_to_preview
            && self.cfg.background.engine != BackgroundEngine::ClassicChromaKey
        {
            self.bg_worker.as_ref().and_then(|w| w.latest_mask())
        } else {
            None
        };
        let active_bg_img: Option<Arc<BackgroundImage>> = if self.cfg.background.enabled
            && self.cfg.background.apply_to_preview
            && self.cfg.background.output_mode == BackgroundOutputMode::Image
        {
            self.bg_image_cache.clone()
        } else {
            None
        };
        let cap_fps = self.current_capture_fps();
        let ui_fps = self.current_ui_fps();
        let rec_stats = self
            .recorder
            .as_ref()
            .and_then(|r| r.stats.lock().ok().map(|s| s.clone()))
            .unwrap_or_default();

        if self.cfg.switcher != self.last_switcher_cfg {
            self.switcher.update_config(self.cfg.switcher.clone());
            self.last_switcher_cfg = self.cfg.switcher.clone();
        }
        self.switcher
            .set_paused_for_recording(rec_stats.is_recording);

        let switcher_visible = self.switcher_ui.popup_open
            || (show_chrome && self.cfg.switcher.dock_position != SwitcherDockPosition::Hidden);
        self.switcher.set_visible(switcher_visible);

        let switcher_snap = if switcher_visible {
            if self.last_active_thumb_push.elapsed() >= Duration::from_millis(120) {
                if let Some(ref f) = latest_frame {
                    self.switcher.update_active_thumbnail(f);
                    self.last_active_thumb_push = now;
                }
            }
            let snap = self.switcher.snapshot();
            self.switcher_ui.sync_textures(&ctx, &snap);
            Some(snap)
        } else {
            None
        };

        let mut actions = UiActions::default();
        self.process_hotkeys(&ctx, &mut actions);

        // Top Toolbar
        if show_chrome {
            egui::Panel::top("top_toolbar")
                .exact_size(34.0)
                .resizable(false)
                .show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        draw_toolbar(
                            ui,
                            &mut self.cfg,
                            &self.video_devices,
                            self.active_video_id.as_deref(),
                            &self.audio_input_devices,
                            self.paired_audio_id.as_deref(),
                            self.active_audio_id.as_deref(),
                            self.camera.zoom,
                            self.is_fullscreen,
                            self.settings_open,
                            switcher_visible,
                            &rec_stats,
                            &mut actions,
                        );
                    });
                });
        }

        // Bottom Statusbar
        if show_chrome {
            egui::Panel::bottom("bottom_statusbar")
                .exact_size(28.0)
                .resizable(false)
                .show(ui, |ui| {
                    draw_statusbar(
                        ui,
                        &self.cfg,
                        meter_snap,
                        meter_s,
                        latest_frame.as_deref(),
                        cap_fps,
                        self.camera.zoom,
                        self.video_dropped_frames(),
                        &rec_stats,
                        &mut actions,
                    );
                });
        }

        // Optional Docked Switcher Strip (Bottom above statusbar, or Left)
        if show_chrome && self.cfg.switcher.dock_position != SwitcherDockPosition::Hidden {
            if let Some(ref snap) = switcher_snap {
                draw_switcher_dock(
                    ui,
                    &mut self.switcher_ui,
                    &mut self.cfg,
                    snap,
                    &rec_stats,
                    &mut actions,
                );
            }
        }

        // Collapsible Right Settings Panel
        if show_chrome && self.settings_open {
            let active_mode = self.active_video_mode();
            let hw_ctrls = self.hw_controls_snapshot();
            egui::Panel::right("settings_side_panel")
                .default_size(360.0)
                .min_size(320.0)
                .max_size(460.0)
                .show(ui, |ui| {
                    draw_settings_panel(
                        ui,
                        &mut self.settings_state,
                        &mut self.cfg,
                        &self.video_devices,
                        self.active_video_id.as_deref(),
                        active_mode.as_ref(),
                        &hw_ctrls,
                        &self.audio_input_devices,
                        &self.audio_output_devices,
                        self.paired_audio_id.as_deref(),
                        &self.bg_caps,
                        &bg_state,
                        self.bg_benchmark_result.as_ref(),
                        self.bg_benchmark_rx.is_some(),
                        &mut actions,
                    );
                });
        }

        // Central Video Viewport
        let bg = self.cfg.view.background_rgb;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(bg[0], bg[1], bg[2])))
            .show(ui, |ui| {
                let avail = ui.available_rect_before_wrap();
                let resp = ui.allocate_rect(avail, Sense::click_and_drag());

                if let Some(ref frame) = latest_frame {
                    let vp_rect = ViewportRect {
                        x: avail.min.x,
                        y: avail.min.y,
                        w: avail.width(),
                        h: avail.height(),
                    };
                    let vp_params = ViewportParams {
                        source_width: frame.width,
                        source_height: frame.height,
                        crop: CropPixels {
                            top: self.cfg.image.crop_top,
                            bottom: self.cfg.image.crop_bottom,
                            left: self.cfg.image.crop_left,
                            right: self.cfg.image.crop_right,
                        },
                        rotation_deg: self.cfg.view.rotation,
                        scale_mode: self.cfg.view.scale_mode,
                        aspect_override: self.cfg.view.aspect_ratio,
                        custom_aspect_w: self.cfg.view.custom_aspect_w,
                        custom_aspect_h: self.cfg.view.custom_aspect_h,
                        viewport: vp_rect,
                        zoom_min: self.cfg.view.zoom_min,
                        zoom_max: self.cfg.view.zoom_max,
                        clamp_pan: self.cfg.view.clamp_pan,
                    };

                    // Mouse wheel zoom
                    if resp.hovered() {
                        let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                        if scroll_y.abs() > 0.1 {
                            let factor = if scroll_y > 0.0 {
                                self.cfg.view.zoom_step
                            } else {
                                1.0 / self.cfg.view.zoom_step
                            };
                            let target_zoom = self.camera.zoom * factor;
                            if self.cfg.view.zoom_to_cursor {
                                if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                                    zoom_at_cursor(
                                        &mut self.camera,
                                        &vp_params,
                                        [pos.x, pos.y],
                                        target_zoom,
                                    );
                                }
                            } else {
                                self.camera.zoom = target_zoom
                                    .clamp(self.cfg.view.zoom_min, self.cfg.view.zoom_max);
                            }
                            self.show_toast(format!("{:.0}%", self.camera.zoom * 100.0), false);
                        }
                    }

                    // Drag pan
                    if resp.dragged_by(egui::PointerButton::Primary) {
                        let delta = resp.drag_delta();
                        self.camera.pan[0] += delta.x;
                        self.camera.pan[1] += delta.y;
                    }

                    // Double-click action
                    if resp.double_clicked() {
                        match self.cfg.view.double_click_action {
                            DoubleClickAction::ToggleFullscreen => {
                                actions.toggle_fullscreen = true;
                            }
                            DoubleClickAction::ResetZoom => {
                                actions.zoom_reset = true;
                            }
                            DoubleClickAction::None => {}
                        }
                    }

                    let layout = compute_layout(&vp_params, &mut self.camera);
                    let uniforms = build_video_uniforms(
                        frame,
                        &layout,
                        vp_rect,
                        &self.cfg.image,
                        &self.cfg.view,
                        &self.cfg.background,
                    );
                    let cb = create_paint_callback(
                        avail,
                        Arc::clone(frame),
                        uniforms,
                        active_mask.clone(),
                        active_bg_img.clone(),
                    );
                    ui.painter().add(cb);
                }

                // Signal / No Device banner
                let status = self
                    .video_status
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or(CaptureStatus::Stopped);
                let s = tr(self.cfg.general.language);
                let banner_msg = if self.active_video_id.is_none() {
                    Some(s.no_video_selected)
                } else {
                    match &status {
                        CaptureStatus::SignalLost => Some(s.signal_lost),
                        CaptureStatus::Reconnecting => Some(s.reconnecting),
                        CaptureStatus::Error(e) => Some(e.as_str()),
                        _ if latest_frame.is_none() => Some(s.reconnecting),
                        _ => None,
                    }
                };
                if let Some(msg) = banner_msg {
                    draw_center_banner(ui.painter(), avail, msg);
                }

                // Optional Overlay VU Meter
                if matches!(
                    self.cfg.audio.meter_placement,
                    MeterPlacement::Overlay | MeterPlacement::Both
                ) {
                    let overlay_rect = Rect::from_min_size(
                        Pos2::new(avail.left() + 14.0, avail.bottom() - 48.0),
                        Vec2::new(290.0, 36.0),
                    );
                    ui.painter().rect_filled(
                        overlay_rect,
                        6.0,
                        Color32::from_rgba_unmultiplied(15, 17, 22, 200),
                    );
                    let mut child =
                        ui.new_child(egui::UiBuilder::new().max_rect(overlay_rect.shrink(6.0)));
                    if draw_vu_meter(&mut child, meter_snap, meter_s, false, s.clip) {
                        actions.clear_clip = true;
                    }
                }

                // Optional Technical OSD Stats
                if self.cfg.view.show_osd_stats {
                    draw_osd_stats(
                        ui.painter(),
                        avail,
                        &self.cfg,
                        latest_frame.as_deref(),
                        cap_fps,
                        ui_fps,
                        self.camera.zoom,
                        self.video_dropped_frames(),
                        &rec_stats,
                        &bg_state,
                    );
                }

                // Transient Toast Badge (zoom / snapshot / errors)
                if let Some(ref toast) = self.toast {
                    if now < toast.expires_at {
                        draw_toast_badge(ui.painter(), avail, &toast.text, toast.is_error);
                    } else {
                        self.toast = None;
                    }
                }
            });

        // Quick Switcher Grid Popup Overlay
        if self.switcher_ui.popup_open {
            if let Some(ref snap) = switcher_snap {
                draw_switcher_popup(
                    &ctx,
                    &mut self.switcher_ui,
                    &mut self.cfg,
                    snap,
                    &rec_stats,
                    &mut actions,
                );
            }
        }

        self.apply_actions(&ctx, actions);

        let switcher_visible_after = self.switcher_ui.popup_open
            || (show_chrome && self.cfg.switcher.dock_position != SwitcherDockPosition::Hidden);
        if switcher_visible_after != switcher_visible {
            self.switcher.set_visible(switcher_visible_after);
        }

        // Save window geometry periodically when changed
        if self.cfg.general.remember_window_geometry {
            ctx.input(|i| {
                if let Some(outer) = i.viewport().outer_rect {
                    self.cfg.general.window_pos = Some([outer.min.x, outer.min.y]);
                }
                if let Some(inner) = i.viewport().inner_rect {
                    self.cfg.general.window_size = Some([inner.width(), inner.height()]);
                }
                if let Some(max) = i.viewport().maximized {
                    self.cfg.general.window_maximized = max;
                }
            });
        }

        // Smooth video preview repaint pacing
        if self.active_video_id.is_some() {
            ctx.request_repaint_after(Duration::from_millis(8));
        } else if switcher_visible_after {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    fn on_exit(&mut self) {
        if let Some(id) = self.active_video_id.clone() {
            self.save_hw_controls_into_profile(&id);
            self.cfg.capture_device_profile(&id);
        }
        self.switcher.shutdown();
        self.stop_recording();
        self.bg_worker = None;
        if let Some(mut mon) = self.audio_monitor.take() {
            mon.stop();
        }
        self.stop_audio_source();
        self.stop_video_source();
        let _ = self.cfg.save_to_path(&self.config_path);
    }
}

fn open_external_url(url: &str) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    let wide_url = windows::core::HSTRING::from(url);
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            &wide_url,
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

fn meter_settings_from_cfg(cfg: &AppConfig) -> MeterSettings {
    MeterSettings {
        min_db: cfg.audio.meter_min_db,
        yellow_db: cfg.audio.meter_yellow_db,
        red_db: cfg.audio.meter_red_db,
        clip_db: cfg.audio.meter_clip_db,
        peak_hold_ms: cfg.audio.meter_peak_hold_ms,
        peak_decay_db_s: cfg.audio.meter_peak_decay_db_s,
    }
}

fn apply_theme(ctx: &egui::Context, theme: ThemeMode) {
    let mut visuals = match theme {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
        ThemeMode::HighContrast => {
            let mut v = egui::Visuals::dark();
            v.panel_fill = Color32::BLACK;
            v.window_fill = Color32::BLACK;
            v.widgets.noninteractive.fg_stroke.color = Color32::WHITE;
            v.widgets.inactive.bg_stroke.color = Color32::WHITE;
            v
        }
    };
    visuals.window_corner_radius = egui::CornerRadius::same(6);
    ctx.set_visuals(visuals);
}

fn draw_center_banner(painter: &egui::Painter, rect: Rect, text: &str) {
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(320.0, 44.0));
    painter.rect_filled(
        box_rect,
        8.0,
        Color32::from_rgba_unmultiplied(15, 17, 22, 210),
    );
    painter.text(
        box_rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(16.0),
        Color32::from_gray(235),
    );
}

fn draw_toast_badge(painter: &egui::Painter, rect: Rect, text: &str, is_error: bool) {
    let bg = if is_error {
        Color32::from_rgba_unmultiplied(180, 35, 35, 225)
    } else {
        Color32::from_rgba_unmultiplied(20, 24, 30, 215)
    };
    let pos = Pos2::new(rect.center().x, rect.top() + 26.0);
    let galley = painter.layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(14.0),
        Color32::WHITE,
    );
    let box_rect = Rect::from_center_size(pos, galley.size() + Vec2::new(24.0, 12.0));
    painter.rect_filled(box_rect, 6.0, bg);
    painter.galley(box_rect.min + Vec2::new(12.0, 6.0), galley, Color32::WHITE);
}

#[allow(clippy::too_many_arguments)]
fn draw_osd_stats(
    painter: &egui::Painter,
    avail: Rect,
    cfg: &AppConfig,
    frame: Option<&VideoFrame>,
    cap_fps: f32,
    ui_fps: f32,
    zoom: f32,
    drops: u64,
    rec: &RecorderStats,
    bg_state: &BackgroundEngineState,
) {
    let mut lines = Vec::new();
    if let Some(f) = frame {
        lines.push(format!(
            "{}x{} · {} · Cap {:.1} fps · UI {:.1} fps",
            f.width,
            f.height,
            f.format.label(),
            cap_fps,
            ui_fps
        ));
    } else {
        lines.push(format!("No signal · UI {:.1} fps", ui_fps));
    }
    lines.push(format!(
        "Zoom {:.0}% · Drops {}{}",
        zoom * 100.0,
        drops,
        if rec.is_recording {
            format!(
                " · REC {:.1} MB ({}s)",
                rec.bytes_written as f64 / (1024.0 * 1024.0),
                rec.elapsed.as_secs()
            )
        } else {
            String::new()
        }
    ));
    if cfg.background.enabled && !bg_state.active_label.is_empty() {
        lines.push(bg_state.active_label.clone());
    }

    let text = lines.join("\n");
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(11.5), Color32::WHITE);
    let pad = Vec2::new(10.0, 8.0);
    let size = galley.size() + pad * 2.0;
    let margin = 12.0;
    let min = match cfg.view.osd_position {
        OsdPosition::TopLeft => Pos2::new(avail.left() + margin, avail.top() + margin),
        OsdPosition::TopRight => Pos2::new(avail.right() - size.x - margin, avail.top() + margin),
        OsdPosition::BottomLeft => {
            Pos2::new(avail.left() + margin, avail.bottom() - size.y - margin)
        }
        OsdPosition::BottomRight => Pos2::new(
            avail.right() - size.x - margin,
            avail.bottom() - size.y - margin,
        ),
    };
    let box_rect = Rect::from_min_size(min, size);
    let alpha = (cfg.view.osd_opacity * 255.0).round().clamp(30.0, 255.0) as u8;
    painter.rect_filled(
        box_rect,
        6.0,
        Color32::from_rgba_unmultiplied(12, 14, 18, alpha),
    );
    painter.galley(min + pad, galley, Color32::WHITE);
}
