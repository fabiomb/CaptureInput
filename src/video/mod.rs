pub mod convert;
pub mod mf_capture;
pub mod mf_controls;
pub mod mf_enum;
pub mod mock;
pub mod switcher;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Nv12,
    Yuy2,
    Bgra,
    Rgba,
}

impl PixelFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nv12 => "NV12",
            Self::Yuy2 => "YUY2",
            Self::Bgra => "BGRA",
            Self::Rgba => "RGBA",
        }
    }

    pub fn shader_id(self) -> u32 {
        match self {
            Self::Nv12 => 0,
            Self::Yuy2 => 1,
            Self::Bgra => 2,
            Self::Rgba => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub format: PixelFormat,
    pub timestamp_hns: i64,
    pub captured_at: Instant,
    pub interlaced: bool,
    pub sequence: u64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoMode {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub subtype: String,
    pub interlaced: bool,
}

impl VideoMode {
    pub fn fps(&self) -> f32 {
        if self.fps_den == 0 {
            0.0
        } else {
            self.fps_num as f32 / self.fps_den as f32
        }
    }

    pub fn label(&self) -> String {
        let i_flag = if self.interlaced { "i" } else { "" };
        format!(
            "{}x{}{} @ {:.2} fps ({})",
            self.width,
            self.height,
            i_flag,
            self.fps(),
            self.subtype
        )
    }
}

#[derive(Debug, Clone)]
pub struct VideoDeviceInfo {
    pub id: String,
    pub name: String,
    pub container_id: Option<String>,
    pub is_mock: bool,
    pub modes: Vec<VideoMode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CaptureStatus {
    #[default]
    Stopped,
    Running,
    SignalLost,
    Reconnecting,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HardwareControlKind {
    ProcAmp(ProcAmpProperty),
    Camera(CameraControlProperty),
}

impl HardwareControlKind {
    pub fn key_name(self) -> &'static str {
        match self {
            Self::ProcAmp(p) => p.key_name(),
            Self::Camera(c) => c.key_name(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcAmpProperty {
    Brightness,
    Contrast,
    Hue,
    Saturation,
    Sharpness,
    Gamma,
    ColorEnable,
    WhiteBalance,
    BacklightCompensation,
    Gain,
}

impl ProcAmpProperty {
    pub const ALL: &'static [Self] = &[
        Self::Brightness,
        Self::Contrast,
        Self::Hue,
        Self::Saturation,
        Self::Sharpness,
        Self::Gamma,
        Self::ColorEnable,
        Self::WhiteBalance,
        Self::BacklightCompensation,
        Self::Gain,
    ];

    pub fn key_name(self) -> &'static str {
        match self {
            Self::Brightness => "brightness",
            Self::Contrast => "contrast",
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Sharpness => "sharpness",
            Self::Gamma => "gamma",
            Self::ColorEnable => "color_enable",
            Self::WhiteBalance => "white_balance",
            Self::BacklightCompensation => "backlight_comp",
            Self::Gain => "gain",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Brightness => "Brightness",
            Self::Contrast => "Contrast",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Sharpness => "Sharpness",
            Self::Gamma => "Gamma",
            Self::ColorEnable => "Color Enable",
            Self::WhiteBalance => "White Balance",
            Self::BacklightCompensation => "Backlight Comp",
            Self::Gain => "Gain",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CameraControlProperty {
    Pan,
    Tilt,
    Roll,
    Zoom,
    Exposure,
    Iris,
    Focus,
}

impl CameraControlProperty {
    pub const ALL: &'static [Self] = &[
        Self::Exposure,
        Self::Focus,
        Self::Zoom,
        Self::Pan,
        Self::Tilt,
        Self::Roll,
        Self::Iris,
    ];

    pub fn key_name(self) -> &'static str {
        match self {
            Self::Pan => "pan",
            Self::Tilt => "tilt",
            Self::Roll => "roll",
            Self::Zoom => "zoom",
            Self::Exposure => "exposure",
            Self::Iris => "iris",
            Self::Focus => "focus",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pan => "Pan",
            Self::Tilt => "Tilt",
            Self::Roll => "Roll",
            Self::Zoom => "Zoom",
            Self::Exposure => "Exposure",
            Self::Iris => "Iris",
            Self::Focus => "Focus",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HardwareControlState {
    pub kind: HardwareControlKind,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub default: i32,
    pub value: i32,
    pub auto: bool,
    pub supports_auto: bool,
    pub supports_manual: bool,
    pub user_modified: bool,
}

#[derive(Debug, Default)]
pub struct LatestFrameSlot {
    inner: Mutex<Option<Arc<VideoFrame>>>,
    sequence: AtomicU64,
}

impl LatestFrameSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn store(&self, frame: Arc<VideoFrame>) {
        self.sequence.store(frame.sequence, Ordering::Release);
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(frame);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }

    pub fn load(&self) -> Option<Arc<VideoFrame>> {
        self.inner.lock().ok().and_then(|g| g.clone())
    }

    pub fn sequence(&self) -> u64 {
        self.sequence.load(Ordering::Acquire)
    }
}
