use capture_input::audio::f32_to_i16_pcm;
use capture_input::audio::mock::generate_sine_packet;
use capture_input::config::{EncoderMode, H264Profile, RateControl, SnapshotFormat, VideoCodec};
use capture_input::recorder::mf_sink::{AudioSinkConfig, MfSinkWriter, VideoSinkConfig};
use capture_input::recorder::snapshot::save_snapshot_to_path;
use capture_input::video::PixelFormat;
use capture_input::video::mock::generate_smpte_frame;
use capture_input::win_com::MfSessionGuard;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        "captureinput_rec_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn mp4_video_plus_audio_validates_with_ffprobe() {
    let _mf = MfSessionGuard::startup().expect("MFStartup");
    let dir = temp_test_dir("av");
    let mp4_path = dir.join("test_av.mp4");

    let video_cfg = VideoSinkConfig {
        width: 1280,
        height: 720,
        fps_num: 30,
        fps_den: 1,
        codec: VideoCodec::H264,
        encoder_mode: EncoderMode::AutoHardware,
        rate_control: RateControl::Vbr,
        bitrate_kbps: 4000,
        quality: 75,
        h264_profile: H264Profile::High,
        keyframe_interval_secs: 1,
    };
    let audio_cfg = AudioSinkConfig {
        sample_rate: 48000,
        channels: 2,
        bitrate_kbps: 192,
    };

    let mut sink = MfSinkWriter::open(&mp4_path, &video_cfg, Some(audio_cfg))
        .expect("open MfSinkWriter for A/V");

    // Write 60 frames @ 30fps = 2.0 seconds
    let frame_dur_hns: i64 = 10_000_000 / 30;
    for i in 0..60u64 {
        let frame = generate_smpte_frame(1280, 720, PixelFormat::Nv12, i + 1, 0);
        let ts = (i as i64) * frame_dur_hns;
        sink.write_video_nv12(&frame.data, ts, frame_dur_hns)
            .expect("write video frame");
    }

    // Write 2.0 seconds of 48kHz stereo 440Hz sine wave in 20ms chunks (100 chunks)
    let mut cursor = 0u64;
    let chunk_frames = 960usize;
    let chunk_dur_hns = (chunk_frames as i64 * 10_000_000) / 48000;
    for i in 0..100i64 {
        let pkt = generate_sine_packet(48000, chunk_frames, 440.0, 440.0, 0.5, &mut cursor);
        let pcm = f32_to_i16_pcm(&pkt.samples, 2, 2);
        sink.write_audio_pcm_i16(&pcm, i * chunk_dur_hns, chunk_dur_hns)
            .expect("write audio packet");
    }

    sink.finalize().expect("finalize MP4");
    drop(sink);

    let json = run_ffprobe_json(&mp4_path);
    assert!(json.contains("\"codec_name\": \"h264\""), "json={json}");
    assert!(json.contains("\"width\": 1280"), "json={json}");
    assert!(json.contains("\"height\": 720"), "json={json}");
    assert!(json.contains("\"codec_name\": \"aac\""), "json={json}");
    assert!(json.contains("\"sample_rate\": \"48000\""), "json={json}");
    assert!(json.contains("\"channels\": 2"), "json={json}");
    assert!(
        json.contains("\"format_name\": \"mov,mp4,m4a,3gp,3g2,mj2\""),
        "json={json}"
    );

    // Parse approximate duration (~2.0s)
    let dur_line = json
        .lines()
        .find(|l| l.contains("\"duration\":"))
        .expect("duration field in ffprobe");
    let dur_val: f64 = dur_line
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .trim_matches(|c| c == '"' || c == ',')
        .parse()
        .expect("parse duration");
    assert!(
        (1.6..=2.5).contains(&dur_val),
        "unexpected duration {dur_val}s"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mp4_video_only_validates_with_ffprobe() {
    let _mf = MfSessionGuard::startup().expect("MFStartup");
    let dir = temp_test_dir("video_only");
    let mp4_path = dir.join("test_video_only.mp4");

    let video_cfg = VideoSinkConfig {
        width: 1280,
        height: 720,
        fps_num: 30,
        fps_den: 1,
        codec: VideoCodec::H264,
        encoder_mode: EncoderMode::Software,
        rate_control: RateControl::Cbr,
        bitrate_kbps: 3000,
        quality: 75,
        h264_profile: H264Profile::Main,
        keyframe_interval_secs: 1,
    };

    let mut sink = MfSinkWriter::open(&mp4_path, &video_cfg, None).expect("open video-only sink");
    let frame_dur_hns: i64 = 10_000_000 / 30;
    for i in 0..45u64 {
        let frame = generate_smpte_frame(1280, 720, PixelFormat::Nv12, i + 1, 0);
        sink.write_video_nv12(&frame.data, (i as i64) * frame_dur_hns, frame_dur_hns)
            .expect("write video frame");
    }
    sink.finalize().expect("finalize video-only MP4");
    drop(sink);

    let json = run_ffprobe_json(&mp4_path);
    assert!(json.contains("\"codec_name\": \"h264\""), "json={json}");
    assert!(
        !json.contains("\"codec_type\": \"audio\""),
        "should have no audio stream: {json}"
    );
    assert!(json.contains("\"nb_streams\": 1"), "json={json}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshots_png_and_jpeg_decode_with_expected_dimensions() {
    let dir = temp_test_dir("snapshots");
    let frame = generate_smpte_frame(1280, 720, PixelFormat::Nv12, 10, 0);

    let png_path = dir.join("snap.png");
    let jpg_path = dir.join("snap.jpg");

    save_snapshot_to_path(&frame, &png_path, SnapshotFormat::Png, 92).expect("save PNG");
    save_snapshot_to_path(&frame, &jpg_path, SnapshotFormat::Jpeg, 90).expect("save JPEG");

    let png_img = image::open(&png_path).expect("decode PNG");
    assert_eq!(png_img.width(), 1280);
    assert_eq!(png_img.height(), 720);

    let jpg_img = image::open(&jpg_path).expect("decode JPEG");
    assert_eq!(jpg_img.width(), 1280);
    assert_eq!(jpg_img.height(), 720);

    let _ = std::fs::remove_dir_all(&dir);
}
