pub mod viewport;

use crate::config::{
    BackgroundConfig, BackgroundEngine, BackgroundOutputMode, BackgroundPreviewMode, ColorRange,
    ColorSpace, DeinterlaceMode, ImageConfig, ScaleFilter, ViewConfig,
};
use crate::render::viewport::ViewportLayout;
use crate::segmentation::{AlphaMask, BackgroundImage};
use crate::video::{PixelFormat, VideoFrame};
use bytemuck::{Pod, Zeroable};
use eframe::egui;
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use std::borrow::Cow;
use std::sync::Arc;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VideoUniforms {
    pub crop_uv: [f32; 4],
    pub dst_ndc: [f32; 4],
    pub tex_size: [f32; 2],
    pub viewport_size: [f32; 2],
    pub pixel_format: u32,
    pub color_space: u32,
    pub color_range: u32,
    pub deinterlace_mode: u32,
    pub field_parity: u32,
    pub filter_mode: u32,
    pub rotation: u32,
    pub flags: u32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub gamma: f32,
    pub bg_mode: u32,
    pub chroma_mode: u32,
    pub _bg_pad0: u32,
    pub _bg_pad1: u32,
    pub bg_color_rgb: [f32; 4],
    pub chroma_params: [f32; 4],
    pub chroma_params2: [f32; 4],
}

pub struct VideoGpuResources {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    samp_linear: wgpu::Sampler,
    samp_nearest: wgpu::Sampler,
    tex_primary: Option<wgpu::Texture>,
    tex_uv: Option<wgpu::Texture>,
    tex_mask: Option<wgpu::Texture>,
    tex_bg: Option<wgpu::Texture>,
    bind_group: Option<wgpu::BindGroup>,
    allocated_w: u32,
    allocated_h: u32,
    allocated_format: Option<PixelFormat>,
    mask_w: u32,
    mask_h: u32,
    bg_w: u32,
    bg_h: u32,
    last_uploaded_sequence: u64,
    last_mask_seq: u64,
    last_bg_ptr: usize,
    has_real_mask: bool,
    has_real_bg: bool,
}

impl VideoGpuResources {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("captureinput_video_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("video.wgsl"))),
        });

        let texture_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video_bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                texture_entry(5),
                texture_entry(6),
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("video_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video_render_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video_uniforms"),
            size: std::mem::size_of::<VideoUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let samp_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video_samp_linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let samp_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video_samp_nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        Self {
            pipeline,
            bind_group_layout,
            uniform_buffer,
            samp_linear,
            samp_nearest,
            tex_primary: None,
            tex_uv: None,
            tex_mask: None,
            tex_bg: None,
            bind_group: None,
            allocated_w: 0,
            allocated_h: 0,
            allocated_format: None,
            mask_w: 0,
            mask_h: 0,
            bg_w: 0,
            bg_h: 0,
            last_uploaded_sequence: 0,
            last_mask_seq: 0,
            last_bg_ptr: 0,
            has_real_mask: false,
            has_real_bg: false,
        }
    }

    fn create_2d_texture(
        device: &wgpu::Device,
        label: &str,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn ensure_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        w: u32,
        h: u32,
        fmt: PixelFormat,
        mask: Option<&AlphaMask>,
        bg_image: Option<&BackgroundImage>,
    ) {
        let mut rebuild_bg = false;

        if self.allocated_w != w
            || self.allocated_h != h
            || self.allocated_format != Some(fmt)
            || self.bind_group.is_none()
        {
            let (primary_w, primary_h, primary_fmt, uv_w, uv_h, uv_fmt) = match fmt {
                PixelFormat::Nv12 => (
                    w.max(2),
                    h.max(2),
                    wgpu::TextureFormat::R8Unorm,
                    (w / 2).max(1),
                    (h / 2).max(1),
                    wgpu::TextureFormat::Rg8Unorm,
                ),
                PixelFormat::Yuy2 => (
                    (w / 2).max(1),
                    h.max(1),
                    wgpu::TextureFormat::Rgba8Unorm,
                    1,
                    1,
                    wgpu::TextureFormat::Rg8Unorm,
                ),
                PixelFormat::Bgra => (
                    w.max(1),
                    h.max(1),
                    wgpu::TextureFormat::Bgra8Unorm,
                    1,
                    1,
                    wgpu::TextureFormat::Rg8Unorm,
                ),
                PixelFormat::Rgba => (
                    w.max(1),
                    h.max(1),
                    wgpu::TextureFormat::Rgba8Unorm,
                    1,
                    1,
                    wgpu::TextureFormat::Rg8Unorm,
                ),
            };

            self.tex_primary = Some(Self::create_2d_texture(
                device,
                "video_tex_primary",
                primary_w,
                primary_h,
                primary_fmt,
            ));
            self.tex_uv = Some(Self::create_2d_texture(
                device,
                "video_tex_uv",
                uv_w,
                uv_h,
                uv_fmt,
            ));
            self.allocated_w = w;
            self.allocated_h = h;
            self.allocated_format = Some(fmt);
            self.last_uploaded_sequence = 0;
            rebuild_bg = true;
        }

        // Mask texture: 1x1 dummy white when disabled/absent, or exact mask dimensions when active
        let (target_mw, target_mh, want_real_mask) = match mask {
            Some(m)
                if m.width > 0 && m.height > 0 && m.data.len() >= (m.width * m.height) as usize =>
            {
                (m.width, m.height, true)
            }
            _ => (1, 1, false),
        };
        if self.tex_mask.is_none()
            || self.mask_w != target_mw
            || self.mask_h != target_mh
            || self.has_real_mask != want_real_mask
        {
            let tex = Self::create_2d_texture(
                device,
                "video_tex_mask",
                target_mw,
                target_mh,
                wgpu::TextureFormat::R8Unorm,
            );
            if !want_real_mask {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &[255u8],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(1),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
            }
            self.tex_mask = Some(tex);
            self.mask_w = target_mw;
            self.mask_h = target_mh;
            self.has_real_mask = want_real_mask;
            self.last_mask_seq = 0;
            rebuild_bg = true;
        }

        // Background image texture: 1x1 dummy black when absent, or exact image dimensions
        let (target_bw, target_bh, want_real_bg) = match bg_image {
            Some(img)
                if img.width > 0
                    && img.height > 0
                    && img.rgba.len() >= (img.width * img.height * 4) as usize =>
            {
                (img.width, img.height, true)
            }
            _ => (1, 1, false),
        };
        if self.tex_bg.is_none()
            || self.bg_w != target_bw
            || self.bg_h != target_bh
            || self.has_real_bg != want_real_bg
        {
            let tex = Self::create_2d_texture(
                device,
                "video_tex_bg",
                target_bw,
                target_bh,
                wgpu::TextureFormat::Rgba8Unorm,
            );
            if !want_real_bg {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &[0u8, 0, 0, 255],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
            }
            self.tex_bg = Some(tex);
            self.bg_w = target_bw;
            self.bg_h = target_bh;
            self.has_real_bg = want_real_bg;
            self.last_bg_ptr = 0;
            rebuild_bg = true;
        }

        if rebuild_bg {
            if let (Some(tp), Some(tu), Some(tm), Some(tb)) = (
                self.tex_primary.as_ref(),
                self.tex_uv.as_ref(),
                self.tex_mask.as_ref(),
                self.tex_bg.as_ref(),
            ) {
                let view_primary = tp.create_view(&wgpu::TextureViewDescriptor::default());
                let view_uv = tu.create_view(&wgpu::TextureViewDescriptor::default());
                let view_mask = tm.create_view(&wgpu::TextureViewDescriptor::default());
                let view_bg = tb.create_view(&wgpu::TextureViewDescriptor::default());

                self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("video_bind_group"),
                    layout: &self.bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: self.uniform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&view_primary),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&view_uv),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&self.samp_linear),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&self.samp_nearest),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(&view_mask),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: wgpu::BindingResource::TextureView(&view_bg),
                        },
                    ],
                }));
            }
        }
    }

    fn upload_frame(&mut self, queue: &wgpu::Queue, frame: &VideoFrame) {
        if frame.sequence == self.last_uploaded_sequence && self.last_uploaded_sequence != 0 {
            return;
        }
        let Some(tex_primary) = self.tex_primary.as_ref() else {
            return;
        };
        let Some(tex_uv) = self.tex_uv.as_ref() else {
            return;
        };

        let w = frame.width;
        let h = frame.height;
        match frame.format {
            PixelFormat::Nv12 => {
                let y_size = (h as usize) * frame.stride;
                let uv_h = h / 2;
                let uv_size = (uv_h as usize) * frame.stride;
                if frame.data.len() >= y_size + uv_size && w >= 2 && h >= 2 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: tex_primary,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &frame.data[..y_size],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(frame.stride as u32),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: tex_uv,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &frame.data[y_size..y_size + uv_size],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(frame.stride as u32),
                            rows_per_image: Some(uv_h),
                        },
                        wgpu::Extent3d {
                            width: w / 2,
                            height: uv_h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            PixelFormat::Yuy2 => {
                let required = (h as usize) * frame.stride;
                if frame.data.len() >= required && w >= 2 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: tex_primary,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &frame.data[..required],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(frame.stride as u32),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w / 2,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            PixelFormat::Bgra | PixelFormat::Rgba => {
                let required = (h as usize) * frame.stride;
                if frame.data.len() >= required && w >= 1 && h >= 1 {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: tex_primary,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &frame.data[..required],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(frame.stride as u32),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
        }
        self.last_uploaded_sequence = frame.sequence;
    }

    fn upload_mask(&mut self, queue: &wgpu::Queue, mask: &AlphaMask) {
        if !self.has_real_mask {
            return;
        }
        if mask.frame_sequence == self.last_mask_seq && self.last_mask_seq != 0 {
            return;
        }
        let Some(tex_mask) = self.tex_mask.as_ref() else {
            return;
        };
        let need = (self.mask_w as usize) * (self.mask_h as usize);
        if mask.data.len() >= need && self.mask_w >= 1 && self.mask_h >= 1 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex_mask,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &mask.data[..need],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.mask_w),
                    rows_per_image: Some(self.mask_h),
                },
                wgpu::Extent3d {
                    width: self.mask_w,
                    height: self.mask_h,
                    depth_or_array_layers: 1,
                },
            );
            self.last_mask_seq = mask.frame_sequence;
        }
    }

    fn upload_bg_image(&mut self, queue: &wgpu::Queue, bg: &Arc<BackgroundImage>) {
        if !self.has_real_bg {
            return;
        }
        let ptr = Arc::as_ptr(bg) as usize;
        if ptr == self.last_bg_ptr && self.last_bg_ptr != 0 {
            return;
        }
        let Some(tex_bg) = self.tex_bg.as_ref() else {
            return;
        };
        let need = (self.bg_w as usize) * (self.bg_h as usize) * 4;
        if bg.rgba.len() >= need && self.bg_w >= 1 && self.bg_h >= 1 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex_bg,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bg.rgba[..need],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bg_w * 4),
                    rows_per_image: Some(self.bg_h),
                },
                wgpu::Extent3d {
                    width: self.bg_w,
                    height: self.bg_h,
                    depth_or_array_layers: 1,
                },
            );
            self.last_bg_ptr = ptr;
        }
    }
}

pub struct VideoRenderCallback {
    pub frame: Arc<VideoFrame>,
    pub uniforms: VideoUniforms,
    pub mask: Option<Arc<AlphaMask>>,
    pub bg_image: Option<Arc<BackgroundImage>>,
}

impl CallbackTrait for VideoRenderCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(res) = callback_resources.get_mut::<VideoGpuResources>() {
            res.ensure_textures(
                device,
                queue,
                self.frame.width,
                self.frame.height,
                self.frame.format,
                self.mask.as_deref(),
                self.bg_image.as_deref(),
            );
            res.upload_frame(queue, &self.frame);
            if let Some(ref m) = self.mask {
                res.upload_mask(queue, m);
            }
            if let Some(ref bg) = self.bg_image {
                res.upload_bg_image(queue, bg);
            }
            queue.write_buffer(&res.uniform_buffer, 0, bytemuck::bytes_of(&self.uniforms));
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<VideoGpuResources>() else {
            return;
        };
        let Some(bg) = res.bind_group.as_ref() else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..4, 0..1);
    }
}

pub fn init_video_renderer(render_state: &egui_wgpu::RenderState) {
    let resources = VideoGpuResources::new(&render_state.device, render_state.target_format);
    render_state
        .renderer
        .write()
        .callback_resources
        .insert(resources);
}

pub fn build_video_uniforms(
    frame: &VideoFrame,
    layout: &ViewportLayout,
    viewport_rect: viewport::ViewportRect,
    image_cfg: &ImageConfig,
    view_cfg: &ViewConfig,
    bg_cfg: &BackgroundConfig,
) -> VideoUniforms {
    let vp_w = viewport_rect.w.max(1.0);
    let vp_h = viewport_rect.h.max(1.0);

    let ndc_x0 = ((layout.drawn_rect.x - viewport_rect.x) / vp_w) * 2.0 - 1.0;
    let ndc_x1 = ((layout.drawn_rect.right() - viewport_rect.x) / vp_w) * 2.0 - 1.0;
    let ndc_y1 = 1.0 - ((layout.drawn_rect.y - viewport_rect.y) / vp_h) * 2.0;
    let ndc_y0 = 1.0 - ((layout.drawn_rect.bottom() - viewport_rect.y) / vp_h) * 2.0;

    let color_space = match image_cfg.color_space {
        ColorSpace::Auto => 0,
        ColorSpace::Bt601 => 1,
        ColorSpace::Bt709 => 2,
        ColorSpace::Bt2020 => 3,
    };
    let color_range = match image_cfg.color_range {
        ColorRange::Auto => 0,
        ColorRange::Limited => 1,
        ColorRange::Full => 2,
    };
    let deinterlace_mode = match image_cfg.deinterlace {
        DeinterlaceMode::Off => 0,
        DeinterlaceMode::BobTff => 1,
        DeinterlaceMode::BobBff => 2,
        DeinterlaceMode::Blend => 3,
    };
    let filter_mode = match view_cfg.scale_filter {
        ScaleFilter::Bilinear => 0,
        ScaleFilter::Nearest => 1,
        ScaleFilter::SharpBilinear => 2,
    };
    let flags = (u32::from(view_cfg.flip_h))
        | (u32::from(view_cfg.flip_v) << 1)
        | (u32::from(bg_cfg.invert_mask) << 2);

    let bg_mode = if !bg_cfg.enabled || !bg_cfg.apply_to_preview {
        0
    } else {
        match bg_cfg.preview_mode {
            BackgroundPreviewMode::CleanVideo => 0,
            BackgroundPreviewMode::MaskOnly => 4,
            BackgroundPreviewMode::MaskOverlay => 5,
            BackgroundPreviewMode::MatchOutput => match bg_cfg.output_mode {
                BackgroundOutputMode::SolidColor => 1,
                BackgroundOutputMode::Image => 2,
                BackgroundOutputMode::Blur => 3,
                BackgroundOutputMode::DualMaskMp4 => 5,
                BackgroundOutputMode::SideBySideMatte => 6,
            },
        }
    };

    let chroma_mode = if bg_cfg.engine == BackgroundEngine::ClassicChromaKey {
        1
    } else {
        0
    };

    VideoUniforms {
        crop_uv: layout.crop_uv,
        dst_ndc: [ndc_x0, ndc_y0, ndc_x1, ndc_y1],
        tex_size: [frame.width as f32, frame.height as f32],
        viewport_size: [layout.drawn_rect.w.max(1.0), layout.drawn_rect.h.max(1.0)],
        pixel_format: frame.format.shader_id(),
        color_space,
        color_range,
        deinterlace_mode,
        field_parity: (frame.sequence & 1) as u32,
        filter_mode,
        rotation: (view_cfg.rotation % 360) as u32,
        flags,
        brightness: image_cfg.sw_brightness,
        contrast: image_cfg.sw_contrast,
        saturation: image_cfg.sw_saturation,
        gamma: image_cfg.sw_gamma,
        bg_mode,
        chroma_mode,
        _bg_pad0: 0,
        _bg_pad1: 0,
        bg_color_rgb: [
            bg_cfg.solid_color_rgb[0] as f32 / 255.0,
            bg_cfg.solid_color_rgb[1] as f32 / 255.0,
            bg_cfg.solid_color_rgb[2] as f32 / 255.0,
            bg_cfg.blur_radius as f32,
        ],
        chroma_params: [
            bg_cfg.chroma_key_rgb[0] as f32 / 255.0,
            bg_cfg.chroma_key_rgb[1] as f32 / 255.0,
            bg_cfg.chroma_key_rgb[2] as f32 / 255.0,
            bg_cfg.chroma_similarity,
        ],
        chroma_params2: [
            bg_cfg.chroma_smoothness,
            bg_cfg.chroma_spill_reduction,
            0.65,
            0.0,
        ],
    }
}

pub fn create_paint_callback(
    viewport_egui_rect: egui::Rect,
    frame: Arc<VideoFrame>,
    uniforms: VideoUniforms,
    mask: Option<Arc<AlphaMask>>,
    bg_image: Option<Arc<BackgroundImage>>,
) -> egui::PaintCallback {
    egui_wgpu::Callback::new_paint_callback(
        viewport_egui_rect,
        VideoRenderCallback {
            frame,
            uniforms,
            mask,
            bg_image,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    #[test]
    fn video_uniforms_matches_wgsl_16_byte_alignment() {
        assert_eq!(size_of::<VideoUniforms>(), 160);
        assert_eq!(size_of::<VideoUniforms>() % 16, 0);
        assert_eq!(offset_of!(VideoUniforms, bg_mode), 96);
        assert_eq!(offset_of!(VideoUniforms, chroma_mode), 100);
        assert_eq!(offset_of!(VideoUniforms, bg_color_rgb), 112);
        assert_eq!(offset_of!(VideoUniforms, chroma_params), 128);
        assert_eq!(offset_of!(VideoUniforms, chroma_params2), 144);
    }
}
