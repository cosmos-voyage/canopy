use std::collections::HashSet;
use std::path::Path;
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{PROPERTYKEY, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc, PROPVARIANT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, IShellLinkW,
    SHCreateItemInKnownFolder, SHGetKnownFolderItem, ShellLink, KF_FLAG_DEFAULT,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SLGP_RAWPATH,
};

pub const APPS_FOLDER_PREFIX: &str = "shell:AppsFolder\\";

const PKEY_APPUSERMODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
    pid: 5,
};

const PKEY_LINK_TARGET_PARSING_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25),
    pid: 2,
};

pub struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    pub fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            // Best-effort: COM calls below will return errors if initialization actually failed.
        }
        Self { should_uninit }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn take_pwstr(pwstr: PWSTR) -> Option<String> {
    if pwstr.is_null() {
        return None;
    }
    let s = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const _));
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

unsafe fn propvariant_to_string(pv: &mut PROPVARIANT) -> Option<String> {
    let res = PropVariantToStringAlloc(pv);
    let _ = PropVariantClear(pv);
    match res {
        Ok(pwstr) => take_pwstr(pwstr),
        Err(_) => None,
    }
}

pub fn is_apps_folder_path(path: &str) -> bool {
    let trimmed = path.trim();
    trimmed.len() > APPS_FOLDER_PREFIX.len()
        && trimmed[..APPS_FOLDER_PREFIX.len()].eq_ignore_ascii_case(APPS_FOLDER_PREFIX)
}

pub fn extract_aumid(path: &str) -> Option<&str> {
    let trimmed = path.trim();
    if is_apps_folder_path(trimmed) {
        let rest = trimmed[APPS_FOLDER_PREFIX.len()..].trim();
        if !rest.is_empty() {
            return Some(rest);
        }
    }
    None
}

pub fn apps_folder_path(aumid: &str) -> String {
    format!("{APPS_FOLDER_PREFIX}{}", aumid.trim())
}

pub fn canonical_norm_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if Path::new(trimmed).exists() {
        if let Ok(canon) = std::fs::canonicalize(trimmed) {
            let s = canon.to_string_lossy().into_owned();
            if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{unc}")
            } else if let Some(plain) = s.strip_prefix(r"\\?\") {
                plain.to_string()
            } else {
                s
            }
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };

    let mut normalized = candidate.replace('/', "\\");
    while normalized.ends_with('\\') {
        let bytes = normalized.as_bytes();
        // Preserve drive root like "C:\"
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\' {
            break;
        }
        normalized.pop();
    }
    normalized.to_lowercase()
}

pub fn normalize_args(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn resolve_lnk(path: &str) -> Option<(Option<String>, String, Option<String>)> {
    let _com = ComGuard::init();
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let path_w = wide(path);
        pf.Load(PCWSTR(path_w.as_ptr()), STGM_READ).ok()?;

        let mut target_buf = vec![0u16; 1024];
        let _ = link.GetPath(&mut target_buf, std::ptr::null_mut(), 0);
        let mut target = utf16_z_to_string(&target_buf).trim().to_string();
        if target.is_empty() {
            target_buf.fill(0);
            let _ = link.GetPath(&mut target_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32);
            target = utf16_z_to_string(&target_buf).trim().to_string();
        }

        let mut arg_buf = vec![0u16; 2048];
        let _ = link.GetArguments(&mut arg_buf);
        let args = normalize_args(&utf16_z_to_string(&arg_buf));

        let aumid = if target.is_empty() {
            link.cast::<IPropertyStore>().ok().and_then(|store| {
                store
                    .GetValue(&PKEY_APPUSERMODEL_ID)
                    .ok()
                    .and_then(|mut pv| propvariant_to_string(&mut pv))
            })
        } else {
            None
        };

        let target_opt = if target.is_empty() { None } else { Some(target) };
        Some((target_opt, args, aumid))
    }
}

pub fn resolve_url_file(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("url") {
                let url = v.trim().trim_end_matches('/').to_lowercase();
                if !url.is_empty() {
                    return Some(url);
                }
            }
        }
    }
    None
}

pub fn item_identity_key(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(aumid) = extract_aumid(trimmed) {
        return format!("aumid:{}", aumid.to_lowercase());
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "lnk" => {
            if let Some((target_opt, args, aumid_opt)) = resolve_lnk(trimmed) {
                if let Some(tp) = target_opt.filter(|s| !s.trim().is_empty()) {
                    return format!("target:{}|args:{}", canonical_norm_path(&tp), args);
                }
                if let Some(aid) = aumid_opt.filter(|s| !s.trim().is_empty()) {
                    return format!("aumid:{}", aid.to_lowercase());
                }
            }
            format!("file:{}", canonical_norm_path(trimmed))
        }
        "url" => {
            if let Some(u) = resolve_url_file(trimmed) {
                format!("url:{u}")
            } else {
                format!("file:{}", canonical_norm_path(trimmed))
            }
        }
        _ => format!("target:{}|args:", canonical_norm_path(trimmed)),
    }
}

#[derive(Debug, Clone)]
pub struct AppsFolderEntry {
    pub name: String,
    pub aumid: String,
    pub target_path: Option<String>,
    pub is_packaged: bool,
}

pub fn enumerate_apps_folder() -> Vec<AppsFolderEntry> {
    let _com = ComGuard::init();
    let mut out = Vec::new();
    unsafe {
        let Ok(folder): windows::core::Result<IShellItem> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return out;
        };
        let Ok(enum_items): windows::core::Result<IEnumShellItems> =
            folder.BindToHandler(None, &BHID_EnumItems)
        else {
            return out;
        };

        let mut items = [None];
        loop {
            let mut fetched = 0u32;
            let hr = enum_items.Next(&mut items, Some(&mut fetched));
            if hr.is_err() || fetched == 0 {
                break;
            }
            if let Some(item) = items[0].take() {
                let name = item
                    .GetDisplayName(SIGDN_NORMALDISPLAY)
                    .ok()
                    .and_then(|pw| take_pwstr(pw));

                let mut aumid: Option<String> = None;
                let mut target_path: Option<String> = None;
                if let Ok(item2) = item.cast::<IShellItem2>() {
                    if let Ok(pw) = item2.GetString(&PKEY_APPUSERMODEL_ID) {
                        aumid = take_pwstr(pw);
                    }
                    if let Ok(pw) = item2.GetString(&PKEY_LINK_TARGET_PARSING_PATH) {
                        target_path = take_pwstr(pw);
                    }
                }
                if aumid.is_none() {
                    aumid = item
                        .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                        .ok()
                        .and_then(|pw| take_pwstr(pw));
                }

                if let (Some(name), Some(aumid)) = (name, aumid) {
                    if !name.is_empty() && !aumid.is_empty() {
                        let is_packaged = aumid.contains('!');
                        out.push(AppsFolderEntry {
                            name,
                            aumid,
                            target_path,
                            is_packaged,
                        });
                    }
                }
            }
        }
    }
    out
}

pub fn active_apps_folder_aumids() -> HashSet<String> {
    enumerate_apps_folder()
        .into_iter()
        .map(|e| e.aumid.to_lowercase())
        .collect()
}

pub fn item_path_exists(path: &str) -> bool {
    if let Some(aumid) = extract_aumid(path) {
        let _com = ComGuard::init();
        let aumid_w = wide(aumid);
        unsafe {
            let item: windows::core::Result<IShellItem> = SHCreateItemInKnownFolder(
                &FOLDERID_AppsFolder,
                KF_FLAG_DEFAULT,
                PCWSTR(aumid_w.as_ptr()),
            );
            item.is_ok()
        }
    } else {
        Path::new(path).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires interactive Windows shell:AppsFolder with Store apps installed"]
    fn live_apps_folder_enumeration_and_icon_extraction() {
        let entries = enumerate_apps_folder();
        let packaged: Vec<_> = entries.iter().filter(|e| e.is_packaged).collect();
        println!(
            "Total AppsFolder entries: {}, packaged: {}",
            entries.len(),
            packaged.len()
        );
        for e in packaged.iter().take(10) {
            println!("  - {} => {}", e.name, e.aumid);
        }
        assert!(!packaged.is_empty(), "expected at least one packaged Store app");
        let first_path = apps_folder_path(&packaged[0].aumid);
        assert!(item_path_exists(&first_path));
        let icon = crate::icons::extract_icon_bgra(&first_path, 64);
        assert!(icon.is_some(), "expected icon for {}", first_path);
        let (px, w, h) = icon.unwrap();
        println!("Extracted icon for {}: {}x{}, {} bytes", packaged[0].name, w, h, px.len());
    }
}
