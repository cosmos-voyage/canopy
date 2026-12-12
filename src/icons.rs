use std::collections::HashSet;
use std::sync::mpsc::{self, Sender};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHCreateItemInKnownFolder, SHGetFileInfoW, SHGetImageList, KF_FLAG_DEFAULT, SHFILEINFOW,
    SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, PostMessageW, DI_MASK, DI_NORMAL, HICON,
};

pub const WM_APP_ICON_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;

pub struct DecodedIcon {
    pub path: String,
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub struct IconLoader {
    tx: Sender<Vec<String>>,
    rx: mpsc::Receiver<DecodedIcon>,
    requested: HashSet<String>,
}

impl IconLoader {
    pub fn spawn(hwnd: HWND) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<Vec<String>>();
        let (res_tx, res_rx) = mpsc::channel::<DecodedIcon>();
        let hwnd_raw = hwnd.0 as usize;

        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            while let Ok(paths) = req_rx.recv() {
                let mut any_sent = false;
                for p in paths {
                    if let Some((bgra, w, h)) = extract_icon_bgra(&p, 64) {
                        if res_tx
                            .send(DecodedIcon {
                                path: p,
                                bgra,
                                width: w,
                                height: h,
                            })
                            .is_ok()
                        {
                            any_sent = true;
                        }
                    }
                }
                if any_sent {
                    let target = HWND(hwnd_raw as *mut _);
                    let _ = PostMessageW(Some(target), WM_APP_ICON_READY, WPARAM(0), LPARAM(0));
                }
            }
            CoUninitialize();
        });

        Self {
            tx: req_tx,
            rx: res_rx,
            requested: HashSet::new(),
        }
    }

    pub fn request_missing<'a, I: IntoIterator<Item = &'a str>>(&mut self, paths: I) {
        let mut batch = Vec::new();
        for p in paths {
            if !p.is_empty() && !self.requested.contains(p) {
                self.requested.insert(p.to_string());
                batch.push(p.to_string());
            }
        }
        if !batch.is_empty() {
            let _ = self.tx.send(batch);
        }
    }

    pub fn drain_ready(&self) -> Vec<DecodedIcon> {
        let mut out = Vec::new();
        while let Ok(item) = self.rx.try_recv() {
            out.push(item);
        }
        out
    }
}

pub fn extract_icon_bgra(path: &str, size: i32) -> Option<(Vec<u8>, u32, u32)> {
    if let Some(aumid) = crate::shortcut::extract_aumid(path) {
        return extract_apps_folder_icon_bgra(aumid, size);
    }
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut shfi = SHFILEINFOW::default();
    let got = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if got == 0 {
        return None;
    }

    let fallback_hicon: HICON = shfi.hIcon;
    let mut best_px: Option<Vec<u8>> = None;

    for list_id in [SHIL_JUMBO as i32, SHIL_EXTRALARGE as i32] {
        if let Ok(list) = unsafe { SHGetImageList::<IImageList>(list_id) } {
            if let Ok(h) = unsafe { list.GetIcon(shfi.iIcon, ILD_TRANSPARENT.0) } {
                if !h.is_invalid() {
                    let px = unsafe { render_hicon_to_premultiplied_bgra(h, size) };
                    unsafe {
                        let _ = DestroyIcon(h);
                    }
                    if let Some(bytes) = px {
                        if !is_top_left_tiny_artifact(&bytes, size) {
                            if !fallback_hicon.is_invalid() {
                                unsafe {
                                    let _ = DestroyIcon(fallback_hicon);
                                }
                            }
                            return Some((bytes, size as u32, size as u32));
                        }
                        if best_px.is_none() {
                            best_px = Some(bytes);
                        }
                    }
                }
            }
        }
    }

    if !fallback_hicon.is_invalid() {
        let px = unsafe { render_hicon_to_premultiplied_bgra(fallback_hicon, size) };
        unsafe {
            let _ = DestroyIcon(fallback_hicon);
        }
        if let Some(bytes) = px {
            if !is_empty_icon(&bytes) {
                return Some((bytes, size as u32, size as u32));
            }
        }
    }

    best_px.map(|px| (px, size as u32, size as u32))
}

fn extract_apps_folder_icon_bgra(aumid: &str, size: i32) -> Option<(Vec<u8>, u32, u32)> {
    let _com = crate::shortcut::ComGuard::init();
    let aumid_w: Vec<u16> = aumid.encode_utf16().chain(std::iter::once(0)).collect();
    let full_w: Vec<u16> = crate::shortcut::apps_folder_path(aumid)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemInKnownFolder(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            PCWSTR(aumid_w.as_ptr()),
        )
        .or_else(|_| SHCreateItemFromParsingName(PCWSTR(full_w.as_ptr()), None))
        .ok()?;

        let sz = SIZE { cx: size, cy: size };
        let hbmp = factory
            .GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_BIGGERSIZEOK))
            .ok()?;

        let mut bmp_info = BITMAP::default();
        let got_obj = GetObjectW(
            hbmp.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp_info as *mut _ as *mut _),
        );
        if got_obj == 0 || bmp_info.bmWidth <= 0 || bmp_info.bmHeight <= 0 {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let bw = bmp_info.bmWidth;
        let bh = bmp_info.bmHeight;

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = bw;
        bmi.bmiHeader.biHeight = -bh;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let mut px = vec![0u8; (bw * bh * 4) as usize];
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let _ = DeleteObject(hbmp.into());
            return None;
        }
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            bh as u32,
            Some(px.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        let _ = DeleteObject(hbmp.into());
        if lines == 0 {
            return None;
        }

        let has_alpha = px.chunks_exact(4).any(|c| c[3] != 0);
        if !has_alpha {
            for c in px.chunks_exact_mut(4) {
                c[3] = 255;
            }
        } else {
            let needs_premul = px
                .chunks_exact(4)
                .any(|c| c[0] > c[3] || c[1] > c[3] || c[2] > c[3]);
            if needs_premul {
                for c in px.chunks_exact_mut(4) {
                    let a = c[3] as u16;
                    c[0] = ((c[0] as u16 * a + 127) / 255) as u8;
                    c[1] = ((c[1] as u16 * a + 127) / 255) as u8;
                    c[2] = ((c[2] as u16 * a + 127) / 255) as u8;
                }
            }
        }

        Some((px, bw as u32, bh as u32))
    }
}

fn is_empty_icon(px: &[u8]) -> bool {
    !px.chunks_exact(4).any(|c| c[3] > 12)
}

/// Detects the Windows SHIL_JUMBO artifact where legacy 32px icons are drawn in
/// the top-left corner of a 256px canvas instead of filling it.
fn is_top_left_tiny_artifact(px: &[u8], size: i32) -> bool {
    let mut min_x = size;
    let mut max_x = -1;
    let mut min_y = size;
    let mut max_y = -1;

    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            if px[idx + 3] > 12 {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }

    if max_x < min_x {
        return true;
    }
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    bw < (size * 45 / 100)
        && bh < (size * 45 / 100)
        && max_x < (size * 55 / 100)
        && max_y < (size * 55 / 100)
}

unsafe fn render_hicon_to_premultiplied_bgra(hicon: HICON, size: i32) -> Option<Vec<u8>> {
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let hdc = CreateCompatibleDC(None);
    if hdc.is_invalid() {
        return None;
    }

    let mut bits = std::ptr::null_mut();
    let Ok(hbmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(hdc);
        return None;
    };

    let n = (size * size * 4) as usize;
    std::ptr::write_bytes(bits, 0, n);
    let old = SelectObject(hdc, hbmp.into());
    let _ = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_NORMAL);
    let mut px = std::slice::from_raw_parts(bits as *const u8, n).to_vec();

    let has_alpha = px.chunks_exact(4).any(|c| c[3] != 0);
    if has_alpha {
        // Check if pixels are straight-alpha (RGB > A); if so, premultiply for Direct2D.
        let needs_premul = px
            .chunks_exact(4)
            .any(|c| c[0] > c[3] || c[1] > c[3] || c[2] > c[3]);
        if needs_premul {
            for c in px.chunks_exact_mut(4) {
                let a = c[3] as u16;
                c[0] = ((c[0] as u16 * a + 127) / 255) as u8;
                c[1] = ((c[1] as u16 * a + 127) / 255) as u8;
                c[2] = ((c[2] as u16 * a + 127) / 255) as u8;
            }
        }
    } else {
        // Legacy icon without alpha channel: read its mask to recover opaque pixels.
        std::ptr::write_bytes(bits, 0, n);
        let _ = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_MASK);
        let mask = std::slice::from_raw_parts(bits as *const u8, n);
        for (c, m) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
            let is_transparent = m[0] > 128 && m[1] > 128 && m[2] > 128;
            if !is_transparent {
                c[3] = 255;
            } else {
                c[0] = 0;
                c[1] = 0;
                c[2] = 0;
                c[3] = 0;
            }
        }
    }

    SelectObject(hdc, old);
    let _ = DeleteObject(hbmp.into());
    let _ = DeleteDC(hdc);
    Some(px)
}
