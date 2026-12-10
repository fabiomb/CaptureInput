use crate::audio::meter::{AudioMeterAtomics, MeterSettings};
use crate::audio::{AudioDeviceInfo, AudioPacket};
use crossbeam_channel::Sender;
use ringbuf::traits::Producer;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEMO_AUDIO_ID: &str = "demo://sine";

pub fn demo_audio_device_info() -> AudioDeviceInfo {
    AudioDeviceInfo {
        id: DEMO_AUDIO_ID.to_string(),
        name: "Demo Audio (440/554 Hz Sine)".to_string(),
        container_id: None,
        is_default: false,
        is_mock: true,
        sample_rate: 48000,
        channels: 2,
    }
}

pub fn generate_sine_packet(
    sample_rate: u32,
    frames: usize,
    freq_l: f32,
    freq_r: f32,
    amplitude: f32,
    sample_cursor: &mut u64,
) -> AudioPacket {
    let mut samples = Vec::with_capacity(frames * 2);
    let sr = sample_rate as f32;
    for _ in 0..frames {
        let t = (*sample_cursor as f32) / sr;
        samples.push((TAU * freq_l * t).sin() * amplitude);
        samples.push((TAU * freq_r * t).sin() * amplitude);
        *sample_cursor += 1;
    }
    AudioPacket {
        samples,
        sample_rate,
        channels: 2,
        captured_at: Instant::now(),
    }
}

pub struct MockAudioCapture {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockAudioCapture {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        sample_rate: u32,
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

        let handle = thread::Builder::new()
            .name("mock-audio-capture".into())
            .spawn(move || {
                let block_frames = (sample_rate / 100).max(128) as usize; // 10ms packets
                let interval = Duration::from_millis(10);
                let mut cursor: u64 = 0;
                let start = Instant::now();
                let mut tick: u64 = 1;

                while !stop_clone.load(Ordering::Relaxed) {
                    let mut pkt = generate_sine_packet(
                        sample_rate,
                        block_frames,
                        440.0,
                        554.37,
                        0.25,
                        &mut cursor,
                    );

                    let g_db = gain_db.lock().map(|g| *g).unwrap_or(0.0);
                    let linear_gain = if muted.load(Ordering::Relaxed) {
                        0.0
                    } else {
                        10.0f32.powf(g_db / 20.0)
                    };
                    let mono = force_mono.load(Ordering::Relaxed);

                    let (pairs, _) = pkt.samples.as_chunks_mut::<2>();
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
                    meter.push_samples(&pkt.samples, 2, ms);

                    if let Ok(mut mon) = monitor_prod.lock() {
                        if let Some(prod) = mon.as_mut() {
                            let _ = prod.push_slice(&pkt.samples);
                        }
                    }

                    if let Ok(rec) = recorder_tx.lock() {
                        if let Some(tx) = rec.as_ref() {
                            let _ = tx.try_send(pkt);
                        }
                    }

                    let target = start + interval.saturating_mul(tick as u32);
                    tick += 1;
                    let now = Instant::now();
                    if target > now {
                        thread::sleep(target - now);
                    }
                }
            })
            .expect("spawn mock audio thread");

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

impl Drop for MockAudioCapture {
    fn drop(&mut self) {
        self.stop();
    }
}
