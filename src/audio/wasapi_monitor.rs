use crate::audio::AudioResampler;
use crate::audio::wasapi_capture::{SampleFmt, detect_sample_format};
use crate::win_com::ComMtaGuard;
use ringbuf::HeapCons;
use ringbuf::traits::{Consumer, Observer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient, IAudioRenderClient,
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{HSTRING, w};

struct MmcssGuard(HANDLE);
impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(self.0);
            }
        }
    }
}

struct EventGuard(HANDLE);
impl Drop for EventGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub struct WasapiMonitor {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl WasapiMonitor {
    pub fn start(
        output_device_id: Option<String>,
        input_sample_rate: u32,
        target_buffer_ms: u32,
        volume: Arc<Mutex<f32>>,
        muted: Arc<AtomicBool>,
        cons: HeapCons<f32>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("wasapi-monitor-render".into())
            .spawn(move || {
                run_monitor(
                    output_device_id,
                    input_sample_rate,
                    target_buffer_ms,
                    volume,
                    muted,
                    cons,
                    stop_clone,
                );
            })
            .expect("spawn wasapi monitor thread");

        Self {
            stop_flag,
            handle: Some(handle),
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WasapiMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_monitor(
    output_device_id: Option<String>,
    input_sample_rate: u32,
    target_buffer_ms: u32,
    volume: Arc<Mutex<f32>>,
    muted: Arc<AtomicBool>,
    mut cons: HeapCons<f32>,
    stop_flag: Arc<AtomicBool>,
) {
    let Ok(_com) = ComMtaGuard::init() else {
        return;
    };

    let mut task_idx = 0u32;
    let _mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_idx) }
        .ok()
        .map(MmcssGuard);

    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return;
    };

    let dev_res: windows::core::Result<IMMDevice> = match output_device_id.as_deref() {
        Some(id) if !id.is_empty() => {
            let h = HSTRING::from(id);
            unsafe { enumerator.GetDevice(&h) }
        }
        _ => unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) },
    };
    let Ok(device) = dev_res else {
        tracing::warn!("Failed to open WASAPI render device");
        return;
    };

    let Ok(audio_client) = (unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }) else {
        return;
    };

    let Ok(fmt_ptr) = (unsafe { audio_client.GetMixFormat() }) else {
        return;
    };
    let wfx = unsafe { *fmt_ptr };
    let sample_fmt = detect_sample_format(unsafe { &*fmt_ptr }).unwrap_or(SampleFmt::Float32);
    let render_sr = wfx.nSamplesPerSec.max(8000);
    let render_ch = wfx.nChannels.max(1) as usize;
    let block_align = wfx.nBlockAlign as usize;

    let hns_buf = (target_buffer_ms.clamp(20, 200) as i64) * 10_000;
    let init_res = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            hns_buf,
            0,
            fmt_ptr,
            None,
        )
    };
    unsafe {
        CoTaskMemFree(Some(fmt_ptr.cast()));
    }
    if init_res.is_err() {
        return;
    }

    let Ok(buf_frames) = (unsafe { audio_client.GetBufferSize() }) else {
        return;
    };
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let _event_guard = EventGuard(event);
    if unsafe { audio_client.SetEventHandle(event) }.is_err() {
        return;
    }

    let Ok(render_client) = (unsafe { audio_client.GetService::<IAudioRenderClient>() }) else {
        return;
    };

    if unsafe { audio_client.Start() }.is_err() {
        return;
    }

    let mut resampler = AudioResampler::new(input_sample_rate, render_sr, 2);
    let target_samples = ((input_sample_rate as usize * target_buffer_ms as usize) / 1000) * 2;
    let mut pending_resampled: Vec<f32> = Vec::new();
    let mut scratch_in: Vec<f32> = Vec::with_capacity(4096);

    while !stop_flag.load(Ordering::Relaxed) {
        let wait = unsafe { WaitForSingleObject(event, 100) };
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        if wait != WAIT_OBJECT_0 {
            continue;
        }

        // Drift control: trim ringbuf if accumulation exceeds 2x target_buffer_ms
        let occ = cons.occupied_len();
        if occ > target_samples * 2 && target_samples > 0 {
            let excess = (occ - target_samples) & !1;
            cons.skip(excess);
        }

        let padding = unsafe { audio_client.GetCurrentPadding() }.unwrap_or(0);
        let available_frames = buf_frames.saturating_sub(padding) as usize;
        if available_frames == 0 {
            continue;
        }

        // Pull from ringbuf and resample if needed
        let avail_in = cons.occupied_len() & !1;
        if avail_in > 0 {
            scratch_in.resize(avail_in, 0.0);
            let n = cons.pop_slice(&mut scratch_in);
            let resampled = resampler.process(&scratch_in[..n]);
            pending_resampled.extend_from_slice(&resampled);
        }

        let Ok(out_ptr) = (unsafe { render_client.GetBuffer(available_frames as u32) }) else {
            continue;
        };

        let vol = if muted.load(Ordering::Relaxed) {
            0.0
        } else {
            volume.lock().map(|v| *v).unwrap_or(1.0).clamp(0.0, 2.0)
        };

        let needed_stereo = available_frames * 2;
        let ready_stereo = pending_resampled.len().min(needed_stereo) & !1;
        let out_bytes =
            unsafe { std::slice::from_raw_parts_mut(out_ptr, available_frames * block_align) };
        out_bytes.fill(0);

        let frames_to_write = ready_stereo / 2;
        for f in 0..frames_to_write {
            let l = (pending_resampled[f * 2] * vol).clamp(-1.0, 1.0);
            let r = (pending_resampled[f * 2 + 1] * vol).clamp(-1.0, 1.0);
            write_frame(out_bytes, f, render_ch, sample_fmt, l, r);
        }
        if ready_stereo > 0 {
            pending_resampled.drain(..ready_stereo);
        }

        unsafe {
            let _ = render_client.ReleaseBuffer(available_frames as u32, 0);
        }
    }

    unsafe {
        let _ = audio_client.Stop();
    }
}

fn write_frame(out: &mut [u8], frame_idx: usize, channels: usize, fmt: SampleFmt, l: f32, r: f32) {
    for c in 0..channels {
        let val = if c == 0 {
            l
        } else if c == 1 {
            r
        } else {
            (l + r) * 0.5
        };
        match fmt {
            SampleFmt::Float32 => {
                let off = (frame_idx * channels + c) * 4;
                if off + 4 <= out.len() {
                    out[off..off + 4].copy_from_slice(&val.to_le_bytes());
                }
            }
            SampleFmt::Pcm16 => {
                let off = (frame_idx * channels + c) * 2;
                if off + 2 <= out.len() {
                    let s = (val * 32767.0).round() as i16;
                    out[off..off + 2].copy_from_slice(&s.to_le_bytes());
                }
            }
            SampleFmt::Pcm24In32 => {
                let off = (frame_idx * channels + c) * 4;
                if off + 4 <= out.len() {
                    let s = ((val * 8_388_607.0).round() as i32) << 8;
                    out[off..off + 4].copy_from_slice(&s.to_le_bytes());
                }
            }
            SampleFmt::Pcm32 => {
                let off = (frame_idx * channels + c) * 4;
                if off + 4 <= out.len() {
                    let s = (val * 2_147_483_647.0).round() as i32;
                    out[off..off + 4].copy_from_slice(&s.to_le_bytes());
                }
            }
        }
    }
}
