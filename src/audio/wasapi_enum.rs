use crate::audio::AudioDeviceInfo;
use crate::win_com::ComMtaGuard;
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_FriendlyName,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};
use windows::core::{BSTR, PWSTR};

fn propkey_from_devpropkey(k: &windows::Win32::Devices::Properties::DEVPROPKEY) -> PROPERTYKEY {
    PROPERTYKEY {
        fmtid: k.fmtid,
        pid: k.pid,
    }
}

unsafe fn read_prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let pv = unsafe { store.GetValue(key).ok()? };
    let s = BSTR::try_from(&pv).ok()?.to_string();
    if s.is_empty() { None } else { Some(s) }
}

unsafe fn read_prop_guid(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let pv = unsafe { store.GetValue(key).ok()? };
    let s = BSTR::try_from(&pv).ok()?.to_string();
    if s.is_empty() { None } else { Some(s) }
}

unsafe fn get_device_id(dev: &IMMDevice) -> Option<String> {
    let id_pwstr: PWSTR = unsafe { dev.GetId().ok()? };
    let s = unsafe { id_pwstr.to_string().ok() };
    unsafe {
        CoTaskMemFree(Some(id_pwstr.0.cast()));
    }
    s
}

fn query_mix_format(dev: &IMMDevice) -> (u32, u16) {
    let Ok(client) = (unsafe { dev.Activate::<IAudioClient>(CLSCTX_ALL, None) }) else {
        return (48000, 2);
    };
    let Ok(fmt_ptr) = (unsafe { client.GetMixFormat() }) else {
        return (48000, 2);
    };
    let (sr, ch) = if !fmt_ptr.is_null() {
        let wfx: &WAVEFORMATEX = unsafe { &*fmt_ptr };
        (wfx.nSamplesPerSec, wfx.nChannels)
    } else {
        (48000, 2)
    };
    unsafe {
        CoTaskMemFree(Some(fmt_ptr.cast()));
    }
    (sr, ch)
}

fn enumerate_endpoints(flow: EDataFlow) -> Vec<AudioDeviceInfo> {
    let Ok(_com) = ComMtaGuard::init() else {
        return Vec::new();
    };

    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return Vec::new();
    };

    let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
        .ok()
        .and_then(|d| unsafe { get_device_id(&d) });

    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) })
    else {
        return Vec::new();
    };

    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let mut devices = Vec::with_capacity(count as usize);

    let pk_name = propkey_from_devpropkey(&DEVPKEY_Device_FriendlyName);
    let pk_container = propkey_from_devpropkey(&DEVPKEY_Device_ContainerId);

    for i in 0..count {
        let Ok(dev) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let Some(id) = (unsafe { get_device_id(&dev) }) else {
            continue;
        };
        let mut name = format!("Audio Device {}", i + 1);
        let mut container_id = None;
        if let Ok(store) = unsafe { dev.OpenPropertyStore(STGM_READ) } {
            if let Some(n) = unsafe { read_prop_string(&store, &pk_name) } {
                name = n;
            }
            container_id = unsafe { read_prop_guid(&store, &pk_container) };
        }
        let (sample_rate, channels) = query_mix_format(&dev);
        let is_default = default_id.as_deref() == Some(id.as_str());

        devices.push(AudioDeviceInfo {
            id,
            name,
            container_id,
            is_default,
            is_mock: false,
            sample_rate,
            channels,
        });
    }

    devices
}

pub fn enumerate_capture_devices() -> Vec<AudioDeviceInfo> {
    enumerate_endpoints(eCapture)
}

pub fn enumerate_render_devices() -> Vec<AudioDeviceInfo> {
    enumerate_endpoints(eRender)
}
