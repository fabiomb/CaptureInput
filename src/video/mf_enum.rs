use crate::video::{VideoDeviceInfo, VideoMode};
use crate::win_com::{MfSessionGuard, format_guid};
use std::collections::HashSet;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_PropertyW, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID, DEVPROPTYPE,
};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFPresentationDescriptor,
    IMFStreamDescriptor, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_SUBTYPE, MFCreateAttributes, MFEnumDeviceSources,
    MFVideoFormat_ARGB32, MFVideoFormat_I420, MFVideoFormat_IYUV, MFVideoFormat_MJPG,
    MFVideoFormat_NV12, MFVideoFormat_RGB24, MFVideoFormat_RGB32, MFVideoFormat_UYVY,
    MFVideoFormat_YUY2, MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, HSTRING, PWSTR};

pub fn unpack_u64_pair(packed: u64) -> (u32, u32) {
    let hi = (packed >> 32) as u32;
    let lo = (packed & 0xFFFF_FFFF) as u32;
    (hi, lo)
}

pub fn pack_u64_pair(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

pub fn subtype_guid_to_name(guid: &GUID) -> String {
    if *guid == MFVideoFormat_NV12 {
        "NV12".into()
    } else if *guid == MFVideoFormat_YUY2 {
        "YUY2".into()
    } else if *guid == MFVideoFormat_MJPG {
        "MJPG".into()
    } else if *guid == MFVideoFormat_RGB24 {
        "RGB24".into()
    } else if *guid == MFVideoFormat_RGB32 {
        "RGB32".into()
    } else if *guid == MFVideoFormat_ARGB32 {
        "ARGB32".into()
    } else if *guid == MFVideoFormat_UYVY {
        "UYVY".into()
    } else if *guid == MFVideoFormat_I420 {
        "I420".into()
    } else if *guid == MFVideoFormat_IYUV {
        "IYUV".into()
    } else {
        // Check FourCC pattern: XXXXXXXX-0000-0010-8000-00AA00389B71
        let bytes = guid.data1.to_le_bytes();
        if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
            String::from_utf8_lossy(&bytes).trim().to_string()
        } else {
            format_guid(guid)
        }
    }
}

pub fn read_container_id_from_symbolic_link(symbolic_link: &str) -> Option<String> {
    if symbolic_link.is_empty() {
        return None;
    }
    let wide = HSTRING::from(symbolic_link);
    let mut prop_type = DEVPROPTYPE::default();
    let mut guid = GUID::zeroed();
    let mut buf_size = std::mem::size_of::<GUID>() as u32;
    let cr = unsafe {
        CM_Get_Device_Interface_PropertyW(
            &wide,
            &DEVPKEY_Device_ContainerId,
            &mut prop_type,
            Some((&mut guid as *mut GUID).cast::<u8>()),
            &mut buf_size,
            0,
        )
    };
    if cr == CR_SUCCESS && prop_type == DEVPROP_TYPE_GUID && guid != GUID::zeroed() {
        Some(format_guid(&guid))
    } else {
        None
    }
}

unsafe fn get_allocated_string(attrs: &IMFAttributes, key: &GUID) -> Option<String> {
    let mut ptr = PWSTR::null();
    let mut len = 0u32;
    unsafe {
        if attrs.GetAllocatedString(key, &mut ptr, &mut len).is_ok() && !ptr.is_null() {
            let s = ptr.to_string().ok();
            CoTaskMemFree(Some(ptr.0.cast()));
            s
        } else {
            None
        }
    }
}

pub fn enumerate_video_devices() -> Vec<VideoDeviceInfo> {
    let Ok(_mf) = MfSessionGuard::startup() else {
        return Vec::new();
    };

    let mut result = Vec::new();
    let Ok(attrs) = (unsafe {
        let mut a: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut a, 1)
            .map(|()| a)
            .transpose()
            .unwrap_or_else(|| Err(windows::core::Error::empty()))
    }) else {
        return Vec::new();
    };

    if unsafe {
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
    }
    .is_err()
    {
        return Vec::new();
    }

    let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count: u32 = 0;
    if unsafe { MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count) }.is_err() {
        return Vec::new();
    }
    if devices_ptr.is_null() || count == 0 {
        return Vec::new();
    }

    let slice = unsafe { std::slice::from_raw_parts_mut(devices_ptr, count as usize) };
    for slot in slice.iter_mut() {
        let Some(activate) = slot.take() else {
            continue;
        };
        let Ok(activate_attrs): windows::core::Result<IMFAttributes> =
            windows::core::Interface::cast(&activate)
        else {
            continue;
        };
        let name =
            unsafe { get_allocated_string(&activate_attrs, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME) }
                .unwrap_or_else(|| "Unknown Video Device".into());
        let id = unsafe {
            get_allocated_string(
                &activate_attrs,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )
        }
        .unwrap_or_else(|| name.clone());

        let container_id = read_container_id_from_symbolic_link(&id);
        let modes = query_modes_from_activate(&activate);

        result.push(VideoDeviceInfo {
            id,
            name,
            container_id,
            is_mock: false,
            modes,
        });
    }

    unsafe {
        CoTaskMemFree(Some(devices_ptr.cast()));
    }
    result
}

fn query_modes_from_activate(activate: &IMFActivate) -> Vec<VideoMode> {
    let mut modes = Vec::new();
    let Ok(source) = (unsafe { activate.ActivateObject::<IMFMediaSource>() }) else {
        return modes;
    };

    let Ok(pd): windows::core::Result<IMFPresentationDescriptor> =
        (unsafe { source.CreatePresentationDescriptor() })
    else {
        unsafe {
            let _ = source.Shutdown();
        }
        return modes;
    };

    let mut seen = HashSet::new();
    let stream_count = unsafe { pd.GetStreamDescriptorCount() }.unwrap_or(0);
    for s_idx in 0..stream_count {
        let mut selected = windows::Win32::Foundation::BOOL::default();
        let mut sd_opt: Option<IMFStreamDescriptor> = None;
        if unsafe { pd.GetStreamDescriptorByIndex(s_idx, &mut selected, &mut sd_opt) }.is_err() {
            continue;
        }
        let Some(sd) = sd_opt else {
            continue;
        };
        let Ok(handler) = (unsafe { sd.GetMediaTypeHandler() }) else {
            continue;
        };
        let type_count = unsafe { handler.GetMediaTypeCount() }.unwrap_or(0);
        for t_idx in 0..type_count {
            let Ok(mt): windows::core::Result<IMFMediaType> =
                (unsafe { handler.GetMediaTypeByIndex(t_idx) })
            else {
                continue;
            };
            if let Some(mode) = parse_video_mode(&mt) {
                let key = (
                    mode.width,
                    mode.height,
                    mode.fps_num,
                    mode.fps_den,
                    mode.subtype.clone(),
                    mode.interlaced,
                );
                if seen.insert(key) {
                    modes.push(mode);
                }
            }
        }
        // Only inspect first video stream
        if !modes.is_empty() {
            break;
        }
    }

    unsafe {
        let _ = source.Shutdown();
        let _ = activate.ShutdownObject();
    }

    modes.sort_by(|a, b| {
        b.width
            .cmp(&a.width)
            .then_with(|| b.height.cmp(&a.height))
            .then_with(|| {
                b.fps()
                    .partial_cmp(&a.fps())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    modes
}

pub fn parse_video_mode(mt: &IMFMediaType) -> Option<VideoMode> {
    let packed_size = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;
    let (width, height) = unpack_u64_pair(packed_size);
    if width == 0 || height == 0 {
        return None;
    }

    let (fps_num, fps_den) = unsafe { mt.GetUINT64(&MF_MT_FRAME_RATE) }
        .map(unpack_u64_pair)
        .unwrap_or((30, 1));
    let subtype_guid = unsafe { mt.GetGUID(&MF_MT_SUBTYPE) }.ok()?;
    let subtype = subtype_guid_to_name(&subtype_guid);
    let interlace = unsafe { mt.GetUINT32(&MF_MT_INTERLACE_MODE) }
        .unwrap_or(MFVideoInterlace_Progressive.0 as u32);
    let interlaced = interlace != MFVideoInterlace_Progressive.0 as u32 && interlace != 0;

    Some(VideoMode {
        width,
        height,
        fps_num,
        fps_den: fps_den.max(1),
        subtype,
        interlaced,
    })
}

pub fn create_media_source_by_id(symbolic_link: &str) -> windows::core::Result<IMFMediaSource> {
    let attrs = unsafe {
        let mut a: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut a, 1)?;
        a.ok_or_else(windows::core::Error::empty)?
    };
    unsafe {
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
    }

    let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe { MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count)? };
    if devices_ptr.is_null() || count == 0 {
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_FAIL,
        ));
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(devices_ptr, count as usize) };
    let mut matched_activate: Option<IMFActivate> = None;
    for slot in slice.iter_mut() {
        let Some(act) = slot.take() else {
            continue;
        };
        if matched_activate.is_some() {
            continue;
        }
        let Ok(act_attrs) = windows::core::Interface::cast::<IMFAttributes>(&act) else {
            continue;
        };
        let dev_id = unsafe {
            get_allocated_string(
                &act_attrs,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )
            .or_else(|| get_allocated_string(&act_attrs, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME))
        };
        if dev_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(symbolic_link))
        {
            matched_activate = Some(act);
        }
    }
    unsafe {
        CoTaskMemFree(Some(devices_ptr.cast()));
    }
    match matched_activate {
        Some(act) => unsafe { act.ActivateObject::<IMFMediaSource>() },
        None => Err(windows::core::Error::from(
            windows::Win32::Foundation::E_NOTIMPL,
        )),
    }
}
