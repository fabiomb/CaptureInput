use crate::config::{AppConfig, BackgroundConfig};
use crate::segmentation::{
    AiPackStatus, BackgroundCapabilities, DiscoveredModel, GpuAdapterInfo, ModelKind,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1, IDXGIFactory1,
};

pub fn enumerate_dxgi_adapters() -> Vec<GpuAdapterInfo> {
    let mut adapters = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return adapters;
    };

    let mut idx = 0u32;
    loop {
        let adapter: IDXGIAdapter1 = match unsafe { factory.EnumAdapters1(idx) } {
            Ok(a) => a,
            Err(_) => break,
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end])
                .trim()
                .to_string();
            let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
            let is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
            adapters.push(GpuAdapterInfo {
                device_id: idx as i32,
                name,
                dedicated_vram_mb: vram_mb,
                is_software,
            });
        }
        idx += 1;
    }
    adapters
}

pub fn default_ai_dir() -> PathBuf {
    if let Some(exe_d) = crate::config::exe_dir() {
        return exe_d.join("ai");
    }
    PathBuf::from("ai")
}

/// Resolves the `ai/` directory and `onnxruntime.dll` / `DirectML.dll` following the documented search order:
/// 1. `cfg.ai_dir` (if configured)
/// 2. `<exe_dir>\ai\onnxruntime.dll`
/// 3. `<exe_dir>\onnxruntime.dll`
/// 4. `%APPDATA%\CaptureInput\ai\onnxruntime.dll`
pub fn resolve_ai_paths(cfg: &BackgroundConfig) -> (PathBuf, Option<PathBuf>, Option<PathBuf>) {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(ref custom) = cfg.ai_dir {
        if !custom.as_os_str().is_empty() {
            candidate_dirs.push(custom.clone());
        }
    } else {
        if let Some(exe_d) = crate::config::exe_dir() {
            candidate_dirs.push(exe_d.join("ai"));
            candidate_dirs.push(exe_d);
        }
        candidate_dirs.push(crate::config::appdata_config_dir().join("ai"));
        candidate_dirs.push(PathBuf::from("ai"));
    }

    let preferred_dir = candidate_dirs
        .first()
        .cloned()
        .unwrap_or_else(default_ai_dir);

    for dir in &candidate_dirs {
        let ort = dir.join("onnxruntime.dll");
        if ort.is_file() {
            let dml = dir.join("DirectML.dll");
            let dml_opt = if dml.is_file() { Some(dml) } else { None };
            return (dir.clone(), Some(ort), dml_opt);
        }
    }

    // If none had onnxruntime.dll, return the first existing directory (or default)
    let active_dir = candidate_dirs
        .into_iter()
        .find(|d| d.is_dir())
        .unwrap_or(preferred_dir);

    (active_dir, None, None)
}

pub fn classify_model_filename(filename: &str) -> ModelKind {
    let lower = filename.to_ascii_lowercase();
    if lower.contains("rvm") || lower.contains("robustvideomatting") {
        ModelKind::Rvm
    } else if lower.contains("selfie") || lower.contains("mediapipe") {
        ModelKind::MediaPipe
    } else {
        ModelKind::GenericSingleInput
    }
}

pub fn scan_models_in_dir(ai_dir: &Path) -> Vec<DiscoveredModel> {
    let mut seen = BTreeSet::new();
    let mut models = Vec::new();
    let search_dirs = [ai_dir.join("models"), ai_dir.to_path_buf()];

    for dir in search_dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_onnx = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("onnx"));
            if !is_onnx {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let key = fname.to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let kind = classify_model_filename(fname);
            models.push(DiscoveredModel {
                filename: fname.to_string(),
                path,
                kind,
                size_bytes,
            });
        }
    }

    // Prefer RVM first, then MediaPipe, then Generic, sorted alphabetically within each group
    models.sort_by_key(|m| {
        let rank = match m.kind {
            ModelKind::Rvm => 0u8,
            ModelKind::MediaPipe => 1,
            ModelKind::GenericSingleInput => 2,
        };
        (rank, m.filename.to_ascii_lowercase())
    });

    models
}

pub fn select_best_model<'a>(
    models: &'a [DiscoveredModel],
    configured: Option<&str>,
    has_gpu: bool,
) -> Option<&'a DiscoveredModel> {
    if let Some(name) = configured {
        if let Some(found) = models
            .iter()
            .find(|m| m.filename.eq_ignore_ascii_case(name))
        {
            return Some(found);
        }
    }
    if has_gpu {
        if let Some(rvm) = models.iter().find(|m| m.kind == ModelKind::Rvm) {
            return Some(rvm);
        }
    } else if let Some(mp) = models.iter().find(|m| m.kind == ModelKind::MediaPipe) {
        return Some(mp);
    }
    models.first()
}

/// Probes AI Pack availability (`onnxruntime.dll`, `*.onnx` models) and DXGI GPU adapters
/// without initializing or loading `onnxruntime.dll`.
pub fn probe_capabilities(cfg: &BackgroundConfig) -> BackgroundCapabilities {
    let gpu_adapters = enumerate_dxgi_adapters();
    let (ai_dir, ort_dll_path, directml_dll_path) = resolve_ai_paths(cfg);
    let models = scan_models_in_dir(&ai_dir);

    let has_hw_gpu = gpu_adapters.iter().any(|a| !a.is_software);

    let (status, status_detail) = if ort_dll_path.is_none() {
        (
            AiPackStatus::NotInstalled,
            format!("onnxruntime.dll not found in {}", ai_dir.display()),
        )
    } else if models.is_empty() {
        (
            AiPackStatus::Error(format!(
                "No .onnx models found in {}",
                ai_dir.join("models").display()
            )),
            format!(
                "onnxruntime.dll found, but no .onnx models in {}",
                ai_dir.join("models").display()
            ),
        )
    } else if has_hw_gpu {
        let gpu_name = gpu_adapters
            .iter()
            .find(|a| a.device_id == cfg.directml_device_id && !a.is_software)
            .or_else(|| gpu_adapters.iter().find(|a| !a.is_software))
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "DirectML GPU".to_string());
        (
            AiPackStatus::ReadyDirectMl,
            format!("DirectML ({gpu_name}) · {} model(s)", models.len()),
        )
    } else {
        (
            AiPackStatus::ReadyCpuFallback,
            format!("CPU Fallback · {} model(s)", models.len()),
        )
    };

    BackgroundCapabilities {
        ai_dir,
        ort_dll_path,
        directml_dll_path,
        models,
        gpu_adapters,
        status,
        status_detail,
    }
}

pub fn probe_for_app(cfg: &AppConfig) -> BackgroundCapabilities {
    probe_capabilities(&cfg.background)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_reports_not_installed_cleanly_when_onnxruntime_is_missing() {
        let empty_dir = std::env::temp_dir().join(format!(
            "captureinput_ai_probe_missing_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&empty_dir);
        fs::create_dir_all(&empty_dir).unwrap();

        let cfg = BackgroundConfig {
            ai_dir: Some(empty_dir.clone()),
            ..Default::default()
        };
        let caps = probe_capabilities(&cfg);
        assert_eq!(caps.status, AiPackStatus::NotInstalled);
        assert!(caps.ort_dll_path.is_none());
        assert!(caps.models.is_empty());

        let _ = fs::remove_dir_all(&empty_dir);
    }
}
