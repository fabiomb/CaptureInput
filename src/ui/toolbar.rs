use crate::audio::AudioDeviceInfo;
use crate::config::{AppConfig, AudioInputMode, ScaleMode};
use crate::recorder::RecorderStats;
use crate::ui::UiActions;
use crate::ui::i18n::tr;
use crate::ui::icons::{IconKind, icon_button};
use crate::video::VideoDeviceInfo;
use eframe::egui::{self, Color32};

#[allow(clippy::too_many_arguments)]
pub fn draw_toolbar(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    video_devices: &[VideoDeviceInfo],
    active_video_id: Option<&str>,
    audio_devices: &[AudioDeviceInfo],
    paired_audio_id: Option<&str>,
    active_audio_id: Option<&str>,
    zoom: f32,
    is_fullscreen: bool,
    settings_open: bool,
    switcher_active: bool,
    rec_stats: &RecorderStats,
    actions: &mut UiActions,
) {
    let s = tr(cfg.general.language);
    let block_switch = rec_stats.is_recording
        && cfg.recording.on_source_change_while_recording
            == crate::config::SourceChangeRecordingAction::BlockSwitch;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        // Video Source dropdown
        ui.label(s.video_source);
        let cur_v_name = active_video_id
            .and_then(|id| video_devices.iter().find(|d| d.id == id))
            .map(|d| d.name.as_str())
            .unwrap_or(s.no_device);

        ui.add_enabled_ui(!block_switch, |ui| {
            egui::ComboBox::from_id_salt("toolbar_video_src")
                .selected_text(truncate_label(cur_v_name, 22))
                .width(160.0)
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
        });

        if icon_button(ui, IconKind::Refresh, None, false, None, None)
            .on_hover_text(s.refresh)
            .clicked()
        {
            actions.refresh_devices = true;
        }

        if icon_button(
            ui,
            IconKind::SwitcherGrid,
            None,
            switcher_active,
            None,
            None,
        )
        .on_hover_text(format!(
            "{} ({})",
            s.switcher_tooltip, cfg.hotkeys.toggle_switcher
        ))
        .clicked()
        {
            actions.toggle_switcher_popup = true;
        }

        ui.separator();

        // Audio Source dropdown
        ui.label(s.audio_source);
        let cur_a_label = match cfg.audio.input_mode {
            AudioInputMode::Disabled => s.audio_disabled.to_string(),
            AudioInputMode::AutoPaired => {
                if let Some(pid) = paired_audio_id {
                    let pname = audio_devices
                        .iter()
                        .find(|d| d.id == pid)
                        .map(|d| d.name.as_str())
                        .unwrap_or("Audio");
                    format!("{} {}", s.paired_tag, truncate_label(pname, 14))
                } else if let Some(aid) = active_audio_id {
                    let aname = audio_devices
                        .iter()
                        .find(|d| d.id == aid)
                        .map(|d| d.name.as_str())
                        .unwrap_or("Default");
                    truncate_label(aname, 18)
                } else {
                    s.auto.to_string()
                }
            }
            AudioInputMode::Manual => active_audio_id
                .and_then(|id| audio_devices.iter().find(|d| d.id == id))
                .map(|d| truncate_label(&d.name, 18))
                .unwrap_or_else(|| s.no_device.to_string()),
        };

        egui::ComboBox::from_id_salt("toolbar_audio_src")
            .selected_text(cur_a_label)
            .width(150.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        cfg.audio.input_mode == AudioInputMode::AutoPaired,
                        format!("{} {}", s.auto, s.paired_tag),
                    )
                    .clicked()
                {
                    cfg.audio.input_mode = AudioInputMode::AutoPaired;
                    actions.restart_audio_source = true;
                    actions.save_config_now = true;
                }
                if ui
                    .selectable_label(
                        cfg.audio.input_mode == AudioInputMode::Disabled,
                        s.audio_disabled,
                    )
                    .clicked()
                {
                    cfg.audio.input_mode = AudioInputMode::Disabled;
                    actions.restart_audio_source = true;
                    actions.save_config_now = true;
                }
                ui.separator();
                for dev in audio_devices {
                    let is_paired = paired_audio_id == Some(dev.id.as_str());
                    let label = if is_paired {
                        format!("{} {}", s.paired_tag, dev.name)
                    } else {
                        dev.name.clone()
                    };
                    let selected = cfg.audio.input_mode == AudioInputMode::Manual
                        && cfg.audio.manual_input_device_id.as_deref() == Some(dev.id.as_str());
                    if ui.selectable_label(selected, label).clicked() {
                        cfg.audio.input_mode = AudioInputMode::Manual;
                        cfg.audio.manual_input_device_id = Some(dev.id.clone());
                        actions.restart_audio_source = true;
                        actions.save_config_now = true;
                    }
                }
            });

        // Monitor toggle + volume
        let mon_icon = if !cfg.audio.monitor_enabled || cfg.audio.monitor_muted {
            IconKind::SpeakerMuted
        } else if cfg.audio.monitor_volume < 0.5 {
            IconKind::SpeakerLow
        } else {
            IconKind::SpeakerOn
        };
        if icon_button(
            ui,
            mon_icon,
            None,
            cfg.audio.monitor_enabled && !cfg.audio.monitor_muted,
            None,
            None,
        )
        .on_hover_text(s.monitor)
        .clicked()
        {
            actions.toggle_monitor = true;
        }
        if cfg.audio.monitor_enabled {
            ui.add_sized(
                [56.0, 18.0],
                egui::Slider::new(&mut cfg.audio.monitor_volume, 0.0..=2.0)
                    .show_value(false)
                    .step_by(0.02),
            )
            .on_hover_text(format!(
                "{}: {:.0}%",
                s.monitor_volume,
                cfg.audio.monitor_volume * 100.0
            ));
        }

        ui.separator();

        // Quick Scale + Zoom
        for (mode, lbl) in [
            (ScaleMode::Fit, s.fit),
            (ScaleMode::Fill, s.fill),
            (ScaleMode::Native1to1, s.native_1to1),
        ] {
            if ui
                .selectable_label(cfg.view.scale_mode == mode, lbl)
                .clicked()
            {
                cfg.view.scale_mode = mode;
                actions.save_config_now = true;
            }
        }

        if ui.button("-").clicked() {
            actions.zoom_out = true;
        }
        if ui
            .button(format!("{:.0}%", zoom * 100.0))
            .on_hover_text("Reset Zoom")
            .clicked()
        {
            actions.zoom_reset = true;
        }
        if ui.button("+").clicked() {
            actions.zoom_in = true;
        }

        ui.separator();

        if icon_button(
            ui,
            IconKind::Pin,
            Some(s.always_on_top),
            cfg.view.always_on_top,
            None,
            None,
        )
        .clicked()
        {
            actions.toggle_always_on_top = true;
        }
        if icon_button(
            ui,
            IconKind::Fullscreen,
            Some(s.fullscreen),
            is_fullscreen,
            None,
            None,
        )
        .clicked()
        {
            actions.toggle_fullscreen = true;
        }
        if icon_button(
            ui,
            IconKind::PersonMask,
            Some(s.bg_mask_btn),
            cfg.background.enabled,
            None,
            None,
        )
        .on_hover_text(s.bg_enable_mask)
        .clicked()
        {
            actions.toggle_background_mask = true;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(
                ui,
                IconKind::Gear,
                Some(s.settings),
                settings_open,
                None,
                None,
            )
            .clicked()
            {
                actions.toggle_settings = true;
            }

            if icon_button(ui, IconKind::Camera, Some(s.snap), false, None, None).clicked() {
                actions.take_snapshot = true;
            }

            if rec_stats.is_recording {
                let secs = rec_stats.elapsed.as_secs();
                let hh = secs / 3600;
                let mm = (secs % 3600) / 60;
                let ss = secs % 60;
                // Subtle pulse at 1Hz
                let pulse = (ui.ctx().input(|i| i.time) * 2.0).sin() > 0.0;
                let rec_icon = if pulse {
                    IconKind::StopSquare
                } else {
                    IconKind::RecRing
                };
                let label = format!("{} {hh:02}:{mm:02}:{ss:02}", s.stop);
                if icon_button(
                    ui,
                    rec_icon,
                    Some(&label),
                    true,
                    Some(Color32::from_rgb(195, 32, 32)),
                    Some(Color32::WHITE),
                )
                .clicked()
                {
                    actions.toggle_recording = true;
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            } else if icon_button(
                ui,
                IconKind::RecDot,
                Some(s.rec),
                false,
                Some(Color32::from_rgb(150, 28, 28)),
                Some(Color32::WHITE),
            )
            .clicked()
            {
                actions.toggle_recording = true;
            }
        });
    });
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
