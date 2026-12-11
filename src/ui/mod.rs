pub mod i18n;
pub mod icons;
pub mod settings_panel;
pub mod statusbar;
pub mod switcher;
pub mod toolbar;
pub mod vu_meter;

use crate::video::{HardwareControlKind, VideoMode};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Source,
    CameraImage,
    View,
    Audio,
    Recording,
    Background,
    General,
    About,
}

#[derive(Debug, Clone, Default)]
pub struct UiActions {
    pub refresh_devices: bool,
    pub select_video_device: Option<Option<String>>,
    pub select_video_mode: Option<VideoMode>,
    pub restart_video_source: bool,
    pub restart_audio_source: bool,
    pub restart_audio_monitor: bool,
    pub toggle_monitor: bool,
    pub toggle_monitor_mute: bool,
    pub toggle_recording: bool,
    pub take_snapshot: bool,
    pub toggle_fullscreen: bool,
    pub toggle_always_on_top: bool,
    pub toggle_clean_ui: bool,
    pub toggle_settings: bool,
    pub toggle_background_mask: bool,
    pub toggle_switcher_popup: bool,
    pub toggle_switcher_dock: bool,
    pub refresh_switcher_previews: bool,
    pub refresh_background_caps: bool,
    pub open_ai_folder: bool,
    pub open_url: Option<String>,
    pub run_background_benchmark: bool,
    pub reload_background_worker: bool,
    pub reload_background_image: bool,
    pub zoom_in: bool,
    pub zoom_out: bool,
    pub zoom_reset: bool,
    pub clear_clip: bool,
    pub set_hw_control: Option<(HardwareControlKind, i32, bool)>,
    pub reset_hw_controls: bool,
    pub save_config_now: bool,
    pub import_config_path: Option<PathBuf>,
    pub export_config_path: Option<PathBuf>,
    pub factory_reset: bool,
}
