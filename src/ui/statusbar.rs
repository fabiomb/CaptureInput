use crate::audio::meter::{MeterSettings, StereoMeterSnapshot};
use crate::config::{AppConfig, MeterPlacement};
use crate::recorder::RecorderStats;
use crate::ui::UiActions;
use crate::ui::i18n::tr;
use crate::ui::vu_meter::draw_vu_meter;
use crate::video::VideoFrame;
use eframe::egui::{self, Color32, RichText};

#[allow(clippy::too_many_arguments)]
pub fn draw_statusbar(
    ui: &mut egui::Ui,
    cfg: &AppConfig,
    meter_snap: StereoMeterSnapshot,
    meter_settings: MeterSettings,
    latest_frame: Option<&VideoFrame>,
    capture_fps: f32,
    zoom: f32,
    dropped_frames: u64,
    rec_stats: &RecorderStats,
    actions: &mut UiActions,
) {
    let s = tr(cfg.general.language);
    ui.horizontal(|ui| {
        if matches!(
            cfg.audio.meter_placement,
            MeterPlacement::Statusbar | MeterPlacement::Both
        ) {
            if draw_vu_meter(ui, meter_snap, meter_settings, true, s.clip) {
                actions.clear_clip = true;
            }
            ui.separator();
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if rec_stats.is_recording {
                let mb = rec_stats.bytes_written as f64 / (1024.0 * 1024.0);
                ui.label(
                    RichText::new(format!("REC {mb:.1} MB · {dropped_frames} {}", s.drops))
                        .color(Color32::from_rgb(245, 95, 95))
                        .monospace()
                        .size(11.5),
                );
                ui.separator();
            }

            let telemetry = if let Some(f) = latest_frame {
                format!(
                    "{}x{} @ {:.1} fps · {} · {} {:.0}%",
                    f.width,
                    f.height,
                    capture_fps,
                    f.format.label(),
                    s.zoom_label,
                    zoom * 100.0
                )
            } else {
                format!("--x-- · {} {:.0}%", s.zoom_label, zoom * 100.0)
            };
            ui.label(RichText::new(telemetry).monospace().size(11.5));
        });
    });
}
