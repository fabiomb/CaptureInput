use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Stroke, Vec2};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Refresh,
    SpeakerOn,
    SpeakerLow,
    SpeakerMuted,
    Pin,
    Fullscreen,
    Camera,
    Gear,
    Reset,
    RecDot,
    RecRing,
    StopSquare,
    PersonMask,
    SwitcherGrid,
    CloseX,
    StatusDotFilled,
    StatusDotHollow,
    PauseBars,
    WarningTriangle,
}

pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.42;
    let stroke = Stroke::new((r * 0.24).clamp(1.2, 2.0), color);

    match kind {
        IconKind::Refresh => {
            // 270-degree arc + arrowhead
            let steps = 16;
            let start_a = -0.35;
            let end_a = start_a + TAU * 0.78;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let a = start_a + (end_a - start_a) * (i as f32 / steps as f32);
                pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
            }
            painter.add(egui::Shape::line(pts, stroke));
            let tip = Pos2::new(c.x + start_a.cos() * r, c.y + start_a.sin() * r);
            painter.line_segment([tip, tip + Vec2::new(-r * 0.45, -r * 0.15)], stroke);
            painter.line_segment([tip, tip + Vec2::new(-r * 0.05, r * 0.45)], stroke);
        }
        IconKind::Reset => {
            // Counter-clockwise arc + arrowhead on top-left
            let steps = 16;
            let start_a = -2.2;
            let end_a = 1.6;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let a = start_a + (end_a - start_a) * (i as f32 / steps as f32);
                pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
            }
            painter.add(egui::Shape::line(pts, stroke));
            let tip = Pos2::new(c.x + start_a.cos() * r, c.y + start_a.sin() * r);
            painter.line_segment([tip, tip + Vec2::new(r * 0.45, -r * 0.10)], stroke);
            painter.line_segment([tip, tip + Vec2::new(r * 0.05, r * 0.42)], stroke);
        }
        IconKind::SpeakerOn | IconKind::SpeakerLow | IconKind::SpeakerMuted => {
            // Speaker cone on left half
            let cone = vec![
                Pos2::new(c.x - r * 0.9, c.y - r * 0.35),
                Pos2::new(c.x - r * 0.45, c.y - r * 0.35),
                Pos2::new(c.x + r * 0.05, c.y - r * 0.78),
                Pos2::new(c.x + r * 0.05, c.y + r * 0.78),
                Pos2::new(c.x - r * 0.45, c.y + r * 0.35),
                Pos2::new(c.x - r * 0.9, c.y + r * 0.35),
            ];
            painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));

            match kind {
                IconKind::SpeakerOn => {
                    draw_arc(
                        painter,
                        Pos2::new(c.x + r * 0.15, c.y),
                        r * 0.45,
                        -0.75,
                        0.75,
                        stroke,
                    );
                    draw_arc(
                        painter,
                        Pos2::new(c.x + r * 0.15, c.y),
                        r * 0.80,
                        -0.85,
                        0.85,
                        stroke,
                    );
                }
                IconKind::SpeakerLow => {
                    draw_arc(
                        painter,
                        Pos2::new(c.x + r * 0.15, c.y),
                        r * 0.45,
                        -0.75,
                        0.75,
                        stroke,
                    );
                }
                IconKind::SpeakerMuted => {
                    let s = r * 0.55;
                    let xc = Pos2::new(c.x + r * 0.58, c.y);
                    painter.line_segment(
                        [
                            Pos2::new(xc.x - s * 0.5, xc.y - s * 0.5),
                            Pos2::new(xc.x + s * 0.5, xc.y + s * 0.5),
                        ],
                        stroke,
                    );
                    painter.line_segment(
                        [
                            Pos2::new(xc.x + s * 0.5, xc.y - s * 0.5),
                            Pos2::new(xc.x - s * 0.5, xc.y + s * 0.5),
                        ],
                        stroke,
                    );
                }
                _ => {}
            }
        }
        IconKind::Pin => {
            // Upright pushpin: top cap + body + needle
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, c.y - r * 0.75),
                    Pos2::new(c.x + r * 0.45, c.y - r * 0.75),
                ],
                stroke,
            );
            let body = Rect::from_min_max(
                Pos2::new(c.x - r * 0.30, c.y - r * 0.70),
                Pos2::new(c.x + r * 0.30, c.y + r * 0.05),
            );
            painter.rect_filled(body, 1.0, color);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.55, c.y + r * 0.15),
                    Pos2::new(c.x + r * 0.55, c.y + r * 0.15),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y + r * 0.15),
                    Pos2::new(c.x, c.y + r * 0.85),
                ],
                stroke,
            );
        }
        IconKind::Fullscreen => {
            let d = r * 0.85;
            let k = r * 0.42;
            // Top-left
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d + k), Pos2::new(c.x - d, c.y - d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x - d + k, c.y - d)],
                stroke,
            );
            // Top-right
            painter.line_segment(
                [Pos2::new(c.x + d - k, c.y - d), Pos2::new(c.x + d, c.y - d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x + d, c.y - d + k)],
                stroke,
            );
            // Bottom-left
            painter.line_segment(
                [Pos2::new(c.x - d, c.y + d - k), Pos2::new(c.x - d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x - d + k, c.y + d)],
                stroke,
            );
            // Bottom-right
            painter.line_segment(
                [Pos2::new(c.x + d - k, c.y + d), Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + d, c.y + d), Pos2::new(c.x + d, c.y + d - k)],
                stroke,
            );
        }
        IconKind::Camera => {
            // Camera body + top viewfinder + lens ring
            let body = Rect::from_min_max(
                Pos2::new(c.x - r * 0.95, c.y - r * 0.45),
                Pos2::new(c.x + r * 0.95, c.y + r * 0.72),
            );
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
            let hump = Rect::from_min_max(
                Pos2::new(c.x - r * 0.35, c.y - r * 0.78),
                Pos2::new(c.x + r * 0.35, c.y - r * 0.45),
            );
            painter.rect_filled(hump, 1.0, color);
            painter.circle_stroke(Pos2::new(c.x, c.y + r * 0.14), r * 0.34, stroke);
        }
        IconKind::Gear => {
            painter.circle_stroke(c, r * 0.50, stroke);
            painter.circle_filled(c, r * 0.18, color);
            for i in 0..8 {
                let a = (i as f32) * (TAU / 8.0);
                let p0 = Pos2::new(c.x + a.cos() * r * 0.56, c.y + a.sin() * r * 0.56);
                let p1 = Pos2::new(c.x + a.cos() * r * 0.92, c.y + a.sin() * r * 0.92);
                painter.line_segment([p0, p1], stroke);
            }
        }
        IconKind::RecDot => {
            painter.circle_filled(c, r * 0.72, color);
        }
        IconKind::RecRing => {
            painter.circle_stroke(c, r * 0.68, stroke);
        }
        IconKind::StopSquare => {
            let sq = Rect::from_center_size(c, Vec2::splat(r * 1.25));
            painter.rect_filled(sq, 1.0, color);
        }
        IconKind::PersonMask => {
            // Frame outline + head + shoulders silhouette
            let frame = Rect::from_center_size(c, Vec2::splat(r * 1.8));
            painter.rect_stroke(frame, 2.0, stroke, egui::StrokeKind::Inside);
            painter.circle_filled(Pos2::new(c.x, c.y - r * 0.25), r * 0.30, color);
            let shoulders = Rect::from_min_max(
                Pos2::new(c.x - r * 0.52, c.y + r * 0.14),
                Pos2::new(c.x + r * 0.52, c.y + r * 0.72),
            );
            painter.rect_filled(shoulders, r * 0.25, color);
        }
        IconKind::SwitcherGrid => {
            let gap = r * 0.16;
            let cell = r * 0.72;
            let offsets = [
                Vec2::new(-gap - cell, -gap - cell),
                Vec2::new(gap, -gap - cell),
                Vec2::new(-gap - cell, gap),
                Vec2::new(gap, gap),
            ];
            for off in offsets {
                let cell_rect = Rect::from_min_size(c + off, Vec2::splat(cell));
                painter.rect_stroke(cell_rect, 1.2, stroke, egui::StrokeKind::Inside);
            }
        }
        IconKind::CloseX => {
            let d = r * 0.68;
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)],
                stroke,
            );
        }
        IconKind::StatusDotFilled => {
            painter.circle_filled(c, r * 0.62, color);
        }
        IconKind::StatusDotHollow => {
            painter.circle_stroke(c, r * 0.58, stroke);
        }
        IconKind::PauseBars => {
            let bar_w = (r * 0.34).max(1.5);
            let bar_h = r * 1.25;
            let gap = r * 0.22;
            let left = Rect::from_min_size(
                Pos2::new(c.x - gap - bar_w, c.y - bar_h * 0.5),
                Vec2::new(bar_w, bar_h),
            );
            let right = Rect::from_min_size(
                Pos2::new(c.x + gap, c.y - bar_h * 0.5),
                Vec2::new(bar_w, bar_h),
            );
            painter.rect_filled(left, 0.5, color);
            painter.rect_filled(right, 0.5, color);
        }
        IconKind::WarningTriangle => {
            let top = Pos2::new(c.x, c.y - r * 0.80);
            let bl = Pos2::new(c.x - r * 0.85, c.y + r * 0.72);
            let br = Pos2::new(c.x + r * 0.85, c.y + r * 0.72);
            painter.line_segment([top, bl], stroke);
            painter.line_segment([bl, br], stroke);
            painter.line_segment([br, top], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x, c.y - r * 0.28),
                    Pos2::new(c.x, c.y + r * 0.18),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.45), (r * 0.14).max(1.0), color);
        }
    }
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
) {
    let steps = 8;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start_angle + (end_angle - start_angle) * (i as f32 / steps as f32);
            Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
}

pub fn icon_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    label: Option<&str>,
    selected: bool,
    fill_override: Option<Color32>,
    text_override: Option<Color32>,
) -> Response {
    let icon_sz = 14.0;
    let pad = ui.spacing().button_padding;
    let font_id = egui::TextStyle::Button.resolve(ui.style());

    let galley = label.map(|txt| {
        ui.painter().layout_no_wrap(
            txt.to_string(),
            font_id,
            text_override.unwrap_or_else(|| ui.visuals().text_color()),
        )
    });

    let gap = if galley.is_some() { 5.0 } else { 0.0 };
    let text_w = galley.as_ref().map(|g| g.size().x).unwrap_or(0.0);
    let text_h = galley.as_ref().map(|g| g.size().y).unwrap_or(0.0);
    let inner_w = icon_sz + gap + text_w;
    let inner_h = icon_sz.max(text_h);
    let desired = Vec2::new(inner_w + pad.x * 2.0, inner_h + pad.y * 2.0);

    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        let bg = fill_override.unwrap_or(visuals.weak_bg_fill);
        let stroke = if fill_override.is_some() {
            Stroke::NONE
        } else {
            visuals.bg_stroke
        };
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            bg,
            stroke,
            egui::StrokeKind::Inside,
        );

        let fg = text_override.unwrap_or(visuals.fg_stroke.color);
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + pad.x, rect.center().y - icon_sz * 0.5),
            Vec2::splat(icon_sz),
        );
        draw_icon(ui.painter(), icon_rect, kind, fg);

        if let Some(g) = galley {
            let text_pos = Pos2::new(icon_rect.right() + gap, rect.center().y - g.size().y * 0.5);
            ui.painter().galley(text_pos, g, fg);
        }
    }
    response
}
