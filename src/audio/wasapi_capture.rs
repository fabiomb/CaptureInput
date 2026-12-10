use crate::audio::AudioPacket;
use crate::audio::meter::{AudioMeterAtomics, MeterSettings};
use crate::win_com::ComMtaGuard;
use crossbeam_channel::Sender;
use ringbuf::traits::Producer;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eConsole,
};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{HSTRING, w};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFmt {
    Float32,
    Pcm16,
    Pcm24In32,
    Pcm32,
}

pub fn detect_sample_format(wfx: &WAVEFORMATEX) -> Option<SampleFmt> {
    const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
    if wfx.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT {
        Some(SampleFmt::Float32)
    } else if wfx.wFormatTag as u32 == WAVE_FORMAT_PCM {
        match wfx.wBitsPerSample {
            16 => Some(SampleFmt::Pcm16),
            32 => Some(SampleFmt::Pcm32),
            _ => None,
        }
    } else if wfx.wFormatTag == WAVE_FORMAT_EXTENSIBLE_TAG
        && wfx.cbSize as usize
            >= std::mem::size_of::<WAVEFORMATEXTENSIBLE>() - std::mem::size_of::<WAVEFORMATEX>()
    {
        let ext: &WAVEFORMATEXTENSIBLE = unsafe { &*(wfx as *const WAVEFORMATEX).cast() };
        let sub = unsafe { std::ptr::addr_of!(ext.SubFormat).read_unaligned() };
        if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && wfx.wBitsPerSample == 32 {
            Some(SampleFmt::Float32)
        } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
            match wfx.wBitsPerSample {
                16 => Some(SampleFmt::Pcm16),
                24 => Some(SampleFmt::Pcm24In32),
                32 => {
                    let valid = unsafe {
                        std::ptr::addr_of!(ext.Samples.wValidBitsPerSample).read_unaligned()
                    };
                    if valid == 24 {
                        Some(SampleFmt::Pcm24In32)
                    } else {
                        Some(SampleFmt::Pcm32)
                    }
                }
                _ => None,
            }
        } else {
            None
        }
    } else {
        None
    }
}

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

pub struct WasapiAudioCapture {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub native_sample_rate: Arc<Mutex<u32>>,
}

impl WasapiAudioCapture {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        device_id: Option<String>,
        meter: Arc<AudioMeterAtomics>,
        meter_settings: Arc<Mutex<MeterSettings>>,
        gain_db: Arc<Mutex<f32>>,
        muted: Arc<AtomicBool>,
        force_mono: Arc<AtomicBool>,
        recorder_tx: Arc<Mutex<Option<Sender<AudioPacket>>>>,
        monitor_prod: Arc<Mutex<Option<ringbuf::HeapProd<f32>>>>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let native_sample_rate = Arc::new(Mutex::new(48000));
        let sr_clone = Arc::clone(&native_sample_rate);

        let handle = thread::Builder::new()
            .name("wasapi-audio-capture".into())
            .spawn(move || {
                run_wasapi_capture(
                    device_id,
                    stop_clone,
                    meter,
                    meter_settings,
                    gain_db,
                    muted,
                    force_mono,
                    recorder_tx,
                    monitor_prod,
                    sr_clone,
                );
            })
            .expect("spawn wasapi capture thread");

        Self {
            stop_flag,
            handle: Some(handle),
            native_sample_rate,
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WasapiAudioCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_wasapi_capture(
    device_id: Option<String>,
    stop_flag: Arc<AtomicBool>,
    meter: Arc<AudioMeterAtomics>,
    meter_settings: Arc<Mutex<MeterSettings>>,
    gain_db: Arc<Mutex<f32>>,
    muted: Arc<AtomicBool>,
    force_mono: Arc<AtomicBool>,
    recorder_tx: Arc<Mutex<Option<Sender<AudioPacket>>>>,
    monitor_prod: Arc<Mutex<Option<ringbuf::HeapProd<f32>>>>,
    native_sample_rate: Arc<Mutex<u32>>,
) {
    let Ok(_com) = ComMtaGuard::init() else {
        return;
    };

    let mut task_idx = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_idx) }
        .ok()
        .map(MmcssGuard);
    let _ = mmcss;

    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return;
    };

    let dev_res: windows::core::Result<IMMDevice> = match device_id.as_deref() {
        Some(id) if !id.is_empty() => {
            let h = HSTRING::from(id);
            unsafe { enumerator.GetDevice(&h) }
        }
        _ => unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) },
    };
    let Ok(device) = dev_res else {
        tracing::warn!("Failed to open WASAPI capture device");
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
    let sr = wfx.nSamplesPerSec.max(8000);
    let ch = wfx.nChannels.max(1);
    let block_align = wfx.nBlockAlign as usize;

    if let Ok(mut g) = native_sample_rate.lock() {
        *g = sr;
    }

    // 20 ms buffer in 100ns units
    let hns_duration = 200_000i64;
    let init_res = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            hns_duration,
            0,
            fmt_ptr,
            None,
        )
    };
    unsafe {
        CoTaskMemFree(Some(fmt_ptr.cast()));
    }
    if let Err(e) = init_res {
        tracing::warn!("WASAPI capture Initialize failed: {e:?}");
        return;
    }

    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let _event_guard = EventGuard(event);

    if unsafe { audio_client.SetEventHandle(event) }.is_err() {
        return;
    }

    let Ok(capture_client) = (unsafe { audio_client.GetService::<IAudioCaptureClient>() }) else {
        return;
    };

    if unsafe { audio_client.Start() }.is_err() {
        return;
    }

    while !stop_flag.load(Ordering::Relaxed) {
        let wait = unsafe { WaitForSingleObject(event, 100) };
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        if wait != WAIT_OBJECT_0 {
            continue;
        }

        loop {
            let pkt_frames = match unsafe { capture_client.GetNextPacketSize() } {
                Ok(n) => n,
                Err(_) => break,
            };
            if pkt_frames == 0 {
                break;
            }

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if unsafe {
                capture_client.GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None)
            }
            .is_err()
            {
                break;
            }

            let frame_count = frames as usize;
            let mut stereo = Vec::with_capacity(frame_count * 2);
            let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null();

            if silent {
                stereo.resize(frame_count * 2, 0.0);
            } else {
                let byte_len = frame_count * block_align;
                let raw = unsafe { std::slice::from_raw_parts(data_ptr, byte_len) };
                decode_to_stereo_f32(raw, frame_count, ch as usize, sample_fmt, &mut stereo);
            }

            unsafe {
                let _ = capture_client.ReleaseBuffer(frames);
            }

            if stereo.is_empty() {
                continue;
            }

            let g_db = gain_db.lock().map(|g| *g).unwrap_or(0.0);
            let linear_gain = if muted.load(Ordering::Relaxed) {
                0.0
            } else {
                10.0f32.powf(g_db / 20.0)
            };
            let mono = force_mono.load(Ordering::Relaxed);

            let (pairs, _) = stereo.as_chunks_mut::<2>();
            for frame in pairs {
                let mut l = (frame[0] * linear_gain).clamp(-1.0, 1.0);
                let mut r = (frame[1] * linear_gain).clamp(-1.0, 1.0);
                if mono {
                    let m = (l + r) * 0.5;
                    l = m;
                    r = m;
                }
                frame[0] = l;
                frame[1] = r;
            }

            let ms = meter_settings.lock().map(|s| *s).unwrap_or_default();
            meter.push_samples(&stereo, 2, ms);

            if let Ok(mut mon) = monitor_prod.lock() {
                if let Some(prod) = mon.as_mut() {
                    let _ = prod.push_slice(&stereo);
                }
            }

            if let Ok(rec) = recorder_tx.lock() {
                if let Some(tx) = rec.as_ref() {
                    let _ = tx.try_send(AudioPacket {
                        samples: stereo,
                        sample_rate: sr,
                        channels: 2,
                        captured_at: Instant::now(),
                    });
                }
            }
        }
    }

    unsafe {
        let _ = audio_client.Stop();
    }
    let ms = meter_settings.lock().map(|s| *s).unwrap_or_default();
    meter.reset_silent(ms.min_db);
}

fn decode_to_stereo_f32(
    raw: &[u8],
    frames: usize,
    channels: usize,
    fmt: SampleFmt,
    out: &mut Vec<f32>,
) {
    let ch = channels.max(1);
    for f in 0..frames {
        let read_sample = |c: usize| -> f32 {
            let c_clamped = c.min(ch - 1);
            match fmt {
                SampleFmt::Float32 => {
                    let off = (f * ch + c_clamped) * 4;
                    if off + 4 <= raw.len() {
                        f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
                    } else {
                        0.0
                    }
                }
                SampleFmt::Pcm16 => {
                    let off = (f * ch + c_clamped) * 2;
                    if off + 2 <= raw.len() {
                        (i16::from_le_bytes([raw[off], raw[off + 1]]) as f32) / 32768.0
                    } else {
                        0.0
                    }
                }
                SampleFmt::Pcm24In32 => {
                    let off = (f * ch + c_clamped) * 4;
                    if off + 4 <= raw.len() {
                        let s = i32::from_le_bytes([
                            raw[off],
                            raw[off + 1],
                            raw[off + 2],
                            raw[off + 3],
                        ]);
                        (s >> 8) as f32 / 8_388_608.0
                    } else {
                        0.0
                    }
                }
                SampleFmt::Pcm32 => {
                    let off = (f * ch + c_clamped) * 4;
                    if off + 4 <= raw.len() {
                        let s = i32::from_le_bytes([
                            raw[off],
                            raw[off + 1],
                            raw[off + 2],
                            raw[off + 3],
                        ]);
                        s as f32 / 2_147_483_648.0
                    } else {
                        0.0
                    }
                }
            }
        };

        let l = read_sample(0);
        let r = if ch >= 2 { read_sample(1) } else { l };
        out.push(l);
        out.push(r);
    }
}
