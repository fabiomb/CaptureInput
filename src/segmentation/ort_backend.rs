use crate::config::{BackgroundConfig, BackgroundEngine};
use crate::segmentation::probe::{probe_capabilities, select_best_model};
use crate::segmentation::refine::MaskRefiner;
use crate::segmentation::{
    AlphaMask, BenchmarkResult, DiscoveredModel, ModelKind, SegmentationBackend,
};
use crate::video::{PixelFormat, VideoFrame};
use half::f16;
use ort::environment::Environment;
use ort::ep::{DirectML, ExecutionProviderDispatch};
use ort::session::{Session, SessionInputValue};
use ort::value::{Tensor, TensorElementType, ValueType};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

static ORT_DLL_LOCK: OnceLock<Result<PathBuf, String>> = OnceLock::new();
static ORT_ENV_LOCK: OnceLock<Result<Environment, String>> = OnceLock::new();

fn ensure_ort_environment(
    ort_dll: &Path,
    directml_dll: Option<&Path>,
) -> Result<&'static Environment, String> {
    let init_res = ORT_DLL_LOCK.get_or_init(|| {
        if !ort_dll.is_file() {
            return Err(format!(
                "onnxruntime.dll not found at {}",
                ort_dll.display()
            ));
        }
        if let Some(dml) = directml_dll {
            if dml.is_file() {
                if let Err(e) = ort::util::preload_dylib(dml) {
                    tracing::warn!("Could not preload DirectML.dll ({}): {e}", dml.display());
                }
            }
        }
        Ok(ort_dll.to_path_buf())
    });

    let dll_path = match init_res {
        Ok(p) => p,
        Err(e) => return Err(e.clone()),
    };

    let env_res = ORT_ENV_LOCK.get_or_init(|| {
        let builder = ort::init_from(dll_path).map_err(|e| {
            format!(
                "Failed to load onnxruntime.dll ({}): {e}",
                dll_path.display()
            )
        })?;
        builder
            .with_name("CaptureInput")
            .build()
            .map_err(|e| format!("Failed to initialize ORT environment: {e}"))
    });

    env_res.as_ref().map_err(|e| e.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FloatKind {
    F32,
    F16,
}

impl FloatKind {
    fn from_ort(ty: TensorElementType) -> Result<Self, String> {
        match ty {
            TensorElementType::Float32 => Ok(Self::F32),
            TensorElementType::Float16 => Ok(Self::F16),
            other => Err(format!("Unsupported tensor element type: {other:?}")),
        }
    }
}

#[derive(Debug, Clone)]
enum RecurrentBuffer {
    F32 { shape: Vec<usize>, data: Vec<f32> },
    F16 { shape: Vec<usize>, data: Vec<f16> },
}

impl RecurrentBuffer {
    fn zero_1x1x1x1(kind: FloatKind) -> Self {
        match kind {
            FloatKind::F32 => Self::F32 {
                shape: vec![1, 1, 1, 1],
                data: vec![0.0],
            },
            FloatKind::F16 => Self::F16 {
                shape: vec![1, 1, 1, 1],
                data: vec![f16::ZERO],
            },
        }
    }

    fn to_session_input(&self) -> Result<SessionInputValue<'static>, String> {
        match self {
            Self::F32 { shape, data } => {
                let t = Tensor::from_array((shape.clone(), data.clone().into_boxed_slice()))
                    .map_err(|e| format!("create f32 recurrent tensor: {e}"))?;
                Ok(t.into())
            }
            Self::F16 { shape, data } => {
                let t = Tensor::from_array((shape.clone(), data.clone().into_boxed_slice()))
                    .map_err(|e| format!("create f16 recurrent tensor: {e}"))?;
                Ok(t.into())
            }
        }
    }
}

#[derive(Debug, Clone)]
struct RvmSpec {
    src_dtype: FloatKind,
    r_dtypes: [FloatKind; 4],
    ds_dtype: FloatKind,
    rec_states: [RecurrentBuffer; 4],
    last_src_dims: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageLayout {
    Nchw,
    Nhwc,
}

#[derive(Debug, Clone)]
struct SingleInputSpec {
    input_name: String,
    layout: ImageLayout,
    dtype: FloatKind,
    width: u32,
    height: u32,
}

enum PipelineSpec {
    Rvm(RvmSpec),
    SingleInput(SingleInputSpec),
}

pub struct OrtSegmentationBackend {
    session: Session,
    spec: PipelineSpec,
    model_kind: ModelKind,
    model_filename: String,
    provider_label: String,
    using_gpu: bool,
    refiner: MaskRefiner,
}

impl OrtSegmentationBackend {
    pub fn from_config(cfg: &BackgroundConfig) -> Result<Self, String> {
        let caps = probe_capabilities(cfg);
        let ort_dll = caps
            .ort_dll_path
            .as_deref()
            .ok_or_else(|| "AI Pack not installed: onnxruntime.dll not found".to_string())?;
        let has_hw_gpu = caps.gpu_adapters.iter().any(|a| !a.is_software);
        let want_gpu = match cfg.engine {
            BackgroundEngine::DirectMl => true,
            BackgroundEngine::Cpu => false,
            BackgroundEngine::Auto => has_hw_gpu,
            BackgroundEngine::ClassicChromaKey | BackgroundEngine::MockDemo => {
                return Err("ORT backend requested for non-AI engine".to_string());
            }
        };

        let model: &DiscoveredModel =
            select_best_model(&caps.models, cfg.model_filename.as_deref(), want_gpu)
                .ok_or_else(|| "No .onnx segmentation models found in ai/models/".to_string())?;

        let env = ensure_ort_environment(ort_dll, caps.directml_dll_path.as_deref())?;

        let (session, provider_label, using_gpu) = match cfg.engine {
            BackgroundEngine::DirectMl => {
                let sess = build_session(&model.path, env, Some(cfg.directml_device_id))?;
                ("DirectML".to_string(), true).pipe_with_session(sess)
            }
            BackgroundEngine::Cpu => {
                let sess = build_session(&model.path, env, None)?;
                (sess, "CPU".to_string(), false)
            }
            BackgroundEngine::Auto => {
                if want_gpu {
                    match build_session(&model.path, env, Some(cfg.directml_device_id)) {
                        Ok(sess) => (sess, "DirectML".to_string(), true),
                        Err(dml_err) => {
                            tracing::warn!(
                                "DirectML session init failed ({dml_err}); falling back to CPU EP"
                            );
                            let sess = build_session(&model.path, env, None)?;
                            (sess, "CPU".to_string(), false)
                        }
                    }
                } else {
                    let sess = build_session(&model.path, env, None)?;
                    (sess, "CPU".to_string(), false)
                }
            }
            _ => unreachable!(),
        };

        let (spec, detected_kind) = inspect_session_spec(&session, model.kind)?;

        Ok(Self {
            session,
            spec,
            model_kind: detected_kind,
            model_filename: model.filename.clone(),
            provider_label,
            using_gpu,
            refiner: MaskRefiner::new(),
        })
    }

    pub fn model_filename(&self) -> &str {
        &self.model_filename
    }

    pub fn provider_label(&self) -> &str {
        &self.provider_label
    }
}

trait PipeSessionExt {
    fn pipe_with_session(self, sess: Session) -> (Session, String, bool);
}

impl PipeSessionExt for (String, bool) {
    fn pipe_with_session(self, sess: Session) -> (Session, String, bool) {
        (sess, self.0, self.1)
    }
}

fn build_session(
    model_path: &Path,
    env: &Environment,
    directml_device_id: Option<i32>,
) -> Result<Session, String> {
    let builder = Session::builder(env)
        .map_err(|e| format!("Session::builder failed: {e}"))?
        .with_memory_pattern(false)
        .map_err(|e| format!("with_memory_pattern(false) failed: {e}"))?
        .with_parallel_execution(false)
        .map_err(|e| format!("with_parallel_execution(false) failed: {e}"))?;

    let mut builder = if let Some(dev_id) = directml_device_id {
        let ep: ExecutionProviderDispatch = DirectML::default().with_device_id(dev_id).build();
        builder
            .with_execution_providers([ep])
            .map_err(|e| format!("DirectML EP registration failed (device {dev_id}): {e}"))?
    } else {
        builder
    };

    builder
        .commit_from_file(model_path)
        .map_err(|e| format!("Failed to load model '{}': {e}", model_path.display()))
}

fn input_tensor_info(outlet: &ort::value::Outlet) -> Result<(FloatKind, Vec<i64>), String> {
    match outlet.dtype() {
        ValueType::Tensor { ty, shape, .. } => {
            let fk = FloatKind::from_ort(*ty)?;
            let dims: Vec<i64> = shape.iter().copied().collect();
            Ok((fk, dims))
        }
        other => Err(format!(
            "Expected tensor input '{}', found {other:?}",
            outlet.name()
        )),
    }
}

fn inspect_session_spec(
    session: &Session,
    filename_kind: ModelKind,
) -> Result<(PipelineSpec, ModelKind), String> {
    let inputs = session.inputs();
    let find_input = |name: &str| inputs.iter().find(|o| o.name() == name);

    if let (Some(src), Some(r1), Some(r2), Some(r3), Some(r4), Some(ds)) = (
        find_input("src"),
        find_input("r1i"),
        find_input("r2i"),
        find_input("r3i"),
        find_input("r4i"),
        find_input("downsample_ratio"),
    ) {
        let (src_dtype, _) = input_tensor_info(src)?;
        let r_dtypes = [
            input_tensor_info(r1)?.0,
            input_tensor_info(r2)?.0,
            input_tensor_info(r3)?.0,
            input_tensor_info(r4)?.0,
        ];
        let (ds_dtype, _) = input_tensor_info(ds)?;
        let rec_states = [
            RecurrentBuffer::zero_1x1x1x1(r_dtypes[0]),
            RecurrentBuffer::zero_1x1x1x1(r_dtypes[1]),
            RecurrentBuffer::zero_1x1x1x1(r_dtypes[2]),
            RecurrentBuffer::zero_1x1x1x1(r_dtypes[3]),
        ];
        return Ok((
            PipelineSpec::Rvm(RvmSpec {
                src_dtype,
                r_dtypes,
                ds_dtype,
                rec_states,
                last_src_dims: (0, 0),
            }),
            ModelKind::Rvm,
        ));
    }

    let first = inputs
        .first()
        .ok_or_else(|| "ONNX model has no inputs".to_string())?;
    let (dtype, shape) = input_tensor_info(first)?;

    let (layout, width, height) = if shape.len() == 4 {
        if shape[3] == 3 {
            let h = if shape[1] > 0 { shape[1] as u32 } else { 144 };
            let w = if shape[2] > 0 { shape[2] as u32 } else { 256 };
            (ImageLayout::Nhwc, w, h)
        } else {
            let h = if shape[2] > 0 { shape[2] as u32 } else { 288 };
            let w = if shape[3] > 0 { shape[3] as u32 } else { 512 };
            (ImageLayout::Nchw, w, h)
        }
    } else {
        (ImageLayout::Nchw, 256, 144)
    };

    let detected_kind = if layout == ImageLayout::Nhwc && width <= 320 {
        ModelKind::MediaPipe
    } else {
        filename_kind
    };

    Ok((
        PipelineSpec::SingleInput(SingleInputSpec {
            input_name: first.name().to_string(),
            layout,
            dtype,
            width,
            height,
        }),
        detected_kind,
    ))
}

impl SegmentationBackend for OrtSegmentationBackend {
    fn name(&self) -> &str {
        &self.provider_label
    }

    fn uses_gpu(&self) -> bool {
        self.using_gpu
    }

    fn reset_state(&mut self) {
        self.refiner.reset();
        if let PipelineSpec::Rvm(ref mut rvm) = self.spec {
            for (i, slot) in rvm.rec_states.iter_mut().enumerate() {
                *slot = RecurrentBuffer::zero_1x1x1x1(rvm.r_dtypes[i]);
            }
            rvm.last_src_dims = (0, 0);
        }
    }

    fn segment(&mut self, frame: &VideoFrame, cfg: &BackgroundConfig) -> Result<AlphaMask, String> {
        let t0 = Instant::now();
        let (raw, mask_w, mask_h) = match &mut self.spec {
            PipelineSpec::Rvm(rvm) => run_rvm_step(&mut self.session, rvm, frame, cfg)?,
            PipelineSpec::SingleInput(spec) => {
                run_single_input_step(&mut self.session, spec, frame)?
            }
        };

        let effective_smoothing =
            if self.model_kind == ModelKind::MediaPipe && cfg.temporal_smoothing == 0.0 {
                0.25
            } else {
                cfg.temporal_smoothing
            };

        let refined = self.refiner.refine(
            &raw,
            mask_w,
            mask_h,
            cfg.threshold,
            cfg.softness,
            cfg.edge_shift_px,
            effective_smoothing,
            cfg.invert_mask,
        );

        let inference_ms = t0.elapsed().as_secs_f32() * 1000.0;
        Ok(AlphaMask {
            width: mask_w,
            height: mask_h,
            data: refined,
            frame_sequence: frame.sequence,
            inference_ms,
            provider_label: self.provider_label.clone(),
        })
    }
}

fn compute_rvm_work_size(src_w: u32, src_h: u32) -> (u32, u32) {
    let max_w = 960.0f32;
    let max_h = 540.0f32;
    let sw = src_w.max(16) as f32;
    let sh = src_h.max(16) as f32;
    let scale = (max_w / sw).min(max_h / sh).min(1.0);
    let w = (((sw * scale).round() as u32) & !1).max(16);
    let h = (((sh * scale).round() as u32) & !1).max(16);
    (w, h)
}

fn run_rvm_step(
    session: &mut Session,
    rvm: &mut RvmSpec,
    frame: &VideoFrame,
    cfg: &BackgroundConfig,
) -> Result<(Vec<f32>, u32, u32), String> {
    let (work_w, work_h) = compute_rvm_work_size(frame.width, frame.height);
    if rvm.last_src_dims != (work_w, work_h) {
        for (i, slot) in rvm.rec_states.iter_mut().enumerate() {
            *slot = RecurrentBuffer::zero_1x1x1x1(rvm.r_dtypes[i]);
        }
        rvm.last_src_dims = (work_w, work_h);
    }

    let src_input: SessionInputValue<'static> = match rvm.src_dtype {
        FloatKind::F32 => {
            let buf = preprocess_frame_rgb(frame, work_w, work_h, ImageLayout::Nchw);
            Tensor::from_array((
                vec![1usize, 3, work_h as usize, work_w as usize],
                buf.into_boxed_slice(),
            ))
            .map_err(|e| format!("create RVM src f32: {e}"))?
            .into()
        }
        FloatKind::F16 => {
            let buf = preprocess_frame_rgb_f16(frame, work_w, work_h, ImageLayout::Nchw);
            Tensor::from_array((
                vec![1usize, 3, work_h as usize, work_w as usize],
                buf.into_boxed_slice(),
            ))
            .map_err(|e| format!("create RVM src f16: {e}"))?
            .into()
        }
    };

    let ratio = cfg.rvm_downsample_ratio.clamp(0.125, 1.0);
    let ds_input: SessionInputValue<'static> = match rvm.ds_dtype {
        FloatKind::F32 => Tensor::from_array((vec![1usize], vec![ratio].into_boxed_slice()))
            .map_err(|e| format!("create RVM downsample f32: {e}"))?
            .into(),
        FloatKind::F16 => {
            Tensor::from_array((vec![1usize], vec![f16::from_f32(ratio)].into_boxed_slice()))
                .map_err(|e| format!("create RVM downsample f16: {e}"))?
                .into()
        }
    };

    let r1_in = rvm.rec_states[0].to_session_input()?;
    let r2_in = rvm.rec_states[1].to_session_input()?;
    let r3_in = rvm.rec_states[2].to_session_input()?;
    let r4_in = rvm.rec_states[3].to_session_input()?;

    let inputs: Vec<(&str, SessionInputValue<'static>)> = vec![
        ("src", src_input),
        ("r1i", r1_in),
        ("r2i", r2_in),
        ("r3i", r3_in),
        ("r4i", r4_in),
        ("downsample_ratio", ds_input),
    ];

    let outputs = session
        .run(inputs)
        .map_err(|e| format!("RVM session.run failed: {e}"))?;

    let pha_val = outputs
        .get("pha")
        .ok_or_else(|| "RVM output missing 'pha'".to_string())?;
    let pha = extract_tensor_as_f32(pha_val)?;

    for (idx, out_name) in ["r1o", "r2o", "r3o", "r4o"].iter().enumerate() {
        if let Some(val) = outputs.get(*out_name) {
            rvm.rec_states[idx] = extract_recurrent_state(val, rvm.r_dtypes[idx])?;
        }
    }

    Ok((pha, work_w, work_h))
}

fn run_single_input_step(
    session: &mut Session,
    spec: &SingleInputSpec,
    frame: &VideoFrame,
) -> Result<(Vec<f32>, u32, u32), String> {
    let shape = match spec.layout {
        ImageLayout::Nchw => vec![1usize, 3, spec.height as usize, spec.width as usize],
        ImageLayout::Nhwc => vec![1usize, spec.height as usize, spec.width as usize, 3],
    };

    let input_val: SessionInputValue<'static> = match spec.dtype {
        FloatKind::F32 => {
            let buf = preprocess_frame_rgb(frame, spec.width, spec.height, spec.layout);
            Tensor::from_array((shape, buf.into_boxed_slice()))
                .map_err(|e| format!("create input tensor f32: {e}"))?
                .into()
        }
        FloatKind::F16 => {
            let buf = preprocess_frame_rgb_f16(frame, spec.width, spec.height, spec.layout);
            Tensor::from_array((shape, buf.into_boxed_slice()))
                .map_err(|e| format!("create input tensor f16: {e}"))?
                .into()
        }
    };

    let inputs: Vec<(&str, SessionInputValue<'static>)> =
        vec![(spec.input_name.as_str(), input_val)];
    let outputs = session
        .run(inputs)
        .map_err(|e| format!("ONNX session.run failed: {e}"))?;

    let out0 = &outputs[0];
    let raw_out = extract_single_output_mask(out0, spec.width, spec.height)?;
    Ok((raw_out, spec.width, spec.height))
}

fn extract_tensor_as_f32(val: &ort::value::DynValue) -> Result<Vec<f32>, String> {
    if let Ok((_, data)) = val.try_extract_tensor::<f32>() {
        return Ok(data.to_vec());
    }
    if let Ok((_, data)) = val.try_extract_tensor::<f16>() {
        return Ok(data.iter().map(|v| v.to_f32()).collect());
    }
    Err(format!(
        "Unsupported output tensor dtype: {:?}",
        val.dtype()
    ))
}

fn extract_recurrent_state(
    val: &ort::value::DynValue,
    target_dtype: FloatKind,
) -> Result<RecurrentBuffer, String> {
    match target_dtype {
        FloatKind::F32 => {
            if let Ok((shape, data)) = val.try_extract_tensor::<f32>() {
                return Ok(RecurrentBuffer::F32 {
                    shape: shape.iter().map(|&d| d.max(1) as usize).collect(),
                    data: data.to_vec(),
                });
            }
            if let Ok((shape, data)) = val.try_extract_tensor::<f16>() {
                return Ok(RecurrentBuffer::F32 {
                    shape: shape.iter().map(|&d| d.max(1) as usize).collect(),
                    data: data.iter().map(|v| v.to_f32()).collect(),
                });
            }
        }
        FloatKind::F16 => {
            if let Ok((shape, data)) = val.try_extract_tensor::<f16>() {
                return Ok(RecurrentBuffer::F16 {
                    shape: shape.iter().map(|&d| d.max(1) as usize).collect(),
                    data: data.to_vec(),
                });
            }
            if let Ok((shape, data)) = val.try_extract_tensor::<f32>() {
                return Ok(RecurrentBuffer::F16 {
                    shape: shape.iter().map(|&d| d.max(1) as usize).collect(),
                    data: data.iter().map(|&v| f16::from_f32(v)).collect(),
                });
            }
        }
    }
    Err(format!(
        "Failed to extract recurrent tensor of dtype {:?}",
        val.dtype()
    ))
}

fn extract_single_output_mask(
    val: &ort::value::DynValue,
    w: u32,
    h: u32,
) -> Result<Vec<f32>, String> {
    let shape: Vec<usize> = val.shape().iter().map(|&d| d.max(1) as usize).collect();
    let data = extract_tensor_as_f32(val)?;
    let px_count = (w as usize) * (h as usize);

    if data.len() == px_count {
        return Ok(data);
    }

    // 2-channel segmentation logits/probabilities: take channel 1 (person)
    if data.len() == px_count * 2 {
        let mut out = vec![0.0f32; px_count];
        let is_nhwc = shape.len() == 4 && shape[3] == 2;
        if is_nhwc {
            for i in 0..px_count {
                let c0 = data[i * 2];
                let c1 = data[i * 2 + 1];
                let m = c0.max(c1);
                let e0 = (c0 - m).exp();
                let e1 = (c1 - m).exp();
                out[i] = e1 / (e0 + e1);
            }
        } else {
            // NCHW: [1, 2, H, W]
            for i in 0..px_count {
                let c0 = data[i];
                let c1 = data[px_count + i];
                let m = c0.max(c1);
                let e0 = (c0 - m).exp();
                let e1 = (c1 - m).exp();
                out[i] = e1 / (e0 + e1);
            }
        }
        return Ok(out);
    }

    if data.len() > px_count {
        return Ok(data[..px_count].to_vec());
    }

    Err(format!(
        "Unexpected output mask element count {} for {}x{}",
        data.len(),
        w,
        h
    ))
}

#[inline]
fn yuv_bt709_limited_to_rgb_f32(y: u8, u: u8, v: u8) -> [f32; 3] {
    let yf = (y as f32 - 16.0) * (1.0 / 219.0);
    let cb = (u as f32 - 128.0) * (1.0 / 224.0);
    let cr = (v as f32 - 128.0) * (1.0 / 224.0);
    let r = (yf + 1.5748 * cr).clamp(0.0, 1.0);
    let g = (yf - 0.187324 * cb - 0.468124 * cr).clamp(0.0, 1.0);
    let b = (yf + 1.8556 * cb).clamp(0.0, 1.0);
    [r, g, b]
}

#[inline]
fn sample_frame_rgb_f32(frame: &VideoFrame, sx: usize, sy: usize) -> [f32; 3] {
    match frame.format {
        PixelFormat::Nv12 => {
            let y_val = frame.data[sy * frame.stride + sx];
            let uv_base = (frame.height as usize) * frame.stride;
            let uv_idx = uv_base + (sy / 2) * frame.stride + (sx / 2) * 2;
            let u = frame.data[uv_idx];
            let v = frame.data[uv_idx + 1];
            yuv_bt709_limited_to_rgb_f32(y_val, u, v)
        }
        PixelFormat::Yuy2 => {
            let row = sy * frame.stride;
            let pair = (sx / 2) * 4;
            let y_val = if (sx & 1) == 0 {
                frame.data[row + pair]
            } else {
                frame.data[row + pair + 2]
            };
            let u = frame.data[row + pair + 1];
            let v = frame.data[row + pair + 3];
            yuv_bt709_limited_to_rgb_f32(y_val, u, v)
        }
        PixelFormat::Bgra => {
            let off = sy * frame.stride + sx * 4;
            [
                frame.data[off + 2] as f32 / 255.0,
                frame.data[off + 1] as f32 / 255.0,
                frame.data[off] as f32 / 255.0,
            ]
        }
        PixelFormat::Rgba => {
            let off = sy * frame.stride + sx * 4;
            [
                frame.data[off] as f32 / 255.0,
                frame.data[off + 1] as f32 / 255.0,
                frame.data[off + 2] as f32 / 255.0,
            ]
        }
    }
}

/// Downscales `VideoFrame` directly to `[0.0, 1.0]` RGB tensor in one pass without intermediate allocations.
fn preprocess_frame_rgb(
    frame: &VideoFrame,
    dst_w: u32,
    dst_h: u32,
    layout: ImageLayout,
) -> Vec<f32> {
    let sw = frame.width.max(1) as usize;
    let sh = frame.height.max(1) as usize;
    let dw = dst_w.max(1) as usize;
    let dh = dst_h.max(1) as usize;
    let plane = dw * dh;
    let mut out = vec![0.0f32; plane * 3];

    for dy in 0..dh {
        let sy = ((dy * sh + sh / 2) / dh).min(sh - 1);
        for dx in 0..dw {
            let sx = ((dx * sw + sw / 2) / dw).min(sw - 1);
            let [r, g, b] = sample_frame_rgb_f32(frame, sx, sy);
            let px = dy * dw + dx;
            match layout {
                ImageLayout::Nchw => {
                    out[px] = r;
                    out[plane + px] = g;
                    out[plane * 2 + px] = b;
                }
                ImageLayout::Nhwc => {
                    let o = px * 3;
                    out[o] = r;
                    out[o + 1] = g;
                    out[o + 2] = b;
                }
            }
        }
    }
    out
}

fn preprocess_frame_rgb_f16(
    frame: &VideoFrame,
    dst_w: u32,
    dst_h: u32,
    layout: ImageLayout,
) -> Vec<f16> {
    let sw = frame.width.max(1) as usize;
    let sh = frame.height.max(1) as usize;
    let dw = dst_w.max(1) as usize;
    let dh = dst_h.max(1) as usize;
    let plane = dw * dh;
    let mut out = vec![f16::ZERO; plane * 3];

    for dy in 0..dh {
        let sy = ((dy * sh + sh / 2) / dh).min(sh - 1);
        for dx in 0..dw {
            let sx = ((dx * sw + sw / 2) / dw).min(sw - 1);
            let [r, g, b] = sample_frame_rgb_f32(frame, sx, sy);
            let px = dy * dw + dx;
            match layout {
                ImageLayout::Nchw => {
                    out[px] = f16::from_f32(r);
                    out[plane + px] = f16::from_f32(g);
                    out[plane * 2 + px] = f16::from_f32(b);
                }
                ImageLayout::Nhwc => {
                    let o = px * 3;
                    out[o] = f16::from_f32(r);
                    out[o + 1] = f16::from_f32(g);
                    out[o + 2] = f16::from_f32(b);
                }
            }
        }
    }
    out
}

pub fn run_benchmark(cfg: &BackgroundConfig, frames: usize) -> Result<BenchmarkResult, String> {
    let mut bench_cfg = cfg.clone();
    if matches!(
        bench_cfg.engine,
        BackgroundEngine::ClassicChromaKey | BackgroundEngine::MockDemo
    ) {
        bench_cfg.engine = BackgroundEngine::Auto;
    }

    let caps = probe_capabilities(&bench_cfg);
    let mut backend = OrtSegmentationBackend::from_config(&bench_cfg)?;
    let gpu_name = if backend.uses_gpu() {
        caps.gpu_adapters
            .iter()
            .find(|a| a.device_id == bench_cfg.directml_device_id)
            .or_else(|| caps.gpu_adapters.iter().find(|a| !a.is_software))
            .map(|a| a.name.clone())
    } else {
        None
    };

    let sample = crate::video::mock::generate_smpte_frame(1280, 720, PixelFormat::Nv12, 1, 0);
    // Warmup 2 frames
    for _ in 0..2 {
        let _ = backend.segment(&sample, &bench_cfg)?;
    }

    let n = frames.max(1);
    let start = Instant::now();
    for i in 0..n {
        let mut f = sample.clone();
        f.sequence = (i + 1) as u64;
        let _ = backend.segment(&f, &bench_cfg)?;
    }
    let total_ms = start.elapsed().as_secs_f32() * 1000.0;
    let avg_ms = total_ms / n as f32;
    let theoretical_fps = if avg_ms > 0.001 { 1000.0 / avg_ms } else { 0.0 };

    Ok(BenchmarkResult {
        model_filename: backend.model_filename().to_string(),
        provider: backend.provider_label().to_string(),
        gpu_name,
        frames: n,
        avg_ms,
        theoretical_fps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_real_ort_directml_if_available() {
        let mut cfg = BackgroundConfig::default();
        let mut caps = probe_capabilities(&cfg);
        if caps.ort_dll_path.is_none() || caps.models.is_empty() {
            let release_ai = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("release")
                .join("ai");
            if release_ai.join("onnxruntime.dll").is_file() {
                cfg.ai_dir = Some(release_ai);
                caps = probe_capabilities(&cfg);
            }
        }
        if caps.ort_dll_path.is_none() || caps.models.is_empty() {
            eprintln!(
                "Skipping real ORT DirectML benchmark test: AI Pack not installed ({})",
                caps.status_detail
            );
            return;
        }

        // Prefer discrete GPU with highest VRAM if multiple GPUs exist
        if let Some(best_gpu) = caps
            .gpu_adapters
            .iter()
            .filter(|a| !a.is_software)
            .max_by_key(|a| a.dedicated_vram_mb)
        {
            cfg.directml_device_id = best_gpu.device_id;
        }

        let res = run_benchmark(&cfg, 10).expect("real ORT inference benchmark");
        eprintln!(
            "Real ORT Benchmark: model={}, provider={}, gpu={:?}, avg={:.2} ms/frame ({:.1} fps)",
            res.model_filename, res.provider, res.gpu_name, res.avg_ms, res.theoretical_fps
        );
        assert!(res.avg_ms > 0.0);
    }
}
