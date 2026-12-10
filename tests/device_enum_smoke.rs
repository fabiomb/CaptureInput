use capture_input::audio::wasapi_enum::{enumerate_capture_devices, enumerate_render_devices};
use capture_input::hotplug::UsbHotplugWatcher;
use capture_input::video::mf_enum::enumerate_video_devices;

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

    // Also verify USB hotplug watcher registers and unregisters cleanly
    let watcher = UsbHotplugWatcher::start();
    assert!(
        watcher.is_some(),
        "CM_Register_Notification should succeed on Windows"
    );
    drop(watcher);
}
