# CaptureInput — Plan de Desarrollo: Selector Visual de Entradas (Visual Input Switcher)

> **Propósito de este documento:** Especificación técnica y plan de implementación por fases para incorporar un **Selector Visual de Entradas (Input Switcher)** opcional con miniaturas de preview y cambio en 1 clic a `CaptureInput`, diseñado para que **Gemini 4 Hydrogen** lo implemente y verifique sobre la base de código actual en `d:\dev\CaptureInput`.

---

## 1. Objetivos y Principios de Diseño

1. **Identificación visual inmediata y cambio en 1 clic:**
   - Permitir ver qué imagen entrega cada entrada de video conectada (webcams, capturadoras HDMI-a-USB, digitalizadoras) sin depender únicamente de nombres genéricos de Windows (ej. múltiples *"USB Video"*).
   - Cambiar de origen con **1 solo clic** sobre la miniatura (o teclas `1`–`9` cuando el Quick Grid está abierto).
2. **Arquitectura segura para el Bus USB (Round-Robin por defecto):**
   - **Modo por defecto: `RoundRobin` (Smart Scanner secuencial)** — abre **una sola entrada secundaria por vez**, captura un frame nítido, cierra y libera inmediatamente el dispositivo (`IMFMediaSource::Shutdown()`), y pasa al siguiente.
   - Evita saturación de hubs USB 2.0 (`ERROR_NO_SYSTEM_RESOURCES`), mantiene el uso de CPU/RAM mínimo (< 1% CPU, < 5 MB RAM) y no deja encendidos simultáneamente los LEDs de todas las webcams.
   - Además ofrecer como modos configurables:
     - `OnDemand`: escanea todas las entradas **una sola vez** al abrir el switcher (o al pulsar *Refresh Previews*) y luego queda en reposo total.
     - `Live` (opcional avanzado para USB 3.0): mantiene abiertos hasta `max_live_streams` previews simultáneos en la menor resolución nativa a FPS bajos (`1–15 fps`, default `5 fps`).
3. **100% Opcional — Cero Consumo Cuando Está Oculto:**
   - El dropdown existente en la toolbar (`src/ui/toolbar.rs`) se mantiene intacto.
   - El Switcher arranca **cerrado/oculto por defecto**.
   - Mientras no está visible (ni el Quick Grid Popup ni la Tira acoplable), **0 lectores secundarios abiertos, 0% CPU, 0 tráfico USB, 0 LEDs encendidos**.
4. **Dos Formatos Visuales Opcionales:**
   - **Quick Switcher Grid (Popup / Overlay):** grilla centrada sobre el viewport invocada desde botón en toolbar o atajo configurable (`Ctrl+Space` o `Tab`). Al hacer 1 clic (o presionar `1..9`), cambia la entrada y **se cierra automáticamente** (configurable), liberando todo de inmediato.
   - **Docked Switcher Strip (Tira acoplable opcional):** barra fija colapsable en la parte inferior (`Bottom`, encima de la status bar) o lateral izquierda (`Left`) con tamaño de miniatura configurable (`Small`, `Medium`, `Large`).
5. **Protección Automática Durante Grabación MP4:**
   - Configurable (`pause_while_recording: bool`, **default `true`**): al iniciar una grabación MP4, detiene y libera inmediatamente cualquier escaneo secundario para dejar 100% libre el bus USB y CPU al encoder, manteniendo congeladas las últimas miniaturas capturadas con badge `Paused (REC)`.
   - Respeta estrictamente `cfg.recording.on_source_change_while_recording` (`StopAndSave` vs `BlockSwitch`).
6. **Portabilidad e Idioma:**
   - **0 dependencias nuevas en `Cargo.toml`** (usa 100% Media Foundation + `egui::TextureHandle` ya presentes).
   - **Inglés (`en`) por defecto**, traducido completamente a **Español (`es`)** en `src/ui/i18n.rs`.

---

## 2. Arquitectura Técnica y Trampas Críticas de Windows / Media Foundation

### 2.1. Estructura de Módulos

#### Nuevos Archivos
```text
src\video\
└── switcher.rs          # SwitcherManager, ThumbnailFrame, TileState, RoundRobin/OnDemand/Live workers, downscale rápido
src\ui\
└── switcher.rs          # Renderizado de Quick Grid Popup + Docked Switcher Strip + gestión de TextureHandles egui
tests\
└── switcher_tests.rs    # Tests unitarios y de integración (RoundRobin, lock release en cambio, pause REC, downscale)
```

#### Archivos Existentes a Integrar
- `src/video/mod.rs`: exportar `pub mod switcher;`.
- `src/video/mock.rs`: añadir 3 dispositivos virtuales adicionales en modo `--demo` para probar el Switcher con 4 fuentes visualmente distintas:
  - `demo://smpte` — `"Demo 1: SMPTE Bars"` (el actual)
  - `demo://grid` — `"Demo 2: Color Grid"` (cuadrícula de colores + índice grande)
  - `demo://pulse` — `"Demo 3: Radar Sweep"` (patrón geométrico móvil distinto)
  - `demo://nosignal` — `"Demo 4: No Signal"` (simula entrada sin señal para validar el badge `No Signal`)
- `src/config/mod.rs`: agregar `#[serde(default)] pub switcher: SwitcherConfig` en `AppConfig` + `validate_and_clamp()` (100% retrocompatible con `CaptureInput.toml` existentes).
- `src/config/hotkeys.rs`: agregar atajo configurable `toggle_switcher` (default `"Ctrl+Space"`) y `toggle_switcher_dock` (default `"None"` o `"Ctrl+Shift+S"`).
- `src/ui/mod.rs`: agregar acciones en `UiActions`:
  - `toggle_switcher_popup: bool`
  - `toggle_switcher_dock: bool`
  - `refresh_switcher_previews: bool`
- `src/ui/toolbar.rs` y `src/ui/icons.rs`: agregar icono de grilla (`IconKind::SwitcherGrid`) junto al dropdown de entrada de video para abrir/cerrar el Quick Switcher con 1 clic (con tooltip indicando el atajo).
- `src/ui/settings_panel.rs`: agregar sección colapsable/clara **"Visual Input Switcher"** dentro de `SettingsTab::Source` con todos los parámetros configurables + botón Reset.
- `src/ui/i18n.rs`: agregar todos los textos en inglés (default) y español.
- `src/app.rs`: integrar `SwitcherManager` y `SwitcherUiState`, alimentar la miniatura de la fuente activa desde `frame_slot` (sin abrir dos veces el dispositivo activo!), coordinar liberación segura antes de cambiar de fuente y pausar automáticamente al grabar.

---

### 2.2. Reglas e Invariantes Críticas (Obligatorias para Gemini 4 Hydrogen)

1. **Entrada Activa = Cero Doble Apertura:**
   - `SwitcherManager` **NUNCA** intenta abrir `active_video_id`.
   - En `app.rs`, mientras el switcher está visible, se toma el último `Arc<VideoFrame>` de `self.frame_slot` (throttled a ~`6–10 fps`, ej. cada `120 ms`) y se genera su `ThumbnailFrame` directo para el tile de la entrada activa. Esto garantiza cero conflicto UVC y preview fluido en vivo para la entrada activa.

2. **Protocolo Obligatorio de Liberación en 1-Clic (Cero "Device Busy"):**
   - Al ejecutar `select_video_device(Some(target_id))` en `src/app.rs`:
     1. Llamar **primero** a `self.switcher.release_device_and_wait(&target_id, Duration::from_millis(1500))` (bloquea brevemente usando `Condvar` hasta que el hilo del switcher confirme que cerró y liberó `target_id`; si el switcher no tenía abierto `target_id`, retorna en < 1 ms).
     2. Cerrar `self.video_source` actual (liberando la fuente anterior `A`).
     3. Abrir la nueva fuente principal `target_id` (`B`).
     4. Notificar `self.switcher.set_active_device(Some(target_id))` para que el escáner pueda volver a muestrear `A` en la siguiente vuelta.

3. **Llamada Obligatoria a `IMFMediaSource::Shutdown()` en cada ciclo Round-Robin:**
   - **Trampa crítica de Media Foundation:** En un escáner Round-Robin que abre y cierra dispositivos UVC repetidamente, hacer solo `drop(reader)` puede dejar el handle del driver colgado o retrasar varios segundos la liberación del LED/dispositivo.
   - En cada probe de un dispositivo:
     ```rust
     // 1. drop(reader) primero
     // 2. unsafe { let _ = media_source.Shutdown(); }
     // 3. drop(media_source)
     ```
   - Verificar siempre el `stop_flag` y `interrupt_device_id` entre cada `ReadSample` para que un clic del usuario aborte un probe en curso en milisegundos.

4. **Selección del Modo Nativo Más Liviano para Thumbnails:**
   - Al abrir una entrada secundaria para preview, elegir de `dev.modes` el modo más económico:
     - Filtrar modos con `width <= cfg.switcher.max_probe_width` (default `640`) si existen; si el dispositivo solo ofrece resoluciones mayores (ej. algunas capturadoras HDMI solo exponen 720p/1080p), elegir la **menor resolución disponible**.
     - Priorizar `MJPG` o `NV12` o `YUY2` (evitando formatos exóticos sin soporte).
     - Habilitar `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING = TRUE` solicitando salida `NV12` o `RGB32`/`BGRA` para garantizar decodificación universal.

5. **Warmup Frames (Evitar Miniaturas Negras por Auto-Exposición UVC):**
   - Muchas webcams/capturadoras entregan 1–3 frames negros o subexpuestos inmediatamente tras abrir el stream.
   - En cada probe Round-Robin, leer hasta `warmup_frames` (configurable `1..=10`, default `3`) acotado por `probe_timeout_ms` (default `1500 ms`):
     - Si el frame leído ya tiene luminancia media > `8` (no completamente negro) y se leyó al menos `warmup_frames` (o se agotó el tiempo), convertir a `ThumbnailFrame` y cerrar el dispositivo.
     - Si `probe_timeout_ms` expira sin ningún frame válido, marcar el tile como `TileStatus::NoSignal`.
     - Si `MFCreateSourceReaderFromMediaSource` / `ReadSample` devuelve error de acceso exclusivo (`MF_E_HW_MFT_FAILED_START_STREAMING`, `E_ACCESSDENIED`, `0xC00D3704` / `MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED`), marcar el tile como `TileStatus::Busy` (y aplicar backoff temporal para no bombardear una cámara ocupada por Zoom/OBS!).

6. **Downscale Directo a `ThumbnailFrame` (`RGBA8` compacto):**
   - Implementar `downscale_frame_to_thumbnail(frame: &VideoFrame, max_w: u32, max_h: u32) -> ThumbnailFrame` en `src/video/switcher.rs`:
     - Mantiene la relación de aspecto del frame fuente (máx `320×180` por defecto).
     - Lee directamente desde `NV12`, `YUY2`, `BGRA` o `RGBA` muestreando a la resolución final de la miniatura sin alocar jamás un buffer `1920×1080×4` intermedio!
     - Costo: ~0.05–0.15 ms por thumbnail.

7. **Comportamiento de Hilos y Ciclo de Vida:**
   - El hilo del `SwitcherManager` (`COINIT_MULTITHREADED` + `MfSessionGuard`) solo corre cuando `visible == true && !(is_recording && cfg.switcher.pause_while_recording)`.
   - Al ocultarse el switcher (cerrar popup y sin tira acoplada), detener/pausar inmediatamente el escáner liberando cualquier dispositivo abierto.
   - Al recibir evento `hotplug` (conexión/desconexión USB), actualizar la lista de dispositivos del `SwitcherManager` y purgar tiles de dispositivos desconectados.
   - En `Drop` de `SwitcherManager`, señalizar `stop_flag` y hacer `join()` limpio del hilo trabajador.

---

## 3. Catálogo de Parámetros Configurables (`[switcher]` en `CaptureInput.toml`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherCaptureMode {
    #[default]
    RoundRobin, // Escanea 1 dispositivo secundario a la vez en ciclo (seguro para USB)
    OnDemand,   // Escanea 1 sola pasada al abrir o al pulsar Refresh
    Live,       // Opcional: múltiples streams livianos simultáneos (para USB 3.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherDockPosition {
    #[default]
    Hidden,     // Sin tira fija (solo se usa Quick Grid Popup cuando se invoca)
    Bottom,     // Tira acoplada abajo (encima de la status bar)
    Left,       // Tira acoplada a la izquierda
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherTileSize {
    Small,      // ~144x81 px
    #[default]
    Medium,     // ~200x112 px
    Large,      // ~264x148 px
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitcherConfig {
    pub capture_mode: SwitcherCaptureMode,     // default: RoundRobin
    pub dock_position: SwitcherDockPosition,   // default: Hidden
    pub tile_size: SwitcherTileSize,           // default: Medium
    pub auto_close_popup_on_select: bool,      // default: true
    pub pause_while_recording: bool,           // default: true
    pub round_robin_interval_ms: u64,          // 500..=30000, default: 2500 (pausa entre pasadas/dispositivos)
    pub probe_timeout_ms: u64,                 // 300..=5000, default: 1500
    pub warmup_frames: u32,                    // 1..=10, default: 3
    pub max_probe_width: u32,                  // 160..=1280, default: 640
    pub live_preview_fps: u32,                 // 1..=15, default: 5 (solo usado en modo Live)
    pub max_live_streams: usize,               // 1..=8, default: 4 (solo usado en modo Live)
    pub show_device_resolution: bool,          // default: true
    pub show_hotkey_numbers: bool,             // default: true (muestra [1]..[9])
    pub show_last_updated_age: bool,           // default: true (ej. "3s ago" en RoundRobin/OnDemand)
}
```

---

## 4. Diseño de UI / UX (`src/ui/switcher.rs`)

### 4.1. Botón de Acceso en Toolbar (`src/ui/toolbar.rs`)
- Inmediatamente al lado del ComboBox de **Video Source** y del botón 🔄 **Refresh**, añadir botón de icono **`⊞` (Switcher)** (`IconKind::SwitcherGrid`):
  - Clic izquierdo: abre/cierra el **Quick Switcher Grid Popup**.
  - Resaltado cuando el popup o la tira acoplada están activos.
  - Tooltip: `"Visual Input Switcher (Ctrl+Space)"`.

### 4.2. Quick Switcher Grid Popup (Overlay Centrado)
- Se dibuja como `egui::Area` / `egui::Window` modal centrada sobre el viewport (sin barra de título del SO, borde estilizado, fondo semitransparente oscuro detrás clicable para cerrar, tecla `Esc` para cerrar).
- **Cabecera compacta:**
  - Título `"Input Switcher"` + badge de modo actual (`Round-Robin` / `On-Demand` / `Live`) + estado (`Scanning 2/5...` / `Paused (REC)` / `Idle`).
  - Controles rápidos en la cabecera:
    - Botón 🔄 **`Refresh`** (fuerza una pasada de escaneo inmediata).
    - Selector rápido de modo (`Round-Robin` / `On-Demand` / `Live`).
    - Botón 📌 **`Dock`** (alterna `Hidden → Bottom → Left` directamente desde el switcher).
    - Botón `✕` cerrar.
- **Grilla responsiva de Tiles:**
  - Columnas automáticas según cantidad de entradas (1–2 → 2 cols; 3–4 → 2 cols; 5–6 → 3 cols; 7+ → 4 cols).
  - Cada Tile muestra:
    - Imagen 16:9 (`egui::Image`) con placeholder limpio si aún no se capturó (`Scanning...`, `No Signal`, `Busy / In Use`).
    - Borde destacado (ej. verde/cyan 2.5 px) + pill **`ACTIVE`** en la entrada actual.
    - Badge en esquina superior izquierda **`[1]`..`[9]`** (si `show_hotkey_numbers`).
    - Badge en esquina superior derecha de estado:
      - `● LIVE` (entrada activa o modo Live)
      - `↻ 2s` (edad de la última captura en Round-Robin / On-Demand)
      - `⏸ REC` (pausado por grabación)
      - `⚠ BUSY` (ocupada por otra app)
      - `○ NO SIGNAL` (sin señal)
      - Spinner sutil si es el dispositivo que se está escaneando en este instante!
    - Pie del tile: nombre del dispositivo (truncado con tooltip completo al pasar el mouse) + resolución/modo (si `show_device_resolution`).
  - **Interacción:**
    - 1 clic (o pulsar tecla numérica `1`–`9` mientras el popup está abierto) → emite `actions.select_video_device = Some(Some(dev.id))` y cierra el popup si `auto_close_popup_on_select == true`.
    - Si está grabando con `BlockSwitch`, muestra candado y deshabilita clic con tooltip explicativo.

### 4.3. Docked Switcher Strip (Tira Acoplable Opcional)
- Cuando `cfg.switcher.dock_position == Bottom`: `egui::TopBottomPanel::bottom("switcher_dock")` (renderizado **encima** de la status bar, con scroll horizontal si hay muchas entradas).
- Cuando `cfg.switcher.dock_position == Left`: `egui::SidePanel::left("switcher_dock")` (con scroll vertical).
- Reutiliza exactamente el mismo widget de Tile y la misma cabecera compacta (con botones 🔄 Refresh, modo, cambiar posición `Bottom/Left` y `✕` para ocultar/desacoplar y liberar recursos).
- Se oculta automáticamente en modo `clean_ui` o fullscreen con `auto_hide_ui_in_fullscreen` para no estorbar la vista limpia.

---

## 5. Plan de Implementación por Fases (Para Gemini 4 Hydrogen)

### Fase 1 — Configuración, Hotkeys y Ampliación de Modo `--demo`
- Agregar `SwitcherConfig`, `SwitcherCaptureMode`, `SwitcherDockPosition`, `SwitcherTileSize` en `src/config/mod.rs` (con `#[serde(default)]` y `validate_and_clamp()`).
- Agregar `toggle_switcher` (default `"Ctrl+Space"`) y `toggle_switcher_dock` en `src/config/hotkeys.rs`.
- Ampliar `src/video/mock.rs` para exponer 4 dispositivos demo distintos en `--demo` (`demo://smpte`, `demo://grid`, `demo://pulse`, `demo://nosignal`), con un generador de frames propio para cada patrón.
- **Verificación de fase:** Unit tests de roundtrip TOML, carga de TOML antiguo sin `[switcher]`, clamping de rangos y generación de los 4 patrones demo.

### Fase 2 — Motor del Switcher (`src/video/switcher.rs`)
- Implementar `ThumbnailFrame`, `TileStatus`, `TileSnapshot`, `downscale_frame_to_thumbnail` (soporte directo para `NV12`, `YUY2`, `BGRA`, `RGBA`).
- Implementar `SwitcherManager`:
  - Modo **`RoundRobin`** (default): abre 1 dispositivo secundario por vez, warmup frames, downscale, `drop(reader)` + `media_source.Shutdown()`, pasa al siguiente con pausa configurable.
  - Modo **`OnDemand`**: realiza una sola pasada completa al abrirse o al recibir `trigger_refresh()` y luego entra en espera pasiva (`Condvar::wait`).
  - Modo **`Live`** (opcional): pool acotado de hasta `max_live_streams` readers livianos a `live_preview_fps` con cierre limpio al desactivar/cambiar modo.
  - Manejo de dispositivos mock (`is_mock == true`) sin tocar Media Foundation (permite testing completo y `--demo`!).
  - Método bloqueante `release_device_and_wait(&self, device_id: &str, timeout: Duration)` para garantizar liberación de lock UVC antes del cambio en 1 clic.
  - Métodos `set_visible(bool)`, `set_paused_for_recording(bool)`, `set_active_device(Option<String>)`, `update_devices(Vec<VideoDeviceInfo>)`, `update_active_thumbnail(ThumbnailFrame)`.
- **Verificación de fase (`tests/switcher_tests.rs`):**
  - Unit tests de `downscale_frame_to_thumbnail` en `NV12`, `YUY2`, `BGRA`, `RGBA` (verificando dimensiones, preservación de aspecto y colores esperados).
  - Test de `SwitcherManager` en modo `RoundRobin` con los 4 dispositivos mock: verifica que escanea los inactivos uno por vez, actualiza sus thumbnails, marca `demo://nosignal` como `NoSignal` y nunca reabre el dispositivo activo.
  - Test de `release_device_and_wait`: verifica que libera inmediatamente el dispositivo objetivo y retorna en < 200 ms.
  - Test de `set_paused_for_recording(true)`: verifica que congela las miniaturas y detiene el escaneo, y reanuda al volver a `false`.
  - Test de `set_visible(false)`: verifica que no realiza escaneos mientras está oculto.

### Fase 3 — Componentes UI del Switcher (`src/ui/switcher.rs`) e Integración en `src/app.rs`
- Implementar `src/ui/switcher.rs` con:
  - Caché de `egui::TextureHandle` por `device_id` (actualizando textura solo cuando cambia `thumbnail.sequence`!).
  - `draw_switcher_popup(...)` (Quick Grid Popup con soporte de teclas `1..9` y `Esc`).
  - `draw_switcher_dock(...)` (Bottom y Left strips).
- Integrar en `src/app.rs`:
  - Conectar botón de toolbar, hotkeys (`Ctrl+Space`), auto-pausa al grabar, alimentación de miniatura de la fuente activa desde `frame_slot`, y protocolo `release_device_and_wait` en `select_video_device`.
  - Conectar eventos de `hotplug` para refrescar la lista del switcher automáticamente.
- Agregar icono `IconKind::SwitcherGrid` en `src/ui/icons.rs`, botón en `src/ui/toolbar.rs`, sección de configuración en `SettingsTab::Source` (`src/ui/settings_panel.rs`) y textos completos EN/ES en `src/ui/i18n.rs`.
- Actualizar `README.md` documentando el Visual Input Switcher.

---

## 6. Checklist Final de Aceptación (Obligatoria para Gemini 4 Hydrogen)

1. `cargo test` → **100% en verde** (todos los tests existentes + nueva suite `tests/switcher_tests.rs`).
2. `cargo clippy --all-targets` → sin warnings ni errores.
3. `cargo fmt --check` → formato limpio.
4. `cargo build --release` → compila limpiamente `target\release\CaptureInput.exe`.
5. **Verificación de portabilidad:** `dumpbin /dependents target\release\CaptureInput.exe` confirmando 0 DLLs externas nuevas (solo DLLs estándar de Windows).
6. **Smoke test:** `.\target\release\CaptureInput.exe --smoke-test` saliendo con código `0`.
7. **Verificación funcional recomendada en `--demo`:** comprobar que al abrir con `--demo` y pulsar `Ctrl+Space` (o el botón de grilla en toolbar) aparecen las 4 entradas demo (`SMPTE`, `Color Grid`, `Radar Sweep`, `No Signal`), cambiar entre ellas con 1 clic o teclas `1..4`, probar ambos layouts (`Popup` y `Docked Bottom/Left`) y verificar que al iniciar `● REC` los previews se pausan automáticamente mostrando el indicador `Paused (REC)`.
