# CaptureInput

A fast, portable, single-executable Windows 10/11 viewer and MP4 recorder for USB HDMI capture cards, UVC webcams, retro consoles, headless servers, BIOS/UEFI outputs, and virtual cameras — built in Rust with native Windows Media Foundation, WASAPI, and `wgpu`.

Zero installer. Zero external runtime DLLs. Zero bundled FFmpeg.

![CaptureInput main interface with Visual Input Switcher](img/CaptureInput.png)

---

## Quick Start

1. **Download:** Grab `CaptureInput.exe` (single standalone executable) or `CaptureInput-vX.Y.Z-windows-x64.zip` from the [Latest GitHub Release](https://github.com/fabiomb/CaptureInput/releases/latest) — no installation or external DLLs needed.
2. Run `CaptureInput.exe` directly from any folder on Windows 10/11 (x64).
3. Select your **Video** and **Audio** sources from the top toolbar:
   - Matching USB audio inputs are auto-paired automatically via `DEVPKEY_Device_ContainerId` (marked `[Paired]`).
   - Click the speaker icon to toggle live audio monitoring (passthrough).
4. Use the mouse wheel to zoom centered on the cursor, drag with the left mouse button to pan, or double-click to toggle fullscreen.
5. Press **`F9`** (or click **REC**) to record standard `.mp4` (`H.264`/`HEVC` + `AAC`), or **`F12`** (**Snap**) to save a PNG/JPEG snapshot.
6. Open **Settings** (`Ctrl+,`) to configure every video, hardware camera, GPU image, viewport, audio, recording, hotkey, theme, and language (`English` / `Español`) option.

> [!TIP]
> Want to test all features without a physical capture card? Launch `CaptureInput.exe --demo` to enable 4 distinct virtual video inputs (`SMPTE Bars`, `Color Grid`, `Radar Sweep`, and `No Signal`) for testing the Visual Input Switcher, plus a stereo 440/554 Hz audio test source.

---

## Features

| Area | Capabilities |
| :--- | :--- |
| **Portable Single Binary** | Statically linked MSVC CRT (`+crt-static`). Depends exclusively on native Windows OS DLLs (`mfplat.dll`, `mfreadwrite.dll`, `dxgi.dll`, `cfgmgr32.dll`, `avrt.dll`, etc.). |
| **Video Capture & Resilience** | Media Foundation (`IMFSourceReader`) with USB hot-plug detection (`CM_Register_Notification`), live mode/resolution transition handling (`MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED`, e.g. BIOS → OS boot), signal-loss watchdog, and automatic reconnection. |
| **Hardware Camera Controls** | Live `IAMVideoProcAmp` (brightness, contrast, hue, saturation, sharpness, gamma, white balance, gain, etc.) and `IAMCameraControl` (exposure, focus, zoom, pan, tilt, roll, iris) with per-device profiles preserving Auto flags. |
| **GPU Viewport (`wgpu` + WGSL)** | Native `NV12` / `YUY2` / `BGRA` / `RGBA` GPU shaders, `Fit` / `Fill` / `Stretch` / `1:1` / `Integer` scaling, aspect ratio overrides (`4:3`, `16:9`, `16:10`, `5:4`, `3:2`, `Custom`), `Bilinear` / `Nearest` / `Sharp Bilinear` filters, `0°/90°/180°/270°` rotation, H/V flip, pixel crop, deinterlacing (`Bob TFF/BFF`, `Blend`), `BT.601`/`BT.709`/`BT.2020` color spaces, and software color grading. |
| **Audio & VU Meter (WASAPI)** | Event-driven MMCSS `"Pro Audio"` capture, low-latency lock-free SPSC ring-buffer monitor passthrough with drift control, input gain (`-24..+24 dB`), force mono, A/V sync offset (`-500..+500 ms`), and 60 fps stereo L/R VU & Peak Meter with dBFS scale, peak hold/decay, and clickable `CLIP` LED. |
| **MP4 Recording & Snapshots** | Native `IMFSinkWriter` (`H.264` or `HEVC`) with automatic Hardware → Software encoder fallback, `CBR`/`VBR`/`Quality` rate control, `AAC` audio (`44.1`/`48 kHz`, `96`/`128`/`160`/`192 kbps`), duration/size limits, filename templates, and PNG/JPEG snapshots. |
| **Optional Background Mask / Green Screen** | 100% optional AI person segmentation (dynamically loaded `onnxruntime.dll` + DirectML GPU / CPU fallback) and zero-dependency GPU/NV12 **Classic Chroma Key**. Supports **Solid Color**, **Dual MP4** (`<name>.mp4` + `<name>_mask.mp4`), **Side-by-Side Matte (`2×W`)**, **Custom Image**, and **Background Blur** with 0-frame recording sync (`SyncExact`). |
| **Visual Input Switcher** | Optional thumbnail grid popup (`Ctrl+Space` or toolbar grid icon) and dockable strip (`Bottom` / `Left`, `Ctrl+Shift+S`) with 1-click or `1–9` switching, USB-safe `Round-Robin` (1 device probed at a time with `IMFMediaSource::Shutdown()`), `On-Demand`, and `Live` modes, plus automatic pause during MP4 recording. |
| **UI & Localization** | Clean UI mode (`H`), Fullscreen with pointer-idle auto-hide, Always-on-Top (`Ctrl+T`), technical OSD (`F3`), Dark / Light / High-Contrast themes, adjustable UI scale (`0.75–1.50`), and live **English (`en`)** / **Español (`es`)** switching. |

---

## CLI Options

| Flag | Description |
| :--- | :--- |
| `--demo` | Adds 4 virtual video sources (`SMPTE Bars`, `Color Grid`, `Radar Sweep`, `No Signal`) and a stereo sine wave audio source for testing without hardware. |
| `--config <path>` | Uses an alternate `CaptureInput.toml` configuration file path. |
| `--log` | Writes diagnostic logs to `CaptureInput.log` next to the executable. |
| `--smoke-test` | Initializes config, Media Foundation (`MFStartup`), device enumeration, USB hotplug watcher, and core structures, prints status, and exits with code `0` without opening a window. |
| `--version`, `-V` | Prints the application version and exits with code `0`. |

---

## Default Hotkeys

All hotkeys can be rebound interactively from **Settings → General → Hotkeys**.

| Action | Default Binding | Action | Default Binding |
| :--- | :--- | :--- | :--- |
| Toggle Fullscreen | `F11` | Zoom In / Out | `Ctrl+Plus` / `Ctrl+Minus` |
| Toggle Clean UI (hide bars) | `H` | Reset Zoom | `Ctrl+0` |
| Start / Stop Recording | `F9` | Toggle Always-on-Top | `Ctrl+T` |
| Take Snapshot | `F12` | Open / Close Settings | `Ctrl+Comma` |
| Mute Monitor Output | `M` | Toggle Technical OSD | `F3` |
| Toggle Background Mask | `Ctrl+B` | Quick Switch Video 1–9 | `Ctrl+1` .. `Ctrl+9` |
| Toggle Input Switcher | `Ctrl+Space` | Toggle Switcher Dock | `Ctrl+Shift+S` |

---

## Optional AI Background Mask Addon (`ai/`)

`CaptureInput.exe` always remains a single standalone executable with zero mandatory DLL dependencies. When **Background Mask** is disabled, it consumes 0 extra VRAM, 0 extra threads, and 0 ms of overhead.

- **Without `ai/`:** **Classic Chroma Key** (YCbCr similarity, smoothness, spill reduction) and `--demo` **Mock Silhouette** work out of the box across preview and all MP4 recording modes.
- **With Optional AI Pack (`ai/`):** Enables GPU-accelerated person segmentation via **DirectML** (NVIDIA/AMD/Intel DX12) with automatic CPU fallback.

To download the portable AI Pack (`onnxruntime.dll`, `DirectML.dll`, `rvm_mobilenetv3_fp16.onnx`, and `selfie_segmentation_landscape.onnx`) next to your executable without administrator privileges:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\fetch-ai-pack.ps1 -OutDir .\target\release\ai
```

Or open **Settings → Background → Open `ai/` Folder** and place `onnxruntime.dll` + `models/*.onnx` inside `ai\`.

![CaptureInput AI Background Mask green screen preview](img/mask.jpg)

---

## Portable Configuration (`CaptureInput.toml`)

CaptureInput stores all settings in `CaptureInput.toml` using the following resolution order:

1. Path passed via `--config <path>`
2. `CaptureInput.toml` in the same directory as `CaptureInput.exe` (when `[general].portable_config = true` and the directory is writable)
3. Fallback to `%APPDATA%\CaptureInput\CaptureInput.toml`

Recorded MP4s and snapshots default to `./Recordings` next to `CaptureInput.exe` if writable, or `%USERPROFILE%\Videos\CaptureInput` otherwise.

Filename templates support `{device}`, `{yyyy-MM-dd_HH-mm-ss}`, `{yyyy}`, `{MM}`, `{dd}`, `{HH}`, `{mm}`, `{ss}`, `{width}`, `{height}`, and `{fps}`, with automatic Windows filename sanitization and collision numbering (`_001`, `_002`, ...).

---

## Building from Source

### Prerequisites

- **OS:** Windows 10 or Windows 11 (x64)
- **Rust:** Stable toolchain (`stable-x86_64-pc-windows-msvc`, Edition 2024)
- **C++ Build Tools:** Visual Studio 2022 (MSVC v143+ linker & Windows 10/11 SDK)
- **Optional (integration tests only):** `ffprobe.exe` installed at `C:\Program Files\ffmpeg\bin\ffprobe.exe` to run `tests/recorder_integration.rs` MP4 container validation (never required at runtime).

### Build & Verify Commands

Open **x64 Native Tools Command Prompt for VS 2022** (or load `vcvars64.bat` before running Cargo in PowerShell):

```powershell
# Initialize MSVC environment in PowerShell (adjust path if using BuildTools)
cmd /c '"C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat" && powershell'

# Format & lint checks
cargo fmt --check
cargo clippy --all-targets -- -D warnings

# Run unit tests + shader validation + device enum smoke + ffprobe MP4 integration tests
cargo test

# Build portable release executable (target\release\CaptureInput.exe)
cargo build --release

# Verify zero external DLL dependencies
dumpbin /dependents target\release\CaptureInput.exe

# Run release binary smoke test
.\target\release\CaptureInput.exe --version
.\target\release\CaptureInput.exe --smoke-test
```

### Publishing an Official GitHub Release

Releases are built and published automatically by [`.github/workflows/release.yml`](.github/workflows/release.yml) whenever a version tag (`v*`) is pushed (or triggered manually via **Actions → Release → Run workflow**):

```powershell
# 1. Ensure Cargo.toml version matches the tag (e.g. 0.1.0 -> v0.1.0)
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions will run `cargo fmt --check`, `cargo clippy`, `cargo test`, `cargo build --release`, `dumpbin /dependents`, `--smoke-test`, and publish the release with:
- `CaptureInput.exe` (standalone single-file binary)
- `CaptureInput-v0.1.0-windows-x64.zip` (binary + `README.md` + `LICENSE`)
- `SHA256SUMS.txt`

---

## Project Structure

```text
src/
├── main.rs                 # CLI parsing, logging, eframe launch
├── lib.rs                  # Public module exports for integration tests
├── app.rs                  # CaptureInputApp state, hotkeys, threads, clean shutdown
├── win_com.rs              # COM MTA and Media Foundation RAII guards
├── hotplug.rs              # USB arrival/removal watcher (CM_Register_Notification)
├── config/
│   ├── mod.rs              # AppConfig, DeviceProfile, TOML load/save, clamping
│   └── hotkeys.rs          # HotkeyCombo parsing, formatting, and matching
├── video/
│   ├── mod.rs              # VideoFrame, VideoMode, LatestFrameSlot, hardware control types
│   ├── mf_enum.rs          # MFEnumDeviceSources, ContainerId, mode inspection
│   ├── mf_controls.rs      # IAMVideoProcAmp and IAMCameraControl bridge
│   ├── mf_capture.rs       # IMFSourceReader thread, watchdog, auto-reconnect
│   ├── convert.rs          # CPU pixel converters (YUY2/UYVY/BGRA/RGB24 <-> NV12/RGB)
│   ├── switcher.rs         # Visual Input Switcher engine (RoundRobin/OnDemand/Live + downscale)
│   └── mock.rs             # Animated demo video sources (SMPTE, Color Grid, Radar, No Signal)
├── audio/
│   ├── mod.rs              # Auto-pairing (ContainerId + name heuristic) & resampler
│   ├── wasapi_enum.rs      # WASAPI eCapture/eRender enumeration & ContainerId
│   ├── wasapi_capture.rs   # Event-driven MMCSS capture thread
│   ├── wasapi_monitor.rs   # Lock-free SPSC ringbuf passthrough with drift control
│   ├── meter.rs            # Atomic RMS/Peak dBFS engine, peak hold, decay, clip flag
│   └── mock.rs             # Calibrated stereo sine source (--demo)
├── render/
│   ├── mod.rs              # wgpu textures, uniform buffer, egui_wgpu PaintCallback
│   ├── viewport.rs         # Scale modes, aspect override, rotation, zoom-to-cursor, pan
│   └── video.wgsl          # WGSL shader (YUV->RGB, deinterlace, sharp bilinear, color)
├── segmentation/
│   ├── mod.rs              # AlphaMask, BackgroundImage, capabilities & backend trait
│   ├── probe.rs            # DXGI GPU adapter enumeration + ai/ and models/*.onnx scan
│   ├── ort_backend.rs      # Dynamic ORT + DirectML/CPU engine (RVM f16/f32 & MediaPipe)
│   ├── chroma_key.rs       # Classic YCbCr Chroma Key and spill reduction (no AI)
│   ├── refine.rs           # EMA smoothing, erode/dilate, smoothstep threshold, invert
│   ├── composite.rs        # Fast CPU NV12 compositor (Solid, Image, Blur, Mask, 2xW SBS)
│   ├── worker.rs           # Decoupled preview worker + SyncExact recording segmentation
│   └── mock.rs             # Deterministic animated person silhouette (--demo & tests)
├── recorder/
│   ├── mod.rs              # RecorderController, monotonic A/V sync, size/duration limits
│   ├── mf_sink.rs          # IMFSinkWriter (H.264/HEVC + AAC) with HW->SW fallback
│   ├── filename.rs         # Template expansion and Windows path sanitization
│   └── snapshot.rs         # PNG and JPEG snapshot export
└── ui/
    ├── mod.rs              # UI action dispatch and settings tab enum
    ├── icons.rs            # Vector icons rendered via egui::Painter
    ├── toolbar.rs          # Top source/monitor/zoom/record toolbar
    ├── statusbar.rs        # Bottom VU meter and stream telemetry bar
    ├── switcher.rs         # Quick Grid Popup, Docked Bottom/Left Strip, and texture cache
    ├── vu_meter.rs         # 60 fps stereo dBFS meter widget with clickable CLIP LED
    ├── settings_panel.rs   # 7-tab settings panel (100% of config parameters)
    └── i18n.rs             # Typed English (en) / Spanish (es) dictionary

scripts/
└── fetch-ai-pack.ps1       # Portable downloader for ONNX Runtime DirectML + models

tests/
├── background_recording_integration.rs # Solid, Dual MP4, and 2xW SBS ffprobe checks
├── device_enum_smoke.rs    # Real MF/WASAPI enumeration and symbolic_link open check
├── recorder_integration.rs # Real MP4 A/V + video-only ffprobe & snapshot checks
├── shader_validation.rs    # Static WGSL validation via naga
└── switcher_tests.rs       # Visual Input Switcher unit & integration tests
```

---

## License

This project is licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full license text.
