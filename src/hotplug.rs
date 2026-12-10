use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL,
    CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
    CM_Register_Notification, CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
};

struct CallbackContext {
    dirty: Arc<AtomicBool>,
}

unsafe extern "system" fn notify_callback(
    _hnotify: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    _event_data: *const CM_NOTIFY_EVENT_DATA,
    _event_data_size: u32,
) -> u32 {
    if !context.is_null()
        && (action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL
            || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL)
    {
        let ctx = unsafe { &*(context as *const CallbackContext) };
        ctx.dirty.store(true, Ordering::Release);
    }
    0 // ERROR_SUCCESS
}

pub struct UsbHotplugWatcher {
    handle: HCMNOTIFICATION,
    _ctx: Box<CallbackContext>,
    pub dirty: Arc<AtomicBool>,
}

// HCMNOTIFICATION is an opaque OS handle safe to drop from the owner thread
unsafe impl Send for UsbHotplugWatcher {}
unsafe impl Sync for UsbHotplugWatcher {}

impl UsbHotplugWatcher {
    pub fn start() -> Option<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let mut ctx = Box::new(CallbackContext {
            dirty: Arc::clone(&dirty),
        });

        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            Reserved: 0,
            ..Default::default()
        };

        let mut handle = HCMNOTIFICATION::default();
        let cr = unsafe {
            CM_Register_Notification(
                &filter,
                Some((&mut *ctx as *mut CallbackContext).cast::<c_void>()),
                Some(notify_callback),
                &mut handle,
            )
        };

        if cr == CR_SUCCESS {
            Some(Self {
                handle,
                _ctx: ctx,
                dirty,
            })
        } else {
            None
        }
    }
}

impl Drop for UsbHotplugWatcher {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CM_Unregister_Notification(self.handle);
            }
        }
    }
}
