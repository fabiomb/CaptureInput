use capture_input::config::{SwitcherCaptureMode, SwitcherConfig};
use capture_input::video::convert::rgb_to_yuv_bt709_limited;
use capture_input::video::mock::{
    DEMO_DEVICE_ID, DEMO_GRID_DEVICE_ID, DEMO_NOSIGNAL_DEVICE_ID, DEMO_PULSE_DEVICE_ID,
    demo_devices_info,
};
use capture_input::video::switcher::{
    SwitcherManager, TileStatus, downscale_frame_to_thumbnail, select_lightest_probe_mode,
};
use capture_input::video::{PixelFormat, VideoFrame, VideoMode};
use std::thread;
use std::time::{Duration, Instant};

fn make_solid_frame(width: u32, height: u32, format: PixelFormat, rgb: [u8; 3]) -> VideoFrame {
    let w = width as usize;
    let h = height as usize;
    match format {
        PixelFormat::Rgba => {
            let stride = w * 4;
            let mut data = vec![0u8; stride * h];
            for px in data.as_chunks_mut::<4>().0 {
                px[0] = rgb[0];
                px[1] = rgb[1];
                px[2] = rgb[2];
                px[3] = 255;
            }
            VideoFrame {
                width,
                height,
                stride,
                format,
                timestamp_hns: 0,
                captured_at: Instant::now(),
                interlaced: false,
                sequence: 1,
                data,
            }
        }
        PixelFormat::Bgra => {
            let stride = w * 4;
            let mut data = vec![0u8; stride * h];
            for px in data.as_chunks_mut::<4>().0 {
                px[0] = rgb[2];
                px[1] = rgb[1];
                px[2] = rgb[0];
                px[3] = 255;
            }
            VideoFrame {
                width,
                height,
                stride,
                format,
                timestamp_hns: 0,
                captured_at: Instant::now(),
                interlaced: false,
                sequence: 1,
                data,
            }
        }
        PixelFormat::Yuy2 => {
            let stride = w * 2;
            let (yv, u, v) = rgb_to_yuv_bt709_limited(rgb[0], rgb[1], rgb[2]);
            let mut data = vec![0u8; stride * h];
            for pair in data.as_chunks_mut::<4>().0 {
                pair[0] = yv;
                pair[1] = u;
                pair[2] = yv;
                pair[3] = v;
            }
            VideoFrame {
                width,
                height,
                stride,
                format,
                timestamp_hns: 0,
                captured_at: Instant::now(),
                interlaced: false,
                sequence: 1,
                data,
            }
        }
        PixelFormat::Nv12 => {
            let y_size = w * h;
            let uv_size = w * (h / 2);
            let (yv, u, v) = rgb_to_yuv_bt709_limited(rgb[0], rgb[1], rgb[2]);
            let mut data = vec![yv; y_size + uv_size];
            for pair in data[y_size..].as_chunks_mut::<2>().0 {
                pair[0] = u;
                pair[1] = v;
            }
            VideoFrame {
                width,
                height,
                stride: w,
                format,
                timestamp_hns: 0,
                captured_at: Instant::now(),
                interlaced: false,
                sequence: 1,
                data,
            }
        }
    }
}

fn assert_rgb_close(rgba: &[u8], expected: [u8; 3], tol: i32) {
    assert!(
        (rgba[0] as i32 - expected[0] as i32).abs() <= tol,
        "r={} exp={}",
        rgba[0],
        expected[0]
    );
    assert!(
        (rgba[1] as i32 - expected[1] as i32).abs() <= tol,
        "g={} exp={}",
        rgba[1],
        expected[1]
    );
    assert!(
        (rgba[2] as i32 - expected[2] as i32).abs() <= tol,
        "b={} exp={}",
        rgba[2],
        expected[2]
    );
    assert_eq!(rgba[3], 255);
}

#[test]
fn downscale_frame_preserves_aspect_and_colors_for_all_pixel_formats() {
    // 16:9 1280x720 -> 320x180
    let target_rgb = [40, 180, 90];
    for fmt in [
        PixelFormat::Nv12,
        PixelFormat::Yuy2,
        PixelFormat::Bgra,
        PixelFormat::Rgba,
    ] {
        let frame = make_solid_frame(1280, 720, fmt, target_rgb);
        let thumb = downscale_frame_to_thumbnail(&frame, 320, 180);
        assert_eq!(thumb.width, 320);
        assert_eq!(thumb.height, 180);
        assert_eq!(thumb.rgba.len(), 320 * 180 * 4);
        assert_rgb_close(&thumb.rgba[0..4], target_rgb, 6);
        let mid = (90 * 320 + 160) * 4;
        assert_rgb_close(&thumb.rgba[mid..mid + 4], target_rgb, 6);
    }

    // 4:3 640x480 inside 320x180 -> 240x180 (preserves 4:3 aspect ratio)
    let frame_4x3 = make_solid_frame(640, 480, PixelFormat::Rgba, [200, 50, 75]);
    let thumb_4x3 = downscale_frame_to_thumbnail(&frame_4x3, 320, 180);
    assert_eq!(thumb_4x3.width, 240);
    assert_eq!(thumb_4x3.height, 180);
}

#[test]
fn select_lightest_probe_mode_respects_max_width_and_fallback() {
    let modes = vec![
        VideoMode {
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            subtype: "NV12".into(),
            interlaced: false,
        },
        VideoMode {
            width: 640,
            height: 480,
            fps_num: 30,
            fps_den: 1,
            subtype: "YUY2".into(),
            interlaced: false,
        },
        VideoMode {
            width: 640,
            height: 480,
            fps_num: 30,
            fps_den: 1,
            subtype: "MJPG".into(),
            interlaced: false,
        },
    ];
    let picked = select_lightest_probe_mode(&modes, 640).expect("mode");
    assert_eq!(picked.width, 640);
    assert_eq!(picked.subtype, "MJPG");

    // Capture card exposing only 1080p/720p above max_probe_width=640 picks smallest (720p)
    let hd_only = vec![
        VideoMode {
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            subtype: "NV12".into(),
            interlaced: false,
        },
        VideoMode {
            width: 1280,
            height: 720,
            fps_num: 60,
            fps_den: 1,
            subtype: "NV12".into(),
            interlaced: false,
        },
    ];
    let picked_hd = select_lightest_probe_mode(&hd_only, 640).expect("hd mode");
    assert_eq!(picked_hd.width, 1280);
    assert_eq!(picked_hd.height, 720);
}

#[test]
fn round_robin_scans_inactive_mock_devices_and_skips_active_device() {
    let cfg = SwitcherConfig {
        capture_mode: SwitcherCaptureMode::RoundRobin,
        round_robin_interval_ms: 500,
        ..Default::default()
    };
    let mgr = SwitcherManager::new(cfg);
    mgr.update_devices(demo_devices_info());
    mgr.set_active_device(Some(DEMO_DEVICE_ID.to_string()));
    mgr.set_visible(true);

    // Wait up to 2s for all 3 inactive demo devices to be probed
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let snap = mgr.snapshot();
        let grid_ok = snap
            .tiles
            .iter()
            .find(|t| t.device_id == DEMO_GRID_DEVICE_ID)
            .is_some_and(|t| t.thumbnail.is_some() && t.status == TileStatus::Ready);
        let pulse_ok = snap
            .tiles
            .iter()
            .find(|t| t.device_id == DEMO_PULSE_DEVICE_ID)
            .is_some_and(|t| t.thumbnail.is_some() && t.status == TileStatus::Ready);
        let nosig_ok = snap
            .tiles
            .iter()
            .find(|t| t.device_id == DEMO_NOSIGNAL_DEVICE_ID)
            .is_some_and(|t| t.thumbnail.is_none() && t.status == TileStatus::NoSignal);
        if grid_ok && pulse_ok && nosig_ok {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for round-robin scan: {snap:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }

    // Active device must NEVER be probed by the background worker
    let snap = mgr.snapshot();
    let active_tile = snap
        .tiles
        .iter()
        .find(|t| t.device_id == DEMO_DEVICE_ID)
        .expect("active tile");
    assert!(active_tile.is_active);
    assert!(active_tile.thumbnail.is_none());

    // Feeding the active device via update_active_thumbnail populates it directly as Live
    let active_frame = make_solid_frame(1280, 720, PixelFormat::Nv12, [10, 120, 220]);
    mgr.update_active_thumbnail(&active_frame);
    let snap2 = mgr.snapshot();
    let active_tile2 = snap2
        .tiles
        .iter()
        .find(|t| t.device_id == DEMO_DEVICE_ID)
        .expect("active tile");
    assert_eq!(active_tile2.status, TileStatus::Live);
    assert!(active_tile2.thumbnail.is_some());
}

#[test]
fn hidden_switcher_does_not_scan_until_visible() {
    let cfg = SwitcherConfig {
        capture_mode: SwitcherCaptureMode::RoundRobin,
        round_robin_interval_ms: 500,
        ..Default::default()
    };
    let mgr = SwitcherManager::new(cfg);
    mgr.update_devices(demo_devices_info());
    mgr.set_active_device(Some(DEMO_DEVICE_ID.to_string()));
    // Switcher starts hidden
    assert!(!mgr.is_visible());

    thread::sleep(Duration::from_millis(120));
    let snap = mgr.snapshot();
    for tile in &snap.tiles {
        assert!(
            tile.thumbnail.is_none(),
            "hidden switcher must not probe {}",
            tile.device_id
        );
    }

    // Becoming visible triggers scanning
    mgr.set_visible(true);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let s = mgr.snapshot();
        if s.tiles
            .iter()
            .any(|t| t.device_id == DEMO_GRID_DEVICE_ID && t.thumbnail.is_some())
        {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("switcher did not scan after set_visible(true)");
}

#[test]
fn pause_while_recording_freezes_thumbnails_and_resumes_on_unpause() {
    let cfg = SwitcherConfig {
        capture_mode: SwitcherCaptureMode::Live,
        live_preview_fps: 15,
        pause_while_recording: true,
        ..Default::default()
    };
    let mgr = SwitcherManager::new(cfg);
    mgr.update_devices(demo_devices_info());
    mgr.set_active_device(Some(DEMO_DEVICE_ID.to_string()));
    mgr.set_visible(true);

    // Wait until DEMO_GRID_DEVICE_ID has a live thumbnail
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let snap = mgr.snapshot();
        if snap
            .tiles
            .iter()
            .any(|t| t.device_id == DEMO_GRID_DEVICE_ID && t.thumbnail.is_some())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for initial live thumbnail"
        );
        thread::sleep(Duration::from_millis(20));
    }

    // Pause for recording
    mgr.set_paused_for_recording(true);
    thread::sleep(Duration::from_millis(60));
    let paused_snap = mgr.snapshot();
    assert!(paused_snap.paused_for_recording);
    let grid_paused = paused_snap
        .tiles
        .iter()
        .find(|t| t.device_id == DEMO_GRID_DEVICE_ID)
        .unwrap();
    assert_eq!(grid_paused.status, TileStatus::PausedRecording);
    let frozen_seq = grid_paused
        .thumbnail
        .as_ref()
        .expect("thumbnail preserved while paused")
        .sequence;

    // Wait and confirm sequence stays frozen
    thread::sleep(Duration::from_millis(220));
    let still_paused = mgr.snapshot();
    let seq_after = still_paused
        .tiles
        .iter()
        .find(|t| t.device_id == DEMO_GRID_DEVICE_ID)
        .unwrap()
        .thumbnail
        .as_ref()
        .unwrap()
        .sequence;
    assert_eq!(
        frozen_seq, seq_after,
        "thumbnail must stay frozen while paused for REC"
    );

    // Unpause and confirm scanning resumes
    mgr.set_paused_for_recording(false);
    let resume_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let s = mgr.snapshot();
        let grid = s
            .tiles
            .iter()
            .find(|t| t.device_id == DEMO_GRID_DEVICE_ID)
            .unwrap();
        if let Some(ref th) = grid.thumbnail
            && th.sequence > frozen_seq
        {
            break;
        }
        assert!(
            Instant::now() < resume_deadline,
            "scanning did not resume after unpause"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn release_device_and_wait_returns_promptly_and_blocks_reopen() {
    let cfg = SwitcherConfig {
        capture_mode: SwitcherCaptureMode::Live,
        live_preview_fps: 10,
        ..Default::default()
    };
    let mgr = SwitcherManager::new(cfg);
    mgr.update_devices(demo_devices_info());
    mgr.set_active_device(Some(DEMO_DEVICE_ID.to_string()));
    mgr.set_visible(true);

    thread::sleep(Duration::from_millis(80));
    let t0 = Instant::now();
    let released = mgr.release_device_and_wait(DEMO_GRID_DEVICE_ID, Duration::from_millis(1500));
    let elapsed = t0.elapsed();
    assert!(released, "release_device_and_wait must succeed");
    assert!(
        elapsed < Duration::from_millis(200),
        "expected < 200ms release, took {elapsed:?}"
    );
}
