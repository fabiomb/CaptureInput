use crate::config::{
    AppConfig, SourceChangeRecordingAction, SwitcherCaptureMode, SwitcherDockPosition,
    SwitcherTileSize,
};
use crate::recorder::RecorderStats;
use crate::ui::UiActions;
use crate::ui::i18n::{Strings, tr};
use crate::ui::icons::{IconKind, draw_icon, icon_button};
use crate::video::switcher::{SwitcherStateSnapshot, TileSnapshot, TileStatus};
use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Default)]
pub struct SwitcherUiState {
    pub popup_open: bool,
    textures: HashMap<String, (u64, egui::TextureHandle)>,
}

impl SwitcherUiState {
    pub fn sync_textures(&mut self, ctx: &egui::Context, snap: &SwitcherStateSnapshot) {
        let valid_ids: HashSet<&str> = snap.tiles.iter().map(|t| t.device_id.as_str()).collect();
        self.textures
            .retain(|id, _| valid_ids.contains(id.as_str()));

        for tile in &snap.tiles {
            let Some(ref thumb) = tile.thumbnail else {
                continue;
            };
            let needs_upload = self
                .textures
                .get(&tile.device_id)
                .is_none_or(|(seq, _)| *seq != thumb.sequence);
            if !needs_upload {
                continue;
            }

            let image = egui::ColorImage::from_rgba_unmultiplied(
                [thumb.width as usize, thumb.height as usize],
                &thumb.rgba,
            );
            if let Some((seq, handle)) = self.textures.get_mut(&tile.device_id) {
                handle.set(image, egui::TextureOptions::LINEAR);
                *seq = thumb.sequence;
            } else {
                let handle = ctx.load_texture(
                    format!("switcher_thumb_{}", tile.device_id),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.textures
                    .insert(tile.device_id.clone(), (thumb.sequence, handle));
            }
        }
    }
}

pub fn capture_mode_label(mode: SwitcherCaptureMode, s: &Strings) -> &'static str {
    match mode {
        SwitcherCaptureMode::RoundRobin => s.switcher_mode_round_robin,
        SwitcherCaptureMode::OnDemand => s.switcher_mode_on_demand,
        SwitcherCaptureMode::Live => s.switcher_mode_live,
    }
}

pub fn dock_position_label(pos: SwitcherDockPosition, s: &Strings) -> &'static str {
    match pos {
        SwitcherDockPosition::Hidden => s.switcher_dock_hidden,
        SwitcherDockPosition::Bottom => s.switcher_dock_bottom,
        SwitcherDockPosition::Left => s.switcher_dock_left,
    }
}

pub fn tile_size_label(sz: SwitcherTileSize, s: &Strings) -> &'static str {
    match sz {
        SwitcherTileSize::Small => s.switcher_tile_small,
        SwitcherTileSize::Medium => s.switcher_tile_medium,
        SwitcherTileSize::Large => s.switcher_tile_large,
    }
}

pub fn draw_switcher_popup(
    ctx: &egui::Context,
    ui_state: &mut SwitcherUiState,
    cfg: &mut AppConfig,
    snap: &SwitcherStateSnapshot,
    rec_stats: &RecorderStats,
    actions: &mut UiActions,
) {
    if !ui_state.popup_open {
        return;
    }

    let s = tr(cfg.general.language);
    let block_switch = rec_stats.is_recording
        && cfg.recording.on_source_change_while_recording
            == SourceChangeRecordingAction::BlockSwitch;

    // Handle Esc to close and keys 1..=9 for 1-key input switching
    let mut close_requested = false;
    let mut quick_pick_idx: Option<usize> = None;
    ctx.input(|i| {
        if i.key_pressed(egui::Key::Escape) {
            close_requested = true;
        }
        if !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command {
            let num_keys = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ];
            for (idx, k) in num_keys.iter().enumerate() {
                if i.key_pressed(*k) {
                    quick_pick_idx = Some(idx);
                    break;
                }
            }
        }
    });

    if let Some(idx) = quick_pick_idx {
        if !block_switch {
            if let Some(tile) = snap.tiles.get(idx) {
                actions.select_video_device = Some(Some(tile.device_id.clone()));
                if cfg.switcher.auto_close_popup_on_select {
                    ui_state.popup_open = false;
                    return;
                }
            }
        }
    }

    if close_requested {
        ui_state.popup_open = false;
        return;
    }

    let screen = ctx.content_rect();

    // Dimmed clickable backdrop
    egui::Area::new(egui::Id::unique("switcher_popup_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 8, 12, 165));
            if resp.clicked() {
                ui_state.popup_open = false;
            }
        });

    let tile_dims = cfg.switcher.tile_size.dimensions();
    let tile_w = tile_dims[0];
    let tile_h = tile_dims[1];
    let cols = match snap.tiles.len() {
        0..=4 => 2,
        5..=6 => 3,
        _ => 4,
    };
    let max_popup_w = (screen.width() * 0.92).max(320.0);
    let max_popup_h = (screen.height() * 0.86).max(240.0);
    let est_w = (cols as f32 * (tile_w + 18.0) + 28.0).clamp(440.0, max_popup_w);

    egui::Area::new(egui::Id::unique("switcher_popup_modal"))
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let panel_bg = ui.visuals().window_fill;
            let border_col = Color32::from_rgb(72, 92, 120);
            egui::Frame::new()
                .fill(panel_bg)
                .stroke(Stroke::new(1.5, border_col))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_width(est_w.min(max_popup_w));
                    ui.set_max_width(max_popup_w);
                    ui.set_max_height(max_popup_h);

                    let mut close_clicked = false;
                    draw_switcher_header(ui, cfg, snap, s, true, actions, &mut close_clicked);
                    if close_clicked {
                        ui_state.popup_open = false;
                    }
                    ui.separator();
                    ui.add_space(6.0);

                    if snap.tiles.is_empty() {
                        ui.centered_and_justified(|ui| {
                            ui.weak(s.switcher_no_devices);
                        });
                        return;
                    }

                    egui::ScrollArea::vertical()
                        .max_height((max_popup_h - 70.0).max(160.0))
                        .show(ui, |ui| {
                            egui::Grid::new("switcher_popup_grid")
                                .spacing([12.0, 12.0])
                                .show(ui, |ui| {
                                    for (idx, tile) in snap.tiles.iter().enumerate() {
                                        let clicked = draw_switcher_tile(
                                            ui,
                                            ui_state,
                                            cfg,
                                            tile,
                                            idx,
                                            tile_w,
                                            tile_h,
                                            block_switch,
                                            s,
                                        );
                                        if clicked {
                                            actions.select_video_device =
                                                Some(Some(tile.device_id.clone()));
                                            if cfg.switcher.auto_close_popup_on_select {
                                                ui_state.popup_open = false;
                                            }
                                        }
                                        if (idx + 1) % cols == 0 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        });
                });
        });
}

pub fn draw_switcher_dock(
    ui: &mut egui::Ui,
    ui_state: &mut SwitcherUiState,
    cfg: &mut AppConfig,
    snap: &SwitcherStateSnapshot,
    rec_stats: &RecorderStats,
    actions: &mut UiActions,
) {
    let pos = cfg.switcher.dock_position;
    if pos == SwitcherDockPosition::Hidden {
        return;
    }

    let s = tr(cfg.general.language);
    let block_switch = rec_stats.is_recording
        && cfg.recording.on_source_change_while_recording
            == SourceChangeRecordingAction::BlockSwitch;
    let [tile_w, tile_h] = cfg.switcher.tile_size.dimensions();

    match pos {
        SwitcherDockPosition::Hidden => {}
        SwitcherDockPosition::Bottom => {
            let panel_h = tile_h + 72.0;
            egui::Panel::bottom("switcher_dock")
                .exact_size(panel_h)
                .resizable(false)
                .show(ui, |ui| {
                    let mut close_clicked = false;
                    draw_switcher_header(ui, cfg, snap, s, false, actions, &mut close_clicked);
                    if close_clicked {
                        cfg.switcher.dock_position = SwitcherDockPosition::Hidden;
                        actions.save_config_now = true;
                        return;
                    }
                    ui.add_space(4.0);
                    if snap.tiles.is_empty() {
                        ui.weak(s.switcher_no_devices);
                        return;
                    }
                    egui::ScrollArea::horizontal()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                for (idx, tile) in snap.tiles.iter().enumerate() {
                                    if draw_switcher_tile(
                                        ui,
                                        ui_state,
                                        cfg,
                                        tile,
                                        idx,
                                        tile_w,
                                        tile_h,
                                        block_switch,
                                        s,
                                    ) {
                                        actions.select_video_device =
                                            Some(Some(tile.device_id.clone()));
                                    }
                                }
                            });
                        });
                });
        }
        SwitcherDockPosition::Left => {
            let panel_w = (tile_w + 30.0).clamp(180.0, 300.0);
            let card_w = (panel_w - 26.0).max(136.0);
            let card_h = card_w * (9.0 / 16.0);
            egui::Panel::left("switcher_dock")
                .exact_size(panel_w)
                .resizable(false)
                .show(ui, |ui| {
                    let mut close_clicked = false;
                    draw_switcher_header(ui, cfg, snap, s, false, actions, &mut close_clicked);
                    if close_clicked {
                        cfg.switcher.dock_position = SwitcherDockPosition::Hidden;
                        actions.save_config_now = true;
                        return;
                    }
                    ui.separator();
                    if snap.tiles.is_empty() {
                        ui.weak(s.switcher_no_devices);
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                for (idx, tile) in snap.tiles.iter().enumerate() {
                                    if draw_switcher_tile(
                                        ui,
                                        ui_state,
                                        cfg,
                                        tile,
                                        idx,
                                        card_w,
                                        card_h,
                                        block_switch,
                                        s,
                                    ) {
                                        actions.select_video_device =
                                            Some(Some(tile.device_id.clone()));
                                    }
                                }
                            });
                        });
                });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_switcher_header(
    ui: &mut egui::Ui,
    cfg: &mut AppConfig,
    snap: &SwitcherStateSnapshot,
    s: &Strings,
    in_popup: bool,
    actions: &mut UiActions,
    close_clicked: &mut bool,
) {
    let status_text = if snap.paused_for_recording {
        s.switcher_paused_rec.to_string()
    } else if let Some(idx) = snap.scanning_index {
        format!(
            "{} {}/{}...",
            s.switcher_scanning,
            idx,
            snap.total_scannable.max(1)
        )
    } else {
        s.switcher_idle.to_string()
    };

    let mode_col = match snap.capture_mode {
        SwitcherCaptureMode::RoundRobin => Color32::from_rgb(55, 130, 210),
        SwitcherCaptureMode::OnDemand => Color32::from_rgb(100, 115, 135),
        SwitcherCaptureMode::Live => Color32::from_rgb(38, 175, 115),
    };
    let draw_mode_pill = |ui: &mut egui::Ui| {
        egui::Frame::new()
            .fill(mode_col)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(capture_mode_label(snap.capture_mode, s))
                        .size(11.0)
                        .color(Color32::WHITE),
                );
            });
    };
    let draw_status = |ui: &mut egui::Ui, txt: &str| {
        if snap.paused_for_recording {
            ui.colored_label(Color32::from_rgb(240, 185, 60), txt);
        } else {
            ui.weak(txt);
        }
    };

    if !in_popup && cfg.switcher.dock_position == SwitcherDockPosition::Left {
        ui.horizontal(|ui| {
            ui.strong(truncate_name(s.switcher_title, 16));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, IconKind::CloseX, None, false, None, None)
                    .on_hover_text(s.switcher_close)
                    .clicked()
                {
                    *close_clicked = true;
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            draw_mode_pill(ui);
            if icon_button(ui, IconKind::Refresh, None, false, None, None)
                .on_hover_text(s.switcher_refresh)
                .clicked()
            {
                actions.refresh_switcher_previews = true;
            }
            if ui.button("Bottom").clicked() {
                cfg.switcher.dock_position = SwitcherDockPosition::Bottom;
                actions.save_config_now = true;
            }
            draw_status(ui, &status_text);
        });
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.strong(s.switcher_title);
        draw_mode_pill(ui);
        draw_status(ui, &status_text);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, IconKind::CloseX, None, false, None, None)
                .on_hover_text(s.switcher_close)
                .clicked()
            {
                *close_clicked = true;
            }

            let dock_btn_lbl = if in_popup {
                s.switcher_dock
            } else {
                match cfg.switcher.dock_position {
                    SwitcherDockPosition::Bottom => "Left",
                    SwitcherDockPosition::Left => "Bottom",
                    SwitcherDockPosition::Hidden => s.switcher_dock,
                }
            };
            if ui.button(dock_btn_lbl).clicked() {
                cfg.switcher.dock_position = if in_popup {
                    match cfg.switcher.dock_position {
                        SwitcherDockPosition::Hidden => SwitcherDockPosition::Bottom,
                        SwitcherDockPosition::Bottom => SwitcherDockPosition::Left,
                        SwitcherDockPosition::Left => SwitcherDockPosition::Hidden,
                    }
                } else {
                    match cfg.switcher.dock_position {
                        SwitcherDockPosition::Bottom => SwitcherDockPosition::Left,
                        _ => SwitcherDockPosition::Bottom,
                    }
                };
                actions.save_config_now = true;
            }

            if in_popup || cfg.switcher.dock_position == SwitcherDockPosition::Bottom {
                egui::ComboBox::from_id_salt(if in_popup {
                    "switcher_popup_mode"
                } else {
                    "switcher_dock_mode"
                })
                .selected_text(capture_mode_label(cfg.switcher.capture_mode, s))
                .width(108.0)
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
            }

            if icon_button(ui, IconKind::Refresh, None, false, None, None)
                .on_hover_text(s.switcher_refresh)
                .clicked()
            {
                actions.refresh_switcher_previews = true;
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_switcher_tile(
    ui: &mut egui::Ui,
    ui_state: &SwitcherUiState,
    cfg: &AppConfig,
    tile: &TileSnapshot,
    idx: usize,
    tile_w: f32,
    tile_h: f32,
    block_switch: bool,
    s: &Strings,
) -> bool {
    let footer_h = if cfg.switcher.show_device_resolution {
        36.0
    } else {
        22.0
    };
    let card_size = Vec2::new(tile_w + 8.0, tile_h + footer_h + 8.0);
    let sense = if block_switch && !tile.is_active {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (card_rect, resp) = ui.allocate_exact_size(card_size, sense);
    if !ui.is_rect_visible(card_rect) {
        return false;
    }

    let hovered = resp.hovered() && !block_switch;
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let painter = ui.painter();
    let card_bg = if tile.is_active {
        Color32::from_rgb(24, 38, 42)
    } else if hovered {
        Color32::from_rgb(34, 40, 50)
    } else {
        Color32::from_rgb(22, 25, 31)
    };
    let border = if tile.is_active {
        Stroke::new(2.5, Color32::from_rgb(38, 214, 158))
    } else if hovered {
        Stroke::new(1.5, Color32::from_rgb(110, 155, 225))
    } else {
        Stroke::new(1.0, Color32::from_rgb(52, 58, 70))
    };

    painter.rect(
        card_rect,
        CornerRadius::same(6),
        card_bg,
        border,
        egui::StrokeKind::Inside,
    );

    let img_rect = Rect::from_min_size(card_rect.min + Vec2::splat(4.0), Vec2::new(tile_w, tile_h));
    painter.rect_filled(
        img_rect,
        CornerRadius::same(4),
        Color32::from_rgb(12, 14, 18),
    );

    if let Some((_, tex)) = ui_state.textures.get(&tile.device_id) {
        let tex_sz = tex.resolution_vec2();
        let draw_rect = fit_rect_inside(img_rect, tex_sz);
        painter.image(
            tex.id(),
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let placeholder = match &tile.status {
            TileStatus::Scanning => s.switcher_scanning_badge,
            TileStatus::NoSignal => s.switcher_no_signal_badge,
            TileStatus::Busy => s.switcher_busy_badge,
            TileStatus::PausedRecording => s.switcher_paused_rec,
            TileStatus::Error(_) => "Error",
            _ => s.switcher_waiting_badge,
        };
        painter.text(
            img_rect.center(),
            egui::Align2::CENTER_CENTER,
            placeholder,
            egui::FontId::proportional(12.0),
            Color32::from_gray(165),
        );
    }

    // Top-left hotkey number badge [1]..[9]
    if cfg.switcher.show_hotkey_numbers && idx < 9 {
        draw_pill(
            painter,
            Pos2::new(img_rect.left() + 5.0, img_rect.top() + 5.0),
            egui::Align2::LEFT_TOP,
            None,
            &format!("[{}]", idx + 1),
            Color32::from_rgba_unmultiplied(10, 12, 16, 200),
            Color32::WHITE,
        );
    }

    // Bottom-left ACTIVE pill on active input
    if tile.is_active {
        draw_pill(
            painter,
            Pos2::new(img_rect.left() + 5.0, img_rect.bottom() - 5.0),
            egui::Align2::LEFT_BOTTOM,
            None,
            s.switcher_active_badge,
            Color32::from_rgb(24, 168, 118),
            Color32::WHITE,
        );
    }

    // Top-right status badge
    let now = Instant::now();
    let badge: Option<(Option<IconKind>, String, Color32)> = if tile.is_scanning {
        Some((
            Some(IconKind::Refresh),
            s.switcher_scanning_badge.to_string(),
            Color32::from_rgb(45, 115, 200),
        ))
    } else {
        match &tile.status {
            TileStatus::Live => Some((
                Some(IconKind::StatusDotFilled),
                s.switcher_live_badge.to_string(),
                Color32::from_rgb(26, 155, 95),
            )),
            TileStatus::Ready => {
                if cfg.switcher.show_last_updated_age {
                    let secs = tile
                        .last_updated
                        .map(|t| now.saturating_duration_since(t).as_secs())
                        .unwrap_or(0);
                    Some((
                        Some(IconKind::Refresh),
                        format!("{secs}s"),
                        Color32::from_rgba_unmultiplied(28, 34, 44, 210),
                    ))
                } else {
                    None
                }
            }
            TileStatus::PausedRecording => Some((
                Some(IconKind::PauseBars),
                s.switcher_paused_rec.to_string(),
                Color32::from_rgb(175, 120, 28),
            )),
            TileStatus::Busy => Some((
                Some(IconKind::WarningTriangle),
                s.switcher_busy_badge.to_string(),
                Color32::from_rgb(185, 88, 28),
            )),
            TileStatus::NoSignal => Some((
                Some(IconKind::StatusDotHollow),
                s.switcher_no_signal_badge.to_string(),
                Color32::from_rgb(145, 42, 42),
            )),
            TileStatus::Error(_) => Some((
                Some(IconKind::WarningTriangle),
                "ERR".to_string(),
                Color32::from_rgb(165, 36, 36),
            )),
            TileStatus::Idle | TileStatus::Scanning => None,
        }
    };
    if let Some((icon, txt, bg)) = badge {
        draw_pill(
            painter,
            Pos2::new(img_rect.right() - 5.0, img_rect.top() + 5.0),
            egui::Align2::RIGHT_TOP,
            icon,
            &txt,
            bg,
            Color32::WHITE,
        );
    }

    // Footer: device name + optional resolution
    let name_pos = Pos2::new(img_rect.left() + 2.0, img_rect.bottom() + 4.0);
    let max_chars = ((tile_w / 7.2) as usize).max(12);
    let short_name = truncate_name(&tile.device_name, max_chars);
    painter.text(
        name_pos,
        egui::Align2::LEFT_TOP,
        short_name,
        egui::FontId::proportional(12.5),
        Color32::from_gray(236),
    );

    if cfg.switcher.show_device_resolution {
        if let Some(ref res_lbl) = tile.resolution_label {
            painter.text(
                Pos2::new(img_rect.left() + 2.0, img_rect.bottom() + 20.0),
                egui::Align2::LEFT_TOP,
                res_lbl,
                egui::FontId::monospace(10.5),
                Color32::from_gray(160),
            );
        }
    }

    if tile.is_scanning {
        let spin_rect = Rect::from_center_size(
            Pos2::new(img_rect.right() - 14.0, img_rect.bottom() - 14.0),
            Vec2::splat(16.0),
        );
        ui.put(spin_rect, egui::Spinner::new().size(14.0));
    }

    let full_resp = if block_switch && !tile.is_active {
        resp.on_hover_text(format!(
            "{}\n{}",
            tile.device_name, s.switcher_blocked_rec_tooltip
        ))
    } else {
        resp.on_hover_text(&tile.device_name)
    };

    !block_switch && full_resp.clicked()
}

fn draw_pill(
    painter: &egui::Painter,
    anchor_pos: Pos2,
    align: egui::Align2,
    icon: Option<IconKind>,
    text: &str,
    bg: Color32,
    fg: Color32,
) {
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), fg);
    let pad = Vec2::new(5.0, 2.0);
    let icon_sz = 10.0;
    let icon_gap = if icon.is_some() { 4.0 } else { 0.0 };
    let icon_w = if icon.is_some() {
        icon_sz + icon_gap
    } else {
        0.0
    };
    let content_h = galley
        .size()
        .y
        .max(if icon.is_some() { icon_sz } else { 0.0 });
    let size = Vec2::new(icon_w + galley.size().x, content_h) + pad * 2.0;
    let rect = align.anchor_size(anchor_pos, size);
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    if let Some(kind) = icon {
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + pad.x, rect.center().y - icon_sz * 0.5),
            Vec2::splat(icon_sz),
        );
        draw_icon(painter, icon_rect, kind, fg);
    }
    painter.galley(
        Pos2::new(
            rect.left() + pad.x + icon_w,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
}

fn fit_rect_inside(container: Rect, content_size: Vec2) -> Rect {
    if content_size.x <= 0.0 || content_size.y <= 0.0 {
        return container;
    }
    let scale = (container.width() / content_size.x).min(container.height() / content_size.y);
    let fitted = content_size * scale;
    Rect::from_center_size(container.center(), fitted)
}

fn truncate_name(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
