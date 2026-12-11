pub mod hotkeys;

use hotkeys::HotkeysConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const CONFIG_FILENAME: &str = "CaptureInput.toml";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error accessing config file '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("TOML parse error: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Es,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    HighContrast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PreferredSubtype {
    #[default]
    #[serde(rename = "auto", alias = "Auto")]
    Auto,
    #[serde(rename = "NV12")]
    Nv12,
    #[serde(rename = "YUY2")]
    Yuy2,
    #[serde(rename = "MJPG")]
    Mjpg,
    #[serde(rename = "RGB24")]
    Rgb24,
    #[serde(rename = "RGB32")]
    Rgb32,
    #[serde(rename = "UYVY")]
    Uyvy,
    #[serde(rename = "I420")]
    I420,
}

impl PreferredSubtype {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Nv12 => "NV12",
            Self::Yuy2 => "YUY2",
            Self::Mjpg => "MJPG",
            Self::Rgb24 => "RGB24",
            Self::Rgb32 => "RGB32",
            Self::Uyvy => "UYVY",
            Self::I420 => "I420",
        }
    }

    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::Nv12,
        Self::Yuy2,
        Self::Mjpg,
        Self::Rgb24,
        Self::Rgb32,
        Self::Uyvy,
        Self::I420,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    #[default]
    Auto,
    Bt601,
    Bt709,
    Bt2020,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorRange {
    #[default]
    Auto,
    Limited,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeinterlaceMode {
    #[default]
    Off,
    BobTff,
    BobBff,
    Blend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScaleMode {
    #[default]
    Fit,
    Fill,
    Stretch,
    #[serde(rename = "native_1to1")]
    Native1to1,
    Integer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AspectRatioOverride {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "4:3")]
    Ratio4x3,
    #[serde(rename = "16:9")]
    Ratio16x9,
    #[serde(rename = "16:10")]
    Ratio16x10,
    #[serde(rename = "5:4")]
    Ratio5x4,
    #[serde(rename = "3:2")]
    Ratio3x2,
    #[serde(rename = "custom")]
    Custom,
}

impl AspectRatioOverride {
    pub fn ratio(self, custom_w: f32, custom_h: f32) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Ratio16x10 => Some(16.0 / 10.0),
            Self::Ratio5x4 => Some(5.0 / 4.0),
            Self::Ratio3x2 => Some(3.0 / 2.0),
            Self::Custom => {
                let w = custom_w.max(0.1);
                let h = custom_h.max(0.1);
                Some(w / h)
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Ratio4x3 => "4:3",
            Self::Ratio16x9 => "16:9",
            Self::Ratio16x10 => "16:10",
            Self::Ratio5x4 => "5:4",
            Self::Ratio3x2 => "3:2",
            Self::Custom => "Custom",
        }
    }

    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::Ratio4x3,
        Self::Ratio16x9,
        Self::Ratio16x10,
        Self::Ratio5x4,
        Self::Ratio3x2,
        Self::Custom,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScaleFilter {
    #[default]
    Bilinear,
    Nearest,
    SharpBilinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DoubleClickAction {
    #[default]
    ToggleFullscreen,
    ResetZoom,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OsdPosition {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioInputMode {
    #[default]
    AutoPaired,
    Manual,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MeterPlacement {
    #[default]
    Statusbar,
    Overlay,
    Both,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EncoderMode {
    #[default]
    AutoHardware,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RateControl {
    #[default]
    Vbr,
    Cbr,
    Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum H264Profile {
    Baseline,
    Main,
    #[default]
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SourceChangeRecordingAction {
    #[default]
    StopAndSave,
    BlockSwitch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotFormat {
    #[default]
    Png,
    Jpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundEngine {
    #[default]
    Auto,
    DirectMl,
    Cpu,
    ClassicChromaKey,
    MockDemo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MaskSyncMode {
    #[default]
    SyncExact,
    AsyncLatest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundOutputMode {
    #[default]
    SolidColor,
    DualMaskMp4,
    SideBySideMatte,
    Image,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundPreviewMode {
    #[default]
    MatchOutput,
    MaskOnly,
    MaskOverlay,
    CleanVideo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub language: Language,
    pub theme: ThemeMode,
    pub ui_scale: f32,
    pub portable_config: bool,
    pub auto_start_last_device: bool,
    pub remember_window_geometry: bool,
    pub window_pos: Option<[f32; 2]>,
    pub window_size: Option<[f32; 2]>,
    pub window_maximized: bool,
    pub enable_file_log: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: Language::En,
            theme: ThemeMode::Dark,
            ui_scale: 1.0,
            portable_config: true,
            auto_start_last_device: true,
            remember_window_geometry: true,
            window_pos: None,
            window_size: None,
            window_maximized: false,
            enable_file_log: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SavedHwControl {
    pub value: i32,
    pub auto: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DeviceProfile {
    pub preferred_width: Option<u32>,
    pub preferred_height: Option<u32>,
    pub preferred_fps_num: Option<u32>,
    pub preferred_fps_den: Option<u32>,
    pub preferred_subtype: Option<PreferredSubtype>,
    pub paired_audio_device_id: Option<String>,
    pub hw_controls: BTreeMap<String, SavedHwControl>,
    pub crop_top: u32,
    pub crop_bottom: u32,
    pub crop_left: u32,
    pub crop_right: u32,
    pub aspect_ratio: AspectRatioOverride,
    pub custom_aspect_w: f32,
    pub custom_aspect_h: f32,
}

impl DeviceProfile {
    pub fn validate(&mut self) {
        if self.custom_aspect_w <= 0.0 || !self.custom_aspect_w.is_finite() {
            self.custom_aspect_w = 4.0;
        }
        if self.custom_aspect_h <= 0.0 || !self.custom_aspect_h.is_finite() {
            self.custom_aspect_h = 3.0;
        }
        if let Some(0) = self.preferred_fps_den {
            self.preferred_fps_den = Some(1);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoConfig {
    pub last_device_id: Option<String>,
    pub preferred_width: Option<u32>,
    pub preferred_height: Option<u32>,
    pub preferred_fps_num: Option<u32>,
    pub preferred_fps_den: Option<u32>,
    pub preferred_subtype: PreferredSubtype,
    pub mf_video_processing: bool,
    pub auto_reconnect: bool,
    pub reconnect_timeout_ms: u64,
    pub reconnect_interval_ms: u64,
    pub save_per_device_profiles: bool,
    pub device_profiles: BTreeMap<String, DeviceProfile>,
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            last_device_id: None,
            preferred_width: None,
            preferred_height: None,
            preferred_fps_num: None,
            preferred_fps_den: None,
            preferred_subtype: PreferredSubtype::Auto,
            mf_video_processing: true,
            auto_reconnect: true,
            reconnect_timeout_ms: 2000,
            reconnect_interval_ms: 1000,
            save_per_device_profiles: true,
            device_profiles: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageConfig {
    pub color_space: ColorSpace,
    pub color_range: ColorRange,
    pub deinterlace: DeinterlaceMode,
    pub sw_brightness: f32,
    pub sw_contrast: f32,
    pub sw_saturation: f32,
    pub sw_gamma: f32,
    pub crop_top: u32,
    pub crop_bottom: u32,
    pub crop_left: u32,
    pub crop_right: u32,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            color_space: ColorSpace::Auto,
            color_range: ColorRange::Auto,
            deinterlace: DeinterlaceMode::Off,
            sw_brightness: 0.0,
            sw_contrast: 1.0,
            sw_saturation: 1.0,
            sw_gamma: 1.0,
            crop_top: 0,
            crop_bottom: 0,
            crop_left: 0,
            crop_right: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewConfig {
    pub scale_mode: ScaleMode,
    pub aspect_ratio: AspectRatioOverride,
    pub custom_aspect_w: f32,
    pub custom_aspect_h: f32,
    pub scale_filter: ScaleFilter,
    pub rotation: u16,
    pub flip_h: bool,
    pub flip_v: bool,
    pub zoom_min: f32,
    pub zoom_max: f32,
    pub zoom_step: f32,
    pub zoom_to_cursor: bool,
    pub clamp_pan: bool,
    pub background_rgb: [u8; 3],
    pub double_click_action: DoubleClickAction,
    pub always_on_top: bool,
    pub auto_hide_ui_in_fullscreen: bool,
    pub auto_hide_delay_ms: u64,
    pub show_osd_stats: bool,
    pub osd_position: OsdPosition,
    pub osd_opacity: f32,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            scale_mode: ScaleMode::Fit,
            aspect_ratio: AspectRatioOverride::Auto,
            custom_aspect_w: 4.0,
            custom_aspect_h: 3.0,
            scale_filter: ScaleFilter::Bilinear,
            rotation: 0,
            flip_h: false,
            flip_v: false,
            zoom_min: 0.25,
            zoom_max: 16.0,
            zoom_step: 1.15,
            zoom_to_cursor: true,
            clamp_pan: true,
            background_rgb: [0, 0, 0],
            double_click_action: DoubleClickAction::ToggleFullscreen,
            always_on_top: false,
            auto_hide_ui_in_fullscreen: true,
            auto_hide_delay_ms: 2000,
            show_osd_stats: false,
            osd_position: OsdPosition::TopLeft,
            osd_opacity: 0.75,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub input_mode: AudioInputMode,
    pub manual_input_device_id: Option<String>,
    pub input_gain_db: f32,
    pub input_muted: bool,
    pub force_mono: bool,
    pub monitor_enabled: bool,
    pub monitor_output_device_id: Option<String>,
    pub monitor_volume: f32,
    pub monitor_muted: bool,
    pub monitor_buffer_ms: u32,
    pub av_sync_offset_ms: i32,
    pub meter_min_db: f32,
    pub meter_yellow_db: f32,
    pub meter_red_db: f32,
    pub meter_clip_db: f32,
    pub meter_peak_hold_ms: u32,
    pub meter_peak_decay_db_s: f32,
    pub meter_placement: MeterPlacement,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            input_mode: AudioInputMode::AutoPaired,
            manual_input_device_id: None,
            input_gain_db: 0.0,
            input_muted: false,
            force_mono: false,
            monitor_enabled: false,
            monitor_output_device_id: None,
            monitor_volume: 1.0,
            monitor_muted: false,
            monitor_buffer_ms: 40,
            av_sync_offset_ms: 0,
            meter_min_db: -60.0,
            meter_yellow_db: -12.0,
            meter_red_db: -3.0,
            meter_clip_db: -0.5,
            meter_peak_hold_ms: 1000,
            meter_peak_decay_db_s: 20.0,
            meter_placement: MeterPlacement::Statusbar,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingConfig {
    pub output_dir: PathBuf,
    pub filename_template: String,
    pub video_codec: VideoCodec,
    pub encoder_mode: EncoderMode,
    pub rate_control: RateControl,
    pub video_bitrate_kbps: u32,
    pub video_quality: u32,
    pub h264_profile: H264Profile,
    pub keyframe_interval_secs: u32,
    pub max_fps: Option<u32>,
    pub include_audio: bool,
    pub audio_sample_rate: u32,
    pub audio_bitrate_kbps: u32,
    pub audio_channels: u16,
    pub frame_queue_capacity: usize,
    pub on_source_change_while_recording: SourceChangeRecordingAction,
    pub max_duration_mins: Option<u32>,
    pub max_file_size_mb: Option<u64>,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            output_dir: default_recordings_dir(),
            filename_template: "Capture_{device}_{yyyy-MM-dd_HH-mm-ss}.mp4".into(),
            video_codec: VideoCodec::H264,
            encoder_mode: EncoderMode::AutoHardware,
            rate_control: RateControl::Vbr,
            video_bitrate_kbps: 8000,
            video_quality: 75,
            h264_profile: H264Profile::High,
            keyframe_interval_secs: 2,
            max_fps: None,
            include_audio: true,
            audio_sample_rate: 48000,
            audio_bitrate_kbps: 192,
            audio_channels: 2,
            frame_queue_capacity: 60,
            on_source_change_while_recording: SourceChangeRecordingAction::StopAndSave,
            max_duration_mins: None,
            max_file_size_mb: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotConfig {
    pub output_dir: PathBuf,
    pub filename_template: String,
    pub format: SnapshotFormat,
    pub jpeg_quality: u8,
}

impl Default for SnapshotConfig {
    fn default() -> Self {
        Self {
            output_dir: default_recordings_dir(),
            filename_template: "Snapshot_{device}_{yyyy-MM-dd_HH-mm-ss}".into(),
            format: SnapshotFormat::Png,
            jpeg_quality: 92,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundConfig {
    pub enabled: bool,
    pub engine: BackgroundEngine,
    pub directml_device_id: i32,
    pub ai_dir: Option<PathBuf>,
    pub model_filename: Option<String>,
    pub rvm_downsample_ratio: f32,
    pub use_rvm_foreground: bool,
    pub apply_to_preview: bool,
    pub apply_to_recording: bool,
    pub recording_sync_mode: MaskSyncMode,

    // Output & preview mode
    pub output_mode: BackgroundOutputMode,
    pub preview_mode: BackgroundPreviewMode,
    pub solid_color_rgb: [u8; 3],
    pub background_image_path: Option<PathBuf>,
    pub blur_radius: u32,

    // Mask refinement
    pub threshold: f32,
    pub softness: f32,
    pub edge_shift_px: i32,
    pub temporal_smoothing: f32,
    pub invert_mask: bool,

    // Classic Chroma Key (no AI)
    pub chroma_key_rgb: [u8; 3],
    pub chroma_similarity: f32,
    pub chroma_smoothness: f32,
    pub chroma_spill_reduction: f32,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            engine: BackgroundEngine::Auto,
            directml_device_id: 0,
            ai_dir: None,
            model_filename: None,
            rvm_downsample_ratio: 0.375,
            use_rvm_foreground: true,
            apply_to_preview: true,
            apply_to_recording: true,
            recording_sync_mode: MaskSyncMode::SyncExact,
            output_mode: BackgroundOutputMode::SolidColor,
            preview_mode: BackgroundPreviewMode::MatchOutput,
            solid_color_rgb: [0, 255, 0],
            background_image_path: None,
            blur_radius: 15,
            threshold: 0.50,
            softness: 0.12,
            edge_shift_px: 0,
            temporal_smoothing: 0.0,
            invert_mask: false,
            chroma_key_rgb: [0, 177, 64],
            chroma_similarity: 0.22,
            chroma_smoothness: 0.08,
            chroma_spill_reduction: 0.50,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherCaptureMode {
    #[default]
    RoundRobin,
    OnDemand,
    Live,
}

impl SwitcherCaptureMode {
    pub const ALL: &'static [Self] = &[Self::RoundRobin, Self::OnDemand, Self::Live];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherDockPosition {
    #[default]
    Hidden,
    Bottom,
    Left,
}

impl SwitcherDockPosition {
    pub const ALL: &'static [Self] = &[Self::Hidden, Self::Bottom, Self::Left];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherTileSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl SwitcherTileSize {
    pub const ALL: &'static [Self] = &[Self::Small, Self::Medium, Self::Large];

    pub fn dimensions(self) -> [f32; 2] {
        match self {
            Self::Small => [144.0, 81.0],
            Self::Medium => [200.0, 112.0],
            Self::Large => [264.0, 148.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitcherConfig {
    pub capture_mode: SwitcherCaptureMode,
    pub dock_position: SwitcherDockPosition,
    pub tile_size: SwitcherTileSize,
    pub auto_close_popup_on_select: bool,
    pub pause_while_recording: bool,
    pub round_robin_interval_ms: u64,
    pub probe_timeout_ms: u64,
    pub warmup_frames: u32,
    pub max_probe_width: u32,
    pub live_preview_fps: u32,
    pub max_live_streams: usize,
    pub show_device_resolution: bool,
    pub show_hotkey_numbers: bool,
    pub show_last_updated_age: bool,
}

impl Default for SwitcherConfig {
    fn default() -> Self {
        Self {
            capture_mode: SwitcherCaptureMode::RoundRobin,
            dock_position: SwitcherDockPosition::Hidden,
            tile_size: SwitcherTileSize::Medium,
            auto_close_popup_on_select: true,
            pause_while_recording: true,
            round_robin_interval_ms: 2500,
            probe_timeout_ms: 1500,
            warmup_frames: 3,
            max_probe_width: 640,
            live_preview_fps: 5,
            max_live_streams: 4,
            show_device_resolution: true,
            show_hotkey_numbers: true,
            show_last_updated_age: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub video: VideoConfig,
    pub image: ImageConfig,
    pub view: ViewConfig,
    pub audio: AudioConfig,
    pub recording: RecordingConfig,
    pub snapshot: SnapshotConfig,
    pub background: BackgroundConfig,
    pub switcher: SwitcherConfig,
    pub hotkeys: HotkeysConfig,
}

impl AppConfig {
    pub fn validate_and_clamp(&mut self) {
        // [general]
        self.general.ui_scale = clamp_finite(self.general.ui_scale, 0.75, 1.50, 1.0);

        // [video]
        self.video.reconnect_timeout_ms = self.video.reconnect_timeout_ms.clamp(500, 15000);
        self.video.reconnect_interval_ms = self.video.reconnect_interval_ms.clamp(250, 10000);
        if let Some(0) = self.video.preferred_fps_den {
            self.video.preferred_fps_den = Some(1);
        }
        for profile in self.video.device_profiles.values_mut() {
            profile.validate();
        }

        // [image]
        self.image.sw_brightness = clamp_finite(self.image.sw_brightness, -1.0, 1.0, 0.0);
        self.image.sw_contrast = clamp_finite(self.image.sw_contrast, 0.0, 3.0, 1.0);
        self.image.sw_saturation = clamp_finite(self.image.sw_saturation, 0.0, 3.0, 1.0);
        self.image.sw_gamma = clamp_finite(self.image.sw_gamma, 0.2, 4.0, 1.0);

        // [view]
        self.view.custom_aspect_w = clamp_finite(self.view.custom_aspect_w, 0.1, 100.0, 4.0);
        self.view.custom_aspect_h = clamp_finite(self.view.custom_aspect_h, 0.1, 100.0, 3.0);
        self.view.rotation = snap_rotation(self.view.rotation);
        self.view.zoom_min = clamp_finite(self.view.zoom_min, 0.1, 1.0, 0.25);
        self.view.zoom_max = clamp_finite(self.view.zoom_max, 2.0, 32.0, 16.0);
        if self.view.zoom_min > self.view.zoom_max {
            self.view.zoom_min = 0.25;
            self.view.zoom_max = 16.0;
        }
        self.view.zoom_step = clamp_finite(self.view.zoom_step, 1.05, 2.0, 1.15);
        self.view.auto_hide_delay_ms = self.view.auto_hide_delay_ms.clamp(500, 10000);
        self.view.osd_opacity = clamp_finite(self.view.osd_opacity, 0.2, 1.0, 0.75);

        // [audio]
        self.audio.input_gain_db = clamp_finite(self.audio.input_gain_db, -24.0, 24.0, 0.0);
        self.audio.monitor_volume = clamp_finite(self.audio.monitor_volume, 0.0, 2.0, 1.0);
        self.audio.monitor_buffer_ms = self.audio.monitor_buffer_ms.clamp(20, 200);
        self.audio.av_sync_offset_ms = self.audio.av_sync_offset_ms.clamp(-500, 500);
        self.audio.meter_min_db = clamp_finite(self.audio.meter_min_db, -90.0, -36.0, -60.0);
        self.audio.meter_yellow_db = clamp_finite(self.audio.meter_yellow_db, -30.0, -6.0, -12.0);
        self.audio.meter_red_db = clamp_finite(self.audio.meter_red_db, -12.0, -1.0, -3.0);
        self.audio.meter_clip_db = clamp_finite(self.audio.meter_clip_db, -3.0, 0.0, -0.5);
        if self.audio.meter_yellow_db <= self.audio.meter_min_db {
            self.audio.meter_yellow_db = (self.audio.meter_min_db + 6.0).min(-6.0);
        }
        if self.audio.meter_red_db <= self.audio.meter_yellow_db {
            self.audio.meter_red_db = (self.audio.meter_yellow_db + 3.0).min(-1.0);
        }
        if self.audio.meter_clip_db < self.audio.meter_red_db {
            self.audio.meter_clip_db = self.audio.meter_red_db.min(0.0);
        }
        self.audio.meter_peak_hold_ms = self.audio.meter_peak_hold_ms.clamp(0, 3000);
        self.audio.meter_peak_decay_db_s =
            clamp_finite(self.audio.meter_peak_decay_db_s, 5.0, 60.0, 20.0);

        // [recording]
        if self.recording.filename_template.trim().is_empty() {
            self.recording.filename_template = "Capture_{device}_{yyyy-MM-dd_HH-mm-ss}.mp4".into();
        }
        self.recording.video_bitrate_kbps = self.recording.video_bitrate_kbps.clamp(500, 100_000);
        self.recording.video_quality = self.recording.video_quality.clamp(1, 100);
        self.recording.keyframe_interval_secs = self.recording.keyframe_interval_secs.clamp(1, 10);
        if let Some(fps) = self.recording.max_fps {
            self.recording.max_fps = Some(fps.clamp(1, 240));
        }
        self.recording.audio_sample_rate = match self.recording.audio_sample_rate {
            44100 => 44100,
            _ => 48000,
        };
        self.recording.audio_bitrate_kbps =
            snap_aac_bitrate_kbps(self.recording.audio_bitrate_kbps);
        self.recording.audio_channels = if self.recording.audio_channels <= 1 {
            1
        } else {
            2
        };
        self.recording.frame_queue_capacity = self.recording.frame_queue_capacity.clamp(15, 240);
        if let Some(m) = self.recording.max_duration_mins {
            self.recording.max_duration_mins = Some(m.max(1));
        }
        if let Some(mb) = self.recording.max_file_size_mb {
            self.recording.max_file_size_mb = Some(mb.max(1));
        }
        if self.recording.output_dir.as_os_str().is_empty() {
            self.recording.output_dir = default_recordings_dir();
        }

        // [snapshot]
        if self.snapshot.filename_template.trim().is_empty() {
            self.snapshot.filename_template = "Snapshot_{device}_{yyyy-MM-dd_HH-mm-ss}".into();
        }
        self.snapshot.jpeg_quality = self.snapshot.jpeg_quality.clamp(1, 100);
        if self.snapshot.output_dir.as_os_str().is_empty() {
            self.snapshot.output_dir = self.recording.output_dir.clone();
        }

        // [background]
        self.background.directml_device_id = self.background.directml_device_id.clamp(0, 64);
        self.background.rvm_downsample_ratio =
            clamp_finite(self.background.rvm_downsample_ratio, 0.125, 1.0, 0.375);
        self.background.blur_radius = self.background.blur_radius.clamp(3, 45);
        self.background.threshold = clamp_finite(self.background.threshold, 0.0, 1.0, 0.50);
        self.background.softness = clamp_finite(self.background.softness, 0.0, 1.0, 0.12);
        self.background.edge_shift_px = self.background.edge_shift_px.clamp(-8, 8);
        self.background.temporal_smoothing =
            clamp_finite(self.background.temporal_smoothing, 0.0, 0.95, 0.0);
        self.background.chroma_similarity =
            clamp_finite(self.background.chroma_similarity, 0.01, 1.0, 0.22);
        self.background.chroma_smoothness =
            clamp_finite(self.background.chroma_smoothness, 0.0, 1.0, 0.08);
        self.background.chroma_spill_reduction =
            clamp_finite(self.background.chroma_spill_reduction, 0.0, 1.0, 0.50);
        if self
            .background
            .ai_dir
            .as_ref()
            .is_some_and(|p| p.as_os_str().is_empty())
        {
            self.background.ai_dir = None;
        }
        if self
            .background
            .model_filename
            .as_ref()
            .is_some_and(|s| s.trim().is_empty())
        {
            self.background.model_filename = None;
        }
        if self
            .background
            .background_image_path
            .as_ref()
            .is_some_and(|p| p.as_os_str().is_empty())
        {
            self.background.background_image_path = None;
        }

        // [switcher]
        self.switcher.round_robin_interval_ms =
            self.switcher.round_robin_interval_ms.clamp(500, 30000);
        self.switcher.probe_timeout_ms = self.switcher.probe_timeout_ms.clamp(300, 5000);
        self.switcher.warmup_frames = self.switcher.warmup_frames.clamp(1, 10);
        self.switcher.max_probe_width = self.switcher.max_probe_width.clamp(160, 1280);
        self.switcher.live_preview_fps = self.switcher.live_preview_fps.clamp(1, 15);
        self.switcher.max_live_streams = self.switcher.max_live_streams.clamp(1, 8);

        // [hotkeys]
        self.hotkeys.validate_and_normalize();
    }

    pub fn from_toml_str(s: &str) -> Result<Self, ConfigError> {
        let mut cfg: Self = toml::from_str(s)?;
        cfg.validate_and_clamp();
        Ok(cfg)
    }

    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            let mut cfg = Self::default();
            cfg.validate_and_clamp();
            return Ok(cfg);
        }
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&text)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        let text = self.to_toml_string()?;
        fs::write(path, text).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }

    pub fn apply_device_profile(&mut self, device_id: &str) {
        if !self.video.save_per_device_profiles {
            return;
        }
        if let Some(profile) = self.video.device_profiles.get(device_id) {
            self.video.preferred_width = profile.preferred_width;
            self.video.preferred_height = profile.preferred_height;
            self.video.preferred_fps_num = profile.preferred_fps_num;
            self.video.preferred_fps_den = profile.preferred_fps_den;
            self.video.preferred_subtype =
                profile.preferred_subtype.unwrap_or(PreferredSubtype::Auto);
            self.image.crop_top = profile.crop_top;
            self.image.crop_bottom = profile.crop_bottom;
            self.image.crop_left = profile.crop_left;
            self.image.crop_right = profile.crop_right;
            self.view.aspect_ratio = profile.aspect_ratio;
            if profile.custom_aspect_w > 0.0 {
                self.view.custom_aspect_w = profile.custom_aspect_w;
            }
            if profile.custom_aspect_h > 0.0 {
                self.view.custom_aspect_h = profile.custom_aspect_h;
            }
            if let Some(audio_id) = &profile.paired_audio_device_id {
                self.audio.manual_input_device_id = Some(audio_id.clone());
            }
        } else {
            // Reset source-specific preferences when switching to a device with no saved profile
            self.video.preferred_width = None;
            self.video.preferred_height = None;
            self.video.preferred_fps_num = None;
            self.video.preferred_fps_den = None;
            self.video.preferred_subtype = PreferredSubtype::Auto;
            self.image.crop_top = 0;
            self.image.crop_bottom = 0;
            self.image.crop_left = 0;
            self.image.crop_right = 0;
        }
    }

    pub fn capture_device_profile(&mut self, device_id: &str) {
        if !self.video.save_per_device_profiles || device_id.is_empty() {
            return;
        }
        let entry = self
            .video
            .device_profiles
            .entry(device_id.to_string())
            .or_default();
        entry.preferred_width = self.video.preferred_width;
        entry.preferred_height = self.video.preferred_height;
        entry.preferred_fps_num = self.video.preferred_fps_num;
        entry.preferred_fps_den = self.video.preferred_fps_den;
        entry.preferred_subtype = Some(self.video.preferred_subtype);
        entry.crop_top = self.image.crop_top;
        entry.crop_bottom = self.image.crop_bottom;
        entry.crop_left = self.image.crop_left;
        entry.crop_right = self.image.crop_right;
        entry.aspect_ratio = self.view.aspect_ratio;
        entry.custom_aspect_w = self.view.custom_aspect_w;
        entry.custom_aspect_h = self.view.custom_aspect_h;
        if self.audio.input_mode == AudioInputMode::Manual {
            entry.paired_audio_device_id = self.audio.manual_input_device_id.clone();
        }
    }
}

fn clamp_finite(val: f32, min: f32, max: f32, default: f32) -> f32 {
    if val.is_finite() {
        val.clamp(min, max)
    } else {
        default
    }
}

fn snap_rotation(deg: u16) -> u16 {
    let norm = deg % 360;
    match norm {
        0..=44 | 315..=359 => 0,
        45..=134 => 90,
        135..=224 => 180,
        _ => 270,
    }
}

pub fn snap_aac_bitrate_kbps(kbps: u32) -> u32 {
    const VALID: [u32; 4] = [96, 128, 160, 192];
    *VALID
        .iter()
        .min_by_key(|&&v| v.abs_diff(kbps))
        .unwrap_or(&192)
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

pub fn is_dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".captureinput_write_test.tmp");
    match fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn appdata_config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("CaptureInput");
    }
    PathBuf::from(".")
}

pub fn resolve_config_path(explicit_override: Option<&Path>, portable: bool) -> PathBuf {
    if let Some(p) = explicit_override {
        return p.to_path_buf();
    }
    if portable {
        if let Some(dir) = exe_dir() {
            let candidate = dir.join(CONFIG_FILENAME);
            if candidate.exists() {
                if fs::OpenOptions::new().write(true).open(&candidate).is_ok() {
                    return candidate;
                }
            } else if is_dir_writable(&dir) {
                return candidate;
            }
        }
    }
    appdata_config_dir().join(CONFIG_FILENAME)
}

pub fn default_recordings_dir() -> PathBuf {
    if let Some(dir) = exe_dir() {
        let rec = dir.join("Recordings");
        if is_dir_writable(&dir) {
            return rec;
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile).join("Videos").join("CaptureInput");
    }
    PathBuf::from("Recordings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_roundtrip_preserves_defaults_and_profiles() {
        let mut cfg = AppConfig::default();
        cfg.general.language = Language::Es;
        cfg.view.aspect_ratio = AspectRatioOverride::Ratio4x3;
        cfg.recording.audio_bitrate_kbps = 160;
        cfg.video.device_profiles.insert(
            "usb#vid_1234".into(),
            DeviceProfile {
                preferred_width: Some(1920),
                preferred_height: Some(1080),
                preferred_fps_num: Some(60),
                preferred_fps_den: Some(1),
                preferred_subtype: Some(PreferredSubtype::Nv12),
                paired_audio_device_id: Some("audio-endpoint-1".into()),
                crop_top: 8,
                aspect_ratio: AspectRatioOverride::Ratio16x9,
                custom_aspect_w: 16.0,
                custom_aspect_h: 9.0,
                ..Default::default()
            },
        );
        cfg.validate_and_clamp();

        let serialized = cfg.to_toml_string().expect("serialize");
        let parsed = AppConfig::from_toml_str(&serialized).expect("deserialize");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn clamping_enforces_safe_ranges_and_aac_constraints() {
        let mut cfg = AppConfig::default();
        cfg.general.ui_scale = 5.0;
        cfg.image.sw_brightness = -99.0;
        cfg.image.sw_gamma = 0.01;
        cfg.view.rotation = 95;
        cfg.view.zoom_min = 0.01;
        cfg.view.zoom_max = 99.0;
        cfg.audio.input_gain_db = 80.0;
        cfg.audio.monitor_buffer_ms = 5;
        cfg.recording.audio_sample_rate = 96000;
        cfg.recording.audio_bitrate_kbps = 320;
        cfg.recording.audio_channels = 8;
        cfg.snapshot.jpeg_quality = 0;

        cfg.validate_and_clamp();

        assert_eq!(cfg.general.ui_scale, 1.5);
        assert_eq!(cfg.image.sw_brightness, -1.0);
        assert_eq!(cfg.image.sw_gamma, 0.2);
        assert_eq!(cfg.view.rotation, 90);
        assert_eq!(cfg.view.zoom_min, 0.1);
        assert_eq!(cfg.view.zoom_max, 32.0);
        assert_eq!(cfg.audio.input_gain_db, 24.0);
        assert_eq!(cfg.audio.monitor_buffer_ms, 20);
        assert_eq!(cfg.recording.audio_sample_rate, 48000);
        assert_eq!(cfg.recording.audio_bitrate_kbps, 192);
        assert_eq!(cfg.recording.audio_channels, 2);
        assert_eq!(cfg.snapshot.jpeg_quality, 1);
    }

    #[test]
    fn per_device_profile_capture_and_apply() {
        let mut cfg = AppConfig::default();
        cfg.video.preferred_width = Some(720);
        cfg.video.preferred_height = Some(480);
        cfg.image.crop_left = 12;
        cfg.view.aspect_ratio = AspectRatioOverride::Ratio4x3;
        cfg.capture_device_profile("dev-a");

        // Change active settings
        cfg.video.preferred_width = Some(1920);
        cfg.image.crop_left = 0;
        cfg.view.aspect_ratio = AspectRatioOverride::Auto;

        // Reapply dev-a
        cfg.apply_device_profile("dev-a");
        assert_eq!(cfg.video.preferred_width, Some(720));
        assert_eq!(cfg.video.preferred_height, Some(480));
        assert_eq!(cfg.image.crop_left, 12);
        assert_eq!(cfg.view.aspect_ratio, AspectRatioOverride::Ratio4x3);
    }

    #[test]
    fn background_toml_roundtrip_legacy_compat_and_clamping() {
        // Legacy TOML without [background] section must parse cleanly with defaults
        let legacy_toml = r#"
[general]
language = "es"
ui_scale = 1.25
"#;
        let parsed_legacy = AppConfig::from_toml_str(legacy_toml).expect("parse legacy TOML");
        assert_eq!(parsed_legacy.general.language, Language::Es);
        assert_eq!(parsed_legacy.background, BackgroundConfig::default());
        assert_eq!(parsed_legacy.hotkeys.toggle_background_mask, "Ctrl+B");

        // Roundtrip custom background settings + clamping
        let mut cfg = AppConfig::default();
        cfg.background.enabled = true;
        cfg.background.engine = BackgroundEngine::DirectMl;
        cfg.background.directml_device_id = 1;
        cfg.background.output_mode = BackgroundOutputMode::DualMaskMp4;
        cfg.background.preview_mode = BackgroundPreviewMode::MaskOverlay;
        cfg.background.solid_color_rgb = [255, 0, 255];
        cfg.background.rvm_downsample_ratio = 5.0; // out of range -> clamp to 1.0
        cfg.background.blur_radius = 999; // out of range -> clamp to 45
        cfg.background.edge_shift_px = -20; // out of range -> clamp to -8
        cfg.background.temporal_smoothing = 0.99; // -> clamp to 0.95
        cfg.background.threshold = f32::NAN; // -> reset to 0.50
        cfg.background.chroma_similarity = 0.0; // -> clamp to 0.01
        cfg.validate_and_clamp();

        assert_eq!(cfg.background.rvm_downsample_ratio, 1.0);
        assert_eq!(cfg.background.blur_radius, 45);
        assert_eq!(cfg.background.edge_shift_px, -8);
        assert_eq!(cfg.background.temporal_smoothing, 0.95);
        assert_eq!(cfg.background.threshold, 0.50);
        assert_eq!(cfg.background.chroma_similarity, 0.01);

        let toml_str = cfg.to_toml_string().expect("serialize");
        let reparsed = AppConfig::from_toml_str(&toml_str).expect("reparse");
        assert_eq!(cfg, reparsed);
    }

    #[test]
    fn switcher_toml_roundtrip_legacy_compat_and_clamping() {
        let legacy_toml = r#"
[general]
language = "en"
"#;
        let parsed_legacy = AppConfig::from_toml_str(legacy_toml).expect("parse legacy TOML");
        assert_eq!(parsed_legacy.switcher, SwitcherConfig::default());
        assert_eq!(parsed_legacy.hotkeys.toggle_switcher, "Ctrl+Space");
        assert_eq!(parsed_legacy.hotkeys.toggle_switcher_dock, "Ctrl+Shift+S");

        let mut cfg = AppConfig::default();
        cfg.switcher.capture_mode = SwitcherCaptureMode::Live;
        cfg.switcher.dock_position = SwitcherDockPosition::Bottom;
        cfg.switcher.tile_size = SwitcherTileSize::Large;
        cfg.switcher.auto_close_popup_on_select = false;
        cfg.switcher.pause_while_recording = false;
        cfg.switcher.round_robin_interval_ms = 10;
        cfg.switcher.probe_timeout_ms = 99999;
        cfg.switcher.warmup_frames = 0;
        cfg.switcher.max_probe_width = 9999;
        cfg.switcher.live_preview_fps = 60;
        cfg.switcher.max_live_streams = 99;
        cfg.validate_and_clamp();

        assert_eq!(cfg.switcher.round_robin_interval_ms, 500);
        assert_eq!(cfg.switcher.probe_timeout_ms, 5000);
        assert_eq!(cfg.switcher.warmup_frames, 1);
        assert_eq!(cfg.switcher.max_probe_width, 1280);
        assert_eq!(cfg.switcher.live_preview_fps, 15);
        assert_eq!(cfg.switcher.max_live_streams, 8);

        let serialized = cfg.to_toml_string().expect("serialize");
        let reparsed = AppConfig::from_toml_str(&serialized).expect("reparse");
        assert_eq!(cfg, reparsed);
    }
}
