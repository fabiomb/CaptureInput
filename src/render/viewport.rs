use crate::config::{AspectRatioOverride, ScaleMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CropPixels {
    pub top: u32,
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl ViewportRect {
    pub fn center(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportCamera {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Default for ViewportCamera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportParams {
    pub source_width: u32,
    pub source_height: u32,
    pub crop: CropPixels,
    pub rotation_deg: u16,
    pub scale_mode: ScaleMode,
    pub aspect_override: AspectRatioOverride,
    pub custom_aspect_w: f32,
    pub custom_aspect_h: f32,
    pub viewport: ViewportRect,
    pub zoom_min: f32,
    pub zoom_max: f32,
    pub clamp_pan: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportLayout {
    pub base_rect: ViewportRect,
    pub drawn_rect: ViewportRect,
    /// Normalized crop bounds in source texture UV space: [left, top, right, bottom]
    pub crop_uv: [f32; 4],
    pub cropped_size: (u32, u32),
    /// Logical dimensions after rotation (and before scaling)
    pub logical_size: (f32, f32),
}

pub fn compute_crop_uv(
    source_width: u32,
    source_height: u32,
    crop: CropPixels,
) -> ([f32; 4], (u32, u32)) {
    if source_width == 0 || source_height == 0 {
        return ([0.0, 0.0, 1.0, 1.0], (1, 1));
    }
    let left = crop.left.min(source_width.saturating_sub(1));
    let right_margin = crop.right.min(source_width.saturating_sub(left + 1));
    let top = crop.top.min(source_height.saturating_sub(1));
    let bottom_margin = crop.bottom.min(source_height.saturating_sub(top + 1));

    let cropped_w = (source_width - left - right_margin).max(1);
    let cropped_h = (source_height - top - bottom_margin).max(1);

    let u0 = left as f32 / source_width as f32;
    let v0 = top as f32 / source_height as f32;
    let u1 = (left + cropped_w) as f32 / source_width as f32;
    let v1 = (top + cropped_h) as f32 / source_height as f32;

    ([u0, v0, u1, v1], (cropped_w, cropped_h))
}

pub fn compute_base_rect(
    params: &ViewportParams,
) -> (ViewportRect, [f32; 4], (u32, u32), (f32, f32)) {
    let (crop_uv, (cw, ch)) =
        compute_crop_uv(params.source_width, params.source_height, params.crop);

    let rot = params.rotation_deg % 360;
    let (rot_w, rot_h) = if rot == 90 || rot == 270 {
        (ch as f32, cw as f32)
    } else {
        (cw as f32, ch as f32)
    };

    let target_aspect = params
        .aspect_override
        .ratio(params.custom_aspect_w, params.custom_aspect_h)
        .unwrap_or_else(|| (rot_w / rot_h.max(1.0)).max(0.01));

    let vp = params.viewport;
    let vp_w = vp.w.max(1.0);
    let vp_h = vp.h.max(1.0);
    let vp_aspect = vp_w / vp_h;

    let (base_w, base_h) = match params.scale_mode {
        ScaleMode::Fit => {
            if vp_aspect > target_aspect {
                (vp_h * target_aspect, vp_h)
            } else {
                (vp_w, vp_w / target_aspect)
            }
        }
        ScaleMode::Fill => {
            if vp_aspect > target_aspect {
                (vp_w, vp_w / target_aspect)
            } else {
                (vp_h * target_aspect, vp_h)
            }
        }
        ScaleMode::Stretch => (vp_w, vp_h),
        ScaleMode::Native1to1 => {
            if params.aspect_override == AspectRatioOverride::Auto {
                (rot_w, rot_h)
            } else {
                (rot_h * target_aspect, rot_h)
            }
        }
        ScaleMode::Integer => {
            let (nat_w, nat_h) = if params.aspect_override == AspectRatioOverride::Auto {
                (rot_w, rot_h)
            } else {
                (rot_h * target_aspect, rot_h)
            };
            let factor_w = (vp_w / nat_w.max(1.0)).floor();
            let factor_h = (vp_h / nat_h.max(1.0)).floor();
            let factor = factor_w.min(factor_h).max(1.0);
            (nat_w * factor, nat_h * factor)
        }
    };

    let base_rect = ViewportRect {
        x: vp.x + (vp_w - base_w) * 0.5,
        y: vp.y + (vp_h - base_h) * 0.5,
        w: base_w,
        h: base_h,
    };

    (base_rect, crop_uv, (cw, ch), (rot_w, rot_h))
}

pub fn clamp_camera_pan(
    camera: &mut ViewportCamera,
    base_rect: ViewportRect,
    viewport: ViewportRect,
) {
    let drawn_w = base_rect.w * camera.zoom;
    let drawn_h = base_rect.h * camera.zoom;
    let max_pan_x = ((drawn_w - viewport.w).abs() * 0.5).max(0.0);
    let max_pan_y = ((drawn_h - viewport.h).abs() * 0.5).max(0.0);

    // Also account for any offset between base_rect center and viewport center
    let base_c = base_rect.center();
    let vp_c = viewport.center();
    let dx = vp_c[0] - base_c[0];
    let dy = vp_c[1] - base_c[1];

    camera.pan[0] = (camera.pan[0] - dx).clamp(-max_pan_x, max_pan_x) + dx;
    camera.pan[1] = (camera.pan[1] - dy).clamp(-max_pan_y, max_pan_y) + dy;
}

pub fn compute_layout(params: &ViewportParams, camera: &mut ViewportCamera) -> ViewportLayout {
    camera.zoom = camera.zoom.clamp(params.zoom_min, params.zoom_max);
    let (base_rect, crop_uv, cropped_size, logical_size) = compute_base_rect(params);

    if params.clamp_pan {
        clamp_camera_pan(camera, base_rect, params.viewport);
    }

    let base_c = base_rect.center();
    let drawn_w = base_rect.w * camera.zoom;
    let drawn_h = base_rect.h * camera.zoom;
    let drawn_rect = ViewportRect {
        x: base_c[0] + camera.pan[0] - drawn_w * 0.5,
        y: base_c[1] + camera.pan[1] - drawn_h * 0.5,
        w: drawn_w,
        h: drawn_h,
    };

    ViewportLayout {
        base_rect,
        drawn_rect,
        crop_uv,
        cropped_size,
        logical_size,
    }
}

/// Adjusts `camera.zoom` and `camera.pan` so the texture point directly underneath `cursor_pos`
/// remains at the exact same screen coordinate before and after zooming.
pub fn zoom_at_cursor(
    camera: &mut ViewportCamera,
    params: &ViewportParams,
    cursor_pos: [f32; 2],
    requested_zoom: f32,
) {
    let old_zoom = camera.zoom.max(1e-4);
    let new_zoom = requested_zoom.clamp(params.zoom_min, params.zoom_max);
    if (new_zoom - old_zoom).abs() < 1e-6 {
        return;
    }

    let (base_rect, _, _, _) = compute_base_rect(params);
    let base_c = base_rect.center();
    let rel_x = cursor_pos[0] - base_c[0];
    let rel_y = cursor_pos[1] - base_c[1];
    let ratio = new_zoom / old_zoom;

    camera.pan[0] = rel_x - (rel_x - camera.pan[0]) * ratio;
    camera.pan[1] = rel_y - (rel_y - camera.pan[1]) * ratio;
    camera.zoom = new_zoom;

    if params.clamp_pan {
        clamp_camera_pan(camera, base_rect, params.viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_params(scale_mode: ScaleMode) -> ViewportParams {
        ViewportParams {
            source_width: 1920,
            source_height: 1080,
            crop: CropPixels::default(),
            rotation_deg: 0,
            scale_mode,
            aspect_override: AspectRatioOverride::Auto,
            custom_aspect_w: 4.0,
            custom_aspect_h: 3.0,
            viewport: ViewportRect {
                x: 0.0,
                y: 0.0,
                w: 1280.0,
                h: 960.0,
            },
            zoom_min: 0.25,
            zoom_max: 16.0,
            clamp_pan: true,
        }
    }

    #[test]
    fn scale_modes_fit_fill_stretch_native_integer() {
        // 16:9 inside 4:3 (1280x960)
        let (fit, _, _, _) = compute_base_rect(&default_params(ScaleMode::Fit));
        assert!((fit.w - 1280.0).abs() < 1e-3);
        assert!((fit.h - 720.0).abs() < 1e-3);
        assert!((fit.y - 120.0).abs() < 1e-3);

        let (fill, _, _, _) = compute_base_rect(&default_params(ScaleMode::Fill));
        assert!((fill.h - 960.0).abs() < 1e-3);
        assert!((fill.w - 960.0 * (16.0 / 9.0)).abs() < 1e-2);

        let (stretch, _, _, _) = compute_base_rect(&default_params(ScaleMode::Stretch));
        assert!((stretch.w - 1280.0).abs() < 1e-3);
        assert!((stretch.h - 960.0).abs() < 1e-3);

        let (native, _, _, _) = compute_base_rect(&default_params(ScaleMode::Native1to1));
        assert!((native.w - 1920.0).abs() < 1e-3);
        assert!((native.h - 1080.0).abs() < 1e-3);

        // Integer scaling of 640x480 inside 1920x1080 -> 2x = 1280x960
        let mut int_p = default_params(ScaleMode::Integer);
        int_p.source_width = 640;
        int_p.source_height = 480;
        int_p.viewport = ViewportRect {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1080.0,
        };
        let (integer, _, _, _) = compute_base_rect(&int_p);
        assert!((integer.w - 1280.0).abs() < 1e-3);
        assert!((integer.h - 960.0).abs() < 1e-3);
    }

    #[test]
    fn aspect_override_and_rotation_90_270() {
        let mut p = default_params(ScaleMode::Fit);
        // 720x480 stretched to 4:3 inside 1920x1080
        p.source_width = 720;
        p.source_height = 480;
        p.aspect_override = AspectRatioOverride::Ratio4x3;
        p.viewport = ViewportRect {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1080.0,
        };
        let (rect, _, _, _) = compute_base_rect(&p);
        assert!((rect.h - 1080.0).abs() < 1e-3);
        assert!((rect.w - 1440.0).abs() < 1e-3);

        // Rotation 90 deg on 1920x1080 Auto aspect -> 9:16 portrait
        let mut r = default_params(ScaleMode::Fit);
        r.rotation_deg = 90;
        r.viewport = ViewportRect {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 1000.0,
        };
        let (rot_rect, _, _, logical) = compute_base_rect(&r);
        assert_eq!(logical, (1080.0, 1920.0));
        assert!((rot_rect.h - 1000.0).abs() < 1e-3);
        assert!((rot_rect.w - 1000.0 * (1080.0 / 1920.0)).abs() < 1e-2);
    }

    #[test]
    fn zoom_at_cursor_keeps_point_under_cursor_invariant() {
        let mut p = default_params(ScaleMode::Fit);
        p.clamp_pan = false;
        let mut cam = ViewportCamera {
            zoom: 1.5,
            pan: [45.0, -30.0],
        };
        let cursor = [410.0, 320.0];

        let before = compute_layout(&p, &mut cam);
        let u_before = (cursor[0] - before.drawn_rect.x) / before.drawn_rect.w;
        let v_before = (cursor[1] - before.drawn_rect.y) / before.drawn_rect.h;

        zoom_at_cursor(&mut cam, &p, cursor, 3.25);

        let after = compute_layout(&p, &mut cam);
        let u_after = (cursor[0] - after.drawn_rect.x) / after.drawn_rect.w;
        let v_after = (cursor[1] - after.drawn_rect.y) / after.drawn_rect.h;

        assert!((u_before - u_after).abs() < 1e-5);
        assert!((v_before - v_after).abs() < 1e-5);
    }

    #[test]
    fn pan_clamping_keeps_image_within_bounds() {
        let p = default_params(ScaleMode::Fit);
        let mut cam = ViewportCamera {
            zoom: 2.0,
            pan: [99999.0, -99999.0],
        };
        let layout = compute_layout(&p, &mut cam);
        assert!(layout.drawn_rect.x <= p.viewport.x + 1e-3);
        assert!(layout.drawn_rect.right() >= p.viewport.right() - 1e-3);
        assert!(layout.drawn_rect.y <= p.viewport.y + 1e-3);
        assert!(layout.drawn_rect.bottom() >= p.viewport.bottom() - 1e-3);
    }
}
