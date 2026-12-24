use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, GetMonitorInfoW, GetStockObject, MonitorFromPoint,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, HFONT,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, TranslateMessage, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CS_HREDRAW,
    CS_VREDRAW, ES_AUTOHSCROLL, GWLP_USERDATA, GWLP_WNDPROC, IDC_ARROW, MSG, SW_SHOW, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const ID_EDIT: i32 = 101;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

struct DialogState {
    edit: HWND,
    done: bool,
    accepted: bool,
    text: String,
}

static REGISTER_DIALOG_CLASS: Once = Once::new();
static ORIG_EDIT_PROC: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_KEYDOWN {
        let vk = wparam.0 as u16;
        if vk == VK_RETURN.0 {
            let parent = windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd).unwrap_or_default();
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(parent),
                WM_COMMAND,
                WPARAM(ID_OK as usize),
                LPARAM(0),
            );
            return LRESULT(0);
        } else if vk == VK_ESCAPE.0 {
            let parent = windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd).unwrap_or_default();
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(parent),
                WM_COMMAND,
                WPARAM(ID_CANCEL as usize),
                LPARAM(0),
            );
            return LRESULT(0);
        }
    }
    let orig_ptr = ORIG_EDIT_PROC.load(Ordering::Relaxed);
    if orig_ptr != 0 {
        let orig: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            std::mem::transmute(orig_ptr);
        CallWindowProcW(Some(orig), hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState;
    match msg {
        WM_COMMAND => {
            if !ptr.is_null() {
                let id = (wparam.0 & 0xFFFF) as i32;
                if id == ID_OK {
                    let st = &mut *ptr;
                    let len = GetWindowTextLengthW(st.edit);
                    let mut buf = vec![0u16; (len + 1).max(1) as usize];
                    let got = GetWindowTextW(st.edit, &mut buf);
                    st.text = String::from_utf16_lossy(&buf[..got as usize]);
                    st.accepted = true;
                    st.done = true;
                    return LRESULT(0);
                } else if id == ID_CANCEL {
                    let st = &mut *ptr;
                    st.accepted = false;
                    st.done = true;
                    return LRESULT(0);
                }
            }
        }
        WM_CLOSE => {
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.accepted = false;
                st.done = true;
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            if !ptr.is_null() {
                (*ptr).done = true;
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn prompt_text(owner: HWND, title: &str, prompt: &str, initial: &str) -> Option<String> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cls_name = wide("CanopyPromptDialogClass");
        REGISTER_DIALOG_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(dialog_wnd_proc),
                hInstance: hinst,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetStockObject(WHITE_BRUSH).0),
                lpszClassName: PCWSTR(cls_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&wc);
        });

        let mut cursor = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let hmon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(hmon, &mut mi);
        let dpi = GetDpiForWindow(owner);
        let scale = if dpi == 0 { 1.0_f32 } else { dpi as f32 / 96.0 };
        let sc = |v: i32| -> i32 { ((v as f32) * scale).round() as i32 };

        let w_px = sc(340);
        let h_px = sc(148);
        let x = (mi.rcWork.left + mi.rcWork.right - w_px) / 2;
        let y = (mi.rcWork.top + mi.rcWork.bottom - h_px) / 2;

        let title_w = wide(title);
        let dlg = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_TOPMOST,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            w_px,
            h_px,
            Some(owner),
            None,
            Some(hinst),
            None,
        )
        .ok()?;

        let font_name = wide("Microsoft YaHei UI");
        let hfont: HFONT = CreateFontW(
            -sc(14),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
            PCWSTR(font_name.as_ptr()),
        );

        let static_cls = wide("STATIC");
        let prompt_w = wide(prompt);
        let lbl = CreateWindowExW(
            Default::default(),
            PCWSTR(static_cls.as_ptr()),
            PCWSTR(prompt_w.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            sc(16),
            sc(14),
            sc(296),
            sc(20),
            Some(dlg),
            None,
            Some(hinst),
            None,
        )
        .ok()?;

        let edit_cls = wide("EDIT");
        let init_w = wide(initial);
        let edit = CreateWindowExW(
            Default::default(),
            PCWSTR(edit_cls.as_ptr()),
            PCWSTR(init_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            sc(16),
            sc(40),
            sc(296),
            sc(26),
            Some(dlg),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(ID_EDIT as isize as *mut _)),
            Some(hinst),
            None,
        )
        .ok()?;

        let btn_cls = wide("BUTTON");
        let ok_w = wide("确定");
        let btn_ok = CreateWindowExW(
            Default::default(),
            PCWSTR(btn_cls.as_ptr()),
            PCWSTR(ok_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            sc(152),
            sc(78),
            sc(76),
            sc(28),
            Some(dlg),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(ID_OK as isize as *mut _)),
            Some(hinst),
            None,
        )
        .ok()?;

        let cancel_w = wide("取消");
        let btn_cancel = CreateWindowExW(
            Default::default(),
            PCWSTR(btn_cls.as_ptr()),
            PCWSTR(cancel_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
            sc(236),
            sc(78),
            sc(76),
            sc(28),
            Some(dlg),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(ID_CANCEL as isize as *mut _)),
            Some(hinst),
            None,
        )
        .ok()?;

        for w in [lbl, edit, btn_ok, btn_cancel] {
            SendMessageW(w, WM_SETFONT, Some(WPARAM(hfont.0 as usize)), Some(LPARAM(1)));
        }
        let _ = SetWindowTextW(edit, PCWSTR(init_w.as_ptr()));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));

        let prev_proc = SetWindowLongPtrW(
            edit,
            GWLP_WNDPROC,
            edit_subclass_proc as *const () as usize as isize,
        );
        if prev_proc != 0 {
            let _ = ORIG_EDIT_PROC.compare_exchange(
                0,
                prev_proc,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }

        let mut st = DialogState {
            edit,
            done: false,
            accepted: false,
            text: String::new(),
        };
        SetWindowLongPtrW(dlg, GWLP_USERDATA, &mut st as *mut DialogState as isize);

        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        while !st.done && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(dlg, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(dlg);
        let _ = DeleteObject(hfont.into());

        if st.accepted {
            let trimmed = st.text.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
        None
    }
}
