use crate::audio::AudioDeviceInfo;
use crate::config::hotkeys::{HotkeyCombo, HotkeyKey};
use crate::config::{
    AppConfig, AspectRatioOverride, AudioConfig, AudioInputMode, BackgroundConfig,
    BackgroundEngine, BackgroundOutputMode, BackgroundPreviewMode, ColorRange, ColorSpace,
    DeinterlaceMode, DoubleClickAction, EncoderMode, GeneralConfig, H264Profile, ImageConfig,
    Language, MaskSyncMode, MeterPlacement, OsdPosition, PreferredSubtype, RateControl,
    RecordingConfig, ScaleFilter, ScaleMode, SnapshotConfig, SnapshotFormat,
    SourceChangeRecordingAction, SwitcherCaptureMode, SwitcherConfig, SwitcherDockPosition,
    SwitcherTileSize, ThemeMode, VideoCodec, VideoConfig, ViewConfig,
};
use crate::segmentation::{
    AiPackStatus, BackgroundCapabilities, BackgroundEngineState, BenchmarkResult,
};
use crate::ui::i18n::{Strings, tr};
use crate::ui::icons::{IconKind, draw_icon, icon_button};
use crate::ui::switcher::{capture_mode_label, dock_position_label, tile_size_label};
use crate::ui::{SettingsTab, UiActions};
use crate::video::{HardwareControlKind, HardwareControlState, VideoDeviceInfo, VideoMode};
use eframe::egui::{self, Color32};

#[derive(Default)]
pub struct SettingsPanelState {
    pub active_tab: SettingsTab,
    pub capturing_hotkey_id: Option<&'static str>,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_settings_panel(
    ui: &mut egui::Ui,
    state: &mut SettingsPanelState,
    cfg: &mut AppConfig,
    video_devices: &[VideoDeviceInfo],
    active_video_id: Option<&str>,
    active_video_mode: Option<&VideoMode>,
    hw_controls: &[HardwareControlState],
    audio_input_devices: &[AudioDeviceInfo],
    audio_output_devices: &[AudioDeviceInfo],
    paired_audio_id: Option<&str>,
    bg_caps: &BackgroundCapabilities,
    bg_state: &BackgroundEngineState,
    bg_benchmark: Option<&Result<BenchmarkResult, String>>,
    bg_benchmark_running: bool,
    actions: &mut UiActions,
) {
    let s = tr(cfg.general.language);

    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (SettingsTab::Source, s.tab_source),
            (SettingsTab::CameraImage, s.tab_camera_image),
            (SettingsTab::View, s.tab_view),
            (SettingsTab::Audio, s.tab_audio),
            (SettingsTab::Recording, s.tab_recording),
            (SettingsTab::Background, s.tab_background),
            (SettingsTab::General, s.tab_general),
            (SettingsTab::About, s.tab_about),
        ] {
            if ui
                .selectable_label(state.active_tab == tab, label)
                .clicked()
            {
                state.active_tab = tab;
                state.capturing_hotkey_id = None;
            }
        }
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            match state.active_tab {
                SettingsTab::Source => draw_tab_source(
                    ui,
                    s,
                    cfg,
                    video_devices,
                    active_video_id,
                    active_video_mode,
                    actions,
                ),
                SettingsTab::CameraImage => draw_tab_camera_image(ui, s, cfg, hw_controls, actions),
                SettingsTab::View => draw_tab_view(ui, s, cfg, actions),
                SettingsTab::Audio => draw_tab_audio(
                    ui,
                    s,
                    cfg,
                    audio_input_devices,
                    audio_output_devices,
                    paired_audio_id,
                    actions,
                ),
                SettingsTab::Recording => draw_tab_recording(ui, s, cfg, actions),
                SettingsTab::Background => draw_tab_background(
                    ui,
                    s,
                    cfg,
                    bg_caps,
                    bg_state,
                    bg_benchmark,
                    bg_benchmark_running,
                    actions,
                ),
                SettingsTab::General => draw_tab_general(ui, s, state, cfg, actions),
                SettingsTab::About => draw_tab_about(ui, s, actions),
            }
        });
}

fn draw_tab_source(
    ui: &mut egui::Ui,
    s: &Strings,
    cfg: &mut AppConfig,
    video_devices: &[VideoDeviceInfo],
    active_video_id: Option<&str>,
    active_video_mode: Option<&VideoMode>,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_source);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                let profiles = cfg.video.device_profiles.clone();
                cfg.video = VideoConfig::default();
                cfg.video.device_profiles = profiles;
                actions.restart_video_source = true;
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    // Device picker
    ui.label(s.source_device);
    let cur_name = active_video_id
        .and_then(|id| video_devices.iter().find(|d| d.id == id))
        .map(|d| d.name.as_str())
        .unwrap_or(s.no_device);
    let combo_w = ui.available_width().clamp(160.0, 310.0);
    egui::ComboBox::from_id_salt("settings_video_dev")
        .selected_text(cur_name)
        .width(combo_w)
        .truncate()
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(active_video_id.is_none(), s.no_device)
                .clicked()
            {
                actions.select_video_device = Some(None);
            }
            for dev in video_devices {
                let selected = active_video_id == Some(dev.id.as_str());
                if ui.selectable_label(selected, &dev.name).clicked() {
                    actions.select_video_device = Some(Some(dev.id.clone()));
                }
            }
        });

    ui.add_space(6.0);

    // Resolution / FPS mode picker
    ui.label(s.resolution_mode);
    let modes: &[VideoMode] = active_video_id
        .and_then(|id| video_devices.iter().find(|d| d.id == id))
        .map(|d| d.modes.as_slice())
        .unwrap_or(&[]);

    let mode_text = if let (Some(w), Some(h)) =
        (cfg.video.preferred_width, cfg.video.preferred_height)
    {
        if let (Some(fn_), Some(fd_)) = (cfg.video.preferred_fps_num, cfg.video.preferred_fps_den) {
            format!("{w}x{h} @ {:.2} fps", fn_ as f32 / fd_.max(1) as f32)
        } else {
            format!("{w}x{h}")
        }
    } else if let Some(m) = active_video_mode {
        format!("{} ({})", s.auto, m.label())
    } else {
        s.auto.to_string()
    };

    let mode_combo_w = ui.available_width().clamp(160.0, 310.0);
    egui::ComboBox::from_id_salt("settings_video_mode")
        .selected_text(mode_text)
        .width(mode_combo_w)
        .truncate()
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(cfg.video.preferred_width.is_none(), s.auto)
                .clicked()
            {
                cfg.video.preferred_width = None;
                cfg.video.preferred_height = None;
                cfg.video.preferred_fps_num = None;
                cfg.video.preferred_fps_den = None;
                actions.restart_video_source = true;
                actions.save_config_now = true;
            }
            for m in modes {
                let sel = cfg.video.preferred_width == Some(m.width)
                    && cfg.video.preferred_height == Some(m.height)
                    && cfg.video.preferred_fps_num == Some(m.fps_num);
                if ui.selectable_label(sel, m.label()).clicked() {
                    actions.select_video_mode = Some(m.clone());
                }
            }
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(s.preferred_subtype);
        egui::ComboBox::from_id_salt("settings_subtype")
            .selected_text(cfg.video.preferred_subtype.label())
            .show_ui(ui, |ui| {
                for &st in PreferredSubtype::ALL {
                    if ui
                        .selectable_label(cfg.video.preferred_subtype == st, st.label())
                        .clicked()
                    {
                        cfg.video.preferred_subtype = st;
                        actions.restart_video_source = true;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    if ui
        .checkbox(&mut cfg.video.mf_video_processing, s.mf_video_processing)
        .changed()
    {
        actions.restart_video_source = true;
        actions.save_config_now = true;
    }

    if ui
        .checkbox(&mut cfg.video.auto_reconnect, s.auto_reconnect)
        .changed()
    {
        actions.save_config_now = true;
    }

    ui.add_enabled_ui(cfg.video.auto_reconnect, |ui| {
        ui.horizontal(|ui| {
            ui.label(s.reconnect_timeout_ms);
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.video.reconnect_timeout_ms)
                        .range(500..=15000)
                        .speed(50),
                )
                .changed()
            {
                actions.save_config_now = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(s.reconnect_interval_ms);
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.video.reconnect_interval_ms)
                        .range(250..=10000)
                        .speed(50),
                )
                .changed()
            {
                actions.save_config_now = true;
            }
        });
    });

    if ui
        .checkbox(
            &mut cfg.video.save_per_device_profiles,
            s.save_per_device_profiles,
        )
        .changed()
    {
        actions.save_config_now = true;
    }

    ui.separator();
    egui::CollapsingHeader::new(egui::RichText::new(s.switcher_section_title).strong())
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(s.switcher_capture_mode);
                egui::ComboBox::from_id_salt("sw_capture_mode")
                    .selected_text(capture_mode_label(cfg.switcher.capture_mode, s))
                    .show_ui(ui, |ui| {
                        for &m in SwitcherCaptureMode::ALL {
                            if ui
                                .selectable_label(
                                    cfg.switcher.capture_mode == m,
                                    capture_mode_label(m, s),
                                )
                                .clicked()
                            {
                                cfg.switcher.capture_mode = m;
                                actions.save_config_now = true;
                            }
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label(s.switcher_dock_position);
                egui::ComboBox::from_id_salt("sw_dock_pos")
                    .selected_text(dock_position_label(cfg.switcher.dock_position, s))
                    .show_ui(ui, |ui| {
                        for &p in SwitcherDockPosition::ALL {
                            if ui
                                .selectable_label(
                                    cfg.switcher.dock_position == p,
                                    dock_position_label(p, s),
                                )
                                .clicked()
                            {
                                cfg.switcher.dock_position = p;
                                actions.save_config_now = true;
                            }
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label(s.switcher_tile_size);
                egui::ComboBox::from_id_salt("sw_tile_size")
                    .selected_text(tile_size_label(cfg.switcher.tile_size, s))
                    .show_ui(ui, |ui| {
                        for &sz in SwitcherTileSize::ALL {
                            if ui
                                .selectable_label(
                                    cfg.switcher.tile_size == sz,
                                    tile_size_label(sz, s),
                                )
                                .clicked()
                            {
                                cfg.switcher.tile_size = sz;
                                actions.save_config_now = true;
                            }
                        }
                    });
            });

            if ui
                .checkbox(
                    &mut cfg.switcher.auto_close_popup_on_select,
                    s.switcher_auto_close,
                )
                .changed()
            {
                actions.save_config_now = true;
            }
            if ui
                .checkbox(
                    &mut cfg.switcher.pause_while_recording,
                    s.switcher_pause_rec,
                )
                .changed()
            {
                actions.save_config_now = true;
            }

            ui.horizontal(|ui| {
                ui.label(s.switcher_rr_interval_ms);
                if ui
                    .add(
                        egui::DragValue::new(&mut cfg.switcher.round_robin_interval_ms)
                            .range(500..=30000)
                            .speed(100),
                    )
                    .changed()
                {
                    actions.save_config_now = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(s.switcher_probe_timeout_ms);
                if ui
                    .add(
                        egui::DragValue::new(&mut cfg.switcher.probe_timeout_ms)
                            .range(300..=5000)
                            .speed(50),
                    )
                    .changed()
                {
                    actions.save_config_now = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(s.switcher_warmup_frames);
                if ui
                    .add(egui::DragValue::new(&mut cfg.switcher.warmup_frames).range(1..=10))
                    .changed()
                {
                    actions.save_config_now = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(s.switcher_max_probe_width);
                if ui
                    .add(
                        egui::DragValue::new(&mut cfg.switcher.max_probe_width)
                            .range(160..=1280)
                            .speed(16),
                    )
                    .changed()
                {
                    actions.save_config_now = true;
                }
            });

            ui.add_enabled_ui(
                cfg.switcher.capture_mode == SwitcherCaptureMode::Live,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(s.switcher_live_fps);
                        if ui
                            .add(
                                egui::DragValue::new(&mut cfg.switcher.live_preview_fps)
                                    .range(1..=15),
                            )
                            .changed()
                        {
                            actions.save_config_now = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(s.switcher_max_live_streams);
                        if ui
                            .add(
                                egui::DragValue::new(&mut cfg.switcher.max_live_streams)
                                    .range(1..=8),
                            )
                            .changed()
                        {
                            actions.save_config_now = true;
                        }
                    });
                },
            );

            if ui
                .checkbox(
                    &mut cfg.switcher.show_device_resolution,
                    s.switcher_show_resolution,
                )
                .changed()
            {
                actions.save_config_now = true;
            }
            if ui
                .checkbox(
                    &mut cfg.switcher.show_hotkey_numbers,
                    s.switcher_show_hotkeys,
                )
                .changed()
            {
                actions.save_config_now = true;
            }
            if ui
                .checkbox(&mut cfg.switcher.show_last_updated_age, s.switcher_show_age)
                .changed()
            {
                actions.save_config_now = true;
            }

            if ui.button(s.switcher_reset_settings).clicked() {
                cfg.switcher = SwitcherConfig::default();
                actions.save_config_now = true;
            }
        });
}

fn draw_tab_camera_image(
    ui: &mut egui::Ui,
    s: &Strings,
    cfg: &mut AppConfig,
    hw_controls: &[HardwareControlState],
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_camera_image);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                cfg.image = ImageConfig::default();
                actions.reset_hw_controls = true;
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    // Hardware Controls
    egui::CollapsingHeader::new(s.hw_procamp)
        .default_open(true)
        .show(ui, |ui| {
            let procamp: Vec<_> = hw_controls
                .iter()
                .filter(|c| matches!(c.kind, HardwareControlKind::ProcAmp(_)))
                .collect();
            if procamp.is_empty() {
                ui.weak(s.hw_not_supported);
            } else {
                for c in procamp {
                    draw_hw_control_row(ui, s, c, actions);
                }
            }
        });

    egui::CollapsingHeader::new(s.hw_camera_control)
        .default_open(false)
        .show(ui, |ui| {
            let cam: Vec<_> = hw_controls
                .iter()
                .filter(|c| matches!(c.kind, HardwareControlKind::Camera(_)))
                .collect();
            if cam.is_empty() {
                ui.weak(s.hw_not_supported);
            } else {
                for c in cam {
                    draw_hw_control_row(ui, s, c, actions);
                }
            }
        });

    if !hw_controls.is_empty() && ui.button(format!("{} (HW)", s.reset)).clicked() {
        actions.reset_hw_controls = true;
    }

    ui.separator();
    ui.strong(s.sw_image_processing);
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label(s.color_space);
        egui::ComboBox::from_id_salt("img_cs")
            .selected_text(format!("{:?}", cfg.image.color_space))
            .show_ui(ui, |ui| {
                for cs in [
                    ColorSpace::Auto,
                    ColorSpace::Bt601,
                    ColorSpace::Bt709,
                    ColorSpace::Bt2020,
                ] {
                    if ui
                        .selectable_label(cfg.image.color_space == cs, format!("{cs:?}"))
                        .clicked()
                    {
                        cfg.image.color_space = cs;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.color_range);
        egui::ComboBox::from_id_salt("img_cr")
            .selected_text(format!("{:?}", cfg.image.color_range))
            .show_ui(ui, |ui| {
                for cr in [ColorRange::Auto, ColorRange::Limited, ColorRange::Full] {
                    if ui
                        .selectable_label(cfg.image.color_range == cr, format!("{cr:?}"))
                        .clicked()
                    {
                        cfg.image.color_range = cr;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.deinterlace);
        egui::ComboBox::from_id_salt("img_di")
            .selected_text(format!("{:?}", cfg.image.deinterlace))
            .show_ui(ui, |ui| {
                for di in [
                    DeinterlaceMode::Off,
                    DeinterlaceMode::BobTff,
                    DeinterlaceMode::BobBff,
                    DeinterlaceMode::Blend,
                ] {
                    if ui
                        .selectable_label(cfg.image.deinterlace == di, format!("{di:?}"))
                        .clicked()
                    {
                        cfg.image.deinterlace = di;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    slider_with_reset(
        ui,
        s.brightness,
        &mut cfg.image.sw_brightness,
        -1.0..=1.0,
        0.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.contrast,
        &mut cfg.image.sw_contrast,
        0.0..=3.0,
        1.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.saturation,
        &mut cfg.image.sw_saturation,
        0.0..=3.0,
        1.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.gamma,
        &mut cfg.image.sw_gamma,
        0.2..=4.0,
        1.0,
        s.reset,
        actions,
    );

    ui.separator();
    ui.strong(s.crop_pixels);
    egui::Grid::new("crop_grid").num_columns(4).show(ui, |ui| {
        ui.label(s.crop_top);
        if ui
            .add(egui::DragValue::new(&mut cfg.image.crop_top).range(0..=2000))
            .changed()
        {
            actions.save_config_now = true;
        }
        ui.label(s.crop_bottom);
        if ui
            .add(egui::DragValue::new(&mut cfg.image.crop_bottom).range(0..=2000))
            .changed()
        {
            actions.save_config_now = true;
        }
        ui.end_row();
        ui.label(s.crop_left);
        if ui
            .add(egui::DragValue::new(&mut cfg.image.crop_left).range(0..=2000))
            .changed()
        {
            actions.save_config_now = true;
        }
        ui.label(s.crop_right);
        if ui
            .add(egui::DragValue::new(&mut cfg.image.crop_right).range(0..=2000))
            .changed()
        {
            actions.save_config_now = true;
        }
        ui.end_row();
    });
}

fn draw_hw_control_row(
    ui: &mut egui::Ui,
    s: &Strings,
    c: &HardwareControlState,
    actions: &mut UiActions,
) {
    let label = match c.kind {
        HardwareControlKind::ProcAmp(p) => p.label(),
        HardwareControlKind::Camera(cam) => cam.label(),
    };
    let mut val = c.value;
    let mut auto = c.auto;

    ui.horizontal(|ui| {
        ui.label(label);
        if c.supports_auto && ui.checkbox(&mut auto, s.auto).changed() {
            actions.set_hw_control = Some((c.kind, val, auto));
        }
    });
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!auto && c.supports_manual, |ui| {
            if ui
                .add(egui::Slider::new(&mut val, c.min..=c.max).step_by(c.step.max(1) as f64))
                .changed()
            {
                actions.set_hw_control = Some((c.kind, val, false));
            }
        });
        if icon_button(ui, IconKind::Reset, None, false, None, None)
            .on_hover_text(s.reset)
            .clicked()
        {
            actions.set_hw_control = Some((c.kind, c.default, c.supports_auto));
        }
    });
}

fn draw_tab_view(ui: &mut egui::Ui, s: &Strings, cfg: &mut AppConfig, actions: &mut UiActions) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_view);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                cfg.view = ViewConfig::default();
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label(s.scale_mode);
        egui::ComboBox::from_id_salt("view_scale_mode")
            .selected_text(format!("{:?}", cfg.view.scale_mode))
            .show_ui(ui, |ui| {
                for m in [
                    ScaleMode::Fit,
                    ScaleMode::Fill,
                    ScaleMode::Stretch,
                    ScaleMode::Native1to1,
                    ScaleMode::Integer,
                ] {
                    if ui
                        .selectable_label(cfg.view.scale_mode == m, format!("{m:?}"))
                        .clicked()
                    {
                        cfg.view.scale_mode = m;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.aspect_ratio);
        egui::ComboBox::from_id_salt("view_ar")
            .selected_text(cfg.view.aspect_ratio.label())
            .show_ui(ui, |ui| {
                for &ar in AspectRatioOverride::ALL {
                    if ui
                        .selectable_label(cfg.view.aspect_ratio == ar, ar.label())
                        .clicked()
                    {
                        cfg.view.aspect_ratio = ar;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    if cfg.view.aspect_ratio == AspectRatioOverride::Custom {
        ui.horizontal(|ui| {
            ui.label(s.custom_aspect);
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.view.custom_aspect_w)
                        .range(0.1..=100.0)
                        .speed(0.1),
                )
                .changed()
            {
                actions.save_config_now = true;
            }
            ui.label(":");
            if ui
                .add(
                    egui::DragValue::new(&mut cfg.view.custom_aspect_h)
                        .range(0.1..=100.0)
                        .speed(0.1),
                )
                .changed()
            {
                actions.save_config_now = true;
            }
        });
    }

    ui.horizontal(|ui| {
        ui.label(s.scale_filter);
        egui::ComboBox::from_id_salt("view_filter")
            .selected_text(format!("{:?}", cfg.view.scale_filter))
            .show_ui(ui, |ui| {
                for f in [
                    ScaleFilter::Bilinear,
                    ScaleFilter::Nearest,
                    ScaleFilter::SharpBilinear,
                ] {
                    if ui
                        .selectable_label(cfg.view.scale_filter == f, format!("{f:?}"))
                        .clicked()
                    {
                        cfg.view.scale_filter = f;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.rotation);
        for deg in [0u16, 90, 180, 270] {
            if ui
                .selectable_label(cfg.view.rotation == deg, format!("{deg}°"))
                .clicked()
            {
                cfg.view.rotation = deg;
                actions.save_config_now = true;
            }
        }
    });

    ui.horizontal(|ui| {
        if ui.checkbox(&mut cfg.view.flip_h, s.flip_h).changed() {
            actions.save_config_now = true;
        }
        if ui.checkbox(&mut cfg.view.flip_v, s.flip_v).changed() {
            actions.save_config_now = true;
        }
    });

    ui.separator();
    slider_with_reset(
        ui,
        s.zoom_min,
        &mut cfg.view.zoom_min,
        0.1..=1.0,
        0.25,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.zoom_max,
        &mut cfg.view.zoom_max,
        2.0..=32.0,
        16.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.zoom_step,
        &mut cfg.view.zoom_step,
        1.05..=2.0,
        1.15,
        s.reset,
        actions,
    );
    if ui
        .checkbox(&mut cfg.view.zoom_to_cursor, s.zoom_to_cursor)
        .changed()
    {
        actions.save_config_now = true;
    }
    if ui.checkbox(&mut cfg.view.clamp_pan, s.clamp_pan).changed() {
        actions.save_config_now = true;
    }

    ui.horizontal(|ui| {
        ui.label(s.background_color);
        let mut col = cfg.view.background_rgb;
        if ui.color_edit_button_srgb(&mut col).changed() {
            cfg.view.background_rgb = col;
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.double_click_action);
        egui::ComboBox::from_id_salt("view_dbl")
            .selected_text(format!("{:?}", cfg.view.double_click_action))
            .show_ui(ui, |ui| {
                for a in [
                    DoubleClickAction::ToggleFullscreen,
                    DoubleClickAction::ResetZoom,
                    DoubleClickAction::None,
                ] {
                    if ui
                        .selectable_label(cfg.view.double_click_action == a, format!("{a:?}"))
                        .clicked()
                    {
                        cfg.view.double_click_action = a;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    if ui
        .checkbox(&mut cfg.view.always_on_top, s.always_on_top)
        .changed()
    {
        actions.toggle_always_on_top = true;
        cfg.view.always_on_top = !cfg.view.always_on_top; // toggled by action handler
    }
    if ui
        .checkbox(
            &mut cfg.view.auto_hide_ui_in_fullscreen,
            s.auto_hide_ui_fullscreen,
        )
        .changed()
    {
        actions.save_config_now = true;
    }
    ui.horizontal(|ui| {
        ui.label(s.auto_hide_delay_ms);
        if ui
            .add(
                egui::DragValue::new(&mut cfg.view.auto_hide_delay_ms)
                    .range(500..=10000)
                    .speed(50),
            )
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.separator();
    if ui
        .checkbox(&mut cfg.view.show_osd_stats, s.show_osd_stats)
        .changed()
    {
        actions.save_config_now = true;
    }
    ui.horizontal(|ui| {
        ui.label(s.osd_position);
        egui::ComboBox::from_id_salt("view_osd_pos")
            .selected_text(format!("{:?}", cfg.view.osd_position))
            .show_ui(ui, |ui| {
                for p in [
                    OsdPosition::TopLeft,
                    OsdPosition::TopRight,
                    OsdPosition::BottomLeft,
                    OsdPosition::BottomRight,
                ] {
                    if ui
                        .selectable_label(cfg.view.osd_position == p, format!("{p:?}"))
                        .clicked()
                    {
                        cfg.view.osd_position = p;
                        actions.save_config_now = true;
                    }
                }
            });
    });
    slider_with_reset(
        ui,
        s.osd_opacity,
        &mut cfg.view.osd_opacity,
        0.2..=1.0,
        0.75,
        s.reset,
        actions,
    );
}

fn draw_tab_audio(
    ui: &mut egui::Ui,
    s: &Strings,
    cfg: &mut AppConfig,
    audio_input_devices: &[AudioDeviceInfo],
    audio_output_devices: &[AudioDeviceInfo],
    paired_audio_id: Option<&str>,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_audio);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                cfg.audio = AudioConfig::default();
                actions.restart_audio_source = true;
                actions.restart_audio_monitor = true;
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label(s.audio_input_mode);
        egui::ComboBox::from_id_salt("aud_mode")
            .selected_text(format!("{:?}", cfg.audio.input_mode))
            .show_ui(ui, |ui| {
                for m in [
                    AudioInputMode::AutoPaired,
                    AudioInputMode::Manual,
                    AudioInputMode::Disabled,
                ] {
                    if ui
                        .selectable_label(cfg.audio.input_mode == m, format!("{m:?}"))
                        .clicked()
                    {
                        cfg.audio.input_mode = m;
                        actions.restart_audio_source = true;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    if cfg.audio.input_mode == AudioInputMode::Manual {
        ui.label(s.manual_audio_device);
        let cur = cfg
            .audio
            .manual_input_device_id
            .as_deref()
            .and_then(|id| audio_input_devices.iter().find(|d| d.id == id))
            .map(|d| d.name.as_str())
            .unwrap_or(s.no_device);
        egui::ComboBox::from_id_salt("aud_manual_dev")
            .selected_text(cur)
            .width(310.0)
            .show_ui(ui, |ui| {
                for d in audio_input_devices {
                    let lbl = if paired_audio_id == Some(d.id.as_str()) {
                        format!("{} {}", s.paired_tag, d.name)
                    } else {
                        d.name.clone()
                    };
                    if ui
                        .selectable_label(
                            cfg.audio.manual_input_device_id.as_deref() == Some(d.id.as_str()),
                            lbl,
                        )
                        .clicked()
                    {
                        cfg.audio.manual_input_device_id = Some(d.id.clone());
                        actions.restart_audio_source = true;
                        actions.save_config_now = true;
                    }
                }
            });
    }

    slider_with_reset(
        ui,
        s.input_gain_db,
        &mut cfg.audio.input_gain_db,
        -24.0..=24.0,
        0.0,
        s.reset,
        actions,
    );
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut cfg.audio.input_muted, s.input_muted)
            .changed()
        {
            actions.save_config_now = true;
        }
        if ui
            .checkbox(&mut cfg.audio.force_mono, s.force_mono)
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.separator();
    if ui
        .checkbox(&mut cfg.audio.monitor_enabled, s.monitor_enabled)
        .changed()
    {
        actions.restart_audio_monitor = true;
        actions.save_config_now = true;
    }

    ui.label(s.monitor_output_device);
    let cur_out = cfg
        .audio
        .monitor_output_device_id
        .as_deref()
        .and_then(|id| audio_output_devices.iter().find(|d| d.id == id))
        .map(|d| d.name.as_str())
        .unwrap_or(s.default_output_device);
    egui::ComboBox::from_id_salt("aud_out_dev")
        .selected_text(cur_out)
        .width(310.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    cfg.audio.monitor_output_device_id.is_none(),
                    s.default_output_device,
                )
                .clicked()
            {
                cfg.audio.monitor_output_device_id = None;
                actions.restart_audio_monitor = true;
                actions.save_config_now = true;
            }
            for d in audio_output_devices {
                if ui
                    .selectable_label(
                        cfg.audio.monitor_output_device_id.as_deref() == Some(d.id.as_str()),
                        &d.name,
                    )
                    .clicked()
                {
                    cfg.audio.monitor_output_device_id = Some(d.id.clone());
                    actions.restart_audio_monitor = true;
                    actions.save_config_now = true;
                }
            }
        });

    slider_with_reset(
        ui,
        s.monitor_volume,
        &mut cfg.audio.monitor_volume,
        0.0..=2.0,
        1.0,
        s.reset,
        actions,
    );
    if ui
        .checkbox(&mut cfg.audio.monitor_muted, s.monitor_mute)
        .changed()
    {
        actions.save_config_now = true;
    }
    ui.horizontal(|ui| {
        ui.label(s.monitor_buffer_ms);
        if ui
            .add(egui::DragValue::new(&mut cfg.audio.monitor_buffer_ms).range(20..=200))
            .changed()
        {
            actions.restart_audio_monitor = true;
            actions.save_config_now = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label(s.av_sync_offset_ms);
        if ui
            .add(egui::Slider::new(
                &mut cfg.audio.av_sync_offset_ms,
                -500..=500,
            ))
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.separator();
    ui.strong(s.vu_meter_settings);
    slider_with_reset(
        ui,
        s.meter_min_db,
        &mut cfg.audio.meter_min_db,
        -90.0..=-36.0,
        -60.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.meter_yellow_db,
        &mut cfg.audio.meter_yellow_db,
        -30.0..=-6.0,
        -12.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.meter_red_db,
        &mut cfg.audio.meter_red_db,
        -12.0..=-1.0,
        -3.0,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.meter_clip_db,
        &mut cfg.audio.meter_clip_db,
        -3.0..=0.0,
        -0.5,
        s.reset,
        actions,
    );
    ui.horizontal(|ui| {
        ui.label(s.meter_peak_hold_ms);
        if ui
            .add(
                egui::DragValue::new(&mut cfg.audio.meter_peak_hold_ms)
                    .range(0..=3000)
                    .speed(20),
            )
            .changed()
        {
            actions.save_config_now = true;
        }
    });
    slider_with_reset(
        ui,
        s.meter_peak_decay,
        &mut cfg.audio.meter_peak_decay_db_s,
        5.0..=60.0,
        20.0,
        s.reset,
        actions,
    );
    ui.horizontal(|ui| {
        ui.label(s.meter_placement);
        egui::ComboBox::from_id_salt("aud_meter_place")
            .selected_text(format!("{:?}", cfg.audio.meter_placement))
            .show_ui(ui, |ui| {
                for mp in [
                    MeterPlacement::Statusbar,
                    MeterPlacement::Overlay,
                    MeterPlacement::Both,
                    MeterPlacement::Hidden,
                ] {
                    if ui
                        .selectable_label(cfg.audio.meter_placement == mp, format!("{mp:?}"))
                        .clicked()
                    {
                        cfg.audio.meter_placement = mp;
                        actions.save_config_now = true;
                    }
                }
            });
    });
}

fn draw_tab_recording(
    ui: &mut egui::Ui,
    s: &Strings,
    cfg: &mut AppConfig,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_recording);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                cfg.recording = RecordingConfig::default();
                cfg.snapshot = SnapshotConfig::default();
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    ui.label(s.output_folder);
    ui.horizontal(|ui| {
        let mut dir_str = cfg.recording.output_dir.to_string_lossy().into_owned();
        if ui
            .add(egui::TextEdit::singleline(&mut dir_str).desired_width(220.0))
            .changed()
        {
            cfg.recording.output_dir = std::path::PathBuf::from(dir_str);
            actions.save_config_now = true;
        }
        if ui.button(s.browse).clicked() {
            if let Some(folder) = rfd::FileDialog::new()
                .set_directory(&cfg.recording.output_dir)
                .pick_folder()
            {
                cfg.recording.output_dir = folder;
                actions.save_config_now = true;
            }
        }
    });

    ui.label(s.filename_template);
    if ui
        .add(egui::TextEdit::singleline(&mut cfg.recording.filename_template).desired_width(310.0))
        .changed()
    {
        actions.save_config_now = true;
    }

    ui.horizontal(|ui| {
        ui.label(s.video_codec);
        egui::ComboBox::from_id_salt("rec_codec")
            .selected_text(format!("{:?}", cfg.recording.video_codec))
            .show_ui(ui, |ui| {
                for c in [VideoCodec::H264, VideoCodec::Hevc] {
                    if ui
                        .selectable_label(cfg.recording.video_codec == c, format!("{c:?}"))
                        .clicked()
                    {
                        cfg.recording.video_codec = c;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.encoder_mode);
        egui::ComboBox::from_id_salt("rec_enc_mode")
            .selected_text(format!("{:?}", cfg.recording.encoder_mode))
            .show_ui(ui, |ui| {
                for em in [EncoderMode::AutoHardware, EncoderMode::Software] {
                    if ui
                        .selectable_label(cfg.recording.encoder_mode == em, format!("{em:?}"))
                        .clicked()
                    {
                        cfg.recording.encoder_mode = em;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.rate_control);
        egui::ComboBox::from_id_salt("rec_rc")
            .selected_text(format!("{:?}", cfg.recording.rate_control))
            .show_ui(ui, |ui| {
                for rc in [RateControl::Vbr, RateControl::Cbr, RateControl::Quality] {
                    if ui
                        .selectable_label(cfg.recording.rate_control == rc, format!("{rc:?}"))
                        .clicked()
                    {
                        cfg.recording.rate_control = rc;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.video_bitrate_kbps);
        if ui
            .add(
                egui::DragValue::new(&mut cfg.recording.video_bitrate_kbps)
                    .range(500..=100_000)
                    .speed(100),
            )
            .changed()
        {
            actions.save_config_now = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label(s.video_quality);
        if ui
            .add(egui::Slider::new(&mut cfg.recording.video_quality, 1..=100))
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.h264_profile);
        egui::ComboBox::from_id_salt("rec_prof")
            .selected_text(format!("{:?}", cfg.recording.h264_profile))
            .show_ui(ui, |ui| {
                for p in [H264Profile::Baseline, H264Profile::Main, H264Profile::High] {
                    if ui
                        .selectable_label(cfg.recording.h264_profile == p, format!("{p:?}"))
                        .clicked()
                    {
                        cfg.recording.h264_profile = p;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.keyframe_interval_secs);
        if ui
            .add(egui::Slider::new(
                &mut cfg.recording.keyframe_interval_secs,
                1..=10,
            ))
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.max_fps);
        let mut limited = cfg.recording.max_fps.is_some();
        if ui.checkbox(&mut limited, "").changed() {
            cfg.recording.max_fps = if limited { Some(60) } else { None };
            actions.save_config_now = true;
        }
        if let Some(ref mut fps) = cfg.recording.max_fps {
            if ui.add(egui::DragValue::new(fps).range(1..=240)).changed() {
                actions.save_config_now = true;
            }
        } else {
            ui.weak(s.unlimited);
        }
    });

    ui.separator();
    if ui
        .checkbox(&mut cfg.recording.include_audio, s.include_audio)
        .changed()
    {
        actions.save_config_now = true;
    }
    ui.add_enabled_ui(cfg.recording.include_audio, |ui| {
        ui.horizontal(|ui| {
            ui.label(s.audio_sample_rate);
            for sr in [44100u32, 48000] {
                if ui
                    .selectable_label(cfg.recording.audio_sample_rate == sr, format!("{sr} Hz"))
                    .clicked()
                {
                    cfg.recording.audio_sample_rate = sr;
                    actions.save_config_now = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(s.audio_bitrate_kbps);
            for br in [96u32, 128, 160, 192] {
                if ui
                    .selectable_label(cfg.recording.audio_bitrate_kbps == br, format!("{br}"))
                    .clicked()
                {
                    cfg.recording.audio_bitrate_kbps = br;
                    actions.save_config_now = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(s.audio_channels);
            for ch in [1u16, 2] {
                let lbl = if ch == 1 { "Mono (1)" } else { "Stereo (2)" };
                if ui
                    .selectable_label(cfg.recording.audio_channels == ch, lbl)
                    .clicked()
                {
                    cfg.recording.audio_channels = ch;
                    actions.save_config_now = true;
                }
            }
        });
    });

    ui.horizontal(|ui| {
        ui.label(s.frame_queue_capacity);
        if ui
            .add(egui::DragValue::new(&mut cfg.recording.frame_queue_capacity).range(15..=240))
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.on_source_change_recording);
        egui::ComboBox::from_id_salt("rec_on_src_change")
            .selected_text(format!(
                "{:?}",
                cfg.recording.on_source_change_while_recording
            ))
            .show_ui(ui, |ui| {
                for a in [
                    SourceChangeRecordingAction::StopAndSave,
                    SourceChangeRecordingAction::BlockSwitch,
                ] {
                    if ui
                        .selectable_label(
                            cfg.recording.on_source_change_while_recording == a,
                            format!("{a:?}"),
                        )
                        .clicked()
                    {
                        cfg.recording.on_source_change_while_recording = a;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(s.max_duration_mins);
        let mut enabled = cfg.recording.max_duration_mins.is_some();
        if ui.checkbox(&mut enabled, "").changed() {
            cfg.recording.max_duration_mins = if enabled { Some(60) } else { None };
            actions.save_config_now = true;
        }
        if let Some(ref mut m) = cfg.recording.max_duration_mins {
            if ui.add(egui::DragValue::new(m).range(1..=1440)).changed() {
                actions.save_config_now = true;
            }
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.max_file_size_mb);
        let mut enabled = cfg.recording.max_file_size_mb.is_some();
        if ui.checkbox(&mut enabled, "").changed() {
            cfg.recording.max_file_size_mb = if enabled { Some(2048) } else { None };
            actions.save_config_now = true;
        }
        if let Some(ref mut mb) = cfg.recording.max_file_size_mb {
            if ui
                .add(egui::DragValue::new(mb).range(1..=1_000_000))
                .changed()
            {
                actions.save_config_now = true;
            }
        }
    });

    ui.separator();
    ui.strong(s.snapshot_settings);
    ui.label(s.output_folder);
    ui.horizontal(|ui| {
        let mut dir_str = cfg.snapshot.output_dir.to_string_lossy().into_owned();
        if ui
            .add(egui::TextEdit::singleline(&mut dir_str).desired_width(220.0))
            .changed()
        {
            cfg.snapshot.output_dir = std::path::PathBuf::from(dir_str);
            actions.save_config_now = true;
        }
        if ui.button(s.browse).clicked() {
            if let Some(folder) = rfd::FileDialog::new()
                .set_directory(&cfg.snapshot.output_dir)
                .pick_folder()
            {
                cfg.snapshot.output_dir = folder;
                actions.save_config_now = true;
            }
        }
    });
    ui.label(s.filename_template);
    if ui
        .add(egui::TextEdit::singleline(&mut cfg.snapshot.filename_template).desired_width(310.0))
        .changed()
    {
        actions.save_config_now = true;
    }
    ui.horizontal(|ui| {
        ui.label(s.snapshot_format);
        for fmt in [SnapshotFormat::Png, SnapshotFormat::Jpeg] {
            if ui
                .selectable_label(cfg.snapshot.format == fmt, format!("{fmt:?}"))
                .clicked()
            {
                cfg.snapshot.format = fmt;
                actions.save_config_now = true;
            }
        }
    });
    if cfg.snapshot.format == SnapshotFormat::Jpeg {
        ui.horizontal(|ui| {
            ui.label(s.jpeg_quality);
            if ui
                .add(egui::Slider::new(&mut cfg.snapshot.jpeg_quality, 1..=100))
                .changed()
            {
                actions.save_config_now = true;
            }
        });
    }
}

fn draw_tab_general(
    ui: &mut egui::Ui,
    s: &Strings,
    state: &mut SettingsPanelState,
    cfg: &mut AppConfig,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_general);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.reset_section).clicked() {
                cfg.general = GeneralConfig::default();
                cfg.hotkeys = Default::default();
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label(s.language);
        if ui
            .selectable_label(cfg.general.language == Language::En, "English (en)")
            .clicked()
        {
            cfg.general.language = Language::En;
            actions.save_config_now = true;
        }
        if ui
            .selectable_label(cfg.general.language == Language::Es, "Español (es)")
            .clicked()
        {
            cfg.general.language = Language::Es;
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.theme);
        egui::ComboBox::from_id_salt("gen_theme")
            .selected_text(format!("{:?}", cfg.general.theme))
            .show_ui(ui, |ui| {
                for t in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::HighContrast] {
                    if ui
                        .selectable_label(cfg.general.theme == t, format!("{t:?}"))
                        .clicked()
                    {
                        cfg.general.theme = t;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    slider_with_reset(
        ui,
        s.ui_scale,
        &mut cfg.general.ui_scale,
        0.75..=1.50,
        1.0,
        s.reset,
        actions,
    );

    if ui
        .checkbox(&mut cfg.general.portable_config, s.portable_config)
        .changed()
    {
        actions.save_config_now = true;
    }
    if ui
        .checkbox(
            &mut cfg.general.auto_start_last_device,
            s.auto_start_last_device,
        )
        .changed()
    {
        actions.save_config_now = true;
    }
    if ui
        .checkbox(
            &mut cfg.general.remember_window_geometry,
            s.remember_window_geometry,
        )
        .changed()
    {
        actions.save_config_now = true;
    }
    if ui
        .checkbox(&mut cfg.general.enable_file_log, s.enable_file_log)
        .changed()
    {
        actions.save_config_now = true;
    }

    ui.separator();
    ui.strong(s.hotkeys);
    egui::Grid::new("hotkeys_grid")
        .num_columns(2)
        .show(ui, |ui| {
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_fullscreen",
                "Toggle Fullscreen",
                &mut cfg.hotkeys.toggle_fullscreen,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_clean_ui",
                "Toggle Clean UI",
                &mut cfg.hotkeys.toggle_clean_ui,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_recording",
                "Toggle Recording",
                &mut cfg.hotkeys.toggle_recording,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "take_snapshot",
                "Take Snapshot",
                &mut cfg.hotkeys.take_snapshot,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_monitor_mute",
                "Mute Monitor",
                &mut cfg.hotkeys.toggle_monitor_mute,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "zoom_in",
                "Zoom In",
                &mut cfg.hotkeys.zoom_in,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "zoom_out",
                "Zoom Out",
                &mut cfg.hotkeys.zoom_out,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "zoom_reset",
                "Zoom Reset",
                &mut cfg.hotkeys.zoom_reset,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_always_on_top",
                "Always on Top",
                &mut cfg.hotkeys.toggle_always_on_top,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_settings",
                "Toggle Settings",
                &mut cfg.hotkeys.toggle_settings,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_osd",
                "Toggle OSD",
                &mut cfg.hotkeys.toggle_osd,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_background_mask",
                "Toggle Background Mask",
                &mut cfg.hotkeys.toggle_background_mask,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_switcher",
                "Toggle Input Switcher",
                &mut cfg.hotkeys.toggle_switcher,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "toggle_switcher_dock",
                "Toggle Switcher Dock",
                &mut cfg.hotkeys.toggle_switcher_dock,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_1",
                "Quick Switch #1",
                &mut cfg.hotkeys.quick_switch_1,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_2",
                "Quick Switch #2",
                &mut cfg.hotkeys.quick_switch_2,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_3",
                "Quick Switch #3",
                &mut cfg.hotkeys.quick_switch_3,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_4",
                "Quick Switch #4",
                &mut cfg.hotkeys.quick_switch_4,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_5",
                "Quick Switch #5",
                &mut cfg.hotkeys.quick_switch_5,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_6",
                "Quick Switch #6",
                &mut cfg.hotkeys.quick_switch_6,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_7",
                "Quick Switch #7",
                &mut cfg.hotkeys.quick_switch_7,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_8",
                "Quick Switch #8",
                &mut cfg.hotkeys.quick_switch_8,
                actions,
            );
            hotkey_row(
                ui,
                state,
                s.press_key_prompt,
                "quick_switch_9",
                "Quick Switch #9",
                &mut cfg.hotkeys.quick_switch_9,
                actions,
            );
        });

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button(s.import_config).clicked() {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("TOML", &["toml"])
                .pick_file()
            {
                actions.import_config_path = Some(p);
            }
        }
        if ui.button(s.export_config).clicked() {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("TOML", &["toml"])
                .set_file_name("CaptureInput.toml")
                .save_file()
            {
                actions.export_config_path = Some(p);
            }
        }
    });

    ui.add_space(6.0);
    if ui
        .add(
            egui::Button::new(egui::RichText::new(s.factory_reset).color(Color32::WHITE))
                .fill(Color32::from_rgb(160, 40, 40)),
        )
        .clicked()
    {
        actions.factory_reset = true;
    }
}

fn hotkey_row(
    ui: &mut egui::Ui,
    state: &mut SettingsPanelState,
    prompt: &str,
    id: &'static str,
    label: &str,
    binding: &mut String,
    actions: &mut UiActions,
) {
    ui.label(label);
    let capturing = state.capturing_hotkey_id == Some(id);
    let btn_text = if capturing { prompt } else { binding.as_str() };
    if ui.button(btn_text).clicked() {
        state.capturing_hotkey_id = if capturing { None } else { Some(id) };
    }
    if capturing {
        let captured = ui.ctx().input(|input| {
            for ev in &input.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if let Some(hk) = HotkeyKey::from_egui_key(*key) {
                        return Some(HotkeyCombo {
                            ctrl: modifiers.ctrl,
                            alt: modifiers.alt,
                            shift: modifiers.shift,
                            key: hk,
                        });
                    }
                }
            }
            None
        });
        if let Some(combo) = captured {
            *binding = combo.to_string();
            state.capturing_hotkey_id = None;
            actions.save_config_now = true;
        }
    }
    ui.end_row();
}

fn slider_with_reset(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    reset_lbl: &str,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.add(egui::Slider::new(val, range)).changed() {
            actions.save_config_now = true;
        }
        if icon_button(ui, IconKind::Reset, None, false, None, None)
            .on_hover_text(reset_lbl)
            .clicked()
        {
            *val = default;
            actions.save_config_now = true;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_tab_background(
    ui: &mut egui::Ui,
    s: &Strings,
    cfg: &mut AppConfig,
    caps: &BackgroundCapabilities,
    bg_state: &BackgroundEngineState,
    benchmark: Option<&Result<BenchmarkResult, String>>,
    benchmark_running: bool,
    actions: &mut UiActions,
) {
    ui.horizontal(|ui| {
        ui.heading(s.tab_background);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.bg_reset_settings).clicked() {
                cfg.background = BackgroundConfig::default();
                actions.reload_background_worker = true;
                actions.reload_background_image = true;
                actions.save_config_now = true;
            }
        });
    });
    ui.add_space(6.0);

    // 1. Hardware & AI Pack Status Card
    let (dot_icon, dot_color, status_text, status_tooltip) = match &caps.status {
        AiPackStatus::ReadyDirectMl => {
            let gpu_name = caps
                .gpu_adapters
                .iter()
                .find(|a| a.device_id == cfg.background.directml_device_id)
                .or_else(|| caps.gpu_adapters.iter().find(|a| !a.is_software))
                .map(|a| a.name.as_str())
                .unwrap_or("DirectML");
            let short_gpu = truncate_chars(gpu_name, 22);
            let ms_suffix = if bg_state.active && bg_state.last_inference_ms > 0.0 {
                format!(" · {:.1} ms", bg_state.last_inference_ms)
            } else {
                String::new()
            };
            (
                IconKind::StatusDotFilled,
                Color32::from_rgb(65, 200, 95),
                format!("{} ({short_gpu}){ms_suffix}", s.bg_status_ready_dml),
                format!("{} ({gpu_name}){ms_suffix}", s.bg_status_ready_dml),
            )
        }
        AiPackStatus::ReadyCpuFallback => (
            IconKind::StatusDotFilled,
            Color32::from_rgb(230, 185, 50),
            s.bg_status_ready_cpu.to_string(),
            s.bg_status_ready_cpu.to_string(),
        ),
        AiPackStatus::NotInstalled => (
            IconKind::StatusDotHollow,
            Color32::from_gray(165),
            s.bg_status_not_installed.to_string(),
            s.bg_status_not_installed.to_string(),
        ),
        AiPackStatus::Error(err) => (
            IconKind::StatusDotFilled,
            Color32::from_rgb(225, 75, 75),
            err.clone(),
            err.clone(),
        ),
    };

    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        ui.horizontal(|ui| {
            let (dot_rect, _) =
                ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
            if ui.is_rect_visible(dot_rect) {
                draw_icon(ui.painter(), dot_rect, dot_icon, dot_color);
            }
            let lbl_resp =
                ui.add(egui::Label::new(egui::RichText::new(&status_text).color(dot_color)).wrap());
            if status_tooltip != status_text {
                lbl_resp.on_hover_text(&status_tooltip);
            }
        });
        if let Some(ref err) = bg_state.error {
            ui.add(
                egui::Label::new(egui::RichText::new(err).color(Color32::from_rgb(235, 95, 95)))
                    .wrap(),
            );
        }
        if caps.status == AiPackStatus::NotInstalled {
            ui.add(egui::Label::new(egui::RichText::new(s.bg_ai_pack_hint).small()).wrap());
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(s.bg_open_ai_folder).clicked() {
                actions.open_ai_folder = true;
            }
            if ui.button(s.bg_refresh_models).clicked() {
                actions.refresh_background_caps = true;
            }
            let bench_enabled =
                !benchmark_running && caps.ort_dll_path.is_some() && !caps.models.is_empty();
            let bench_label = if benchmark_running {
                s.bg_benchmark_running
            } else {
                s.bg_run_benchmark
            };
            if ui
                .add_enabled(bench_enabled, egui::Button::new(bench_label))
                .clicked()
            {
                actions.run_background_benchmark = true;
            }
        });
        if let Some(bench_res) = benchmark {
            match bench_res {
                Ok(r) => {
                    let gpu_tag = r
                        .gpu_name
                        .as_deref()
                        .map(|g| format!(" ({g})"))
                        .unwrap_or_default();
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "{} · {}{}: {:.2} ms/frame ({:.1} fps)",
                                r.model_filename, r.provider, gpu_tag, r.avg_ms, r.theoretical_fps
                            ))
                            .small(),
                        )
                        .wrap(),
                    );
                }
                Err(e) => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(e).color(Color32::from_rgb(235, 95, 95)),
                        )
                        .wrap(),
                    );
                }
            }
        }
    });

    ui.add_space(6.0);

    // 2. Main Switch & Destination
    if ui
        .checkbox(
            &mut cfg.background.enabled,
            egui::RichText::new(s.bg_enable_mask).strong(),
        )
        .changed()
    {
        actions.reload_background_worker = true;
        actions.save_config_now = true;
    }

    ui.horizontal_wrapped(|ui| {
        if ui
            .checkbox(&mut cfg.background.apply_to_preview, s.bg_apply_preview)
            .changed()
        {
            actions.save_config_now = true;
        }
        if ui
            .checkbox(&mut cfg.background.apply_to_recording, s.bg_apply_recording)
            .changed()
        {
            actions.save_config_now = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label(s.bg_recording_sync);
        let cw = ui.available_width().clamp(110.0, 185.0);
        egui::ComboBox::from_id_salt("bg_rec_sync")
            .selected_text(match cfg.background.recording_sync_mode {
                MaskSyncMode::SyncExact => "SyncExact (0 desync)",
                MaskSyncMode::AsyncLatest => "AsyncLatest",
            })
            .width(cw)
            .truncate()
            .show_ui(ui, |ui| {
                for (m, lbl) in [
                    (MaskSyncMode::SyncExact, "SyncExact (0 desync)"),
                    (MaskSyncMode::AsyncLatest, "AsyncLatest"),
                ] {
                    if ui
                        .selectable_label(cfg.background.recording_sync_mode == m, lbl)
                        .clicked()
                    {
                        cfg.background.recording_sync_mode = m;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    ui.separator();

    // 3. Engine & Model
    let engine_label = |e: BackgroundEngine| -> &'static str {
        match e {
            BackgroundEngine::Auto => "Auto (GPU -> CPU)",
            BackgroundEngine::DirectMl => "DirectML (GPU)",
            BackgroundEngine::Cpu => "CPU",
            BackgroundEngine::ClassicChromaKey => "Classic Chroma Key (No AI)",
            BackgroundEngine::MockDemo => "Demo Silhouette (Mock)",
        }
    };
    ui.horizontal(|ui| {
        ui.label(s.bg_engine);
        let cw = ui.available_width().clamp(110.0, 195.0);
        egui::ComboBox::from_id_salt("bg_engine")
            .selected_text(engine_label(cfg.background.engine))
            .width(cw)
            .truncate()
            .show_ui(ui, |ui| {
                for e in [
                    BackgroundEngine::Auto,
                    BackgroundEngine::DirectMl,
                    BackgroundEngine::Cpu,
                    BackgroundEngine::ClassicChromaKey,
                    BackgroundEngine::MockDemo,
                ] {
                    if ui
                        .selectable_label(cfg.background.engine == e, engine_label(e))
                        .clicked()
                    {
                        cfg.background.engine = e;
                        actions.reload_background_worker = true;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    if matches!(
        cfg.background.engine,
        BackgroundEngine::Auto | BackgroundEngine::DirectMl
    ) && !caps.gpu_adapters.is_empty()
    {
        let cur_gpu = caps
            .gpu_adapters
            .iter()
            .find(|a| a.device_id == cfg.background.directml_device_id)
            .map(|a| a.label())
            .unwrap_or_else(|| format!("GPU {}", cfg.background.directml_device_id));
        let short_gpu_label = truncate_chars(&cur_gpu, 24);
        ui.horizontal(|ui| {
            ui.label(s.bg_gpu_adapter);
            let cw = ui.available_width().clamp(110.0, 195.0);
            let combo_resp = egui::ComboBox::from_id_salt("bg_gpu_adapter")
                .selected_text(short_gpu_label)
                .width(cw)
                .truncate()
                .show_ui(ui, |ui| {
                    for adapter in &caps.gpu_adapters {
                        if ui
                            .selectable_label(
                                cfg.background.directml_device_id == adapter.device_id,
                                adapter.label(),
                            )
                            .clicked()
                        {
                            cfg.background.directml_device_id = adapter.device_id;
                            actions.reload_background_worker = true;
                            actions.save_config_now = true;
                        }
                    }
                });
            combo_resp.response.on_hover_text(&cur_gpu);
        });
    }

    if matches!(
        cfg.background.engine,
        BackgroundEngine::Auto | BackgroundEngine::DirectMl | BackgroundEngine::Cpu
    ) {
        let cur_model = cfg
            .background
            .model_filename
            .as_deref()
            .unwrap_or(s.bg_model_auto)
            .to_string();
        let short_model = truncate_chars(&cur_model, 24);
        ui.horizontal(|ui| {
            ui.label(s.bg_model_onnx);
            let cw = ui.available_width().clamp(110.0, 195.0);
            let combo_resp = egui::ComboBox::from_id_salt("bg_model_onnx")
                .selected_text(short_model)
                .width(cw)
                .truncate()
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(cfg.background.model_filename.is_none(), s.bg_model_auto)
                        .clicked()
                    {
                        cfg.background.model_filename = None;
                        actions.reload_background_worker = true;
                        actions.save_config_now = true;
                    }
                    for m in &caps.models {
                        let lbl = format!("{} {}", m.kind.badge(), m.filename);
                        let sel =
                            cfg.background.model_filename.as_deref() == Some(m.filename.as_str());
                        if ui.selectable_label(sel, lbl).clicked() {
                            cfg.background.model_filename = Some(m.filename.clone());
                            actions.reload_background_worker = true;
                            actions.save_config_now = true;
                        }
                    }
                });
            combo_resp.response.on_hover_text(&cur_model);
        });

        slider_with_reset(
            ui,
            s.bg_rvm_downsample,
            &mut cfg.background.rvm_downsample_ratio,
            0.125..=1.0,
            0.375,
            s.reset,
            actions,
        );
        if ui
            .checkbox(&mut cfg.background.use_rvm_foreground, s.bg_rvm_foreground)
            .changed()
        {
            actions.save_config_now = true;
        }
    }

    ui.separator();

    // 4. Output & Preview Mode
    let output_label = |m: BackgroundOutputMode| -> &'static str {
        match m {
            BackgroundOutputMode::SolidColor => "Solid Color (Green Screen)",
            BackgroundOutputMode::DualMaskMp4 => "Dual MP4 (Video + _mask.mp4)",
            BackgroundOutputMode::SideBySideMatte => "Side-by-Side Matte (2xW)",
            BackgroundOutputMode::Image => "Custom Image",
            BackgroundOutputMode::Blur => "Background Blur",
        }
    };
    ui.horizontal(|ui| {
        ui.label(s.bg_output_mode);
        let cw = ui.available_width().clamp(110.0, 195.0);
        egui::ComboBox::from_id_salt("bg_output_mode")
            .selected_text(output_label(cfg.background.output_mode))
            .width(cw)
            .truncate()
            .show_ui(ui, |ui| {
                for m in [
                    BackgroundOutputMode::SolidColor,
                    BackgroundOutputMode::DualMaskMp4,
                    BackgroundOutputMode::SideBySideMatte,
                    BackgroundOutputMode::Image,
                    BackgroundOutputMode::Blur,
                ] {
                    if ui
                        .selectable_label(cfg.background.output_mode == m, output_label(m))
                        .clicked()
                    {
                        cfg.background.output_mode = m;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    let preview_label = |m: BackgroundPreviewMode| -> &'static str {
        match m {
            BackgroundPreviewMode::MatchOutput => "Match Output",
            BackgroundPreviewMode::MaskOnly => "Mask Only (B&W)",
            BackgroundPreviewMode::MaskOverlay => "Mask Overlay (Debug)",
            BackgroundPreviewMode::CleanVideo => "Original Video",
        }
    };
    ui.horizontal(|ui| {
        ui.label(s.bg_preview_view);
        let cw = ui.available_width().clamp(110.0, 195.0);
        egui::ComboBox::from_id_salt("bg_preview_mode")
            .selected_text(preview_label(cfg.background.preview_mode))
            .width(cw)
            .truncate()
            .show_ui(ui, |ui| {
                for m in [
                    BackgroundPreviewMode::MatchOutput,
                    BackgroundPreviewMode::MaskOnly,
                    BackgroundPreviewMode::MaskOverlay,
                    BackgroundPreviewMode::CleanVideo,
                ] {
                    if ui
                        .selectable_label(cfg.background.preview_mode == m, preview_label(m))
                        .clicked()
                    {
                        cfg.background.preview_mode = m;
                        actions.save_config_now = true;
                    }
                }
            });
    });

    match cfg.background.output_mode {
        BackgroundOutputMode::SolidColor => {
            ui.horizontal_wrapped(|ui| {
                ui.label(s.bg_solid_color);
                if ui.button(s.bg_preset_green).clicked() {
                    cfg.background.solid_color_rgb = [0, 255, 0];
                    actions.save_config_now = true;
                }
                if ui.button(s.bg_preset_magenta).clicked() {
                    cfg.background.solid_color_rgb = [255, 0, 255];
                    actions.save_config_now = true;
                }
                if ui.button(s.bg_preset_blue).clicked() {
                    cfg.background.solid_color_rgb = [0, 0, 255];
                    actions.save_config_now = true;
                }
                let mut col = cfg.background.solid_color_rgb;
                if ui.color_edit_button_srgb(&mut col).changed() {
                    cfg.background.solid_color_rgb = col;
                    actions.save_config_now = true;
                }
            });
        }
        BackgroundOutputMode::Image => {
            ui.label(s.bg_image_file);
            ui.horizontal(|ui| {
                let mut path_str = cfg
                    .background
                    .background_image_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if ui
                    .add(egui::TextEdit::singleline(&mut path_str).desired_width(220.0))
                    .changed()
                {
                    cfg.background.background_image_path = if path_str.trim().is_empty() {
                        None
                    } else {
                        Some(std::path::PathBuf::from(path_str))
                    };
                    actions.reload_background_image = true;
                    actions.save_config_now = true;
                }
                if ui.button(s.browse).clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg"])
                        .pick_file()
                    {
                        cfg.background.background_image_path = Some(p);
                        actions.reload_background_image = true;
                        actions.save_config_now = true;
                    }
                }
            });
        }
        BackgroundOutputMode::Blur => {
            ui.horizontal(|ui| {
                ui.label(s.bg_blur_radius);
                if ui
                    .add(egui::Slider::new(&mut cfg.background.blur_radius, 3..=45))
                    .changed()
                {
                    actions.save_config_now = true;
                }
                if icon_button(ui, IconKind::Reset, None, false, None, None)
                    .on_hover_text(s.reset)
                    .clicked()
                {
                    cfg.background.blur_radius = 15;
                    actions.save_config_now = true;
                }
            });
        }
        BackgroundOutputMode::DualMaskMp4 | BackgroundOutputMode::SideBySideMatte => {}
    }

    if cfg.background.engine == BackgroundEngine::ClassicChromaKey {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(s.bg_chroma_key_color);
            let mut key = cfg.background.chroma_key_rgb;
            if ui.color_edit_button_srgb(&mut key).changed() {
                cfg.background.chroma_key_rgb = key;
                actions.save_config_now = true;
            }
        });
        slider_with_reset(
            ui,
            s.bg_chroma_similarity,
            &mut cfg.background.chroma_similarity,
            0.01..=1.0,
            0.22,
            s.reset,
            actions,
        );
        slider_with_reset(
            ui,
            s.bg_chroma_smoothness,
            &mut cfg.background.chroma_smoothness,
            0.0..=1.0,
            0.08,
            s.reset,
            actions,
        );
        slider_with_reset(
            ui,
            s.bg_chroma_spill,
            &mut cfg.background.chroma_spill_reduction,
            0.0..=1.0,
            0.50,
            s.reset,
            actions,
        );
    }

    ui.separator();
    ui.strong(s.bg_refinement);
    slider_with_reset(
        ui,
        s.bg_threshold,
        &mut cfg.background.threshold,
        0.0..=1.0,
        0.50,
        s.reset,
        actions,
    );
    slider_with_reset(
        ui,
        s.bg_softness,
        &mut cfg.background.softness,
        0.0..=1.0,
        0.12,
        s.reset,
        actions,
    );
    ui.horizontal(|ui| {
        ui.label(s.bg_edge_shift);
        if ui
            .add(egui::Slider::new(&mut cfg.background.edge_shift_px, -8..=8))
            .changed()
        {
            actions.save_config_now = true;
        }
        if icon_button(ui, IconKind::Reset, None, false, None, None)
            .on_hover_text(s.reset)
            .clicked()
        {
            cfg.background.edge_shift_px = 0;
            actions.save_config_now = true;
        }
    });
    slider_with_reset(
        ui,
        s.bg_temporal_smoothing,
        &mut cfg.background.temporal_smoothing,
        0.0..=0.95,
        0.0,
        s.reset,
        actions,
    );
    if ui
        .checkbox(&mut cfg.background.invert_mask, s.bg_invert_mask)
        .changed()
    {
        actions.save_config_now = true;
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn draw_tab_about(ui: &mut egui::Ui, s: &Strings, actions: &mut UiActions) {
    ui.heading(s.tab_about);
    ui.add_space(8.0);

    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.heading(format!("CaptureInput v{}", env!("CARGO_PKG_VERSION")));
        ui.add_space(4.0);
        ui.label(s.about_description);
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        egui::Grid::new("about_info_grid")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.strong(s.about_author);
                ui.label("Fabio Baccaglioni");
                ui.end_row();

                let website_url = "https://www.fabio.com.ar";
                ui.strong(s.about_website);
                if ui
                    .link("www.fabio.com.ar")
                    .on_hover_text(website_url)
                    .clicked()
                {
                    actions.open_url = Some(website_url.to_string());
                }
                ui.end_row();

                ui.strong(s.about_license);
                ui.label("GNU GPL v3.0 or later (GPL-3.0-or-later)");
                ui.end_row();

                let repo_url = "https://github.com/fabiomb/CaptureInput";
                ui.strong(s.about_repository);
                if ui
                    .link("github.com/fabiomb/CaptureInput")
                    .on_hover_text(repo_url)
                    .clicked()
                {
                    actions.open_url = Some(repo_url.to_string());
                }
                ui.end_row();
            });
    });
}
