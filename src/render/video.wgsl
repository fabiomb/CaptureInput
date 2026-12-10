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

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let base_uv = compute_sample_uv(deinterlace_uv(in.uv));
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

    return vec4<f32>(rgb, 1.0);
}
