use capture_input::audio::AudioPacket;
use capture_input::audio::meter::{AudioMeterAtomics, MeterSettings};
use capture_input::audio::mock::MockAudioCapture;
use capture_input::config::{
    BackgroundConfig, BackgroundEngine, BackgroundOutputMode, EncoderMode, MaskSyncMode,
    RecordingConfig, VideoCodec,
};
use capture_input::recorder::{BackgroundRecorderContext, RecorderController};
use capture_input::segmentation::mock::MockSegmentationBackend;
use capture_input::segmentation::worker::SegmentationWorker;
use capture_input::video::mock::MockVideoCapture;
use capture_input::video::{CaptureStatus, LatestFrameSlot, PixelFormat, VideoFrame};
use crossbeam_channel::Sender;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FFPROBE_DEFAULT_PATH: &str = r"C:\Program Files\ffmpeg\bin\ffprobe.exe";

fn resolve_ffprobe() -> PathBuf {
    let default = PathBuf::from(FFPROBE_DEFAULT_PATH);
    if default.exists() {
        return default;
    }
    PathBuf::from("ffprobe")
}

fn run_ffprobe_json(mp4_path: &Path) -> String {
    let ffprobe = resolve_ffprobe();
    let output = Command::new(&ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(mp4_path)
        .output()
        .unwrap_or_else(|e| panic!("execute ffprobe ({}): {e}", ffprobe.display()));
    assert!(
        output.status.success(),
        "ffprobe failed on {:?}: {}",
        mp4_path,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("valid utf8 ffprobe json")
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "captureinput_bg_rec_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn extract_video_nb_frames(ffprobe_json: &str) -> Option<u64> {
    for line in ffprobe_json.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("\"nb_frames\":") {
            let val = trimmed
                .split(':')
                .nth(1)?
                .trim()
                .trim_matches(|c| c == '"' || c == ',');
            if let Ok(n) = val.parse::<u64>() {
                return Some(n);
            }
        }
    }
    None
}

fn record_mock_session(
    dir: &Path,
    template: &str,
    bg_cfg: BackgroundConfig,
    duration_ms: u64,
) -> (PathBuf, Option<PathBuf>, u64) {
    let rec_cfg = RecordingConfig {
        output_dir: dir.to_path_buf(),
        filename_template: template.to_string(),
        video_codec: VideoCodec::H264,
        encoder_mode: EncoderMode::AutoHardware,
        include_audio: true,
        ..Default::default()
    };

    let frame_slot = Arc::new(LatestFrameSlot::new());
    let video_status = Arc::new(Mutex::new(CaptureStatus::Stopped));
    let rec_video_tx: Arc<Mutex<Option<Sender<Arc<VideoFrame>>>>> = Arc::new(Mutex::new(None));
    let rec_audio_tx: Arc<Mutex<Option<Sender<AudioPacket>>>> = Arc::new(Mutex::new(None));

    let meter_atomics = Arc::new(AudioMeterAtomics::new(-60.0));
    let meter_settings = Arc::new(Mutex::new(MeterSettings::default()));
    let gain_db = Arc::new(Mutex::new(0.0));
    let muted = Arc::new(AtomicBool::new(false));
    let force_mono = Arc::new(AtomicBool::new(false));
    let monitor_prod = Arc::new(Mutex::new(None));

    let worker = Arc::new(SegmentationWorker::from_backend(Box::new(
        MockSegmentationBackend::default(),
    )));

    let mut video_cap = MockVideoCapture::start(
        1280,
        720,
        30,
        PixelFormat::Nv12,
        Arc::clone(&frame_slot),
        Arc::clone(&video_status),
        Arc::clone(&rec_video_tx),
    );
    let mut audio_cap = MockAudioCapture::start(
        48000,
        meter_atomics,
        meter_settings,
        gain_db,
        muted,
        force_mono,
        Arc::clone(&rec_audio_tx),
        monitor_prod,
    );

    let bg_ctx = BackgroundRecorderContext {
        config: bg_cfg,
        worker: Some(Arc::clone(&worker)),
        bg_image: None,
    };

    let mut recorder = RecorderController::start_with_background(
        &rec_cfg,
        "MockCam",
        1280,
        720,
        30,
        1,
        true,
        48000,
        0,
        Arc::clone(&rec_video_tx),
        Arc::clone(&rec_audio_tx),
        Some(bg_ctx),
    )
    .expect("start RecorderController with background");

    std::thread::sleep(Duration::from_millis(duration_ms));

    recorder.stop();
    video_cap.stop();
    audio_cap.stop();

    let stats = recorder.stats.lock().unwrap().clone();
    assert!(
        stats.last_error.is_none(),
        "unexpected recorder error: {:?}",
        stats.last_error
    );
    assert!(
        stats.frames_written >= 20,
        "frames={}",
        stats.frames_written
    );

    (
        stats.output_path.expect("output_path"),
        stats.mask_output_path,
        stats.frames_written,
    )
}

#[test]
fn solid_color_green_screen_recording_validates_with_ffprobe() {
    let dir = temp_test_dir("solid");
    let bg_cfg = BackgroundConfig {
        enabled: true,
        engine: BackgroundEngine::MockDemo,
        apply_to_recording: true,
        recording_sync_mode: MaskSyncMode::SyncExact,
        output_mode: BackgroundOutputMode::SolidColor,
        solid_color_rgb: [0, 255, 0],
        ..Default::default()
    };

    let (mp4_path, mask_path, _) = record_mock_session(&dir, "solid_green.mp4", bg_cfg, 1900);
    assert!(mask_path.is_none());
    assert!(mp4_path.exists());

    let json = run_ffprobe_json(&mp4_path);
    assert!(json.contains("\"codec_name\": \"h264\""), "json={json}");
    assert!(json.contains("\"width\": 1280"), "json={json}");
    assert!(json.contains("\"height\": 720"), "json={json}");
    assert!(json.contains("\"codec_name\": \"aac\""), "json={json}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dual_mask_mp4_recording_produces_synced_main_and_mask_files() {
    let dir = temp_test_dir("dual_mask");
    let bg_cfg = BackgroundConfig {
        enabled: true,
        engine: BackgroundEngine::MockDemo,
        apply_to_recording: true,
        recording_sync_mode: MaskSyncMode::SyncExact,
        output_mode: BackgroundOutputMode::DualMaskMp4,
        ..Default::default()
    };

    let (mp4_path, mask_path, _) = record_mock_session(&dir, "dual_take.mp4", bg_cfg, 1900);
    let mask_mp4 = mask_path.expect("mask_output_path must be Some");
    assert!(mp4_path.exists(), "main mp4 missing");
    assert!(mask_mp4.exists(), "mask mp4 missing");
    assert!(
        mask_mp4
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("_mask.mp4")
    );

    let main_json = run_ffprobe_json(&mp4_path);
    let mask_json = run_ffprobe_json(&mask_mp4);

    assert!(
        main_json.contains("\"codec_name\": \"h264\""),
        "{main_json}"
    );
    assert!(main_json.contains("\"width\": 1280"), "{main_json}");
    assert!(main_json.contains("\"height\": 720"), "{main_json}");
    assert!(main_json.contains("\"codec_name\": \"aac\""), "{main_json}");

    assert!(
        mask_json.contains("\"codec_name\": \"h264\""),
        "{mask_json}"
    );
    assert!(mask_json.contains("\"width\": 1280"), "{mask_json}");
    assert!(mask_json.contains("\"height\": 720"), "{mask_json}");
    assert!(mask_json.contains("\"nb_streams\": 1"), "{mask_json}");

    let main_frames = extract_video_nb_frames(&main_json).expect("main nb_frames");
    let mask_frames = extract_video_nb_frames(&mask_json).expect("mask nb_frames");
    assert_eq!(
        main_frames, mask_frames,
        "DualMaskMp4 main ({main_frames}) and mask ({mask_frames}) frame counts must match"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn side_by_side_matte_recording_validates_2x_width_with_ffprobe() {
    let dir = temp_test_dir("sbs");
    let bg_cfg = BackgroundConfig {
        enabled: true,
        engine: BackgroundEngine::MockDemo,
        apply_to_recording: true,
        recording_sync_mode: MaskSyncMode::SyncExact,
        output_mode: BackgroundOutputMode::SideBySideMatte,
        ..Default::default()
    };

    let (mp4_path, mask_path, _) = record_mock_session(&dir, "sbs_matte.mp4", bg_cfg, 1900);
    assert!(mask_path.is_none());
    assert!(mp4_path.exists());

    let json = run_ffprobe_json(&mp4_path);
    assert!(json.contains("\"codec_name\": \"h264\""), "json={json}");
    assert!(json.contains("\"width\": 2560"), "json={json}");
    assert!(json.contains("\"height\": 720"), "json={json}");
    assert!(json.contains("\"codec_name\": \"aac\""), "json={json}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn side_by_side_matte_rejects_width_above_h264_limit() {
    let dir = temp_test_dir("sbs_limit");
    let rec_cfg = RecordingConfig {
        output_dir: dir.clone(),
        video_codec: VideoCodec::H264,
        ..Default::default()
    };
    let bg_ctx = BackgroundRecorderContext {
        config: BackgroundConfig {
            enabled: true,
            apply_to_recording: true,
            output_mode: BackgroundOutputMode::SideBySideMatte,
            ..Default::default()
        },
        worker: None,
        bg_image: None,
    };

    let v_slot = Arc::new(Mutex::new(None));
    let a_slot = Arc::new(Mutex::new(None));
    let res = RecorderController::start_with_background(
        &rec_cfg,
        "4KCam",
        2560,
        1440,
        30,
        1,
        false,
        48000,
        0,
        v_slot,
        a_slot,
        Some(bg_ctx),
    );
    assert!(res.is_err());
    let err = res.err().unwrap();
    assert!(err.contains("4096"), "unexpected error: {err}");

    let _ = std::fs::remove_dir_all(&dir);
}
