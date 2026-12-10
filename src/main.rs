#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(clippy::collapsible_if)]

use capture_input::app::CaptureInputApp;
use capture_input::audio::meter::MeterSettings;
use capture_input::audio::wasapi_enum::{enumerate_capture_devices, enumerate_render_devices};
use capture_input::config::{AppConfig, exe_dir, resolve_config_path};
use capture_input::hotplug::UsbHotplugWatcher;
use capture_input::render::viewport::{
    CropPixels, ViewportCamera, ViewportParams, ViewportRect, compute_layout,
};
use capture_input::video::mf_enum::enumerate_video_devices;
use capture_input::win_com::MfSessionGuard;
use eframe::egui;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::ExitCode;

struct CliOptions {
    demo: bool,
    config_override: Option<PathBuf>,
    log_to_file: bool,
    smoke_test: bool,
    show_version: bool,
}

fn parse_cli() -> CliOptions {
    let mut opts = CliOptions {
        demo: false,
        config_override: None,
        log_to_file: false,
        smoke_test: false,
        show_version: false,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => opts.demo = true,
            "--log" => opts.log_to_file = true,
            "--smoke-test" => opts.smoke_test = true,
            "--version" | "-V" => opts.show_version = true,
            "--config" => {
                if let Some(val) = args.next() {
                    opts.config_override = Some(PathBuf::from(val));
                }
            }
            _ => {}
        }
    }
    opts
}

fn init_logging(enable_file_log: bool) {
    if enable_file_log {
        if let Some(dir) = exe_dir() {
            let log_path = dir.join("CaptureInput.log");
            if let Ok(file) = OpenOptions::new().create(true).append(true).open(log_path) {
                let _ = tracing_subscriber::fmt()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(file))
                    .try_init();
                return;
            }
        }
    }
    let _ = tracing_subscriber::fmt().try_init();
}

fn run_smoke_test(cfg: &AppConfig, config_path: &std::path::Path) -> Result<(), String> {
    let _mf = MfSessionGuard::startup().map_err(|e| format!("MFStartup failed: {e}"))?;
    let video = enumerate_video_devices();
    let audio_in = enumerate_capture_devices();
    let audio_out = enumerate_render_devices();
    let _watcher =
        UsbHotplugWatcher::start().ok_or_else(|| "CM_Register_Notification failed".to_string())?;

    // Verify core viewport & meter structures compile and evaluate cleanly
    let params = ViewportParams {
        source_width: 1920,
        source_height: 1080,
        crop: CropPixels::default(),
        rotation_deg: cfg.view.rotation,
        scale_mode: cfg.view.scale_mode,
        aspect_override: cfg.view.aspect_ratio,
        custom_aspect_w: cfg.view.custom_aspect_w,
        custom_aspect_h: cfg.view.custom_aspect_h,
        viewport: ViewportRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 720.0,
        },
        zoom_min: cfg.view.zoom_min,
        zoom_max: cfg.view.zoom_max,
        clamp_pan: cfg.view.clamp_pan,
    };
    let mut cam = ViewportCamera::default();
    let layout = compute_layout(&params, &mut cam);
    let _ms = MeterSettings::default();

    println!(
        "CaptureInput smoke-test OK: config={}, video={}, audio_in={}, audio_out={}, drawn={}x{}",
        config_path.display(),
        video.len(),
        audio_in.len(),
        audio_out.len(),
        layout.drawn_rect.w as u32,
        layout.drawn_rect.h as u32
    );
    Ok(())
}

fn main() -> ExitCode {
    let cli = parse_cli();
    if cli.show_version {
        println!("CaptureInput {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let initial_path = resolve_config_path(cli.config_override.as_deref(), true);
    let mut cfg = AppConfig::load_or_default(&initial_path).unwrap_or_default();
    let config_path = if cli.config_override.is_some() {
        initial_path
    } else {
        resolve_config_path(None, cfg.general.portable_config)
    };
    cfg.validate_and_clamp();

    init_logging(cli.log_to_file || cfg.general.enable_file_log);

    if cli.smoke_test {
        return match run_smoke_test(&cfg, &config_path) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Smoke test failed: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("CaptureInput")
        .with_min_inner_size([640.0, 400.0]);

    if cfg.general.remember_window_geometry {
        if let Some([w, h]) = cfg.general.window_size {
            viewport = viewport.with_inner_size([w.max(640.0), h.max(400.0)]);
        } else {
            viewport = viewport.with_inner_size([1280.0, 780.0]);
        }
        if let Some([x, y]) = cfg.general.window_pos {
            viewport = viewport.with_position([x, y]);
        }
        if cfg.general.window_maximized {
            viewport = viewport.with_maximized(true);
        }
    } else {
        viewport = viewport.with_inner_size([1280.0, 780.0]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    let demo = cli.demo;
    let res = eframe::run_native(
        "CaptureInput",
        native_options,
        Box::new(move |cc| Ok(Box::new(CaptureInputApp::new(cc, cfg, config_path, demo)))),
    );

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("eframe error: {e}");
            ExitCode::FAILURE
        }
    }
}
