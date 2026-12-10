use crate::audio::meter::{MeterSettings, StereoMeterSnapshot};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

pub fn draw_vu_meter(
    ui: &mut egui::Ui,
    snapshot: StereoMeterSnapshot,
    settings: MeterSettings,
    compact: bool,
    clip_label: &str,
) -> bool {
    let mut clear_clip_clicked = false;
    let bar_width = if compact { 170.0 } else { 220.0 };
    let bar_h = if compact { 6.0 } else { 8.0 };
    let gap = 2.0;
    let scale_h = if compact { 8.0 } else { 10.0 };
    let total_h = bar_h * 2.0 + gap + scale_h;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;

        // Channel labels L / R and meter bars allocation
        let (lbl_rect, _) = ui.allocate_exact_size(Vec2::new(10.0, total_h), Sense::hover());
        let (bars_rect, _) = ui.allocate_exact_size(Vec2::new(bar_width, total_h), Sense::hover());
        let p = ui.painter();
        let text_col = ui.visuals().text_color();
        p.text(
            Pos2::new(lbl_rect.left(), lbl_rect.top() + bar_h * 0.5),
            egui::Align2::LEFT_CENTER,
            "L",
            egui::FontId::monospace(8.5),
            text_col,
        );
        p.text(
            Pos2::new(lbl_rect.left(), lbl_rect.top() + bar_h + gap + bar_h * 0.5),
            egui::Align2::LEFT_CENTER,
            "R",
            egui::FontId::monospace(8.5),
            text_col,
        );

        let l_rect = Rect::from_min_size(bars_rect.min, Vec2::new(bar_width, bar_h));
        let r_rect = Rect::from_min_size(
            Pos2::new(bars_rect.min.x, bars_rect.min.y + bar_h + gap),
            Vec2::new(bar_width, bar_h),
        );

        draw_channel_bar(
            p,
            l_rect,
            snapshot.left.rms_db,
            snapshot.left.peak_db,
            snapshot.left.peak_hold_db,
            settings,
        );
        draw_channel_bar(
            p,
            r_rect,
            snapshot.right.rms_db,
            snapshot.right.peak_db,
            snapshot.right.peak_hold_db,
            settings,
        );

        // Scale ticks below R bar
        let tick_y = r_rect.bottom() + 1.0;
        let ticks = [-60.0f32, -36.0, -24.0, -12.0, -6.0, 0.0];
        for &db in &ticks {
            if db < settings.min_db - 0.1 {
                continue;
            }
            let t = db_to_norm(db, settings.min_db);
            let x = bars_rect.left() + t * bar_width;
            p.line_segment(
                [Pos2::new(x, tick_y), Pos2::new(x, tick_y + 2.0)],
                Stroke::new(1.0, Color32::from_gray(140)),
            );
            let align = if db == 0.0 {
                egui::Align2::RIGHT_TOP
            } else if (db - settings.min_db).abs() < 1.0 {
                egui::Align2::LEFT_TOP
            } else {
                egui::Align2::CENTER_TOP
            };
            p.text(
                Pos2::new(x, tick_y + 1.5),
                align,
                format!("{}", db as i32),
                egui::FontId::monospace(7.5),
                Color32::from_gray(155),
            );
        }

        // Clickable CLIP LED
        let any_clip = snapshot.left.clipped || snapshot.right.clipped;
        let clip_bg = if any_clip {
            Color32::from_rgb(220, 35, 35)
        } else {
            Color32::from_gray(50)
        };
        let clip_fg = if any_clip {
            Color32::WHITE
        } else {
            Color32::from_gray(140)
        };
        let btn = egui::Button::new(
            egui::RichText::new(clip_label)
                .monospace()
                .size(9.0)
                .color(clip_fg),
        )
        .fill(clip_bg)
        .min_size(Vec2::new(34.0, bar_h * 2.0 + gap));
        if ui.add(btn).clicked() {
            clear_clip_clicked = true;
        }
    });

    clear_clip_clicked
}

fn db_to_norm(db: f32, min_db: f32) -> f32 {
    let span = (0.0 - min_db).max(1.0);
    ((db - min_db) / span).clamp(0.0, 1.0)
}

fn draw_channel_bar(
    painter: &egui::Painter,
    rect: Rect,
    rms_db: f32,
    peak_db: f32,
    peak_hold_db: f32,
    s: MeterSettings,
) {
    // Background track
    painter.rect_filled(rect, 1.0, Color32::from_rgb(24, 26, 30));

    let norm_yellow = db_to_norm(s.yellow_db, s.min_db);
    let norm_red = db_to_norm(s.red_db, s.min_db);

    // Draw peak/RMS fill in 3 colored zones (green / yellow / red)
    let fill_norm = db_to_norm(rms_db.max(peak_db * 0.35 + rms_db * 0.65), s.min_db);
    let w = rect.width();

    let zones: [(f32, f32, Color32); 3] = [
        (0.0, norm_yellow, Color32::from_rgb(46, 204, 80)),
        (norm_yellow, norm_red, Color32::from_rgb(241, 196, 15)),
        (norm_red, 1.0, Color32::from_rgb(231, 60, 50)),
    ];

    for (z_start, z_end, color) in zones {
        let end = fill_norm.min(z_end);
        if end > z_start {
            let x0 = rect.left() + z_start * w;
            let x1 = rect.left() + end * w;
            let seg = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom()));
            painter.rect_filled(seg, 0.0, color);
        }
    }

    // Subtle dim overlay for RMS vs Peak differentiation
    let rms_norm = db_to_norm(rms_db, s.min_db);
    if fill_norm > rms_norm {
        let dim_rect = Rect::from_min_max(
            Pos2::new(rect.left() + rms_norm * w, rect.top()),
            Pos2::new(rect.left() + fill_norm * w, rect.bottom()),
        );
        painter.rect_filled(dim_rect, 0.0, Color32::from_black_alpha(70));
    }

    // Peak Hold white vertical tick
    let hold_norm = db_to_norm(peak_hold_db, s.min_db);
    if hold_norm > 0.005 {
        let hx = (rect.left() + hold_norm * w).clamp(rect.left() + 1.0, rect.right() - 1.0);
        painter.line_segment(
            [Pos2::new(hx, rect.top()), Pos2::new(hx, rect.bottom())],
            Stroke::new(1.5, Color32::WHITE),
        );
    }

    painter.rect_stroke(
        rect,
        1.0,
        Stroke::new(0.5, Color32::from_gray(70)),
        egui::StrokeKind::Inside,
    );
}
