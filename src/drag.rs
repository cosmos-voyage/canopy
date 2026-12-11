use std::sync::mpsc::Sender;
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, POINTL, WPARAM};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, ReleaseStgMedium, CF_HDROP, DROPEFFECT, DROPEFFECT_LINK,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{implement, Ref, Result};

pub const WM_APP_DRAG: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 11;

pub enum DragEvent {
    Move { screen_x: i32, screen_y: i32 },
    Leave,
    Drop {
        paths: Vec<String>,
        screen_x: i32,
        screen_y: i32,
    },
}

#[implement(IDropTarget)]
pub struct CanopyDropTarget {
    hwnd_raw: usize,
    tx: Sender<DragEvent>,
    has_files: Mutex<bool>,
}

impl CanopyDropTarget {
    pub fn new(hwnd: HWND, tx: Sender<DragEvent>) -> Self {
        Self {
            hwnd_raw: hwnd.0 as usize,
            tx,
            has_files: Mutex::new(false),
        }
    }

    fn post(&self, ev: DragEvent) {
        if self.tx.send(ev).is_ok() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as *mut _)),
                    WM_APP_DRAG,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn extract_paths(data_obj: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    let fmt = hdrop_format();
    let Ok(mut medium): Result<STGMEDIUM> = data_obj.GetData(&fmt) else {
        return out;
    };
    let hglobal = medium.u.hGlobal;
    let ptr = GlobalLock(hglobal);
    if !ptr.is_null() {
        let hdrop = HDROP(ptr);
        let count = DragQueryFileW(hdrop, u32::MAX, None);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len > 0 {
                let mut buf = vec![0u16; (len + 1) as usize];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                if got > 0 {
                    out.push(String::from_utf16_lossy(&buf[..got as usize]));
                }
            }
        }
        let _ = GlobalUnlock(hglobal);
    }
    ReleaseStgMedium(&mut medium);
    out
}

impl IDropTarget_Impl for CanopyDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = if let Some(obj) = pdataobj.as_ref() {
            let fmt = hdrop_format();
            unsafe { obj.QueryGetData(&fmt).is_ok() }
        } else {
            false
        };
        if let Ok(mut guard) = self.has_files.lock() {
            *guard = ok;
        }
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if ok { DROPEFFECT_LINK } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.post(DragEvent::Move {
                screen_x: pt.x,
                screen_y: pt.y,
            });
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = self.has_files.lock().map(|g| *g).unwrap_or(false);
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if ok { DROPEFFECT_LINK } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.post(DragEvent::Move {
                screen_x: pt.x,
                screen_y: pt.y,
            });
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Ok(mut guard) = self.has_files.lock() {
            *guard = false;
        }
        self.post(DragEvent::Leave);
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = if let Some(obj) = pdataobj.as_ref() {
            unsafe { extract_paths(obj) }
        } else {
            Vec::new()
        };
        if let Ok(mut guard) = self.has_files.lock() {
            *guard = false;
        }
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if paths.is_empty() {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_LINK
                };
            }
        }
        if paths.is_empty() {
            self.post(DragEvent::Leave);
        } else {
            self.post(DragEvent::Drop {
                paths,
                screen_x: pt.x,
                screen_y: pt.y,
            });
        }
        Ok(())
    }
}
