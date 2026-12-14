//! Output routing only for the plugin's own WASAPI client.
use crate::sdk::CValuesPush;
use crate::util::to_wide;
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
    StructuredStorage::PropVariantToString,
};
use windows::core::PCWSTR;

static OUTPUTS: Mutex<Outputs> = Mutex::new(Outputs { selected: String::new(), devices: Vec::new() });
static MONITOR: OnceLock<std::thread::Thread> = OnceLock::new();
pub static REVISION: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Outputs {
    selected: String,
    devices: Vec<(String, Option<String>)>,
}

impl Outputs {
    // Keep indices stable. The host calls values() again to validate the index before set().
    fn refresh(&mut self, devices: Vec<(String, String)>) {
        for (_, name) in &mut self.devices {
            *name = None;
        }
        for (id, label) in devices {
            if let Some((_, name)) = self.devices.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&id)) {
                *name = Some(label);
            } else {
                self.devices.push((id, Some(label)));
            }
        }
        if !self.selected.is_empty() && self.index() == 0 {
            self.devices.push((self.selected.clone(), None));
        }
    }

    fn index(&self) -> usize {
        self.devices.iter().position(|(k, _)| k.eq_ignore_ascii_case(&self.selected)).map_or(0, |i| i + 1)
    }

    fn select(&mut self, index: usize) -> bool {
        let id = match index.checked_sub(1) {
            None => String::new(),
            Some(i) => match self.devices.get(i) {
                Some((id, _)) => id.clone(),
                _ => return false,
            },
        };
        if id == self.selected {
            return false;
        }
        self.selected = id;
        true
    }

    fn labels(&self) -> Vec<String> {
        let mut labels = vec!["System default".to_string()];
        for (i, (_, label)) in self.devices.iter().enumerate() {
            let name = label.as_deref().unwrap_or("Offline");
            let repeated = self.devices.iter().filter(|(_, s)| s == label).count() > 1;
            labels.push(if repeated { format!("{name} ({})", i + 1) } else { name.to_string() });
        }
        labels
    }
}

fn outputs() -> std::sync::MutexGuard<'static, Outputs> {
    OUTPUTS.lock().unwrap_or_else(|e| e.into_inner())
}

pub extern "C" fn values(ctx: *mut c_void, push: CValuesPush) {
    let labels = outputs().labels();
    for label in labels {
        push(ctx, label.as_ptr(), label.len());
    }
}

pub extern "C" fn get() -> usize {
    outputs().index()
}

pub extern "C" fn set(index: usize) {
    if outputs().select(index) {
        REVISION.fetch_add(1, Ordering::Release);
        if let Some(thread) = MONITOR.get() {
            thread.unpark();
        }
    }
}

fn identifier(dev: &IMMDevice) -> windows_core::Result<String> {
    unsafe {
        let raw = dev.GetId()?;
        let id = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(id?)
    }
}

fn label(dev: &IMMDevice) -> windows_core::Result<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let mut text = [0u16; 512];
        PropVariantToString(&value, &mut text)?;
        Ok(String::from_utf16_lossy(
            &text[..text.iter().position(|ch| *ch == 0).unwrap_or(text.len())],
        ))
    }
}

fn catalog(en: &IMMDeviceEnumerator) -> windows_core::Result<Vec<(String, String)>> {
    let mut list = Vec::new();
    unsafe {
        let endpoints = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..endpoints.GetCount()? {
            let Ok(dev) = endpoints.Item(i) else { continue };
            let Ok(id) = identifier(&dev) else { continue };
            let name = label(&dev).unwrap_or_else(|_| format!("Audio {}", i + 1));
            list.push((id, name));
        }
    }
    list.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    Ok(list)
}

pub fn resolve(en: &IMMDeviceEnumerator) -> Result<IMMDevice, String> {
    let id = outputs().selected.clone();
    unsafe {
        if id.is_empty() {
            return en.GetDefaultAudioEndpoint(eRender, eConsole).map_err(|e| e.to_string());
        }
        // Never fall through to another device when a pinned headset or speaker disconnects.
        let device = en.GetDevice(PCWSTR(to_wide(&id).as_ptr())).map_err(|e| e.to_string())?;
        if !device.GetState().is_ok_and(|state| state == DEVICE_STATE_ACTIVE) {
            return Err("Selected radio output is offline".into());
        }
        Ok(device)
    }
}

fn save(path: &Path, id: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, id)?;
    std::fs::rename(tmp, path)
}

pub fn install(dir: &Path) {
    let path = dir.join("radio-output.txt");
    let mut saved = std::fs::read_to_string(&path).unwrap_or_default().trim().to_string();
    outputs().selected = saved.clone();
    outputs().refresh(Vec::new());
    // Property store queries and preference writes can stall. Keep both off the render and UI threads.
    let result = std::thread::Builder::new().name("custom-radio-outputs".into()).spawn(move || {
        let _ = MONITOR.set(std::thread::current());
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let mut default_id = None;
        loop {
            let selected = outputs().selected.clone();
            if selected != saved {
                match save(&path, &selected) {
                    Ok(()) => saved = selected,
                    Err(e) => tracing::warn!("custom-radio: could not save output: {e}"),
                }
            }
            let en = unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) };
            if let Ok(en) = en {
                if let Ok(devices) = catalog(&en) {
                    outputs().refresh(devices);
                }
                let next = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
                    .and_then(|dev| identifier(&dev)).ok();
                if default_id.is_some() && next != default_id && outputs().selected.is_empty() {
                    REVISION.fetch_add(1, Ordering::Release);
                }
                default_id = next;
            }
            std::thread::park_timeout(Duration::from_secs(3));
        }
    });
    if let Err(e) = result {
        tracing::warn!("custom-radio: output monitor unavailable: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_survives_reordering_and_disconnect() {
        let mut list = Outputs::default();
        list.refresh(vec![("a".into(), "USB".into()), ("b".into(), "USB".into())]);
        assert_ne!(list.labels()[1], list.labels()[2]);
        assert!(list.select(2));
        list.refresh(vec![("b".into(), "Headphones".into()), ("c".into(), "Speakers".into())]);
        assert_eq!(list.index(), 2);
        assert_eq!(list.labels()[2], "Headphones");
        assert!(list.select(1));
        assert!(list.select(2));
        assert!(!list.select(99));
        list.refresh(Vec::new());
        assert_eq!(list.index(), 2);
        assert_eq!(list.selected, "b");
        assert!(list.select(0));
        assert!(list.selected.is_empty());
    }

    #[test]
    fn offline_selection_reconnects_in_the_same_slot() {
        let mut list = Outputs { selected: "id".into(), ..Outputs::default() };
        list.refresh(Vec::new());
        assert_eq!(list.labels()[list.index()], "Offline");
        list.refresh(vec![("ID".into(), "Speakers".into())]);
        assert_eq!(list.index(), 1);
        assert_eq!(list.labels().len(), 2);
    }
}
