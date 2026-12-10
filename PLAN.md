# CaptureInput — Plan Técnico y Especificación de Implementación

> **Propósito de este documento:** Especificación completa de arquitectura, requisitos funcionales, parámetros configurables, restricciones de APIs de Windows, plan por fases y checklist de pruebas para que **Gemini 4 Hydrogen** implemente, compile y verifique `CaptureInput.exe` de extremo a extremo.

---

## 1. Visión del Producto y Requisitos No Negociables

**Problema que resuelve:** Poder visualizar en pantalla completa o ventana la salida de video (y audio) de equipos antiguos, servidores sin monitor, BIOS, consolas o cámaras conectados mediante una capturadora USB (HDMI-a-USB, UVC, RCA/S-Video) o webcam, sin la pesadez ni fricción de OBS, con la posibilidad de grabar a MP4 cuando haga falta.

### Requisitos Clave
1. **Un único `.exe` portable (`CaptureInput.exe`)** sin instalador, sin DLLs externas de terceros, sin FFmpeg embebido ni runtime externo (compatible con Windows 10/11 x64).
2. **Detección completa y cambio rápido de entradas:** Enumerar todas las webcams UVC, capturadoras USB y cámaras virtuales disponibles; permitir cambiar de fuente al instante y detectar hot-plug (conexión/desconexión USB) y cambios de resolución al vuelo (ej. transición BIOS → OS) sin crashear ni quedar congelado.
3. **Visualización tipo monitor:** Escalado flexible (`Fit`, `Fill`, `Stretch`, `1:1`, `Integer`), override de Aspect Ratio (`4:3`, `16:9`, etc.), filtro seleccionable (`Nearest Neighbor`, `Bilinear`, `Sharp Bilinear`), **zoom fluido centrado en el cursor + pan**, rotación, espejo, crop, modo Fullscreen, modo Limpio (sin barras) y Always-on-Top.
4. **Grabación MP4 autocontenida:** Guardar stream de video (+ audio si existe/está habilitado) en `.mp4` estándar (H.264/HEVC + AAC) usando Media Foundation nativo (`IMFSinkWriter`), sin interrumpir el preview.
5. **Audio completo:** Detección y auto-emparejamiento automático de la entrada de audio USB de la capturadora/webcam (con opción manual), monitoreo en vivo (passthrough a parlantes/auriculares), ganancia, offset A/V y **VU / Peak Meter estéreo (L/R) en tiempo real**.
6. **Todo parámetro configurable debe ser configurable:** Toda opción de video, cámara/imagen, vista, audio, VU meter, grabación, snapshot, UI y atajos debe estar expuesta en la interfaz, persistida en `CaptureInput.toml` (modo portable junto al `.exe`), validada con rangos seguros y reseteable a valores de fábrica.
7. **Idioma de UI:** **Inglés por defecto (`en`)**, configurable a **Español (`es`)** en tiempo real desde configuración.

---

## 2. Entorno, Lenguaje y Stack Técnico

### 2.1. Toolchain y Entorno Verificado
- **Lenguaje:** Rust (Edition `2021` o `2024`, toolchain `stable-x86_64-pc-windows-msvc`).
- **Compilador / Linker:** Visual Studio 2022 MSVC + Windows 10/11 SDK (ya instalados).
- **Herramienta auxiliar para tests de integración:** `ffprobe` instalado en `C:\Program Files\ffmpeg\bin\ffprobe.exe` (solo usado por `cargo test` para verificar los `.mp4` generados; **nunca** requerido en runtime por `CaptureInput.exe`).

### 2.2. Configuración de Portabilidad (`.cargo/config.toml` y `Cargo.toml`)
Para garantizar que `CaptureInput.exe` no dependa ni siquiera de `vcruntime140.dll`:

```toml
# .cargo/config.toml
[target.x86_64-pc-windows-msvc]
rustflags = ["-C", "target-feature=+crt-static"]
```

```toml
# Perfil release en Cargo.toml
[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = true
panic = "abort"
```

En `src/main.rs`:
```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```
> Nota: Mantener soporte opcional de archivo de log (`CaptureInput.log`) mediante configuración o flag `--log` para diagnóstico cuando no hay consola adjunta.

### 2.3. Dependencias Recomendadas (`Cargo.toml`)
- **UI + Render GPU:** `eframe` con `default-features = false, features = ["wgpu", "default_fonts"]` (evitar `glow` para mantener el binario limpio y usar el pipeline DX12/DX11/Vulkan de `wgpu`).
  - **IMPORTANTE:** Importar `wgpu` y `egui_wgpu` **re-exportados desde `eframe`** (`eframe::wgpu`, `eframe::egui_wgpu`) para evitar conflictos de versiones duplicadas de `wgpu`.
- **APIs nativas de Windows:** `windows` (crate oficial de Microsoft, ej. `0.58` o última versión estable compatible) con las features mínimas necesarias:
  - `Win32_Foundation`
  - `Win32_System_Com`
  - `Win32_System_Com_StructuredStorage`
  - `Win32_System_Threading` *(incluye `AvSetMmThreadCharacteristicsW`)*
  - `Win32_System_Variant`
  - `Win32_Media_MediaFoundation`
  - `Win32_Media_DirectShow` *(`IAMVideoProcAmp`, `IAMCameraControl`)*
  - `Win32_Media_Audio` *(WASAPI: `IMMDeviceEnumerator`, `IAudioClient`, `IAudioCaptureClient`, `IAudioRenderClient`, `WAVEFORMATEX`, `WAVEFORMATEXTENSIBLE`)*
  - `Win32_Media_KernelStreaming`
  - `Win32_Devices_Properties` *(`DEVPKEY_Device_FriendlyName`, `DEVPKEY_Device_ContainerId`)*
  - `Win32_Devices_DeviceAndDriverInstallation` *(`CM_Get_Device_Interface_PropertyW`, `CM_Register_Notification`, `CM_Unregister_Notification`)*
  - `Win32_UI_Shell_PropertiesSystem` *(`IPropertyStore`, `PROPERTYKEY`)*
  - `Win32_UI_WindowsAndMessaging`
- **Utilidades core:**
  - `bytemuck` (`features = ["derive"]`) — uniforms WGSL.
  - `serde` (`features = ["derive"]`), `toml` — configuración portable.
  - `crossbeam-channel` — canales bounded entre captura y grabación.
  - `ringbuf` — buffer circular SPSC lock-free para monitoreo de audio WASAPI de baja latencia.
  - `image` (`default-features = false, features = ["png", "jpeg"]`) — exportación de snapshots.
  - `chrono` — timestamps en nombres de archivo.
  - `rfd` — diálogos nativos de Windows para seleccionar carpeta/archivos.
  - `thiserror` — tipos de error limpios.
  - `tracing`, `tracing-subscriber` — logging estructurado.
- **Dev-dependencies (solo tests):**
  - `naga` (`features = ["wgsl-in"]`) — validación estática del shader `src/render/video.wgsl` en `cargo test` sin requerir GPU.

---

## 3. Estructura del Proyecto

```text
d:\dev\CaptureInput\
├── PLAN.md                        # Este documento
├── Cargo.toml
├── .cargo\
│   └── config.toml                # +crt-static para MSVC x64
├── src\
│   ├── main.rs                    # Entrypoint, flags CLI (--demo, --config, --smoke-test, --log, --version)
│   ├── lib.rs                     # Re-exports públicos para tests de integración en tests/
│   ├── app.rs                     # CaptureInputApp (eframe::App), coordinación de hilos y cierre limpio
│   ├── config\
│   │   ├── mod.rs                 # AppConfig, DeviceProfile, defaults, clamping/validación, load/save portable
│   │   └── hotkeys.rs             # Definición, parseo, serialización y detección de atajos configurables
│   ├── video\
│   │   ├── mod.rs                 # Trait VideoSource, VideoFrame (Arc), PixelFormat, VideoMode, VideoDeviceInfo
│   │   ├── mf_enum.rs             # MFEnumDeviceSources, GetNativeMediaType, lectura de ContainerId (CfgMgr32)
│   │   ├── mf_capture.rs          # Hilo IMFSourceReader, watchdog de señal, auto-reconexión, cambio de modo al vuelo
│   │   ├── mf_controls.rs         # IAMVideoProcAmp + IAMCameraControl (GetRange / Get / Set / Reset)
│   │   ├── convert.rs             # Conversores optimizados CPU: YUY2/BGRA/RGB24/UYVY -> NV12 y NV12/YUY2 -> RGB
│   │   └── mock.rs                # MockVideoSource (barras SMPTE + movimiento + simulación de cortes/cambios)
│   ├── audio\
│   │   ├── mod.rs                 # Trait AudioSource, AudioPacket, AudioDeviceInfo, algoritmo de auto-emparejamiento
│   │   ├── wasapi_enum.rs         # Enumeración eCapture/eRender + lectura de DEVPKEY_Device_ContainerId
│   │   ├── wasapi_capture.rs      # Hilo WASAPI event-driven (MMCSS "Pro Audio"), ganancia, resample a 44.1/48kHz
│   │   ├── wasapi_monitor.rs      # Hilo WASAPI render (passthrough SPSC + volumen + control de drift)
│   │   ├── meter.rs               # Motor lock-free de RMS/Peak en dBFS, Peak Hold, decay y clipping por canal
│   │   └── mock.rs                # MockAudioSource (senoidal estéreo calibrada para tests y --demo)
│   ├── render\
│   │   ├── mod.rs                 # VideoRenderer (egui_wgpu::Callback), texturas NV12/YUY2/RGBA, uniforms GPU
│   │   ├── viewport.rs            # Matemática pura: Fit/Fill/Stretch/1:1/Integer, Aspect Override, Zoom-to-cursor, Pan
│   │   └── video.wgsl             # Shader WGSL: YUV->RGB, BT.601/709/2020, Full/Limited, Deinterlace, Crop, Sharp Bilinear
│   ├── recorder\
│   │   ├── mod.rs                 # RecorderController, reloj monotónico A/V, cola bounded, límites de tiempo/tamaño
│   │   ├── mf_sink.rs             # IMFSinkWriter (H.264/HEVC + AAC), fallback HW->SW, Finalize seguro
│   │   ├── filename.rs            # Expansión de plantillas {device}/{yyyy-MM-dd_HH-mm-ss} y sanitización Windows
│   │   └── snapshot.rs            # Guardado de PNG/JPEG desde VideoFrame
│   ├── hotplug.rs                 # Notificaciones USB (CM_Register_Notification) para refresco automático de dispositivos
│   └── ui\
│       ├── mod.rs                 # Layout principal, Fullscreen, modo Limpio, auto-hide de barras, OSD de stats
│       ├── toolbar.rs             # Barra superior compacta (Video, Audio, Zoom, REC, Snapshot, Settings)
│       ├── statusbar.rs           # Barra inferior (VU Meter + telemetría)
│       ├── vu_meter.rs            # Widget VU/Peak Meter estéreo L/R a 60fps con escala dBFS y LED CLIP
│       ├── settings_panel.rs      # Panel lateral colapsable con las 6 pestañas de configuración completa
│       └── i18n.rs                # Diccionario tipado EN (default) / ES
└── tests\
    ├── recorder_integration.rs    # Test real IMFSinkWriter (MP4 video+audio y solo video) validado con ffprobe
    ├── device_enum_smoke.rs       # Test real de enumeración MF + WASAPI sin crashear con 0..N dispositivos
    └── shader_validation.rs       # Validación estática de src/render/video.wgsl mediante naga
```

---

## 4. Arquitectura de Concurrencia y Pipelines

### 4.1. Flujo de Datos (Cero bloqueos en el preview)

```text
[Hilo Captura Video (MF, MTA)] ──► LatestFrameSlot (Arc<VideoFrame>) ──► [Hilo UI/Render (egui + wgpu, STA)]
            │                                                                         ▲
            └── (si REC activo, Arc::clone, bounded(N)) ──► [Hilo Recorder (IMFSinkWriter, MTA)]
                                                                      ▲
[Hilo Captura Audio (WASAPI, MTA)] ── (si REC activo, bounded) ───────┘
            ├──► AudioMeterAtomics (L/R RMS, Peak, Clip) ──► [Hilo UI (VU Meter 60fps)]
            └──► RingBuf SPSC (si monitoreo activo) ──► [Hilo Render Audio (WASAPI Render, MTA)]
```

### 4.2. Reglas de Diseño por Pipeline

#### A. Pipeline de Video (`src/video/`)
- **Abstracción:** `VideoFrame` contiene `width: u32`, `height: u32`, `stride: usize`, `format: PixelFormat` (`Nv12`, `Yuy2`, `Bgra`, `Rgba`), `timestamp_hns: i64`, `captured_at: Instant`, `interlaced: bool`, `sequence: u64`, `data: Vec<u8>`. Se comparte mediante `Arc<VideoFrame>` para evitar copias entre preview, recorder y snapshots.
- **Formato de transporte interno preferido:** `NV12` (1.5 bytes/píxel; aceptado nativamente por `IMFSinkWriter` H.264/HEVC y decodificado en GPU por `video.wgsl`). Si el usuario desactiva la conversión de Media Foundation o el driver entrega `YUY2`/`BGRA`/`RGB24`, `VideoRenderer` renderiza `NV12`/`YUY2`/`BGRA`/`RGBA` directamente en GPU y `video/convert.rs` convierte a `NV12` solo cuando hace falta alimentar el recorder.
- **Resiliencia ante cambios de señal (equipos antiguos / BIOS / reinicios):**
  - Al recibir `MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED`, releer el `IMFMediaType` actual, actualizar dimensiones/stride al vuelo y continuar sin cortar el preview.
  - Watchdog de señal: si no llega un frame válido en `reconnect_timeout_ms` o `ReadSample` devuelve error de dispositivo perdido (`MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED`, `MF_SOURCE_READERF_ENDOFSTREAM`), pasar a estado `SignalLost / Reconnecting` y reintentar reabrir cada `reconnect_interval_ms`, reaplicando el perfil y los controles `IAMVideoProcAmp`/`IAMCameraControl` al volver la señal.
- **Controles Hardware:** Al abrir el `IMFMediaSource`, intentar `cast::<IAMVideoProcAmp>()` y `cast::<IAMCameraControl>()`. Consultar `GetRange` para cada propiedad; las propiedades que devuelvan `E_PROP_ID_UNSUPPORTED` se marcan como no soportadas y no bloquean el resto.

#### B. Pipeline de Audio (`src/audio/`)
- **Emparejamiento automático Video ↔ Audio:**
  - Obtener `DEVPKEY_Device_ContainerId` del `symbolic_link` del dispositivo de video vía `CM_Get_Device_Interface_PropertyW`.
  - Obtener `DEVPKEY_Device_ContainerId` del `IPropertyStore` de cada `IMMDevice` de captura WASAPI.
  - Si coinciden (y el GUID no es nulo `{00000000-...}`), marcar como `paired_with_video = true`. Como heurística secundaria de respaldo, comparar coincidencia de prefijo significativo del nombre amigable (ej. `"USB Digital Audio"` / nombre del dispositivo compuesto).
- **Captura WASAPI:**
  - Hilo dedicado con `CoInitializeEx(COINIT_MULTITHREADED)` y `AvSetMmThreadCharacteristicsW("Pro Audio")`.
  - Modo compartido event-driven (`AUDCLNT_SHAREMODE_SHARED | AUDCLNT_STREAMFLAGS_EVENTCALLBACK`).
  - Convertir el mix format nativo (típicamente `f32` IEEE float o `i16` PCM) a muestras `f32` estéreo/mono normalizadas `[-1.0, 1.0]`, aplicar ganancia digital (`10^(gain_db / 20.0)`), actualizar `AudioMeter` y distribuir al monitoreo y al recorder.
  - Si la frecuencia nativa no es `44100` ni `48000` Hz (o no coincide con la frecuencia configurada del encoder/monitor), aplicar resampling lineal/Hermite de baja latencia antes de enviar al recorder o al render de monitoreo.
- **Monitoreo en Vivo (Passthrough):**
  - Hilo dedicado WASAPI `eRender` leyendo de un `ringbuf` SPSC lock-free.
  - Control de drift: si el nivel de llenado del ring buffer supera `target_buffer_ms * 2`, descartar muestras viejas suavemente para mantener la latencia acotada y evitar acumulación de delay tras horas de uso.
- **Medidor de Nivel (`src/audio/meter.rs`):**
  - Calcula por canal (L/R):
    - $\text{RMS}_{\text{dBFS}} = 20 \cdot \log_{10}(\max(\text{rms}, 10^{-6}))$
    - $\text{Peak}_{\text{dBFS}} = 20 \cdot \log_{10}(\max(\text{peak}, 10^{-6}))$
  - Mantiene `peak_hold_db` durante `peak_hold_ms` y luego decae a razón de `peak_decay_db_per_sec`.
  - Activa flag `clipped` si $\text{Peak}_{\text{dBFS}} \ge \text{clip\_threshold\_db}$ (reseteable por clic del usuario en el LED `CLIP`).

#### C. Renderizado GPU y Viewport (`src/render/`)
- **Texturas GPU en `VideoRenderer`:**
  - `NV12`: textura Y (`TextureFormat::R8Unorm`, `W x H`) + textura UV (`TextureFormat::Rg8Unorm`, `W/2 x H/2`).
  - `YUY2`: textura empaquetada (`TextureFormat::Rgba8Unorm`, `W/2 x H`), decodificada por par de píxeles `(Y0, U, Y1, V)` en el fragment shader.
  - `BGRA` / `RGBA`: textura única (`Bgra8Unorm` / `Rgba8Unorm`, `W x H`).
  - Solo se recrean las texturas al cambiar dimensiones o formato; en cada frame nuevo se actualiza con `queue.write_texture(...)`.
- **Shader `src/render/video.wgsl`:**
  - Uniform buffer alineado a 16 bytes (`#[repr(C)]`, `bytemuck::Pod + Zeroable`):
    - `pixel_format` (NV12 / YUY2 / BGRA / RGBA)
    - `color_space` (BT.601 / BT.709 / BT.2020)
    - `color_range` (Limited 16–235 / Full 0–255)
    - `deinterlace_mode` (Off / Bob TFF / Bob BFF / Blend) + `field_parity`
    - `filter_mode` (Nearest / Bilinear / Sharp Bilinear)
    - `rotation` (0/90/180/270), `flip_h`, `flip_v`
    - `crop_uv` (`left, top, right, bottom` normalizados)
    - `brightness`, `contrast`, `saturation`, `gamma` (post-procesado software)
    - `tex_size`, `viewport_size`
- **Matemática de Viewport (`src/render/viewport.rs` — 100% pura y testeable):**
  - Calcula el rectángulo base según `ScaleMode` (`Fit`, `Fill`, `Stretch`, `Native1to1`, `Integer`), `AspectRatioOverride` (`Auto`, `4:3`, `16:9`, `16:10`, `5:4`, `3:2`, `Custom`), `crop` y `rotation` (intercambiando ancho/alto lógico en 90°/270°).
  - Aplica `zoom` (`0.25..=16.0`) y `pan_offset`.
  - Implementa `zoom_at_cursor(cursor_pos, new_zoom)` garantizando que el punto de textura bajo el puntero permanezca inmóvil al hacer scroll con la rueda.
  - Clamping opcional del pan para evitar perder el video fuera de pantalla.

#### D. Grabación MP4 (`src/recorder/`)
- **API:** `MFCreateSinkWriterFromURL` (Media Foundation).
- **Stream de Video:**
  - Output: `MFVideoFormat_H264` (default) o `MFVideoFormat_HEVC`.
  - Input al SinkWriter: `MFVideoFormat_NV12` con ancho y alto **pares** (`w & !1`, `h & !1`).
  - Configurar `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS` si `encoder_mode == AutoHardware`. Si falla la negociación del stream o `BeginWriting()`, reintentar automáticamente creando el SinkWriter en modo Software (`FALSE`) y notificar en el log/estado.
  - Aplicar vía `ICodecAPI` (si el MFT lo expone): `CODECAPI_AVEncCommonRateControlMode` (`CBR`/`VBR`/`Quality`), `CODECAPI_AVEncCommonQuality`, `CODECAPI_AVEncMPVGOPSize` (`fps * keyframe_interval_secs`).
  - Aplicar `MF_MT_AVG_BITRATE`, `MF_MT_MPEG2_PROFILE` (`Baseline`/`Main`/`High`), `MF_MT_FRAME_RATE`, `MF_MT_FRAME_SIZE`, `MF_MT_INTERLACE_MODE = MFVideoInterlace_Progressive`.
- **Stream de Audio (cuando `include_audio == true` y hay entrada de audio activa):**
  - Output: `MFAudioFormat_AAC` (`MF_MT_AUDIO_BITS_PER_SAMPLE = 16`, `MF_MT_AAC_PAYLOAD_TYPE = 0`).
  - Input al SinkWriter: `MFAudioFormat_PCM` de **16-bit signed (`i16`)**.
  - **Restricciones obligatorias de `CLSID_AACMFTEncoder` en Windows:**
    - Sample rate permitido únicamente: **`44100`** o **`48000`** Hz.
    - Canales permitidos: **`1`** (Mono) o **`2`** (Stereo).
    - Bitrates válidos exactos (`MF_MT_AUDIO_AVG_BYTES_PER_SECOND`): **`12000` (96 kbps)**, **`16000` (128 kbps)**, **`20000` (160 kbps)** o **`24000` (192 kbps)**. Nunca pasar 256/320 kbps ni valores arbitrarios.
- **Sincronización A/V y Cierre Seguro:**
  - El primer frame de video al iniciar grabación fija `t0 = frame.captured_at` (`llSampleTime = 0`).
  - Los paquetes de audio con timestamp anterior a `t0` se descartan; el resto usa `sample_time_hns = ((pkt.captured_at - t0) + av_offset_ms)` en unidades de 100 ns, clamped a `>= 0` y estrictamente monotónico por stream.
  - Al detener grabación (o al cerrar la ventana si estaba grabando), vaciar la cola de escritura y llamar obligatoriamente a `IMFSinkWriter::Finalize()` para escribir el átomo `moov` y dejar un MP4 válido.

---

## 5. Catálogo Completo de Parámetros Configurables (`CaptureInput.toml`)

Toda propiedad de `AppConfig` debe persistirse en `CaptureInput.toml` (en el directorio del `.exe`, con fallback a `%APPDATA%\CaptureInput\CaptureInput.toml` si el directorio del `.exe` es de solo lectura), validarse/clampearse al cargar y ser editable desde la UI con botón de reset por sección y reset global.

### `[general]`
- `language`: `"en"` (default) | `"es"`
- `theme`: `"dark"` (default) | `"light"` | `"high_contrast"`
- `ui_scale`: `f32` (`0.75..=1.50`, default `1.0`)
- `portable_config`: `bool` (default `true`)
- `auto_start_last_device`: `bool` (default `true`)
- `remember_window_geometry`: `bool` (default `true`)
- `window_pos`: `Option<[f32; 2]>`, `window_size`: `Option<[f32; 2]>`, `window_maximized`: `bool`
- `enable_file_log`: `bool` (default `false`)

### `[video]`
- `last_device_id`: `Option<String>` (`symbolic_link`)
- `preferred_width`: `Option<u32>`, `preferred_height`: `Option<u32>`
- `preferred_fps_num`: `Option<u32>`, `preferred_fps_den`: `Option<u32>`
- `preferred_subtype`: `"auto"` (default) | `"NV12"` | `"YUY2"` | `"MJPG"` | `"RGB24"` | `"RGB32"` | `"UYVY"` | `"I420"`
- `mf_video_processing`: `bool` (default `true`)
- `auto_reconnect`: `bool` (default `true`)
- `reconnect_timeout_ms`: `u64` (`500..=15000`, default `2000`)
- `reconnect_interval_ms`: `u64` (`250..=10000`, default `1000`)
- `save_per_device_profiles`: `bool` (default `true`)
- `device_profiles`: `BTreeMap<String, DeviceProfile>` *(guarda resolución, FPS, subtipo, audio emparejado, ajustes ProcAmp/Camera, crop y aspect ratio por dispositivo)*

### `[image]` *(Procesado Software en GPU)*
- `color_space`: `"auto"` (default) | `"bt601"` | `"bt709"` | `"bt2020"`
- `color_range`: `"auto"` (default) | `"limited"` | `"full"`
- `deinterlace`: `"off"` (default) | `"bob_tff"` | `"bob_bff"` | `"blend"`
- `sw_brightness`: `f32` (`-1.0..=1.0`, default `0.0`)
- `sw_contrast`: `f32` (`0.0..=3.0`, default `1.0`)
- `sw_saturation`: `f32` (`0.0..=3.0`, default `1.0`)
- `sw_gamma`: `f32` (`0.2..=4.0`, default `1.0`)
- `crop_top`: `u32`, `crop_bottom`: `u32`, `crop_left`: `u32`, `crop_right`: `u32` (default `0`)

### `[view]`
- `scale_mode`: `"fit"` (default) | `"fill"` | `"stretch"` | `"native_1to1"` | `"integer"`
- `aspect_ratio`: `"auto"` (default) | `"4:3"` | `"16:9"` | `"16:10"` | `"5:4"` | `"3:2"` | `"custom"`
- `custom_aspect_w`: `f32` (default `4.0`), `custom_aspect_h`: `f32` (default `3.0`)
- `scale_filter`: `"bilinear"` (default) | `"nearest"` | `"sharp_bilinear"`
- `rotation`: `u16` (`0` | `90` | `180` | `270`, default `0`)
- `flip_h`: `bool` (default `false`), `flip_v`: `bool` (default `false`)
- `zoom_min`: `f32` (`0.1..=1.0`, default `0.25`)
- `zoom_max`: `f32` (`2.0..=32.0`, default `16.0`)
- `zoom_step`: `f32` (`1.05..=2.0`, default `1.15`)
- `zoom_to_cursor`: `bool` (default `true`)
- `clamp_pan`: `bool` (default `true`)
- `background_rgb`: `[u8; 3]` (default `[0, 0, 0]`)
- `double_click_action`: `"toggle_fullscreen"` (default) | `"reset_zoom"` | `"none"`
- `always_on_top`: `bool` (default `false`)
- `auto_hide_ui_in_fullscreen`: `bool` (default `true`)
- `auto_hide_delay_ms`: `u64` (`500..=10000`, default `2000`)
- `show_osd_stats`: `bool` (default `false`)
- `osd_position`: `"top_left"` (default) | `"top_right"` | `"bottom_left"` | `"bottom_right"`
- `osd_opacity`: `f32` (`0.2..=1.0`, default `0.75`)

### `[audio]`
- `input_mode`: `"auto_paired"` (default) | `"manual"` | `"disabled"`
- `manual_input_device_id`: `Option<String>`
- `input_gain_db`: `f32` (`-24.0..=24.0`, default `0.0`)
- `input_muted`: `bool` (default `false`)
- `force_mono`: `bool` (default `false`)
- `monitor_enabled`: `bool` (default `false`)
- `monitor_output_device_id`: `Option<String>` (`None` = Default Windows Output)
- `monitor_volume`: `f32` (`0.0..=2.0`, default `1.0`)
- `monitor_muted`: `bool` (default `false`)
- `monitor_buffer_ms`: `u32` (`20..=200`, default `40`)
- `av_sync_offset_ms`: `i32` (`-500..=500`, default `0`)
- `meter_min_db`: `f32` (`-90.0..=-36.0`, default `-60.0`)
- `meter_yellow_db`: `f32` (`-30.0..=-6.0`, default `-12.0`)
- `meter_red_db`: `f32` (`-12.0..=-1.0`, default `-3.0`)
- `meter_clip_db`: `f32` (`-3.0..=0.0`, default `-0.5`)
- `meter_peak_hold_ms`: `u32` (`0..=3000`, default `1000`)
- `meter_peak_decay_db_s`: `f32` (`5.0..=60.0`, default `20.0`)
- `meter_placement`: `"statusbar"` (default) | `"overlay"` | `"both"` | `"hidden"`

### `[recording]`
- `output_dir`: `PathBuf` (default: `./Recordings` junto al `.exe` si es escribible, sino carpeta `Videos/CaptureInput`)
- `filename_template`: `String` (default: `"Capture_{device}_{yyyy-MM-dd_HH-mm-ss}.mp4"`)
- `video_codec`: `"h264"` (default) | `"hevc"`
- `encoder_mode`: `"auto_hardware"` (default) | `"software"`
- `rate_control`: `"vbr"` (default) | `"cbr"` | `"quality"`
- `video_bitrate_kbps`: `u32` (`500..=100000`, default `8000`)
- `video_quality`: `u32` (`1..=100`, default `75`)
- `h264_profile`: `"baseline"` | `"main"` | `"high"` (default `"high"`)
- `keyframe_interval_secs`: `u32` (`1..=10`, default `2`)
- `max_fps`: `Option<u32>` (`None` = igual a la fuente)
- `include_audio`: `bool` (default `true`)
- `audio_sample_rate`: `u32` (`44100` | `48000`, default `48000`)
- `audio_bitrate_kbps`: `u32` (`96` | `128` | `160` | `192`, default `192`)
- `audio_channels`: `u16` (`1` | `2`, default `2`)
- `frame_queue_capacity`: `usize` (`15..=240`, default `60`)
- `on_source_change_while_recording`: `"stop_and_save"` (default) | `"block_switch"`
- `max_duration_mins`: `Option<u32>` (default `None`)
- `max_file_size_mb`: `Option<u64>` (default `None`)

### `[snapshot]`
- `output_dir`: `PathBuf` (default: mismo que `[recording].output_dir`)
- `filename_template`: `String` (default: `"Snapshot_{device}_{yyyy-MM-dd_HH-mm-ss}"`)
- `format`: `"png"` (default) | `"jpeg"`
- `jpeg_quality`: `u8` (`1..=100`, default `92`)

### `[hotkeys]` *(todos editables desde UI)*
- `toggle_fullscreen`: `"F11"`
- `toggle_clean_ui`: `"H"`
- `toggle_recording`: `"F9"`
- `take_snapshot`: `"F12"`
- `toggle_monitor_mute`: `"M"`
- `zoom_in`: `"Ctrl+Plus"`
- `zoom_out`: `"Ctrl+Minus"`
- `zoom_reset`: `"Ctrl+0"`
- `toggle_always_on_top`: `"Ctrl+T"`
- `toggle_settings`: `"Ctrl+Comma"`
- `toggle_osd`: `"F3"`
- `quick_switch_1..9`: `"Ctrl+1"` .. `"Ctrl+9"`

---

## 6. Diseño de Interfaz (UI / UX)

1. **Toolbar superior (compacta, ~34 px, ocultable en modo limpio/fullscreen):**
   - Dropdown **Video Source** + botón 🔄 **Refresh**.
   - Dropdown **Audio Source** (indicando `[Paired]` cuando coincide por `ContainerId`) + botón 🔊/🔇 **Monitor** + mini slider de volumen.
   - Botones rápidos de escala (`Fit` / `Fill` / `1:1`), Zoom (`-` / `100%` / `+`), 📌 **Top**, ⛶ **Fullscreen**.
   - Botón rojo **`● REC`** (cambia a **`■ STOP 00:01:23`** con punto pulsante durante la grabación) + botón 📷 **Snap**.
   - Botón ⚙️ **Settings** (abre/cierra panel lateral derecho de ~360 px).
2. **Viewport central:**
   - Renderiza el frame GPU a máxima fluidez.
   - Rueda del mouse = zoom-to-cursor; arrastrar con botón izquierdo = pan; doble clic = acción configurable.
   - Banner discreto si `No Signal` / `Reconnecting...` / `No video device selected`.
   - Badge flotante transitorio (1.2 s) al cambiar zoom (ej. `150%`) o al guardar snapshot (`Saved Snapshot_...png`).
   - OSD técnico opcional (FPS captura, FPS UI, resolución, subtipo, drops, grabación MB/duración).
3. **Status Bar inferior (~26 px, ocultable):**
   - **VU Meter estéreo (L / R):** dos barras horizontales finas con marcas de escala (`-60`, `-36`, `-24`, `-12`, `-6`, `0 dB`), segmentos verde/amarillo/rojo, rayita vertical blanca de Peak Hold y cuadrito **`CLIP`** rojo clicable para resetear.
   - Telemetría derecha: `1920x1080 @ 60.0 fps · NV12 · Zoom 100%` + estado REC (`REC 18.4 MB · 0 drops`).
4. **Panel de Configuración (6 pestañas claras, todo con Reset individual/por pestaña):**
   - `Source` (Video)
   - `Camera & Image` (Hardware ProcAmp/CameraControl + Software GPU + Crop)
   - `View` (Scaling, Aspect Ratio, Filter, Rotation/Flip, Zoom, Fullscreen, OSD)
   - `Audio` (Input, Gain, Monitor Passthrough, A/V Offset, VU Meter settings)
   - `Recording` (MP4 Codec/Encoder/Bitrate/Audio AAC/Limits + Snapshot)
   - `General` (Language EN/ES, Theme, Portable config, Hotkeys editor, Import/Export TOML, Factory Reset)

---

## 7. Flags CLI de Soporte y Testabilidad

`CaptureInput.exe` debe aceptar los siguientes argumentos CLI (útiles tanto para usuarios avanzados como para pruebas automatizadas):
- `--demo`: Arranca añadiendo/seleccionando `MockVideoSource` (barras SMPTE animadas 1280×720@60fps con selector de formato NV12/YUY2/RGBA) y `MockAudioSource` (tono senoidal calibrado), permitiendo probar todo el flujo visual, zoom, VU meter y grabación MP4 sin cámara física.
- `--config <path>`: Usa un archivo TOML de configuración alternativo.
- `--log`: Habilita escritura de `CaptureInput.log` junto al ejecutable.
- `--smoke-test`: Inicializa configuración, Media Foundation (`MFStartup`), enumeración de dispositivos y compilación de estructuras core, verifica que todo responde sin error y sale inmediatamente con código `0` (sin abrir ventana bloqueante).
- `--version`: Imprime versión y sale con código `0`.

---

## 8. Plan de Implementación por Fases (Para Gemini 4 Hydrogen)

### Fase 1 — Scaffolding, Configuración Portable y Matemática de Viewport
- Crear proyecto Rust (`Cargo.toml`, `.cargo/config.toml`, `src/lib.rs`, `src/main.rs`).
- Implementar `src/config/mod.rs`, `src/config/hotkeys.rs`, `src/render/viewport.rs`, `src/recorder/filename.rs` y `src/ui/i18n.rs` (EN default + ES).
- **Verificación de fase:** `cargo test` pasando unit tests de config (roundtrip TOML, clamping, perfiles por dispositivo), viewport (Fit/Fill/Stretch/1:1/Integer, Aspect Override, rotación 90/270, invariante zoom-to-cursor, pan clamping) y filename templates/sanitización Windows.

### Fase 2 — Pipeline de Renderizado GPU (`wgpu` + `video.wgsl`) y Modo `--demo`
- Implementar `src/video/mod.rs`, `src/video/mock.rs` (patrón SMPTE en `NV12`, `YUY2` y `RGBA`), `src/render/video.wgsl` y `src/render/mod.rs`.
- Montar ventana mínima `eframe` que renderice `MockVideoSource` con zoom/pan/filtros/crop/rotación/deinterlace.
- **Verificación de fase:** `tests/shader_validation.rs` validando `video.wgsl` con `naga` + `cargo build` verde.

### Fase 3 — Captura Real de Video (Media Foundation), Controles Hardware y Hot-Plug
- Implementar `src/video/mf_enum.rs`, `src/video/mf_capture.rs`, `src/video/mf_controls.rs`, `src/video/convert.rs` y `src/hotplug.rs`.
- Asegurar COM MTA en el hilo de captura, manejo de `MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED` y watchdog de auto-reconexión.
- **Verificación de fase:** Unit tests de `video/convert.rs` (`YUY2`/`BGRA`/`RGB24` → `NV12` y `NV12` → `RGB` con dimensiones pares/impares y strides con padding) + `tests/device_enum_smoke.rs` ejecutando enumeración real sin pánico.

### Fase 4 — Pipeline de Audio (WASAPI), Auto-Emparejamiento, Monitoreo y VU Meter
- Implementar `src/audio/mod.rs`, `wasapi_enum.rs`, `wasapi_capture.rs`, `wasapi_monitor.rs`, `meter.rs`, `mock.rs` y `src/ui/vu_meter.rs`.
- Implementar emparejamiento automático por `DEVPKEY_Device_ContainerId` y resampler de baja latencia.
- **Verificación de fase:** Unit tests matemáticos de `meter.rs` (onda senoidal full-scale → Peak `0.0 ± 0.05 dBFS`, RMS `-3.01 ± 0.05 dBFS`; silencio → `meter_min_db`; clipping detection; peak hold y decay) + enumeración WASAPI real en `device_enum_smoke.rs`.

### Fase 5 — Grabación MP4 (`IMFSinkWriter`) y Snapshots
- Implementar `src/recorder/mf_sink.rs`, `src/recorder/mod.rs` y `src/recorder/snapshot.rs`.
- Respetar estrictamente las restricciones de `CLSID_AACMFTEncoder` (PCM `i16`, 44.1/48 kHz, 1/2 ch, 96/128/160/192 kbps) y fallback automático Hardware → Software en H.264/HEVC.
- Garantizar `Finalize()` limpio al detener y en `Drop` / cierre de aplicación.
- **Verificación de fase:** `tests/recorder_integration.rs` generando:
  1. Un `.mp4` real de 2 segundos (`1280x720 @ 30fps` NV12 sintético + `48000 Hz` estéreo 440 Hz PCM `i16`) y validándolo con `C:\Program Files\ffmpeg\bin\ffprobe.exe` (formato MP4 válido, stream `h264` `1280x720`, stream `aac` `48000 Hz` 2ch, duración ~2.0 s).
  2. Un `.mp4` real **solo video** validado con `ffprobe` (sin stream de audio, video `h264` válido).
  3. Snapshots PNG y JPEG validados decodificándolos con `image::open` y comprobando dimensiones.

### Fase 6 — Interfaz Completa, Integración Final y Validación Release Portable
- Implementar `src/app.rs`, `src/ui/mod.rs`, `toolbar.rs`, `statusbar.rs`, `settings_panel.rs` (las 6 pestañas con el 100% de los parámetros de la Sección 5), OSD, atajos configurables, importar/exportar config y cambio de idioma en vivo (`en` ↔ `es`).
- Ejecutar la **Checklist Final de Aceptación** completa.

---

## 9. Checklist Final de Aceptación (Obligatoria antes de dar por terminado)

Gemini 4 Hydrogen debe ejecutar y reportar el resultado de cada uno de estos pasos:

1. `cargo test` → **100% de unit tests e integration tests en verde** (incluyendo validación `ffprobe` de los MP4 reales y validación `naga` de `video.wgsl`).
2. `cargo clippy --all-targets` → sin errores ni warnings relevantes.
3. `cargo fmt --check` → código formateado consistentemente.
4. `cargo build --release` → compila limpiamente generando `target\release\CaptureInput.exe`.
5. **Verificación de portabilidad (0 DLLs externas):**
   Ejecutar `dumpbin /dependents target\release\CaptureInput.exe` (usando `dumpbin.exe` de VS 2022) y confirmar que **solo** aparecen DLLs nativas del sistema operativo Windows (`KERNEL32.dll`, `USER32.dll`, `ole32.dll`, `MFPlat.DLL`, `MFReadWrite.dll`, `MF.dll`, `CFGMGR32.dll`, `d3d11.dll`, `dxgi.dll`, etc.) — **sin** `vcruntime140.dll`, **sin** `avcodec*.dll`, **sin** DLLs externas.
6. **Smoke test de binario Release:**
   Ejecutar `.\target\release\CaptureInput.exe --version` y `.\target\release\CaptureInput.exe --smoke-test` confirmando código de salida `0`.
7. Reportar tamaño final de `CaptureInput.exe` en MB y cualquier observación o limitación detectada durante las pruebas.
