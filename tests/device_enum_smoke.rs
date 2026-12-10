use capture_input::audio::wasapi_enum::{enumerate_capture_devices, enumerate_render_devices};
use capture_input::hotplug::UsbHotplugWatcher;
use capture_input::video::mf_enum::{create_media_source_by_id, enumerate_video_devices};
use capture_input::win_com::MfSessionGuard;

#[test]
fn mf_and_wasapi_device_enumeration_does_not_panic() {
    let video_devs = enumerate_video_devices();
    let audio_in = enumerate_capture_devices();
    let audio_out = enumerate_render_devices();

    println!(
        "Enumerated {} video device(s), {} audio capture device(s), {} audio render device(s)",
        video_devs.len(),
        audio_in.len(),
        audio_out.len()
    );

    // Verify symbolic_link lookup rejects unknown IDs and opens each enumerated device individually
    let _mf = MfSessionGuard::startup().expect("MFStartup");
    assert!(
        create_media_source_by_id("nonexistent://camera-id").is_err(),
        "unknown device id must not silently open index 0"
    );
    const E_ACCESSDENIED_CODE: i32 = -2147024891; // 0x80070005
    for dev in &video_devs {
        match create_media_source_by_id(&dev.id) {
            Ok(s) => {
                println!("Opened '{}' OK", dev.name);
                unsafe {
                    let _ = s.Shutdown();
                }
            }
            Err(e) if e.code().0 == E_ACCESSDENIED_CODE => {
                println!(
                    "Device '{}' busy/access denied (in use or privacy lock): {:?}",
                    dev.name, e
                );
            }
            Err(e) => {
                panic!(
                    "failed to open enumerated device '{}' ({}): {:?}",
                    dev.name, dev.id, e
                );
            }
        }
    }

    // Also verify USB hotplug watcher registers and unregisters cleanly
    let watcher = UsbHotplugWatcher::start();
    assert!(
        watcher.is_some(),
        "CM_Register_Notification should succeed on Windows"
    );
    drop(watcher);
}
