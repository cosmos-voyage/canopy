use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

pub const WM_APP_TRAY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 12;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Generates a crisp 32x32 procedural botanical seed/leaf icon in memory.
pub fn create_procedural_icon() -> HICON {
    let size = 32i32;
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    unsafe {
        let hdc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(color_bmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(hdc);
            return HICON::default();
        };
        let mask_bmp = windows::Win32::Graphics::Gdi::CreateBitmap(size, size, 1, 1, None);
        if mask_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteDC(hdc);
            return HICON::default();
        }

        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let idx = ((y * size + x) * 4) as usize;
                let nx = (x as f32 - 15.5) / 13.0;
                let ny = (y as f32 - 17.5) / 12.0;
                let dist = (nx * nx + ny * ny).sqrt();
                // Leaf bud at top-right
                let lx = (x as f32 - 19.0) / 7.0;
                let ly = (y as f32 - 7.5) / 4.5;
                let leaf_d = (lx + ly * 0.5).powi(2) + (ly - lx * 0.4).powi(2);

                if leaf_d < 0.78 {
                    // Tender mint-green sprout
                    px[idx] = 176;     // B
                    px[idx + 1] = 232; // G
                    px[idx + 2] = 132; // R
                    px[idx + 3] = 255; // A
                } else if dist < 0.88 {
                    // Gradient sakura-plum seed pod
                    let t = (dist / 0.88).clamp(0.0, 1.0);
                    px[idx] = (232.0 - t * 88.0) as u8;     // B
                    px[idx + 1] = (188.0 - t * 114.0) as u8; // G
                    px[idx + 2] = (255.0 - t * 72.0) as u8;  // R
                    px[idx + 3] = 255;
                } else {
                    px[idx] = 0;
                    px[idx + 1] = 0;
                    px[idx + 2] = 0;
                    px[idx + 3] = 0;
                }
            }
        }

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
        let _ = DeleteDC(hdc);
        hicon
    }
}

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let mut hicon = unsafe {
            let hinst: windows::Win32::Foundation::HINSTANCE =
                windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                    .unwrap_or_default()
                    .into();
            let cx = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
            )
            .max(16);
            let cy = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CYSMICON,
            )
            .max(16);
            windows::Win32::UI::WindowsAndMessaging::LoadImageW(
                Some(hinst),
                PCWSTR(1 as *const u16),
                windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
                cx,
                cy,
                windows::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default()
        };
        if hicon.is_invalid() {
            hicon = create_procedural_icon();
        }
        let mut tray = Self {
            hwnd,
            hicon,
            added: false,
        };
        tray.re_add();
        tray
    }

    pub fn re_add(&mut self) {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = self.hicon;
        let tip = "Canopy 穹枝 · 桌面树形收纳 (Alt+`)";
        let tip_u16: Vec<u16> = tip.encode_utf16().collect();
        let n = tip_u16.len().min(nid.szTip.len() - 1);
        nid.szTip[..n].copy_from_slice(&tip_u16[..n]);

        self.added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let mut nid = NOTIFYICONDATAW::default();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = 1;
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL_NAME: &str = "Canopy";

pub fn is_auto_start_enabled() -> bool {
    unsafe {
        let sub = wide(RUN_SUBKEY);
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey)
            .is_err()
        {
            return false;
        }
        let val = wide(RUN_VAL_NAME);
        let ok = RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_auto_start(enabled: bool) -> bool {
    unsafe {
        let sub = wide(RUN_SUBKEY);
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val = wide(RUN_VAL_NAME);
        let ok = if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.to_string_lossy());
                let w = wide(&cmd);
                let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
                RegSetValueExW(hkey, PCWSTR(val.as_ptr()), Some(0), REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            RegDeleteValueW(hkey, PCWSTR(val.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}
