pub mod chroma_key;
pub mod composite;
pub mod mock;
pub mod ort_backend;
pub mod probe;
pub mod refine;
pub mod worker;

use crate::config::BackgroundConfig;
use crate::video::VideoFrame;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AlphaMask {
    pub width: u32,
    pub height: u32,
    /// Row-major `R8` alpha values (`0` = background, `255` = foreground person).
    pub data: Vec<u8>,
    pub frame_sequence: u64,
    pub inference_ms: f32,
    pub provider_label: String,
}

impl AlphaMask {
    pub fn empty(width: u32, height: u32, sequence: u64, provider: impl Into<String>) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            data: vec![255; len],
            frame_sequence: sequence,
            inference_ms: 0.0,
            provider_label: provider.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub path: PathBuf,
}

impl BackgroundImage {
    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let dyn_img = image::open(path)
            .map_err(|e| format!("Failed to open image '{}': {e}", path.display()))?;
        let rgba_img = dyn_img.to_rgba8();
        let (width, height) = rgba_img.dimensions();
        if width == 0 || height == 0 {
            return Err(format!("Image '{}' has zero dimensions", path.display()));
        }
        Ok(Self {
            width,
            height,
            rgba: rgba_img.into_raw(),
            path: path.to_path_buf(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    Rvm,
    MediaPipe,
    GenericSingleInput,
}

impl ModelKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Rvm => "[RVM]",
            Self::MediaPipe => "[MediaPipe]",
            Self::GenericSingleInput => "[ONNX]",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveredModel {
    pub filename: String,
    pub path: PathBuf,
    pub kind: ModelKind,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct GpuAdapterInfo {
    pub device_id: i32,
    pub name: String,
    pub dedicated_vram_mb: u64,
    pub is_software: bool,
}

impl GpuAdapterInfo {
    pub fn label(&self) -> String {
        format!(
            "GPU {}: {} ({} MB)",
            self.device_id, self.name, self.dedicated_vram_mb
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AiPackStatus {
    #[default]
    NotInstalled,
    ReadyDirectMl,
    ReadyCpuFallback,
    Error(String),
}

#[derive(Debug, Clone, Default)]
pub struct BackgroundCapabilities {
    pub ai_dir: PathBuf,
    pub ort_dll_path: Option<PathBuf>,
    pub directml_dll_path: Option<PathBuf>,
    pub models: Vec<DiscoveredModel>,
    pub gpu_adapters: Vec<GpuAdapterInfo>,
    pub status: AiPackStatus,
    pub status_detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct BackgroundEngineState {
    pub active: bool,
    pub active_label: String,
    pub last_inference_ms: f32,
    pub using_gpu: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BenchmarkResult {
    pub model_filename: String,
    pub provider: String,
    pub gpu_name: Option<String>,
    pub frames: usize,
    pub avg_ms: f32,
    pub theoretical_fps: f32,
}

pub trait SegmentationBackend: Send + Sync {
    fn name(&self) -> &str;

    fn uses_gpu(&self) -> bool {
        false
    }

    fn reset_state(&mut self) {}

    fn segment(&mut self, frame: &VideoFrame, cfg: &BackgroundConfig) -> Result<AlphaMask, String>;
}
