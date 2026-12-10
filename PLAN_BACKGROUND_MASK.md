# CaptureInput — Plan de Desarrollo: Filtro Opcional de Máscara de Persona / Green Screen (GPU DirectML + Modos de Edición)

> **Propósito de este documento:** Especificación técnica y plan de implementación por fases para incorporar segmentación de persona / reemplazo de fondo (Green Screen virtual y exportación de máscaras para edición de video) a `CaptureInput`, listo para que **Gemini 4 Hydrogen** lo implemente y pruebe sobre la base de código existente en `d:\dev\CaptureInput`.

---

## 1. Objetivos y Principios de Diseño

1. **100% Opcional y Cero Regresión en Portabilidad:**
   - `CaptureInput.exe` **debe seguir siendo un único `.exe` portable** sin dependencias de carga obligatorias (`dumpbin /dependents` NO debe listar `onnxruntime.dll`, `DirectML.dll` ni `vcruntime140.dll`).
   - Quien no tenga GPU compatible o no descargue el paquete opcional de IA (`ai/`) puede usar la app exactamente igual que hoy, con **0 MB de VRAM extra, 0 hilos adicionales y 0 ms de overhead** cuando el filtro está apagado.
   - Incluso sin el paquete de IA, se incluye un modo **Chroma Key Clásico (sin IA)** acelerado por shader WGSL y compositor NV12 para usuarios que tengan tela verde física.
2. **Aceleración GPU Universal (DirectML) con Fallback Automático a CPU:**
   - Usar **`ort` (ONNX Runtime) con carga dinámica (`load-dynamic`) + DirectML Execution Provider**.
   - Funciona sobre DirectX 12 en **NVIDIA (ej. RTX 3060 6GB con FP16 en Tensor Cores)**, **AMD Radeon** e **Intel Iris/UHD/Arc**, sin exigir instalación de CUDA Toolkit.
   - Si no hay GPU DirectML o falla la inicialización GPU, degrada automáticamente a **CPU Execution Provider** sin crashear ni interrumpir el video.
3. **Orientado a Edición de Video Posterior:**
   - El filtro debe poder aplicarse de forma independiente al **Preview** y a la **Grabación MP4**, con sincronización exacta de máscara por cuadro (`0 frames` de desfase al grabar).
   - Soportar 4 modos de salida:
     1. **Color Sólido Chroma** (Verde `#00FF00`, Magenta `#FF00FF`, Azul `#0000FF`, o color RGB personalizado).
     2. **Dual MP4 — Video Limpio + Luma Matte (`<nombre>.mp4` + `<nombre>_mask.mp4`)** sincronizados cuadro a cuadro (máxima calidad para DaVinci Resolve / Premiere / After Effects / OBS sin halo verde por submuestreo `4:2:0`).
     3. **Side-by-Side Matte (1 solo `.mp4` de ancho `2×W`)**: mitad izquierda video limpio, mitad derecha máscara en escala de grises (imposible desincronizar).
     4. **Fondo Imagen (PNG/JPG) o Desenfoque (Background Blur)**.
4. **Idioma y Configurabilidad Total:**
   - Inglés (`en`) por defecto y Español (`es`) completo en `src/ui/i18n.rs`.
   - Toda opción expuesta en UI, persistida en `[background]` dentro de `CaptureInput.toml` (100% retrocompatible con archivos `CaptureInput.toml` existentes mediante `#[serde(default)]`), validada/clampeada y reseteable.

---

## 2. Arquitectura del Addon Portable (`ai/`) y Detección de Capacidades

### 2.1. Estructura en Disco (Portable, sin instalador)
```text
<carpeta_de_CaptureInput>\
├── CaptureInput.exe              # Funciona solo, 0 DLLs obligatorias
├── CaptureInput.toml             # Config portable
└── ai\                           # Carpeta OPCIONAL (Addon AI Pack)
    ├── onnxruntime.dll           # Microsoft.ML.OnnxRuntime.DirectML (x64)
    ├── DirectML.dll              # Microsoft.AI.DirectML (x64, fallback a System32\DirectML.dll)
    └── models\
        ├── rvm_mobilenetv3_fp16.onnx        # Recomendado GPU (RTX 3060: ~1.5-3 ms/frame, 0 flicker)
        └── selfie_segmentation_landscape.onnx  # Ligero CPU/GPU (~250 KB)
```

### 2.2. Orden de Búsqueda del Runtime y Modelos
Al sondear capacidades (`src/segmentation/probe.rs`):
1. `cfg.background.ai_dir` (si el usuario configuró una ruta personalizada; default: `<exe_dir>\ai`).
2. `<exe_dir>\onnxruntime.dll` (por si el usuario dejó la DLL junto al `.exe`).
3. `%APPDATA%\CaptureInput\ai\onnxruntime.dll` (fallback si `<exe_dir>` es de solo lectura).
4. Escaneo automático de todos los archivos `*.onnx` dentro de `<ai_dir>\models\` (y `<ai_dir>`), clasificando cada modelo como `Rvm`, `MediaPipe` o `GenericSingleInput`.

### 2.3. Script Auxiliar para Descarga Local y Releases (`scripts/fetch-ai-pack.ps1`)
Incluir en el repositorio un script PowerShell sin privilegios de administrador que descarga y extrae en `-OutDir` (default `.\target\release\ai`):
- `Microsoft.ML.OnnxRuntime.DirectML` (NuGet `.nupkg` oficial → extrae `runtimes/win-x64/native/onnxruntime.dll`).
- `Microsoft.AI.DirectML` (NuGet `.nupkg` oficial → extrae `bin/x64-win/DirectML.dll`).
- `rvm_mobilenetv3_fp16.onnx` (release oficial de `PeterL1n/RobustVideoMatting`).
- `selfie_segmentation_landscape.onnx` (modelo ligero `256×144`).
- Imprime resumen de archivos descargados y tamaños. La app principal (`CaptureInput.exe`) **no incluye cliente HTTP ni hace descargas de red**: permanece 100% offline/local y ofrece un botón **"Open `ai/` folder"** + guía breve en UI.

---

## 3. Dependencias Nuevas en `Cargo.toml`

Añadir únicamente:
```toml
ort = { version = "2.0.0-rc.10", default-features = false, features = ["load-dynamic", "directml", "half"] }
half = "2.4"
```
*(Verificar en `crates.io` la versión exacta más reciente de `ort` 2.x que soporte `load-dynamic`, `directml` y `half` en Rust 2024; **NUNCA** activar `download-binaries` ni `copy-dylibs` para no contaminar el linkeo estático ni empaquetar DLLs obligatorias).*

> **Regla crítica de inicialización de `ort`:**
> - `ort::init_from(dll_path)` es global al proceso: proteger con `OnceLock<Result<PathBuf, String>>`.
> - Nunca llamar `ort::init_from` al arrancar la app si el filtro está desactivado o si no existe `onnxruntime.dll`.
> - **Requisito obligatorio de DirectML EP en ONNX Runtime:** al crear una sesión con `DirectMLExecutionProvider`, configurar **siempre**:
>   - `.with_memory_pattern(false)`
>   - `.with_parallel_execution(false)`
>   *(Sin estas dos banderas, DirectML EP falla o corrompe tensores en sesiones recurrentes como RVM).*

---

## 4. Estructura de Módulos Nuevos y Modificaciones sobre el Código Actual

### 4.1. Nuevos Archivos
```text
src\segmentation\
├── mod.rs              # Traits, AlphaMask (Arc), SegmentedFrame, BackgroundEngineState, BenchmarkResult
├── probe.rs            # Detección de ai/onnxruntime.dll, modelos *.onnx, adaptadores DirectML/CPU
├── ort_backend.rs      # Carga dinámica de ort + DirectML/CPU, soporte RVM (f16/f32 recurrente) y MediaPipe/Generic
├── chroma_key.rs       # Chroma Key clásico en espacio YCbCr (sin IA) con similarity/smoothness/spill
├── refine.rs           # Post-proceso puro de máscara: threshold/softness, erode/dilate, temporal EMA, invert
├── composite.rs        # Compositor NV12 CPU rápido (SolidColor, Image, Blur, MaskToNv12, SideBySide2xW)
├── worker.rs           # Hilo dedicado desacoplado para preview + modo sincronizado para grabación
└── mock.rs             # MockSegmentationBackend (silueta animada determinista para --demo y cargo test)
scripts\
└── fetch-ai-pack.ps1   # Descargador portable del AI Pack (ONNX Runtime DirectML + modelos)
tests\
└── background_recording_integration.rs  # Tests reales IMFSinkWriter + ffprobe (Solid, Dual Mask, Side-by-Side)
```

### 4.2. Archivos Existentes a Integrar (Cambios Mínimos y Limpios)
- `src/lib.rs`: agregar `pub mod segmentation;`.
- `src/config/mod.rs`: agregar `#[serde(default)] pub background: BackgroundConfig` en `AppConfig` + enums, defaults y `validate_and_clamp()`.
- `src/render/video.wgsl` y `src/render/mod.rs`:
  - Extender `VideoUniforms` (respetando alineación estricta de 16 bytes) con parámetros de fondo/máscara y Chroma Key clásico.
  - Agregar `@binding(5) var tex_mask: texture_2d<f32>` (`R8Unorm`, textura dummy 1×1 blanca cuando está apagado) y `@binding(6) var tex_bg: texture_2d<f32>` (`Rgba8Unorm`, textura dummy 1×1 negra cuando no hay imagen de fondo).
  - Mantener `bg_mode == 0u` como fast-path sin costo cuando el filtro está desactivado.
- `src/recorder/mod.rs`:
  - Aceptar opcionalmente `BackgroundRecorderConfig` + `Arc<Mutex<...>>` de fondo/segmentador.
  - En el loop de grabación: cuando `background.enabled && background.apply_to_recording`, obtener/computar la máscara **exacta** de cada `VideoFrame` (desfase = 0 frames) y componer el `NV12` antes de `MfSinkWriter::write_video_nv12(...)`.
  - Para `DualMaskMp4`: abrir un segundo `MfSinkWriter` (video-only, mismo FPS/codec/bitrate) escribiendo `<base>_mask.mp4` y llamar `finalize()` en ambos al terminar.
  - Para `SideBySideMatte`: abrir un único `MfSinkWriter` de dimensiones `(2 * w) × h` (validando límite de ancho H.264 ≤ 4096 px; si `2 * w > 4096`, informar error claro o sugerir HEVC / Dual MP4).
- `src/app.rs`:
  - Gestionar ciclo de vida del `SegmentationWorker` (solo se lanza cuando `cfg.background.enabled == true` y se detiene/libera VRAM al apagarlo!).
  - Pasar `Option<Arc<AlphaMask>>` + `Option<Arc<BackgroundImage>>` a `create_paint_callback(...)`.
  - Soportar `--demo` con `MockSegmentationBackend` para probar todos los modos sin necesitar `ai/`.
  - Mostrar estado de segmentación en OSD (ej. `AI: DirectML 2.1 ms` o `Chroma Key`).
- `src/ui/mod.rs`, `src/ui/settings_panel.rs`, `src/ui/toolbar.rs`, `src/ui/i18n.rs`:
  - Agregar `SettingsTab::Background` (7ª pestaña) y toggle rápido opcional en toolbar.
  - Traducciones completas EN (default) y ES.

---

## 5. Detalles Técnicos Críticos de los Modelos ONNX y Pipelines

### 5.1. Autodetección e Inferencia de Modelos (`src/segmentation/ort_backend.rs`)

1. **Inspección Dinámica de Tensores (OBLIGATORIO):**
   - Nunca asumir que todos los inputs tienen el mismo tipo de dato o layout.
   - Al cargar un `.onnx`, inspeccionar `session.inputs` y `session.outputs`:
     - **Detección RVM:** existen inputs llamados `src`, `r1i`, `r2i`, `r3i`, `r4i`, `downsample_ratio` y outputs `fgr`, `pha`, `r1o`, `r2o`, `r3o`, `r4o`.
       - **Trampa clásica de RVM FP16:** en `rvm_mobilenetv3_fp16.onnx`, `src` y `r1i..r4i` son `TensorElementType::Float16`, **pero `downsample_ratio` sigue siendo `Float32`**! Respetar siempre el `TensorElementType` reportado por cada input.
       - Inicializar `r1i..r4i` como tensores `[1, 1, 1, 1]` con valor `0.0` (en el tipo que pida cada input). Resetearlos automáticamente cuando cambia la resolución de entrada, cambia la cámara o se reinicia el filtro.
       - Preprocesar frame a RGB `[0.0, 1.0]` en layout `NCHW` `[1, 3, H_in, W_in]` (escalando el frame de entrada a un tamaño de trabajo razonable, ej. máx `960×540` o resolución nativa según `downsample_ratio`, evitando que 4K sature VRAM innecesariamente).
       - Leer `pha` (`[1, 1, H_in, W_in]`) → convertir a `AlphaMask` (`Vec<u8>` `[0..255]`). Opcionalmente leer `fgr` si `use_rvm_foreground == true`.
     - **Detección MediaPipe / Genérico (1 solo input de imagen):**
       - Inspeccionar shape del input `[N, D1, D2, D3]`:
         - Si `D3 == 3`: layout `NHWC` con `H = D1`, `W = D2` (típico de `selfie_segmentation_landscape.onnx`: `[1, 144, 256, 3]`).
         - Si `D1 == 3`: layout `NCHW` con `H = D2`, `W = D3` (ej. SINet / MODNet / PP-HumanSeg).
         - Si dimensiones dinámicas (`-1`), usar `input_width × input_height` configurado (default `256×144` o `512×288`).
       - Salida: soportar 1 canal (`[1, H, W, 1]` o `[1, 1, H, W]`, probabilidad `[0..1]`) y 2 canales (softmax/argmax tomando canal 1 = persona).

2. **Preprocesado Rápido de `VideoFrame` → Tensor RGB:**
   - Implementar downscale bilineal/nearest directo desde `NV12` / `YUY2` / `BGRA` / `RGBA` a RGB `f32`/`f16` en un solo paso (`src/segmentation/ort_backend.rs`) sin alocar una imagen RGB 1080p intermedia! (Para un input de `256×144` o `512×288`, esto toma < 0.3 ms en CPU).

### 5.2. Refinamiento de Máscara (`src/segmentation/refine.rs` — Matemática Pura)
Aplicado en orden determinista sobre el buffer compacto `W_m × H_m`:
1. **Temporal Smoothing (EMA):** si `temporal_smoothing > 0.0` (útil para MediaPipe; default `0.0` en RVM):
   `m[i] = prev[i] * s + raw[i] * (1.0 - s)`.
2. **Edge Shift (Erosión / Dilatación):** `edge_shift_px` en `-8..=+8`:
   - Negativo → erosión separable 1D (horizontal + vertical, `min` en ventana).
   - Positivo → dilatación separable 1D (`max` en ventana).
3. **Threshold & Softness (Smoothstep):**
   - `low = (threshold - softness * 0.5).clamp(0.0, 1.0)`
   - `high = (threshold + softness * 0.5).clamp(0.0, 1.0)`
   - `smoothstep(low, high, val)` (si `high <= low`, paso binario).
4. **Invert Mask:** si `invert_mask == true`, `val = 1.0 - val`.

### 5.3. Composición en Preview (`video.wgsl`) vs. Composición en Grabación (`composite.rs`)
- **En `video.wgsl` (GPU Preview):**
  - Nuevo bloque de uniforms en `VideoUniforms`:
    - `bg_mode: u32` (`0 = Off`, `1 = SolidColor`, `2 = Image`, `3 = Blur`, `4 = MaskOnlyGrayscale`, `5 = MaskOverlayDebug`, `6 = SideBySidePreview`)
    - `chroma_mode: u32` (`0 = MaskTexture (AI)`, `1 = ClassicChromaKey`)
    - `bg_color_rgb: vec4<f32>` (`r, g, b, blur_strength`)
    - `chroma_params: vec4<f32>` (`key_r, key_g, key_b, similarity`)
    - `chroma_params2: vec4<f32>` (`smoothness, spill_reduction, mask_opacity, _pad`)
  - Cuando `bg_mode != 0u`:
    - Si `chroma_mode == 0u`: muestrea `alpha = textureSampleLevel(tex_mask, samp_linear, uv, 0.0).r`.
    - Si `chroma_mode == 1u`: calcula `alpha` en YCbCr contra `key_rgb` + reducción de spill verde/azul en los bordes.
    - Compone según `bg_mode`:
      - `SolidColor`: `mix(bg_color_rgb.rgb, fg_rgb, alpha)`
      - `Image`: `mix(tex_bg(uv).rgb, fg_rgb, alpha)`
      - `Blur`: 9-tap/13-tap disc blur sobre el video de fondo + `mix(blurred, fg_rgb, alpha)`
      - `MaskOnlyGrayscale`: `vec3(alpha)` (ideal para ajustar threshold/edge shift visualmente!)
      - `MaskOverlayDebug`: tiñe el fondo recortado de rojo/magenta translúcido sobre el video real para inspeccionar bordes con precisión
      - `SideBySidePreview`: mitad izquierda video limpio, mitad derecha máscara en blanco y negro
- **En `src/segmentation/composite.rs` (Grabación MP4 en NV12 — 100% independiente de la ventana):**
  - `composite_nv12_solid_color(src_nv12, mask, bg_yuv, out_nv12)` — mezcla directa en Y y UV con upsampling bilineal de `mask`.
  - `composite_nv12_image(src_nv12, bg_nv12, mask, out_nv12)` — `bg_nv12` pre-escalado una sola vez al cambiar imagen/resolución.
  - `composite_nv12_blur(src_nv12, mask, blur_radius, out_nv12)` — downscale 4× + box blur separable + upscale bilineal en NV12, luego mezcla por `mask`.
  - `mask_to_nv12(mask, width, height, out_nv12)` — plano Y = máscara escalada `0..255`, plano UV = `128` (para `DualMaskMp4`).
  - `compose_side_by_side_nv12(src_nv12, mask, out_nv12_2w)` — izquierda = `src_nv12`, derecha = `mask` en escala de grises (ancho `2*W`).
  - `classic_chroma_key_nv12(src_nv12, params) -> AlphaMask` — genera la misma máscara alfa desde YCbCr para que el Chroma Key clásico funcione con TODOS los modos de salida (incluso Dual MP4 y Side-by-Side!).

### 5.4. Sincronización de Grabación (Cero Desfase de Máscara)
- **Cuando `is_recording == false` (solo Preview):**
  - El `SegmentationWorker` corre en modo *latest-frame-wins* (si un frame llega mientras infiere el anterior, reemplaza el slot pendiente). Jamás frena el preview.
- **Cuando `is_recording == true` y `background.apply_to_recording == true`:**
  - En modo **`SyncExact` (default)**: el hilo del recorder envía cada frame a segmentar (o usa la máscara que ya coincida con `frame.sequence` si el worker ya la produjo), garantizando **0 frames de desfase** entre la persona y la máscara en el MP4.
  - En modo **`AsyncLatest` (opcional para CPUs lentas)**: el recorder reutiliza la última máscara disponible sin frenar el framerate de grabación.

---

## 6. Parámetros Configurables (`[background]` en `CaptureInput.toml`)

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackgroundConfig {
    pub enabled: bool,                           // default: false
    pub engine: BackgroundEngine,                // Auto | DirectMl | Cpu | ClassicChromaKey | MockDemo
    pub directml_device_id: i32,                 // default: 0 (selector de GPU si hay iGPU + dGPU!)
    pub ai_dir: Option<PathBuf>,                 // None = <exe_dir>/ai
    pub model_filename: Option<String>,          // None = auto-select (prioriza RVM si hay GPU, sino MediaPipe)
    pub rvm_downsample_ratio: f32,               // 0.125..=1.0, default: 0.375 (óptimo 1080p en RTX 3060)
    pub use_rvm_foreground: bool,                // default: true (descontaminación de bordes)
    pub apply_to_preview: bool,                  // default: true
    pub apply_to_recording: bool,                // default: true
    pub recording_sync_mode: MaskSyncMode,       // SyncExact (default) | AsyncLatest

    // Modo de salida / reemplazo
    pub output_mode: BackgroundOutputMode,       // SolidColor (default) | DualMaskMp4 | SideBySideMatte | Image | Blur
    pub preview_mode: BackgroundPreviewMode,     // MatchOutput (default) | MaskOnly | MaskOverlay | CleanVideo
    pub solid_color_rgb: [u8; 3],                // default: [0, 255, 0] (presets rápidos: Green, Magenta, Blue)
    pub background_image_path: Option<PathBuf>,  // PNG/JPG para modo Image
    pub blur_radius: u32,                        // 3..=45, default: 15

    // Refinamiento de máscara (AI y Chroma)
    pub threshold: f32,                          // 0.0..=1.0, default: 0.50
    pub softness: f32,                           // 0.0..=1.0, default: 0.12
    pub edge_shift_px: i32,                      // -8..=8, default: 0
    pub temporal_smoothing: f32,                 // 0.0..=0.95, default: 0.0 (auto 0.25 para MediaPipe)
    pub invert_mask: bool,                       // default: false

    // Chroma Key clásico (sin IA)
    pub chroma_key_rgb: [u8; 3],                 // default: [0, 177, 64]
    pub chroma_similarity: f32,                  // 0.01..=1.0, default: 0.22
    pub chroma_smoothness: f32,                  // 0.0..=1.0, default: 0.08
    pub chroma_spill_reduction: f32,             // 0.0..=1.0, default: 0.50
}
```

> **Detalle importante sobre laptops con iGPU + RTX 3060:**
> Muchos portátiles con RTX 3060 6GB tienen GPU 0 = Intel/AMD integrada y GPU 1 = NVIDIA RTX 3060 (o viceversa). Por eso `directml_device_id` debe ser configurable (y el `CapabilityProbe` debe enumerar los adaptadores DXGI reales con su nombre y VRAM usando `IDXGIFactory1::EnumAdapters1` para que el usuario elija `"NVIDIA GeForce RTX 3060 (6144 MB)"` por nombre en un dropdown!).

---

## 7. Diseño de UI — Pestaña `Background` (7ª pestaña en `settings_panel.rs`)

1. **Tarjeta de Estado y Hardware (parte superior):**
   - Indicador visual claro:
     - Verde: `● AI Ready — DirectML (NVIDIA GeForce RTX 3060) · 2.1 ms/frame`
     - Amarillo: `● AI Ready — CPU Fallback (slower)`
     - Gris: `○ AI Pack not installed (optional) — Classic Chroma Key available`
   - Botones de acción rápida: **`Open ai/ Folder`**, **`Refresh Models`**, **`Run Benchmark`** (corre 20 frames de prueba en el modelo/GPU elegidos y muestra latencia promedio en ms y FPS teóricos).
2. **Switch principal + Destino:**
   - Checkbox destacado **`Enable Background Mask`** (también accesible como botón rápido en la toolbar o hotkey configurable `Ctrl+B`).
   - Checkboxes **`Apply to Preview`** y **`Apply to Recording`**.
3. **Motor y Modelo:**
   - Selector `Engine`: `Auto (GPU → CPU)` / `DirectML (GPU)` / `CPU` / `Classic Chroma Key (No AI)` / `Demo Silhouette (Mock)`.
   - Selector `GPU Adapter` (enumerado vía DXGI con nombre + VRAM).
   - Selector `Model (.onnx)` (lista de modelos encontrados en `ai/models/` con badge `[RVM]` o `[MediaPipe]`) + slider `RVM Downsample Ratio` y checkbox `Foreground Decontamination`.
4. **Modo de Salida y Preview:**
   - `Output Mode`: `Solid Color (Green Screen)` / `Dual MP4 (Video + _mask.mp4)` / `Side-by-Side Matte (2×W)` / `Custom Image` / `Background Blur`.
   - `Preview View`: `Match Output` / `Mask Only (B&W)` / `Mask Overlay (Debug)` / `Original Video`.
   - Controles contextuales:
     - En `Solid Color`: botones preset **`Green #00FF00`**, **`Magenta #FF00FF`**, **`Blue #0000FF`** + color picker RGB.
     - En `Custom Image`: selector de archivo PNG/JPG (`rfd`).
     - En `Blur`: slider `Blur Radius`.
     - En `Classic Chroma Key`: color picker de clave + sliders `Similarity`, `Smoothness`, `Spill Reduction`.
5. **Refinamiento de Máscara:**
   - Sliders: `Threshold`, `Softness`, `Edge Shift (px)`, `Temporal Smoothing`, checkbox `Invert Mask`, y botón **`Reset Background Settings`**.

---

## 8. Plan de Implementación por Fases (Para Gemini 4 Hydrogen)

### Fase 1 — Configuración, Tipos Base, Refinamiento y Compositor NV12 (Sin dependencias externas aún)
- Crear `src/segmentation/{mod.rs, refine.rs, chroma_key.rs, composite.rs, mock.rs}`.
- Agregar `BackgroundConfig` y enums en `src/config/mod.rs` (con retrocompatibilidad TOML verificada).
- **Tests de fase:**
  - Roundtrip TOML + carga de TOML antiguo sin sección `[background]` + clamping.
  - Tests unitarios matemáticos de `refine.rs` (threshold/softness, erode/dilate, EMA, invert).
  - Tests unitarios de `composite.rs` (SolidColor verde/magenta exacto en NV12, Image NV12, Blur NV12, `mask_to_nv12`, `compose_side_by_side_nv12` con ancho `2*W`) y `chroma_key.rs`.

### Fase 2 — Preview GPU en `video.wgsl` y `src/render/mod.rs`
- Extender `VideoUniforms` y bindings (`tex_mask`, `tex_bg`) en `src/render/video.wgsl` y `src/render/mod.rs`.
- Implementar los modos de preview (`Off`, `SolidColor`, `Image`, `Blur`, `MaskOnly`, `MaskOverlay`, `SideBySide`, `ClassicChromaKey`).
- **Tests de fase:** actualizar y pasar `tests/shader_validation.rs` con `naga` + verificar alineación de `VideoUniforms`.

### Fase 3 — Motor ONNX Dinámico (`ort` + DirectML), Sondeo DXGI y Script AI Pack
- Agregar `ort` (`load-dynamic`, `directml`, `half`) y `half` en `Cargo.toml`.
- Implementar `src/segmentation/probe.rs` (enumeración DXGI de GPUs + escaneo de `ai/` y `models/*.onnx`).
- Implementar `src/segmentation/ort_backend.rs` (carga dinámica segura sin pánicos si falta `onnxruntime.dll`, soporte completo RVM `f16`/`f32` recurrente con `r1..r4`, soporte MediaPipe `NHWC`/`NCHW`, fallback GPU → CPU, benchmark).
- Implementar `src/segmentation/worker.rs`.
- Crear `scripts/fetch-ai-pack.ps1`.
- **Tests de fase:**
  - Test garantizando que si `ai/onnxruntime.dll` no existe, `probe()` reporta `NotInstalled` limpiamente sin crash.
  - Test opcional (`test_real_ort_directml_if_available`) que si detecta `ai/onnxruntime.dll` + modelo `.onnx`, ejecuta 10 inferencias reales y reporta ms/frame en DirectML.

### Fase 4 — Integración en Grabación MP4 (`src/recorder/mod.rs`)
- Integrar los 4 modos de salida en `RecorderController`:
  - `SolidColor` / `Image` / `Blur` (composición NV12 sincronizada cuadro a cuadro).
  - `DualMaskMp4` (segundo `MfSinkWriter` escribiendo `<base>_mask.mp4` + `finalize()` garantizado en ambos).
  - `SideBySideMatte` (un único `MfSinkWriter` `2*W × H` con validación de ancho H.264).
- **Tests de fase (`tests/background_recording_integration.rs` con `ffprobe` real):**
  1. Grabación `SolidColor` (Green Screen) con `MockVideoSource` + `MockSegmentationBackend` → validar con `ffprobe` (H.264 `1280×720`, duración ~2 s, audio AAC).
  2. Grabación `DualMaskMp4` → validar con `ffprobe` que existen **ambos** archivos (`*.mp4` y `*_mask.mp4`), ambos H.264 `1280×720` con igual cantidad de frames/duración.
  3. Grabación `SideBySideMatte` → validar con `ffprobe` dimensiones exactas `2560×720` H.264.

### Fase 5 — Integración en `src/app.rs`, UI Completa e i18n (`EN` / `ES`)
- Conectar `SegmentationWorker`, caché de `BackgroundImage`, hotkey `Ctrl+B` (`toggle_background_mask`), toggle rápido en toolbar y estadísticas en OSD.
- Implementar pestaña `SettingsTab::Background` en `src/ui/settings_panel.rs` con todos los controles, botón `Open ai/ Folder`, botón `Run Benchmark` y traducciones EN/ES en `src/ui/i18n.rs`.
- Actualizar `README.md` documentando el addon opcional `ai/` y el uso del script `scripts/fetch-ai-pack.ps1`.

---

## 9. Checklist Final de Aceptación (Obligatoria para Gemini 4 Hydrogen)

1. `cargo test` → **100% en verde** (todos los tests existentes + todos los unit tests de segmentación/composición + `shader_validation.rs` + `background_recording_integration.rs` validado con `ffprobe`).
2. `cargo clippy --all-targets` → sin warnings ni errores.
3. `cargo fmt --check` → formateo limpio.
4. `cargo build --release` → compila limpiamente `target\release\CaptureInput.exe`.
5. **Verificación estricta de portabilidad (CRÍTICO):**
   Ejecutar `dumpbin /dependents target\release\CaptureInput.exe` y confirmar que **NO aparecen** `onnxruntime.dll`, `DirectML.dll` ni `vcruntime140.dll` — únicamente DLLs estándar de Windows.
6. **Smoke test sin AI Pack:**
   Ejecutar `.\target\release\CaptureInput.exe --smoke-test` en una carpeta sin `ai/` y confirmar código de salida `0`.
7. **Prueba de rendimiento opcional en RTX 3060 (si se descarga el AI Pack con `scripts/fetch-ai-pack.ps1`):**
   Ejecutar el test de inferencia DirectML y reportar modelo usado, GPU detectada y milisegundos por frame reales.
