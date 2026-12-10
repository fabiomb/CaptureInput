use crate::video::{
    CameraControlProperty, HardwareControlKind, HardwareControlState, ProcAmpProperty,
};
use windows::Win32::Media::DirectShow::{
    CameraControl_Exposure, CameraControl_Flags_Auto, CameraControl_Flags_Manual,
    CameraControl_Focus, CameraControl_Iris, CameraControl_Pan, CameraControl_Roll,
    CameraControl_Tilt, CameraControl_Zoom, IAMCameraControl, IAMVideoProcAmp,
    VideoProcAmp_BacklightCompensation, VideoProcAmp_Brightness, VideoProcAmp_ColorEnable,
    VideoProcAmp_Contrast, VideoProcAmp_Flags_Auto, VideoProcAmp_Flags_Manual, VideoProcAmp_Gain,
    VideoProcAmp_Gamma, VideoProcAmp_Hue, VideoProcAmp_Saturation, VideoProcAmp_Sharpness,
    VideoProcAmp_WhiteBalance,
};
use windows::Win32::Media::MediaFoundation::IMFMediaSource;
use windows::core::Interface;

fn proc_amp_id(prop: ProcAmpProperty) -> i32 {
    match prop {
        ProcAmpProperty::Brightness => VideoProcAmp_Brightness.0,
        ProcAmpProperty::Contrast => VideoProcAmp_Contrast.0,
        ProcAmpProperty::Hue => VideoProcAmp_Hue.0,
        ProcAmpProperty::Saturation => VideoProcAmp_Saturation.0,
        ProcAmpProperty::Sharpness => VideoProcAmp_Sharpness.0,
        ProcAmpProperty::Gamma => VideoProcAmp_Gamma.0,
        ProcAmpProperty::ColorEnable => VideoProcAmp_ColorEnable.0,
        ProcAmpProperty::WhiteBalance => VideoProcAmp_WhiteBalance.0,
        ProcAmpProperty::BacklightCompensation => VideoProcAmp_BacklightCompensation.0,
        ProcAmpProperty::Gain => VideoProcAmp_Gain.0,
    }
}

fn camera_ctrl_id(prop: CameraControlProperty) -> i32 {
    match prop {
        CameraControlProperty::Pan => CameraControl_Pan.0,
        CameraControlProperty::Tilt => CameraControl_Tilt.0,
        CameraControlProperty::Roll => CameraControl_Roll.0,
        CameraControlProperty::Zoom => CameraControl_Zoom.0,
        CameraControlProperty::Exposure => CameraControl_Exposure.0,
        CameraControlProperty::Iris => CameraControl_Iris.0,
        CameraControlProperty::Focus => CameraControl_Focus.0,
    }
}

pub fn query_hardware_controls(source: &IMFMediaSource) -> Vec<HardwareControlState> {
    let mut controls = Vec::new();

    if let Ok(procamp) = source.cast::<IAMVideoProcAmp>() {
        for &prop in ProcAmpProperty::ALL {
            let id = proc_amp_id(prop);
            let mut min = 0i32;
            let mut max = 0i32;
            let mut step = 1i32;
            let mut default = 0i32;
            let mut caps = 0i32;
            if unsafe {
                procamp.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps)
            }
            .is_ok()
            {
                let mut val = default;
                let mut flags = 0i32;
                let _ = unsafe { procamp.Get(id, &mut val, &mut flags) };
                controls.push(HardwareControlState {
                    kind: HardwareControlKind::ProcAmp(prop),
                    min,
                    max,
                    step: step.max(1),
                    default,
                    value: val,
                    auto: (flags & VideoProcAmp_Flags_Auto.0) != 0,
                    supports_auto: (caps & VideoProcAmp_Flags_Auto.0) != 0,
                    supports_manual: (caps & VideoProcAmp_Flags_Manual.0) != 0 || caps == 0,
                    user_modified: false,
                });
            }
        }
    }

    if let Ok(cam) = source.cast::<IAMCameraControl>() {
        for &prop in CameraControlProperty::ALL {
            let id = camera_ctrl_id(prop);
            let mut min = 0i32;
            let mut max = 0i32;
            let mut step = 1i32;
            let mut default = 0i32;
            let mut caps = 0i32;
            if unsafe { cam.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps) }
                .is_ok()
            {
                let mut val = default;
                let mut flags = 0i32;
                let _ = unsafe { cam.Get(id, &mut val, &mut flags) };
                controls.push(HardwareControlState {
                    kind: HardwareControlKind::Camera(prop),
                    min,
                    max,
                    step: step.max(1),
                    default,
                    value: val,
                    auto: (flags & CameraControl_Flags_Auto.0) != 0,
                    supports_auto: (caps & CameraControl_Flags_Auto.0) != 0,
                    supports_manual: (caps & CameraControl_Flags_Manual.0) != 0 || caps == 0,
                    user_modified: false,
                });
            }
        }
    }

    controls
}

pub fn set_hardware_control(
    source: &IMFMediaSource,
    kind: HardwareControlKind,
    value: i32,
    auto: bool,
) -> windows::core::Result<()> {
    match kind {
        HardwareControlKind::ProcAmp(prop) => {
            let procamp: IAMVideoProcAmp = source.cast()?;
            let flags = if auto {
                VideoProcAmp_Flags_Auto.0
            } else {
                VideoProcAmp_Flags_Manual.0
            };
            unsafe { procamp.Set(proc_amp_id(prop), value, flags) }
        }
        HardwareControlKind::Camera(prop) => {
            let cam: IAMCameraControl = source.cast()?;
            let flags = if auto {
                CameraControl_Flags_Auto.0
            } else {
                CameraControl_Flags_Manual.0
            };
            unsafe { cam.Set(camera_ctrl_id(prop), value, flags) }
        }
    }
}
