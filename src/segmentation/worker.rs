use crate::config::{BackgroundConfig, BackgroundEngine};
use crate::segmentation::mock::MockSegmentationBackend;
use crate::segmentation::ort_backend::OrtSegmentationBackend;
use crate::segmentation::{AlphaMask, BackgroundEngineState, SegmentationBackend};
use crate::video::VideoFrame;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

pub fn create_backend_for_config(
    cfg: &BackgroundConfig,
    demo_mode: bool,
) -> Result<Box<dyn SegmentationBackend>, String> {
    match cfg.engine {
        BackgroundEngine::MockDemo => Ok(Box::new(MockSegmentationBackend::default())),
        BackgroundEngine::ClassicChromaKey => {
            Err("Classic Chroma Key runs directly on GPU/NV12 without a segmentation worker".into())
        }
        BackgroundEngine::Auto | BackgroundEngine::DirectMl | BackgroundEngine::Cpu => {
            match OrtSegmentationBackend::from_config(cfg) {
                Ok(ort) => Ok(Box::new(ort)),
                Err(err) => {
                    if demo_mode && cfg.engine == BackgroundEngine::Auto {
                        tracing::info!(
                            "AI Pack unavailable in --demo mode ({err}); using MockSegmentationBackend"
                        );
                        Ok(Box::new(MockSegmentationBackend::default()))
                    } else {
                        Err(err)
                    }
                }
            }
        }
    }
}

pub struct SegmentationWorker {
    backend: Arc<Mutex<Box<dyn SegmentationBackend>>>,
    latest_mask: Arc<Mutex<Option<Arc<AlphaMask>>>>,
    engine_state: Arc<Mutex<BackgroundEngineState>>,
    pending_slot: PendingFrameSlot,
    stop_flag: Arc<AtomicBool>,
    recording_sync_active: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

type PendingFrameSlot = Arc<(Mutex<Option<(Arc<VideoFrame>, BackgroundConfig)>>, Condvar)>;

impl SegmentationWorker {
    pub fn start_from_config(cfg: &BackgroundConfig, demo_mode: bool) -> Result<Self, String> {
        let backend = create_backend_for_config(cfg, demo_mode)?;
        Ok(Self::from_backend(backend))
    }

    pub fn from_backend(backend: Box<dyn SegmentationBackend>) -> Self {
        let initial_label = backend.name().to_string();
        let initial_gpu = backend.uses_gpu();
        let backend_arc = Arc::new(Mutex::new(backend));
        let latest_mask = Arc::new(Mutex::new(None));
        let engine_state = Arc::new(Mutex::new(BackgroundEngineState {
            active: true,
            active_label: initial_label,
            last_inference_ms: 0.0,
            using_gpu: initial_gpu,
            error: None,
        }));
        let pending_slot = Arc::new((Mutex::new(None), Condvar::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let recording_sync_active = Arc::new(AtomicBool::new(false));

        let b_clone = Arc::clone(&backend_arc);
        let m_clone = Arc::clone(&latest_mask);
        let s_clone = Arc::clone(&engine_state);
        let p_clone = Arc::clone(&pending_slot);
        let stop_clone = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("bg-segmentation-worker".into())
            .spawn(move || {
                worker_loop(b_clone, m_clone, s_clone, p_clone, stop_clone);
            })
            .expect("spawn segmentation worker thread");

        Self {
            backend: backend_arc,
            latest_mask,
            engine_state,
            pending_slot,
            stop_flag,
            recording_sync_active,
            handle: Some(handle),
        }
    }

    /// Submits a frame for asynchronous preview segmentation (latest-frame-wins).
    /// Skipped when `SyncExact` recording is actively driving the backend directly.
    pub fn submit_preview(&self, frame: Arc<VideoFrame>, cfg: BackgroundConfig) {
        if self.recording_sync_active.load(Ordering::Acquire) {
            return;
        }
        let (lock, cvar) = &*self.pending_slot;
        if let Ok(mut guard) = lock.lock() {
            // Avoid re-segmenting the exact same frame sequence if already cached
            if let Ok(cur) = self.latest_mask.lock() {
                if cur
                    .as_ref()
                    .is_some_and(|m| m.frame_sequence == frame.sequence)
                    && guard.is_none()
                {
                    return;
                }
            }
            *guard = Some((frame, cfg));
            cvar.notify_one();
        }
    }

    pub fn latest_mask(&self) -> Option<Arc<AlphaMask>> {
        self.latest_mask.lock().ok().and_then(|g| g.clone())
    }

    pub fn engine_state(&self) -> BackgroundEngineState {
        self.engine_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_recording_sync(&self, active: bool) {
        self.recording_sync_active.store(active, Ordering::Release);
    }

    pub fn reset_state(&self) {
        if let Ok(mut b) = self.backend.lock() {
            b.reset_state();
        }
        if let Ok(mut m) = self.latest_mask.lock() {
            *m = None;
        }
    }

    /// Synchronously segments `frame` for `SyncExact` MP4 recording (`0` frames of desync),
    /// reusing an already-computed mask if `frame_sequence` matches, and updates `latest_mask`
    /// so the preview stays synchronized.
    pub fn segment_sync_for_recording(
        &self,
        frame: &VideoFrame,
        cfg: &BackgroundConfig,
    ) -> Result<Arc<AlphaMask>, String> {
        if let Some(existing) = self.latest_mask() {
            if existing.frame_sequence == frame.sequence {
                return Ok(existing);
            }
        }

        let mask = {
            let mut guard = self
                .backend
                .lock()
                .map_err(|_| "Segmentation backend lock poisoned".to_string())?;
            Arc::new(guard.segment(frame, cfg)?)
        };

        if let Ok(mut m) = self.latest_mask.lock() {
            *m = Some(Arc::clone(&mask));
        }
        if let Ok(mut st) = self.engine_state.lock() {
            st.active = true;
            st.last_inference_ms = mask.inference_ms;
            st.active_label = format!("AI: {} {:.1} ms", mask.provider_label, mask.inference_ms);
            st.error = None;
        }

        Ok(mask)
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.pending_slot;
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for SegmentationWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker_loop(
    backend: Arc<Mutex<Box<dyn SegmentationBackend>>>,
    latest_mask: Arc<Mutex<Option<Arc<AlphaMask>>>>,
    engine_state: Arc<Mutex<BackgroundEngineState>>,
    pending_slot: PendingFrameSlot,
    stop_flag: Arc<AtomicBool>,
) {
    let (lock, cvar) = &*pending_slot;
    loop {
        let item = {
            let Ok(mut guard) = lock.lock() else {
                break;
            };
            while guard.is_none() && !stop_flag.load(Ordering::Acquire) {
                let Ok(g) = cvar.wait(guard) else {
                    return;
                };
                guard = g;
            }
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            guard.take()
        };

        let Some((frame, cfg)) = item else {
            continue;
        };

        let res = {
            let Ok(mut b) = backend.lock() else {
                break;
            };
            b.segment(&frame, &cfg)
        };

        match res {
            Ok(mask) => {
                let ms = mask.inference_ms;
                let prov = mask.provider_label.clone();
                let arc_mask = Arc::new(mask);
                if let Ok(mut m) = latest_mask.lock() {
                    *m = Some(arc_mask);
                }
                if let Ok(mut st) = engine_state.lock() {
                    st.active = true;
                    st.last_inference_ms = ms;
                    st.active_label = format!("AI: {prov} {ms:.1} ms");
                    st.error = None;
                }
            }
            Err(e) => {
                if let Ok(mut st) = engine_state.lock() {
                    st.error = Some(e);
                }
            }
        }
    }
}
