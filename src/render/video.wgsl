struct VideoUniforms {
    crop_uv: vec4<f32>,
    dst_ndc: vec4<f32>,
    tex_size: vec2<f32>,
    viewport_size: vec2<f32>,
    pixel_format: u32,
    color_space: u32,
    color_range: u32,
    deinterlace_mode: u32,
    field_parity: u32,
    filter_mode: u32,
    rotation: u32,
    flags: u32,
    brightness: f32,
    contrast: f32,
    saturation: f32,
    gamma: f32,
    bg_mode: u32,
    chroma_mode: u32,
    _bg_pad0: u32,
    _bg_pad1: u32,
    bg_color_rgb: vec4<f32>,
    chroma_params: vec4<f32>,
    chroma_params2: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: VideoUniforms;

@group(0) @binding(1)
var tex_y_or_rgba: texture_2d<f32>;

@group(0) @binding(2)
var tex_uv: texture_2d<f32>;

@group(0) @binding(3)
var samp_linear: sampler;

@group(0) @binding(4)
var samp_nearest: sampler;

@group(0) @binding(5)
var tex_mask: texture_2d<f32>;

@group(0) @binding(6)
var tex_bg: texture_2d<f32>;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var positions = array<vec2<f32>, 4>(
        vec2<f32>(u.dst_ndc.x, u.dst_ndc.w),
        vec2<f32>(u.dst_ndc.z, u.dst_ndc.w),
        vec2<f32>(u.dst_ndc.x, u.dst_ndc.y),
        vec2<f32>(u.dst_ndc.z, u.dst_ndc.y)
    );
    var uvs = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0)
    );

    var uv = uvs[idx];

    // Apply flip_h / flip_v in normalized output space
    if ((u.flags & 1u) != 0u) {
        uv.x = 1.0 - uv.x;
    }
    if ((u.flags & 2u) != 0u) {
        uv.y = 1.0 - uv.y;
    }

    // Apply rotation (0, 90, 180, 270 clockwise)
    var rot_uv = uv;
    if (u.rotation == 90u) {
        rot_uv = vec2<f32>(uv.y, 1.0 - uv.x);
    } else if (u.rotation == 180u) {
        rot_uv = vec2<f32>(1.0 - uv.x, 1.0 - uv.y);
    } else if (u.rotation == 270u) {
        rot_uv = vec2<f32>(1.0 - uv.y, uv.x);
    }

    // Map into cropped UV region [left, top, right, bottom]
    let mapped_uv = vec2<f32>(
        mix(u.crop_uv.x, u.crop_uv.z, rot_uv.x),
        mix(u.crop_uv.y, u.crop_uv.w, rot_uv.y)
    );

    var out: VertexOut;
    out.pos = vec4<f32>(positions[idx], 0.0, 1.0);
    out.uv = mapped_uv;
    return out;
}

fn compute_sample_uv(uv: vec2<f32>) -> vec2<f32> {
    if (u.filter_mode == 2u) {
        // Sharp bilinear anti-aliased nearest-like scaling
        let texel = uv * u.tex_size - 0.5;
        let f = fract(texel);
        let scale = max(u.viewport_size / max(u.tex_size, vec2<f32>(1.0)), vec2<f32>(1.0));
        let region = clamp((f - 0.5) * scale + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        return (floor(texel) + region + 0.5) / max(u.tex_size, vec2<f32>(1.0));
    }
    return uv;
}

fn deinterlace_uv(uv: vec2<f32>) -> vec2<f32> {
    if (u.deinterlace_mode == 1u || u.deinterlace_mode == 2u) {
        let h = max(u.tex_size.y, 2.0);
        let y_px = uv.y * h;
        let field_shift = select(0.5, 1.5, (u.deinterlace_mode == 2u) != (u.field_parity == 1u));
        let snapped_y = (floor(y_px * 0.5) * 2.0 + field_shift) / h;
        return vec2<f32>(uv.x, clamp(snapped_y, 0.0, 1.0));
    }
    return uv;
}

fn sample_raw_pixel(uv: vec2<f32>) -> vec3<f32> {
    let use_nearest = (u.filter_mode == 1u);
    if (u.pixel_format == 0u) {
        // NV12: Y in R8, UV in RG8
        let y_val = select(
            textureSampleLevel(tex_y_or_rgba, samp_linear, uv, 0.0).r,
            textureSampleLevel(tex_y_or_rgba, samp_nearest, uv, 0.0).r,
            use_nearest
        );
        let uv_val = select(
            textureSampleLevel(tex_uv, samp_linear, uv, 0.0).rg,
            textureSampleLevel(tex_uv, samp_nearest, uv, 0.0).rg,
            use_nearest
        );
        return vec3<f32>(y_val, uv_val.x, uv_val.y);
    } else if (u.pixel_format == 1u) {
        // YUY2 packed as Rgba8Unorm (W/2 x H): R=Y0, G=U, B=Y1, A=V
        let pair_w = max(u.tex_size.x * 0.5, 1.0);
        let x_pair = uv.x * pair_w;
        let is_odd = fract(x_pair) >= 0.5;
        let packed = textureSampleLevel(tex_y_or_rgba, samp_nearest, uv, 0.0);
        let y_val = select(packed.r, packed.b, is_odd);
        // Linear interpolate chroma across horizontal pairs when not nearest
        let uv_chroma = select(
            textureSampleLevel(tex_y_or_rgba, samp_linear, uv, 0.0).ga,
            packed.ga,
            use_nearest
        );
        return vec3<f32>(y_val, uv_chroma.x, uv_chroma.y);
    } else {
        // BGRA or RGBA single texture (both return .rgb in normalized linear RGB/sRGB space)
        let c = select(
            textureSampleLevel(tex_y_or_rgba, samp_linear, uv, 0.0).rgb,
            textureSampleLevel(tex_y_or_rgba, samp_nearest, uv, 0.0).rgb,
            use_nearest
        );
        return c;
    }
}

fn yuv_to_rgb(yuv: vec3<f32>) -> vec3<f32> {
    // Resolve Auto color space: BT.709 for >= 720p, BT.601 for SD
    var cs = u.color_space;
    if (cs == 0u) {
        cs = select(1u, 2u, u.tex_size.y >= 720.0);
    }

    // Resolve Auto range: Limited (16-235) default for YUV
    let is_full = (u.color_range == 2u);

    var y = yuv.x;
    var cb = yuv.y - 0.5;
    var cr = yuv.z - 0.5;

    if (!is_full) {
        y = (yuv.x - 16.0 / 255.0) * (255.0 / 219.0);
        cb = (yuv.y - 128.0 / 255.0) * (255.0 / 224.0);
        cr = (yuv.z - 128.0 / 255.0) * (255.0 / 224.0);
    }

    var r = y;
    var g = y;
    var b = y;

    if (cs == 1u) {
        // BT.601
        r = y + 1.402 * cr;
        g = y - 0.344136 * cb - 0.714136 * cr;
        b = y + 1.772 * cb;
    } else if (cs == 3u) {
        // BT.2020
        r = y + 1.4746 * cr;
        g = y - 0.16455 * cb - 0.57135 * cr;
        b = y + 1.8814 * cb;
    } else {
        // BT.709
        r = y + 1.5748 * cr;
        g = y - 0.187324 * cb - 0.468124 * cr;
        b = y + 1.8556 * cb;
    }

    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn eval_rgb_at(uv: vec2<f32>) -> vec3<f32> {
    let raw = sample_raw_pixel(uv);
    if (u.pixel_format <= 1u) {
        return yuv_to_rgb(raw);
    }
    // RGB Full vs Limited adjustment if requested
    if (u.color_range == 1u) {
        return clamp((raw - vec3<f32>(16.0 / 255.0)) * (255.0 / 219.0), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return raw;
}

fn eval_graded_rgb(uv: vec2<f32>) -> vec3<f32> {
    let base_uv = compute_sample_uv(deinterlace_uv(uv));
    var rgb = eval_rgb_at(base_uv);

    if (u.deinterlace_mode == 3u) {
        // Vertical field blend
        let step_y = 1.0 / max(u.tex_size.y, 1.0);
        let neighbor_uv = vec2<f32>(base_uv.x, clamp(base_uv.y + step_y, 0.0, 1.0));
        rgb = 0.5 * (rgb + eval_rgb_at(neighbor_uv));
    }

    // Brightness / Contrast / Saturation / Gamma
    rgb = (rgb - vec3<f32>(0.5)) * u.contrast + vec3<f32>(0.5) + vec3<f32>(u.brightness);
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma), rgb, u.saturation);
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (abs(u.gamma - 1.0) > 0.001) {
        rgb = pow(rgb, vec3<f32>(1.0 / max(u.gamma, 0.05)));
    }
    return rgb;
}

fn rgb_to_bt709_cbcr(c: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(
        -0.1146 * c.r - 0.3854 * c.g + 0.5000 * c.b,
         0.5000 * c.r - 0.4542 * c.g - 0.0458 * c.b
    );
}

fn eval_blur_bg(uv: vec2<f32>) -> vec3<f32> {
    let radius = clamp(u.bg_color_rgb.w, 1.0, 45.0);
    let step_uv = vec2<f32>(radius) / max(u.tex_size, vec2<f32>(1.0));
    var acc = eval_rgb_at(uv);
    let offsets = array<vec2<f32>, 12>(
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.5, 0.866),
        vec2<f32>(-0.5, 0.866),
        vec2<f32>(-1.0, 0.0),
        vec2<f32>(-0.5, -0.866),
        vec2<f32>(0.5, -0.866),
        vec2<f32>(0.45, 0.25),
        vec2<f32>(-0.25, 0.45),
        vec2<f32>(-0.45, -0.25),
        vec2<f32>(0.25, -0.45),
        vec2<f32>(0.75, -0.4),
        vec2<f32>(-0.75, 0.4)
    );
    for (var i: u32 = 0u; i < 12u; i = i + 1u) {
        let off_uv = clamp(uv + offsets[i] * step_uv, vec2<f32>(0.0), vec2<f32>(1.0));
        acc = acc + eval_rgb_at(off_uv);
    }
    return acc / 13.0;
}

fn compute_alpha_and_fg(sample_uv: vec2<f32>, raw_rgb: vec3<f32>) -> vec4<f32> {
    if (u.chroma_mode == 1u) {
        let cbcr = rgb_to_bt709_cbcr(raw_rgb);
        let key_cbcr = rgb_to_bt709_cbcr(u.chroma_params.xyz);
        let dist = length(cbcr - key_cbcr);
        let sim = max(u.chroma_params.w, 0.01);
        let smooth_w = max(u.chroma_params2.x, 0.0);
        var alpha = select(0.0, 1.0, dist >= sim);
        if (smooth_w > 0.0001) {
            alpha = smoothstep(sim, sim + smooth_w, dist);
        }
        if ((u.flags & 4u) != 0u) {
            alpha = 1.0 - alpha;
        }

        // Spill reduction along key chroma axis
        var fg = raw_rgb;
        let spill = clamp(u.chroma_params2.y, 0.0, 1.0);
        let key_len = length(key_cbcr);
        if (spill > 0.0001 && key_len > 0.0001) {
            let k_dir = key_cbcr / key_len;
            let proj = dot(cbcr, k_dir);
            if (proj > 0.0) {
                let d_cbcr = k_dir * (proj * spill);
                let delta_rgb = vec3<f32>(
                    1.5748 * d_cbcr.y,
                    -0.187324 * d_cbcr.x - 0.468124 * d_cbcr.y,
                    1.8556 * d_cbcr.x
                );
                fg = clamp(fg - delta_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
            }
        }
        return vec4<f32>(fg, alpha);
    }

    let alpha = textureSampleLevel(tex_mask, samp_linear, sample_uv, 0.0).r;
    return vec4<f32>(raw_rgb, alpha);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    if (u.bg_mode == 0u) {
        let rgb = eval_graded_rgb(in.uv);
        return vec4<f32>(rgb, 1.0);
    }

    // Side-by-side preview: left half = clean video, right half = grayscale mask
    if (u.bg_mode == 6u) {
        let is_right = in.uv.x >= 0.5;
        let half_x = select(in.uv.x * 2.0, (in.uv.x - 0.5) * 2.0, is_right);
        let sbs_uv = clamp(vec2<f32>(half_x, in.uv.y), vec2<f32>(0.0), vec2<f32>(1.0));
        let rgb = eval_graded_rgb(sbs_uv);
        let fg_alpha = compute_alpha_and_fg(sbs_uv, rgb);
        let out_col = select(rgb, vec3<f32>(fg_alpha.a), is_right);
        return vec4<f32>(out_col, 1.0);
    }

    let rgb = eval_graded_rgb(in.uv);
    let fg_alpha = compute_alpha_and_fg(in.uv, rgb);
    let fg_rgb = fg_alpha.rgb;
    let alpha = fg_alpha.a;

    if (u.bg_mode == 1u) {
        // Solid Color Chroma
        return vec4<f32>(mix(u.bg_color_rgb.rgb, fg_rgb, alpha), 1.0);
    } else if (u.bg_mode == 2u) {
        // Custom Image
        let bg_rgb = textureSampleLevel(tex_bg, samp_linear, in.uv, 0.0).rgb;
        return vec4<f32>(mix(bg_rgb, fg_rgb, alpha), 1.0);
    } else if (u.bg_mode == 3u) {
        // Background Blur
        let blurred = eval_blur_bg(in.uv);
        return vec4<f32>(mix(blurred, fg_rgb, alpha), 1.0);
    } else if (u.bg_mode == 4u) {
        // Mask Only (Grayscale)
        return vec4<f32>(vec3<f32>(alpha), 1.0);
    } else if (u.bg_mode == 5u) {
        // Mask Overlay (Debug tint on masked-out background)
        let tint = mix(rgb, vec3<f32>(0.95, 0.15, 0.45), clamp(u.chroma_params2.z, 0.1, 0.9));
        return vec4<f32>(mix(tint, fg_rgb, alpha), 1.0);
    }

    return vec4<f32>(rgb, 1.0);
}
