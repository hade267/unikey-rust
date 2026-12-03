use crate::CLASS_ID;
use std::slice;
use windows::{
    Win32::{
        Foundation::{E_FAIL, HMODULE},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::GetModuleFileNameW,
            Registry::{
                HKEY, HKEY_CLASSES_ROOT, REG_SZ, RegCloseKey, RegCreateKeyW, RegDeleteTreeW,
                RegSetValueExW,
            },
        },
        UI::{Input::KeyboardAndMouse::HKL, TextServices::*},
    },
    core::{GUID, PCWSTR, Result},
};

pub const PROFILE_GUID: GUID = GUID::from_u128(0x2f7d41b3_6c9a_4a0d_9e22_74c08f5a31d9);
pub const LANGID_VIETNAMESE: u16 = 0x042a;
const DESCRIPTION: &str = "UniKey Rust (TSF)";

const CATEGORIES: &[GUID] = &[
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
    GUID_TFCAT_TIPCAP_COMLESS,
];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(crate) fn format_guid(guid: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7],
    )
}

fn module_path(module: HMODULE) -> Result<Vec<u16>> {
    let mut buffer = vec![0u16; 512];
    loop {
        let len = unsafe { GetModuleFileNameW(module, &mut buffer) } as usize;
        if len == 0 {
            return Err(E_FAIL.into());
        }
        if len < buffer.len() - 1 {
            buffer.truncate(len);
            buffer.push(0);
            return Ok(buffer);
        }
        if buffer.len() >= 32_768 {
            return Err(E_FAIL.into());
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn create_key(root: HKEY, subkey: &str) -> Result<RegKey> {
    let subkey = wide(subkey);
    let mut handle = HKEY::default();
    let status = unsafe { RegCreateKeyW(root, PCWSTR(subkey.as_ptr()), &mut handle) };
    status.ok()?;
    Ok(RegKey(handle))
}

fn set_sz(key: HKEY, name: Option<&str>, value: &[u16]) -> Result<()> {
    let name_wide = name.map(wide);
    let name_ptr = name_wide
        .as_ref()
        .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
    let bytes =
        unsafe { slice::from_raw_parts(value.as_ptr().cast::<u8>(), std::mem::size_of_val(value)) };
    let status = unsafe { RegSetValueExW(key, name_ptr, 0, REG_SZ, Some(bytes)) };
    status.ok()
}

pub(crate) fn register_server(module: HMODULE) -> Result<()> {
    let dll_path = module_path(module)?;
    let clsid_key = format!(r"CLSID\{}", format_guid(&CLASS_ID));
    let inproc_key = format!(r"{clsid_key}\InprocServer32");

    let root = create_key(HKEY_CLASSES_ROOT, &clsid_key)?;
    set_sz(root.0, None, &wide(DESCRIPTION))?;

    let inproc = create_key(HKEY_CLASSES_ROOT, &inproc_key)?;
    set_sz(inproc.0, None, &dll_path)?;
    set_sz(inproc.0, Some("ThreadingModel"), &wide("Apartment"))?;

    let profiles: ITfInputProcessorProfileMgr =
        unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)? };
    let desc: Vec<u16> = DESCRIPTION.encode_utf16().collect();
    let icon = &dll_path[..dll_path.len() - 1];
    unsafe {
        profiles.RegisterProfile(
            &CLASS_ID,
            LANGID_VIETNAMESE,
            &PROFILE_GUID,
            &desc,
            icon,
            0,
            HKL::default(),
            0,
            true,
            0,
        )?;
    }

    let categories: ITfCategoryMgr =
        unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)? };
    for category in CATEGORIES {
        unsafe {
            categories.RegisterCategory(&CLASS_ID, category, &CLASS_ID)?;
        }
    }
    Ok(())
}

pub(crate) fn unregister_server() -> Result<()> {
    if let Ok(categories) = unsafe {
        CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
    } {
        for category in CATEGORIES {
            let _ = unsafe { categories.UnregisterCategory(&CLASS_ID, category, &CLASS_ID) };
        }
    }
    if let Ok(profiles) = unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
    } {
        let _ =
            unsafe { profiles.UnregisterProfile(&CLASS_ID, LANGID_VIETNAMESE, &PROFILE_GUID, 0) };
    }
    let clsid_key = wide(&format!(r"CLSID\{}", format_guid(&CLASS_ID)));
    let _ = unsafe { RegDeleteTreeW(HKEY_CLASSES_ROOT, PCWSTR(clsid_key.as_ptr())) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_formatting_matches_windows_registry_syntax() {
        assert_eq!(
            format_guid(&CLASS_ID),
            "{8AD629ED-2E8B-4FEF-897A-06CBC77EEFC7}"
        );
        assert_eq!(
            format_guid(&PROFILE_GUID),
            "{2F7D41B3-6C9A-4A0D-9E22-74C08F5A31D9}"
        );
    }
}
