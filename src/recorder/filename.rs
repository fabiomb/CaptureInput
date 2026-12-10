use chrono::{DateTime, Local};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct FilenameContext<'a> {
    pub device_name: &'a str,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub now: Option<DateTime<Local>>,
}

impl<'a> FilenameContext<'a> {
    pub fn with_device(device_name: &'a str) -> Self {
        Self {
            device_name,
            width: 0,
            height: 0,
            fps: 0.0,
            now: None,
        }
    }
}

pub fn sanitize_windows_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches(|c: char| c == ' ' || c == '.');
    let mut clean = if trimmed.is_empty() {
        "capture".to_string()
    } else {
        trimmed.to_string()
    };

    // Guard Windows reserved device names (case-insensitive, stem before '.')
    let stem = clean.split('.').next().unwrap_or(&clean);
    if is_windows_reserved_name(stem) {
        clean.insert(0, '_');
    }
    clean
}

fn is_windows_reserved_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn expand_filename_template(
    template: &str,
    ctx: &FilenameContext<'_>,
    default_ext: &str,
) -> String {
    let now = ctx.now.unwrap_or_else(Local::now);
    let safe_device = sanitize_windows_component(if ctx.device_name.trim().is_empty() {
        "Device"
    } else {
        ctx.device_name
    });

    let ts_full = now.format("%Y-%m-%d_%H-%M-%S").to_string();
    let yyyy = now.format("%Y").to_string();
    let mm = now.format("%m").to_string();
    let dd = now.format("%d").to_string();
    let hh = now.format("%H").to_string();
    let min = now.format("%M").to_string();
    let ss = now.format("%S").to_string();
    let fps_str = if ctx.fps > 0.0 {
        format!("{}", ctx.fps.round() as u32)
    } else {
        "0".to_string()
    };

    let mut expanded = template
        .replace("{device}", &safe_device)
        .replace("{yyyy-MM-dd_HH-mm-ss}", &ts_full)
        .replace("{yyyy}", &yyyy)
        .replace("{MM}", &mm)
        .replace("{dd}", &dd)
        .replace("{HH}", &hh)
        .replace("{mm}", &min)
        .replace("{ss}", &ss)
        .replace("{width}", &ctx.width.to_string())
        .replace("{height}", &ctx.height.to_string())
        .replace("{fps}", &fps_str);

    expanded = sanitize_windows_component(&expanded);

    let ext_clean = default_ext.trim_start_matches('.');
    if !ext_clean.is_empty() {
        let lower = expanded.to_ascii_lowercase();
        let expected_suffix = format!(".{}", ext_clean.to_ascii_lowercase());
        if !lower.ends_with(&expected_suffix) {
            expanded.push('.');
            expanded.push_str(ext_clean);
        }
    }

    expanded
}

pub fn resolve_unique_output_path(
    output_dir: &Path,
    template: &str,
    ctx: &FilenameContext<'_>,
    default_ext: &str,
) -> PathBuf {
    let filename = expand_filename_template(template, ctx, default_ext);
    let candidate = output_dir.join(&filename);
    if !candidate.exists() {
        return candidate;
    }

    let p = Path::new(&filename);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Capture");
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or(default_ext.trim_start_matches('.'));

    for idx in 1..10000u32 {
        let numbered = if ext.is_empty() {
            format!("{stem}_{idx:03}")
        } else {
            format!("{stem}_{idx:03}.{ext}")
        };
        let next = output_dir.join(numbered);
        if !next.exists() {
            return next;
        }
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn sanitizes_windows_illegal_and_reserved_names() {
        assert_eq!(
            sanitize_windows_component("USB:Capture<1>/Pro*? "),
            "USB_Capture_1__Pro__"
        );
        assert_eq!(sanitize_windows_component("CON"), "_CON");
        assert_eq!(sanitize_windows_component("com3.txt"), "_com3.txt");
        assert_eq!(sanitize_windows_component("...   "), "capture");
    }

    #[test]
    fn expands_template_and_appends_extension() {
        let dt = Local
            .with_ymd_and_hms(2026, 12, 9, 20, 30, 45)
            .single()
            .unwrap();
        let ctx = FilenameContext {
            device_name: "USB3: HDMI Capture",
            width: 1920,
            height: 1080,
            fps: 60.0,
            now: Some(dt),
        };
        let name = expand_filename_template(
            "Capture_{device}_{yyyy-MM-dd_HH-mm-ss}_{width}x{height}",
            &ctx,
            "mp4",
        );
        assert_eq!(
            name,
            "Capture_USB3_ HDMI Capture_2026-12-09_20-30-45_1920x1080.mp4"
        );
    }

    #[test]
    fn unique_output_path_avoids_existing_collision() {
        let dir = std::env::temp_dir().join(format!("captureinput_fn_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let dt = Local
            .with_ymd_and_hms(2026, 12, 9, 10, 0, 0)
            .single()
            .unwrap();
        let ctx = FilenameContext {
            device_name: "Cam",
            width: 1280,
            height: 720,
            fps: 30.0,
            now: Some(dt),
        };

        let first = resolve_unique_output_path(&dir, "Snap_{device}", &ctx, "png");
        assert_eq!(first.file_name().unwrap(), "Snap_Cam.png");
        std::fs::write(&first, b"x").unwrap();

        let second = resolve_unique_output_path(&dir, "Snap_{device}", &ctx, "png");
        assert_eq!(second.file_name().unwrap(), "Snap_Cam_001.png");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
