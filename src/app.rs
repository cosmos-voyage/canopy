use crate::dialog::prompt_text;
use crate::drag::{CanopyDropTarget, DragEvent, WM_APP_DRAG};
use crate::icons::{extract_icon_bgra, IconLoader, WM_APP_ICON_READY};
use crate::layout::{
    build_sky_layout, build_tree_layout, quad_bezier, BranchRef, SkyLayout, StarSkyTarget,
    TreeLayout,
};
use crate::model::{
    resolve_config_path, AddItemResult, AppData, DropTargetNode, ItemKind, LeafItem, ThemeId,
    TriggerMode,
};
use crate::render::{DragVisual, Renderer, SeedSurface, SkyRenderState, TreeRenderState};
use crate::scanner::import_shortcuts;
use crate::theme::palette_for;
use crate::tray::{is_auto_start_enabled, set_auto_start, TrayIcon, WM_APP_TRAY};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_RETURN,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW, LoadIconW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, TrackPopupMenuEx, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, GWL_EXSTYLE, HWND_BOTTOM, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    IDC_SIZEALL, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL,
    WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const HTCLIENT: u32 = 1;

const SEED_LOGICAL: f32 = 112.0;
const TIMER_ANIM: usize = 1;
const TIMER_HOVER: usize = 2;
const TIMER_OUTSIDE_WATCH: usize = 3;
const HOTKEY_ID: i32 = 1;
const WM_APP_SUMMON: u32 = WM_APP + 13;

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Seed,
    Tree,
    Retracting,
    StarSky {
        target: StarSkyTarget,
        pan_x: f32,
        pan_y: f32,
        zoom: f32,
        search: String,
    },
}

#[derive(Debug, Clone)]
enum MenuAction {
    NewMainBranch,
    NewSubBranch(u64),
    ToggleCollapseBranch(u64),
    ReorderBranch(u64, isize),
    ReorderSubBranch(u64, isize),
    MoveSubBranchTo(u64, u64),
    RenameBranch(BranchRef),
    DeleteBranch(BranchRef),
    AddFilesTo(DropTargetNode),
    AddFolderTo(DropTargetNode),
    RefreshImport,
    PruneWithered,
    ClearIgnored,
    SetMode(TriggerMode),
    SetTheme(ThemeId),
    SetStarThreshold(usize),
    PromptStarThreshold,
    ToggleCloseOnLaunch,
    ToggleBranchLabels,
    ToggleLockSeed,
    ToggleAutoStart,
    OpenConfig,
    OpenItem(u64),
    OpenContainingFolder(u64),
    RunAsAdmin(u64),
    MoveItem(u64, DropTargetNode),
    RenameItem(u64),
    RemoveItem(u64),
    OpenStarSky(StarSkyTarget),
    SummonOrCollapse,
    ResetSeedPos,
    Quit,
}

pub struct App {
    hwnd: HWND,
    config_path: PathBuf,
    data: AppData,
    seed_surface: SeedSurface,
    renderer: Option<Renderer>,
    icon_pixels: HashMap<String, (Vec<u8>, u32, u32)>,
    icon_loader: IconLoader,
    drag_rx: Receiver<DragEvent>,
    tray: TrayIcon,
    taskbar_created_msg: u32,

    mode: Mode,
    layout: TreeLayout,
    sky_layout: SkyLayout,

    // Monitor work area in logical & physical coords
    work_px: RECT,
    scale: f32,

    // Seed state
    seed_hovered: bool,
    seed_dragging: bool,
    seed_down_screen: POINT,
    seed_origin_px: POINT,
    seed_drag_pos: Option<(i32, i32)>,
    trunk_drag_pending: bool,
    trunk_clicked: bool,
    hover_cool_until: Instant,

    // Tree animation & hover state
    anim_time: f32,
    wall_time: f32,
    last_tick: Instant,
    expanded_at: Instant,
    last_launch_at: Option<Instant>,
    hovered_leaf: Option<u64>,
    hovered_star: Option<usize>,
    hovered_branch: Option<BranchRef>,
    leaf_scales: HashMap<u64, f32>,
    leaf_vel: HashMap<u64, f32>,

    // Drag states
    pressed_leaf: Option<u64>,
    leaf_down_pt: (f32, f32),
    dragging_leaf: Option<u64>,
    drag_cursor: (f32, f32),
    external_drag: bool,

    // Star sky pan/hover
    sky_pan_drag: bool,
    sky_pan_start: (f32, f32),
    sky_pan_origin: (f32, f32),
    sky_hovered_star: Option<u64>,
    sky_hover_back: bool,

    // Transient toast feedback
    toast: Option<(String, Instant)>,

    // Guards against accidental collapse
    context_menu_open: bool,
    modal_open: bool,
    anim_timer_on: bool,
    hover_timer_on: bool,
    outside_timer_on: bool,
    prev_lbtn_down: bool,
    prev_rbtn_down: bool,
    prev_esc_down: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn clamp_seed_to_virtual_screen(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(320);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(240);
        let nx = x.clamp(vx, vx + vw - w);
        let ny = y.clamp(vy, vy + vh - h);
        (nx, ny)
    }
}

fn monitor_work_from_point(pt: POINT) -> (RECT, f32) {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(hmon, &mut mi);
        (mi.rcWork, 1.0)
    }
}

fn window_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn shell_open(path: &str, verb: &str) {
    if crate::shortcut::is_apps_folder_path(path) {
        let exp = wide("explorer.exe");
        let p = wide(path);
        let open = wide("open");
        unsafe {
            let _ = ShellExecuteW(
                None,
                PCWSTR(open.as_ptr()),
                PCWSTR(exp.as_ptr()),
                PCWSTR(p.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
        return;
    }
    let v = wide(verb);
    let p = wide(path);
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(v.as_ptr()),
            PCWSTR(p.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn open_containing_folder(path: &str) {
    let p = Path::new(path);
    if p.exists() {
        let arg = wide(&format!("/select,\"{}\"", path));
        let exp = wide("explorer.exe");
        let open = wide("open");
        unsafe {
            let _ = ShellExecuteW(
                None,
                PCWSTR(open.as_ptr()),
                PCWSTR(exp.as_ptr()),
                PCWSTR(arg.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
    } else if let Some(parent) = p.parent() {
        shell_open(&parent.to_string_lossy(), "open");
    }
}

impl App {
    fn save_data(&self) {
        let _ = self.data.save_to(&self.config_path);
    }

    fn seed_px_size(&self) -> i32 {
        (SEED_LOGICAL * self.scale).round().max(48.0) as i32
    }

    fn current_seed_px_pos(&self) -> (i32, i32) {
        let sz = self.seed_px_size();
        if let (Some(sx), Some(sy)) = (self.data.settings.seed_x, self.data.settings.seed_y) {
            return clamp_seed_to_virtual_screen(sx.round() as i32, sy.round() as i32, sz, sz);
        }
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        let (work, _) = monitor_work_from_point(POINT { x: 0, y: 0 });
        let x = work.right - sz - (20.0 * self.scale).round() as i32;
        let y = work.bottom - sz - (28.0 * self.scale).round() as i32;
        clamp_seed_to_virtual_screen(x, y, sz, sz)
    }

    fn set_noactivate(&self, noactivate: bool) {
        unsafe {
            let mut ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            if noactivate {
                ex |= WS_EX_NOACTIVATE.0 as isize;
            } else {
                ex &= !(WS_EX_NOACTIVATE.0 as isize);
            }
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);
        }
    }

    fn start_anim_timer(&mut self) {
        if !self.anim_timer_on {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_ANIM, 16, None);
            }
            self.last_tick = Instant::now();
            self.anim_timer_on = true;
        }
    }

    fn stop_anim_timer(&mut self) {
        if self.anim_timer_on {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
            self.anim_timer_on = false;
        }
    }

    fn start_hover_timer(&mut self) {
        self.stop_hover_timer();
        let delay = self.data.settings.hover_delay_ms.clamp(80, 2000);
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_HOVER, delay, None);
        }
        self.hover_timer_on = true;
    }

    fn stop_hover_timer(&mut self) {
        if self.hover_timer_on {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_HOVER);
            }
            self.hover_timer_on = false;
        }
    }

    fn sync_async_key_baselines(&mut self) {
        unsafe {
            self.prev_lbtn_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            self.prev_rbtn_down = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            self.prev_esc_down = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
        }
    }

    fn start_outside_watch_timer(&mut self) {
        self.sync_async_key_baselines();
        if !self.outside_timer_on {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_OUTSIDE_WATCH, 40, None);
            }
            self.outside_timer_on = true;
        }
    }

    fn stop_outside_watch_timer(&mut self) {
        if self.outside_timer_on {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_OUTSIDE_WATCH);
            }
            self.outside_timer_on = false;
        }
    }

    fn ensure_renderer(&mut self) -> bool {
        if self.renderer.is_some() {
            return true;
        }
        if let Ok(mut r) = Renderer::new() {
            for (p, (bgra, w, h)) in &self.icon_pixels {
                r.upload_icon(p, bgra, *w, *h);
            }
            self.renderer = Some(r);
            true
        } else {
            false
        }
    }

    fn request_visible_icons(&mut self) {
        let mut paths = Vec::new();
        for leaf in &self.layout.leaves {
            if !self.icon_pixels.contains_key(&leaf.path) {
                paths.push(leaf.path.as_str());
            }
        }
        for star in &self.sky_layout.stars {
            if !self.icon_pixels.contains_key(&star.path) {
                paths.push(star.path.as_str());
            }
        }
        self.icon_loader.request_missing(paths);
    }

    fn rebuild_tree_layout(&mut self) {
        let (sx, sy) = self.current_seed_px_pos();
        let sz = self.seed_px_size();
        let center_px = POINT {
            x: sx + sz / 2,
            y: sy + sz / 2,
        };
        let (work, _) = monitor_work_from_point(center_px);
        self.work_px = work;
        self.scale = window_scale(self.hwnd);
        let work_w = (work.right - work.left) as f32 / self.scale;
        let work_h = (work.bottom - work.top) as f32 / self.scale;
        let anchor_x = (center_px.x - work.left) as f32 / self.scale;
        let anchor_y = (center_px.y - work.top) as f32 / self.scale;
        self.layout = build_tree_layout(&self.data, work_w, work_h, anchor_x, anchor_y);
        self.request_visible_icons();
    }

    fn expand_tree(&mut self, steal_focus: bool) {
        self.stop_hover_timer();
        if self.mode != Mode::Seed && self.mode != Mode::Retracting {
            return;
        }
        let was_retracting = self.mode == Mode::Retracting;
        self.ensure_renderer();
        self.data.refresh_local_missing_flags();
        self.rebuild_tree_layout();
        self.mode = Mode::Tree;
        self.expanded_at = Instant::now();
        self.hovered_leaf = None;
        self.hovered_star = None;
        self.hovered_branch = None;
        self.dragging_leaf = None;
        self.pressed_leaf = None;
        self.trunk_clicked = false;
        if !was_retracting {
            self.anim_time = 0.0;
        }
        self.leaf_scales.clear();
        self.leaf_vel.clear();
        for l in &self.layout.leaves {
            self.leaf_scales.insert(l.item_id, 1.0);
            self.leaf_vel.insert(l.item_id, 0.0);
        }

        self.set_noactivate(!steal_focus);
        let w = (self.work_px.right - self.work_px.left).max(100);
        let h = (self.work_px.bottom - self.work_px.top).max(100);
        unsafe {
            let flags = if steal_focus {
                SWP_SHOWWINDOW
            } else {
                SWP_SHOWWINDOW | SWP_NOACTIVATE
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.work_px.left,
                self.work_px.top,
                w,
                h,
                flags,
            );
            if steal_focus {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        self.start_anim_timer();
        self.start_outside_watch_timer();
        self.paint();
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_millis(1800)));
        self.start_anim_timer();
    }

    fn toast_render_info(&mut self) -> Option<(String, f32)> {
        if let Some((msg, until)) = &self.toast {
            let now = Instant::now();
            if now >= *until {
                self.toast = None;
                return None;
            }
            let rem = (*until - now).as_secs_f32();
            let alpha = (rem / 0.35).clamp(0.0, 1.0);
            return Some((msg.clone(), alpha));
        }
        None
    }

    fn retract_tree(&mut self) {
        match self.mode {
            Mode::Seed | Mode::Retracting => return,
            Mode::Tree => {
                self.mode = Mode::Retracting;
                self.hovered_leaf = None;
                self.hovered_star = None;
                self.dragging_leaf = None;
                self.pressed_leaf = None;
                self.start_anim_timer();
            }
            Mode::StarSky { .. } => {
                self.finish_collapse_to_seed();
            }
        }
    }

    fn finish_collapse_to_seed(&mut self) {
        self.mode = Mode::Seed;
        self.seed_hovered = false;
        self.seed_dragging = false;
        self.seed_drag_pos = None;
        self.trunk_drag_pending = false;
        self.external_drag = false;
        self.hovered_leaf = None;
        self.hovered_star = None;
        self.hovered_branch = None;
        self.dragging_leaf = None;
        self.pressed_leaf = None;
        self.trunk_clicked = false;
        self.hover_cool_until = Instant::now() + Duration::from_millis(500);
        self.scale = window_scale(self.hwnd);
        let sz = self.seed_px_size();
        let (sx, sy) = self.current_seed_px_pos();
        self.set_noactivate(true);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_BOTTOM),
                sx,
                sy,
                sz,
                sz,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
        self.stop_anim_timer();
        self.stop_outside_watch_timer();
        self.paint();
        self.renderer = None;
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    fn open_star_sky_with_query(&mut self, target: StarSkyTarget, initial_search: String) {
        self.ensure_renderer();
        self.sky_layout = build_sky_layout(&self.data, target, &initial_search);
        self.mode = Mode::StarSky {
            target,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            search: initial_search,
        };
        self.sky_hovered_star = None;
        self.sky_hover_back = false;
        self.sky_pan_drag = false;
        self.request_visible_icons();
        if self.toast.is_none() {
            self.stop_anim_timer();
        }
        self.paint();
    }

    fn open_star_sky(&mut self, target: StarSkyTarget) {
        self.open_star_sky_with_query(target, String::new());
    }

    fn refresh_current_view(&mut self) {
        self.data.refresh_local_missing_flags();
        match self.mode.clone() {
            Mode::Tree => {
                self.rebuild_tree_layout();
                self.anim_time = self.layout.total_dur;
            }
            Mode::StarSky { target, search, .. } => {
                self.sky_layout = build_sky_layout(&self.data, target, &search);
                self.request_visible_icons();
            }
            _ => {}
        }
        self.paint();
    }

    fn paint(&mut self) {
        let pal = palette_for(self.data.settings.theme);
        let toast = self.toast_render_info();
        match &self.mode {
            Mode::Seed => {
                let (sx, sy) = self.seed_drag_pos.unwrap_or_else(|| self.current_seed_px_pos());
                self.seed_surface.render_seed(
                    Some(self.hwnd),
                    sx,
                    sy,
                    SEED_LOGICAL,
                    self.scale,
                    &pal,
                    self.wall_time,
                    self.seed_hovered,
                );
            }
            Mode::Tree | Mode::Retracting => {
                self.paint_tree_internal(&pal, toast.as_ref().map(|(m, a)| (m.as_str(), *a)));
            }
            Mode::StarSky {
                pan_x,
                pan_y,
                zoom,
                search,
                ..
            } => {
                let logical_w = (self.work_px.right - self.work_px.left) as f32 / self.scale;
                let logical_h = (self.work_px.bottom - self.work_px.top) as f32 / self.scale;
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.render_star_sky(
                        Some(self.hwnd),
                        self.work_px.left,
                        self.work_px.top,
                        &SkyRenderState {
                            sky: &self.sky_layout,
                            palette: &pal,
                            zoom: *zoom,
                            pan_x: *pan_x,
                            pan_y: *pan_y,
                            hovered_star: self.sky_hovered_star,
                            hover_back: self.sky_hover_back,
                            search_query: search,
                            scale: self.scale,
                            logical_w,
                            logical_h,
                            wall_time: self.wall_time,
                            toast: toast.as_ref().map(|(m, a)| (m.as_str(), *a)),
                        },
                    );
                }
            }
        }
    }

    fn paint_tree_internal(&mut self, pal: &crate::theme::ThemePalette, toast: Option<(&str, f32)>) {
        let logical_w = (self.work_px.right - self.work_px.left) as f32 / self.scale;
        let logical_h = (self.work_px.bottom - self.work_px.top) as f32 / self.scale;
        let target_info = if self.dragging_leaf.is_some() || self.external_drag {
            self.nearest_drop_target(self.drag_cursor.0, self.drag_cursor.1, false)
        } else {
            None
        };
        let drag_leaf = self
            .dragging_leaf
            .and_then(|lid| self.layout.leaves.iter().find(|l| l.item_id == lid));
        let drag_visual = if self.dragging_leaf.is_some() || self.external_drag {
            Some(DragVisual {
                x: self.drag_cursor.0,
                y: self.drag_cursor.1,
                leaf: drag_leaf,
                target: target_info
                    .as_ref()
                    .map(|(r, l, p)| (*r, l.as_str(), *p)),
            })
        } else {
            None
        };

        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        renderer.render_tree(
            Some(self.hwnd),
            self.work_px.left,
            self.work_px.top,
            &TreeRenderState {
                layout: &self.layout,
                palette: pal,
                anim_time: self.anim_time,
                wall_time: self.wall_time,
                hovered_leaf: if self.dragging_leaf.is_some() {
                    None
                } else {
                    self.hovered_leaf
                },
                hovered_star: self.hovered_star,
                hovered_branch: self.hovered_branch,
                leaf_scales: &self.leaf_scales,
                external_drag: self.external_drag,
                drag_visual,
                scale: self.scale,
                logical_w,
                logical_h,
                toast,
            },
        );
    }

    fn on_anim_tick(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;
        self.wall_time += dt;

        match self.mode {
            Mode::Seed => {
                self.paint();
                if !self.seed_hovered && !self.seed_dragging {
                    self.stop_anim_timer();
                }
            }
            Mode::Tree => {
                let mut active = false;
                if self.anim_time < self.layout.total_dur {
                    self.anim_time = (self.anim_time + dt).min(self.layout.total_dur);
                    active = true;
                }
                for l in &self.layout.leaves {
                    let target = if self.hovered_leaf == Some(l.item_id) {
                        1.22
                    } else {
                        1.0
                    };
                    let s = self.leaf_scales.entry(l.item_id).or_insert(1.0);
                    let v = self.leaf_vel.entry(l.item_id).or_insert(0.0);
                    let diff = (target - *s).abs();
                    if diff > 0.003 || v.abs() > 0.01 {
                        let accel = (target - *s) * 180.0 - *v * 14.0;
                        *v += accel * dt;
                        *s += *v * dt;
                        active = true;
                    } else {
                        *s = target;
                        *v = 0.0;
                    }
                }
                if !self.layout.star_fruits.is_empty()
                    || self.dragging_leaf.is_some()
                    || self.external_drag
                    || self.toast.is_some()
                {
                    active = true;
                }
                self.paint();
                if !active {
                    self.stop_anim_timer();
                }
            }
            Mode::Retracting => {
                self.anim_time -= dt * 3.4;
                if self.anim_time <= 0.0 {
                    self.anim_time = 0.0;
                    self.finish_collapse_to_seed();
                } else {
                    self.paint();
                }
            }
            Mode::StarSky { .. } => {
                self.paint();
                if self.toast.is_none() {
                    self.stop_anim_timer();
                }
            }
        }
    }

    fn hit_leaf(&self, lx: f32, ly: f32) -> Option<u64> {
        let mut best = None;
        let mut best_d = 28.0_f32;
        for l in &self.layout.leaves {
            let d = ((lx - l.x).powi(2) + (ly - l.y).powi(2)).sqrt();
            if d < best_d {
                best_d = d;
                best = Some(l.item_id);
            }
        }
        best
    }

    fn hit_star_fruit(&self, lx: f32, ly: f32) -> Option<usize> {
        for (i, sf) in self.layout.star_fruits.iter().enumerate() {
            let d = ((lx - sf.x).powi(2) + (ly - sf.y).powi(2)).sqrt();
            if d < 32.0 {
                return Some(i);
            }
        }
        None
    }

    fn hit_branch(&self, lx: f32, ly: f32) -> Option<BranchRef> {
        for seg in self.layout.segments.iter().rev() {
            if let Some(nr) = seg.node_ref {
                if seg.label.is_some() && seg.label_always_visible {
                    let dx = (lx - seg.label_pos.0).abs();
                    let dy = (ly - seg.label_pos.1).abs();
                    if dx < 54.0 && dy < 16.0 {
                        return Some(nr);
                    }
                }
                let mut prev = seg.p0;
                for i in 1..=10 {
                    let cur = quad_bezier(seg.p0, seg.c, seg.p1, i as f32 / 10.0);
                    if seg_dist(lx, ly, prev.0, prev.1, cur.0, cur.1) < 16.0 {
                        return Some(nr);
                    }
                    prev = cur;
                }
            }
        }
        None
    }

    fn is_point_near_trunk_root(&self, lx: f32, ly: f32) -> bool {
        self.layout
            .segments
            .first()
            .map(|s| ((lx - s.p0.0).powi(2) + (ly - s.p0.1).powi(2)).sqrt() < 38.0)
            .unwrap_or(false)
    }

    fn is_point_on_tree(&self, lx: f32, ly: f32) -> bool {
        self.hit_leaf(lx, ly).is_some()
            || self.hit_star_fruit(lx, ly).is_some()
            || self.hit_branch(lx, ly).is_some()
            || self.is_point_near_trunk_root(lx, ly)
    }

    fn nearest_drop_target(
        &self,
        lx: f32,
        ly: f32,
        allow_inbox: bool,
    ) -> Option<(BranchRef, String, (f32, f32))> {
        let mut best: Option<(BranchRef, String, (f32, f32), f32)> = None;
        for dz in &self.layout.drop_zones {
            if !dz.accepts_drop && !allow_inbox {
                continue;
            }
            let d = ((lx - dz.x).powi(2) + (ly - dz.y).powi(2)).sqrt();
            if best.as_ref().map(|b| d < b.3).unwrap_or(true) {
                best = Some((dz.node_ref, dz.label.clone(), (dz.x, dz.y), d));
            }
        }
        best.map(|(r, l, p, _)| (r, l, p))
    }

    fn drop_target_from_ref(nr: BranchRef) -> Option<DropTargetNode> {
        match nr {
            BranchRef::MainBranch(id) => Some(DropTargetNode::MainBranch(id)),
            BranchRef::SubBranch(id) => Some(DropTargetNode::SubBranch(id)),
            BranchRef::Trunk => None,
        }
    }

    fn sky_hit_star(&self, lx: f32, ly: f32) -> Option<u64> {
        let Mode::StarSky {
            pan_x,
            pan_y,
            zoom,
            ..
        } = self.mode
        else {
            return None;
        };
        let logical_w = (self.work_px.right - self.work_px.left) as f32 / self.scale;
        let logical_h = (self.work_px.bottom - self.work_px.top) as f32 / self.scale;
        let mut best = None;
        let mut best_d = (28.0 * zoom).clamp(18.0, 38.0);
        for s in &self.sky_layout.stars {
            let sx = logical_w * 0.5 + (s.x + pan_x) * zoom;
            let sy = logical_h * 0.5 + 24.0 + (s.y + pan_y) * zoom;
            let d = ((lx - sx).powi(2) + (ly - sy).powi(2)).sqrt();
            if d < best_d {
                best_d = d;
                best = Some(s.item_id);
            }
        }
        best
    }

    fn launch_item(&mut self, item_id: u64) {
        if let Some(item) = self.data.find_item(item_id).cloned() {
            self.last_launch_at = Some(Instant::now());
            shell_open(&item.path, "open");
            if self.data.settings.close_on_launch {
                self.retract_tree();
            }
        }
    }

    fn handle_drag_events(&mut self) {
        while let Ok(ev) = self.drag_rx.try_recv() {
            match ev {
                DragEvent::Move { screen_x, screen_y } => {
                    self.external_drag = true;
                    if self.mode == Mode::Seed || self.mode == Mode::Retracting {
                        self.expand_tree(false);
                    }
                    self.drag_cursor = (
                        (screen_x - self.work_px.left) as f32 / self.scale,
                        (screen_y - self.work_px.top) as f32 / self.scale,
                    );
                    self.start_anim_timer();
                    self.paint();
                }
                DragEvent::Leave => {
                    self.external_drag = false;
                    self.paint();
                }
                DragEvent::Drop {
                    paths,
                    screen_x,
                    screen_y,
                } => {
                    self.external_drag = false;
                    let lx = (screen_x - self.work_px.left) as f32 / self.scale;
                    let ly = (screen_y - self.work_px.top) as f32 / self.scale;
                    let mut count = 0usize;
                    let mut skipped = 0usize;
                    let mut last_dup: Option<(String, String)> = None;
                    let target = self
                        .nearest_drop_target(lx, ly, false)
                        .and_then(|(nr, lbl, _)| {
                            Self::drop_target_from_ref(nr).map(|t| (t, lbl))
                        })
                        .unwrap_or_else(|| {
                            let id = self.data.default_user_branch_id();
                            let name = self
                                .data
                                .branches
                                .iter()
                                .find(|b| b.id == id)
                                .map(|b| b.name.clone())
                                .unwrap_or_else(|| "常用".to_string());
                            (DropTargetNode::MainBranch(id), name)
                        });
                    for p in paths {
                        match self.data.add_item_to_target_checked(&p, target.0) {
                            AddItemResult::Added(_) => count += 1,
                            AddItemResult::Duplicate {
                                existing_name,
                                branch_label,
                                ..
                            } => {
                                skipped += 1;
                                last_dup = Some((existing_name, branch_label));
                            }
                            AddItemResult::InvalidTarget => {}
                        }
                    }
                    if count > 0 {
                        self.save_data();
                        self.refresh_current_view();
                    }
                    if count > 0 && skipped > 0 {
                        self.show_toast(format!(
                            "已收纳 {} 项到「{}」，跳过 {} 项重复",
                            count, target.1, skipped
                        ));
                    } else if count > 0 {
                        self.show_toast(format!("已收纳 {} 项到「{}」", count, target.1));
                    } else if skipped == 1 {
                        if let Some((ename, blabel)) = last_dup {
                            self.show_toast(format!(
                                "已存在相同快捷方式「{}」（位于「{}」），已跳过",
                                ename, blabel
                            ));
                        }
                    } else if skipped > 1 {
                        self.show_toast(format!("已存在相同快捷方式，跳过 {} 项", skipped));
                    }
                }
            }
        }
    }

    fn prompt_and_execute(&mut self, title: &str, prompt: &str, initial: &str) -> Option<String> {
        self.modal_open = true;
        let res = prompt_text(self.hwnd, title, prompt, initial);
        self.modal_open = false;
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
        }
        res
    }

    fn show_context_menu(&mut self, screen_x: i32, screen_y: i32, items: Vec<MenuItemSpec>) {
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };
            let mut actions: Vec<MenuAction> = Vec::new();
            Self::populate_menu(hmenu, &items, &mut actions);

            self.context_menu_open = true;
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                TPM_LEFTALIGN.0 | TPM_BOTTOMALIGN.0 | TPM_RETURNCMD.0,
                screen_x,
                screen_y,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            self.context_menu_open = false;
            let _ = DestroyMenu(hmenu);

            if cmd.0 > 0 {
                let idx = (cmd.0 - 1) as usize;
                if let Some(action) = actions.get(idx).cloned() {
                    self.execute_menu_action(action);
                }
            }
        }
    }

    unsafe fn populate_menu(
        hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
        items: &[MenuItemSpec],
        actions: &mut Vec<MenuAction>,
    ) {
        for item in items {
            match item {
                MenuItemSpec::Separator => {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
                }
                MenuItemSpec::Command {
                    label,
                    checked,
                    action,
                } => {
                    let id = actions.len() + 1;
                    actions.push(action.clone());
                    let w = wide(label);
                    let flags = if *checked {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING | MF_UNCHECKED
                    };
                    let _ = AppendMenuW(hmenu, flags, id, PCWSTR(w.as_ptr()));
                }
                MenuItemSpec::SubMenu { label, children } => {
                    if let Ok(sub) = CreatePopupMenu() {
                        Self::populate_menu(sub, children, actions);
                        let w = wide(label);
                        let _ = AppendMenuW(
                            hmenu,
                            MF_POPUP,
                            sub.0 as usize,
                            PCWSTR(w.as_ptr()),
                        );
                    }
                }
            }
        }
    }

    fn build_common_settings_menu(&self) -> Vec<MenuItemSpec> {
        let cur_mode = self.data.settings.trigger_mode;
        let cur_theme = self.data.settings.theme;
        let cur_thr = self.data.settings.star_threshold;
        let theme_items = ThemeId::all()
            .into_iter()
            .map(|tid| MenuItemSpec::Command {
                label: tid.display_name().to_string(),
                checked: cur_theme == tid,
                action: MenuAction::SetTheme(tid),
            })
            .collect();

        let presets: &[(usize, &str)] = &[
            (8, "8 项"),
            (12, "12 项"),
            (15, "15 项 (默认)"),
            (25, "25 项"),
            (40, "40 项"),
            (0, "不限 (始终展开花叶)"),
        ];
        let mut threshold_items: Vec<MenuItemSpec> = presets
            .iter()
            .map(|&(val, lbl)| MenuItemSpec::Command {
                label: lbl.to_string(),
                checked: cur_thr == val,
                action: MenuAction::SetStarThreshold(val),
            })
            .collect();
        let is_custom_thr = !presets.iter().any(|&(val, _)| val == cur_thr);
        threshold_items.push(MenuItemSpec::Separator);
        threshold_items.push(MenuItemSpec::Command {
            label: if is_custom_thr {
                format!("自定义数值… (当前 {})", cur_thr)
            } else {
                "自定义数值…".to_string()
            },
            checked: is_custom_thr,
            action: MenuAction::PromptStarThreshold,
        });
        let threshold_label = if cur_thr == 0 {
            "✦ 星果阈值 (不限)".to_string()
        } else {
            format!("✦ 星果阈值 ({})", cur_thr)
        };

        vec![
            MenuItemSpec::SubMenu {
                label: "触发方式".into(),
                children: vec![
                    MenuItemSpec::Command {
                        label: "悬停发芽 (300ms)".into(),
                        checked: cur_mode == TriggerMode::Hover,
                        action: MenuAction::SetMode(TriggerMode::Hover),
                    },
                    MenuItemSpec::Command {
                        label: "左键点击发芽".into(),
                        checked: cur_mode == TriggerMode::Click,
                        action: MenuAction::SetMode(TriggerMode::Click),
                    },
                ],
            },
            MenuItemSpec::SubMenu {
                label: "视觉主题".into(),
                children: theme_items,
            },
            MenuItemSpec::SubMenu {
                label: threshold_label,
                children: threshold_items,
            },
            MenuItemSpec::Command {
                label: "启动后自动收拢".into(),
                checked: self.data.settings.close_on_launch,
                action: MenuAction::ToggleCloseOnLaunch,
            },
            MenuItemSpec::Command {
                label: "显示枝干名称".into(),
                checked: self.data.settings.show_branch_labels,
                action: MenuAction::ToggleBranchLabels,
            },
            MenuItemSpec::Command {
                label: "🔒 锁定种子位置".into(),
                checked: self.data.settings.lock_seed_pos,
                action: MenuAction::ToggleLockSeed,
            },
            MenuItemSpec::Command {
                label: "开机自启".into(),
                checked: is_auto_start_enabled(),
                action: MenuAction::ToggleAutoStart,
            },
        ]
    }

    fn show_seed_or_trunk_menu(&mut self, sx: i32, sy: i32) {
        let default_target = DropTargetNode::MainBranch(self.data.default_user_branch_id());
        let mut items = vec![MenuItemSpec::Command {
            label: "➕ 新建主枝".into(),
            checked: false,
            action: MenuAction::NewMainBranch,
        }];
        let user_branches = self.data.user_main_branches();
        if !user_branches.is_empty() {
            items.push(MenuItemSpec::SubMenu {
                label: "🌿 新建分枝…".into(),
                children: user_branches
                    .into_iter()
                    .map(|(bid, bname)| MenuItemSpec::Command {
                        label: format!("挂载到 {}", bname),
                        checked: false,
                        action: MenuAction::NewSubBranch(bid),
                    })
                    .collect(),
            });
        }
        items.push(MenuItemSpec::Command {
            label: "📎 添加文件 / 快捷方式…".into(),
            checked: false,
            action: MenuAction::AddFilesTo(default_target),
        });
        items.push(MenuItemSpec::Command {
            label: "📁 添加文件夹…".into(),
            checked: false,
            action: MenuAction::AddFolderTo(default_target),
        });
        items.push(MenuItemSpec::Command {
            label: "🔍 在星空中搜索全部 (Ctrl+F)".into(),
            checked: false,
            action: MenuAction::OpenStarSky(StarSkyTarget::AllBranches),
        });
        items.push(MenuItemSpec::Command {
            label: "🔄 刷新导入桌面与开始菜单".into(),
            checked: false,
            action: MenuAction::RefreshImport,
        });
        let withered = self.data.withered_count();
        if withered > 0 {
            items.push(MenuItemSpec::Command {
                label: format!("🍂 清理全部失效枯叶 ({withered})"),
                checked: false,
                action: MenuAction::PruneWithered,
            });
        }
        if !self.data.ignored_paths.is_empty() {
            items.push(MenuItemSpec::Command {
                label: format!("🧹 清空导入忽略列表 ({})", self.data.ignored_paths.len()),
                checked: false,
                action: MenuAction::ClearIgnored,
            });
        }
        items.push(MenuItemSpec::Separator);
        items.extend(self.build_common_settings_menu());
        items.push(MenuItemSpec::Separator);
        items.push(MenuItemSpec::Command {
            label: "📝 打开配置文件".into(),
            checked: false,
            action: MenuAction::OpenConfig,
        });
        items.push(MenuItemSpec::Command {
            label: "👋 退出 Canopy".into(),
            checked: false,
            action: MenuAction::Quit,
        });
        self.show_context_menu(sx, sy, items);
    }

    fn show_branch_menu(&mut self, sx: i32, sy: i32, nr: BranchRef) {
        match nr {
            BranchRef::Trunk => self.show_seed_or_trunk_menu(sx, sy),
            BranchRef::MainBranch(bid) => {
                let Some(branch) = self.data.branches.iter().find(|b| b.id == bid).cloned() else {
                    return;
                };
                let branch_idx = self
                    .data
                    .branches
                    .iter()
                    .position(|b| b.id == bid)
                    .unwrap_or(0);
                let branch_count = self.data.branches.len();
                let fold_label = if branch.collapsed {
                    "📂 展开此主枝"
                } else {
                    "📂 折叠此主枝"
                };
                let mut items = vec![
                    MenuItemSpec::Command {
                        label: "🌿 在此枝下新建小枝".into(),
                        checked: false,
                        action: MenuAction::NewSubBranch(bid),
                    },
                    MenuItemSpec::Command {
                        label: fold_label.into(),
                        checked: false,
                        action: MenuAction::ToggleCollapseBranch(bid),
                    },
                    MenuItemSpec::Command {
                        label: "📎 添加文件到此枝…".into(),
                        checked: false,
                        action: MenuAction::AddFilesTo(DropTargetNode::MainBranch(bid)),
                    },
                    MenuItemSpec::Command {
                        label: "📁 添加文件夹到此枝…".into(),
                        checked: false,
                        action: MenuAction::AddFolderTo(DropTargetNode::MainBranch(bid)),
                    },
                ];
                if branch.total_items() > 0 {
                    items.push(MenuItemSpec::Command {
                        label: "✦ 在星空中查看此枝".into(),
                        checked: false,
                        action: MenuAction::OpenStarSky(StarSkyTarget::MainBranch(bid)),
                    });
                }
                if branch.is_imported_branch() {
                    items.push(MenuItemSpec::Separator);
                    items.push(MenuItemSpec::Command {
                        label: "🔄 刷新导入桌面与开始菜单".into(),
                        checked: false,
                        action: MenuAction::RefreshImport,
                    });
                    if !self.data.ignored_paths.is_empty() {
                        items.push(MenuItemSpec::Command {
                            label: format!("🧹 清空导入忽略列表 ({})", self.data.ignored_paths.len()),
                            checked: false,
                            action: MenuAction::ClearIgnored,
                        });
                    }
                }
                items.push(MenuItemSpec::Separator);
                if branch_idx > 0 {
                    items.push(MenuItemSpec::Command {
                        label: "⬅️ 向左移位".into(),
                        checked: false,
                        action: MenuAction::ReorderBranch(bid, -1),
                    });
                }
                if branch_idx + 1 < branch_count {
                    items.push(MenuItemSpec::Command {
                        label: "➡️ 向右移位".into(),
                        checked: false,
                        action: MenuAction::ReorderBranch(bid, 1),
                    });
                }
                items.push(MenuItemSpec::Command {
                    label: "✏️ 重命名主枝".into(),
                    checked: false,
                    action: MenuAction::RenameBranch(nr),
                });
                items.push(MenuItemSpec::Command {
                    label: "🗑️ 删除主枝".into(),
                    checked: false,
                    action: MenuAction::DeleteBranch(nr),
                });
                self.show_context_menu(sx, sy, items);
            }
            BranchRef::SubBranch(sid) => {
                let mut parent_bid = 0u64;
                let mut sub_idx = 0usize;
                let mut sub_len = 0usize;
                let mut item_count = 0usize;
                for b in &self.data.branches {
                    if let Some(pos) = b.sub_branches.iter().position(|s| s.id == sid) {
                        parent_bid = b.id;
                        sub_idx = pos;
                        sub_len = b.sub_branches.len();
                        item_count = b.sub_branches[pos].items.len();
                        break;
                    }
                }
                let mut items = vec![
                    MenuItemSpec::Command {
                        label: "📎 添加文件到此小枝…".into(),
                        checked: false,
                        action: MenuAction::AddFilesTo(DropTargetNode::SubBranch(sid)),
                    },
                    MenuItemSpec::Command {
                        label: "📁 添加文件夹到此小枝…".into(),
                        checked: false,
                        action: MenuAction::AddFolderTo(DropTargetNode::SubBranch(sid)),
                    },
                ];
                if item_count > 0 {
                    items.push(MenuItemSpec::Command {
                        label: "✦ 在星空中查看此小枝".into(),
                        checked: false,
                        action: MenuAction::OpenStarSky(StarSkyTarget::SubBranch(sid)),
                    });
                }
                items.push(MenuItemSpec::Separator);
                if sub_idx > 0 {
                    items.push(MenuItemSpec::Command {
                        label: "⬅️ 向左移位".into(),
                        checked: false,
                        action: MenuAction::ReorderSubBranch(sid, -1),
                    });
                }
                if sub_idx + 1 < sub_len {
                    items.push(MenuItemSpec::Command {
                        label: "➡️ 向右移位".into(),
                        checked: false,
                        action: MenuAction::ReorderSubBranch(sid, 1),
                    });
                }
                let other_mains: Vec<_> = self
                    .data
                    .user_main_branches()
                    .into_iter()
                    .filter(|(bid, _)| *bid != parent_bid)
                    .collect();
                if !other_mains.is_empty() {
                    items.push(MenuItemSpec::SubMenu {
                        label: "🔀 迁移分枝到…".into(),
                        children: other_mains
                            .into_iter()
                            .map(|(bid, bname)| MenuItemSpec::Command {
                                label: bname,
                                checked: false,
                                action: MenuAction::MoveSubBranchTo(sid, bid),
                            })
                            .collect(),
                    });
                }
                items.push(MenuItemSpec::Command {
                    label: "✏️ 重命名小枝".into(),
                    checked: false,
                    action: MenuAction::RenameBranch(nr),
                });
                items.push(MenuItemSpec::Command {
                    label: "🗑️ 删除小枝".into(),
                    checked: false,
                    action: MenuAction::DeleteBranch(nr),
                });
                self.show_context_menu(sx, sy, items);
            }
        }
    }

    fn show_item_menu(&mut self, sx: i32, sy: i32, item_id: u64) {
        let is_apps_folder = self
            .data
            .find_item(item_id)
            .map(|it| crate::shortcut::is_apps_folder_path(&it.path))
            .unwrap_or(false);
        let targets = self.data.user_drop_targets();
        let move_items: Vec<MenuItemSpec> = targets
            .into_iter()
            .map(|(t, label)| MenuItemSpec::Command {
                label,
                checked: false,
                action: MenuAction::MoveItem(item_id, t),
            })
            .collect();

        let mut items = vec![MenuItemSpec::Command {
            label: "🚀 打开".into(),
            checked: false,
            action: MenuAction::OpenItem(item_id),
        }];
        if !is_apps_folder {
            items.push(MenuItemSpec::Command {
                label: "📂 打开所在目录".into(),
                checked: false,
                action: MenuAction::OpenContainingFolder(item_id),
            });
            items.push(MenuItemSpec::Command {
                label: "🛡️ 以管理员身份运行".into(),
                checked: false,
                action: MenuAction::RunAsAdmin(item_id),
            });
        }
        items.push(MenuItemSpec::Separator);
        if !move_items.is_empty() {
            items.push(MenuItemSpec::SubMenu {
                label: "🌿 移动到…".into(),
                children: move_items,
            });
        }
        items.push(MenuItemSpec::Command {
            label: "✏️ 重命名别名".into(),
            checked: false,
            action: MenuAction::RenameItem(item_id),
        });
        items.push(MenuItemSpec::Command {
            label: "🍂 从树上摘除".into(),
            checked: false,
            action: MenuAction::RemoveItem(item_id),
        });
        self.show_context_menu(sx, sy, items);
    }

    fn show_tray_menu(&mut self) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mut items = vec![
            MenuItemSpec::Command {
                label: if self.mode == Mode::Seed {
                    "🌱 展开穹枝 (Alt+`)".into()
                } else {
                    "🌱 收拢穹枝".into()
                },
                checked: false,
                action: MenuAction::SummonOrCollapse,
            },
            MenuItemSpec::Command {
                label: "📍 归位种子到右下角".into(),
                checked: false,
                action: MenuAction::ResetSeedPos,
            },
            MenuItemSpec::Command {
                label: "🔍 在星空中搜索全部".into(),
                checked: false,
                action: MenuAction::OpenStarSky(StarSkyTarget::AllBranches),
            },
            MenuItemSpec::Command {
                label: "🔄 刷新导入桌面与开始菜单".into(),
                checked: false,
                action: MenuAction::RefreshImport,
            },
            MenuItemSpec::Separator,
        ];
        items.extend(self.build_common_settings_menu());
        items.push(MenuItemSpec::Separator);
        items.push(MenuItemSpec::Command {
            label: "📝 打开配置文件".into(),
            checked: false,
            action: MenuAction::OpenConfig,
        });
        items.push(MenuItemSpec::Command {
            label: "👋 退出 Canopy".into(),
            checked: false,
            action: MenuAction::Quit,
        });
        self.show_context_menu(pt.x, pt.y, items);
    }

    fn execute_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::NewMainBranch => {
                if let Some(name) =
                    self.prompt_and_execute("新建主枝", "请输入主枝名称（例如：工作 / 工具）：", "新分类")
                {
                    self.data.add_branch(name);
                    self.save_data();
                    self.refresh_current_view();
                }
            }
            MenuAction::NewSubBranch(bid) => {
                if let Some(name) =
                    self.prompt_and_execute("新建小枝", "请输入小枝名称：", "子分类")
                {
                    if let Some(b) = self.data.branches.iter_mut().find(|b| b.id == bid) {
                        b.collapsed = false;
                    }
                    self.data.add_sub_branch(bid, name);
                    self.save_data();
                    self.refresh_current_view();
                }
            }
            MenuAction::ToggleCollapseBranch(bid) => {
                if let Some(collapsed) = self.data.toggle_branch_collapsed(bid) {
                    self.save_data();
                    self.refresh_current_view();
                    self.show_toast(if collapsed {
                        "已折叠主枝"
                    } else {
                        "已展开主枝"
                    });
                }
            }
            MenuAction::ReorderBranch(bid, delta) => {
                if self.data.reorder_branch(bid, delta) {
                    self.save_data();
                    self.refresh_current_view();
                    self.show_toast("已调整主枝顺序");
                }
            }
            MenuAction::ReorderSubBranch(sid, delta) => {
                if self.data.reorder_sub_branch(sid, delta) {
                    self.save_data();
                    self.refresh_current_view();
                    self.show_toast("已调整分枝顺序");
                }
            }
            MenuAction::MoveSubBranchTo(sid, target_bid) => {
                if self.data.move_sub_branch_to_branch(sid, target_bid) {
                    if let Some(b) = self.data.branches.iter_mut().find(|b| b.id == target_bid) {
                        b.collapsed = false;
                    }
                    self.save_data();
                    self.refresh_current_view();
                    self.show_toast("已迁移分枝");
                }
            }
            MenuAction::RenameBranch(nr) => match nr {
                BranchRef::MainBranch(bid) => {
                    let cur = self
                        .data
                        .branches
                        .iter()
                        .find(|b| b.id == bid)
                        .map(|b| b.name.clone())
                        .unwrap_or_default();
                    if let Some(name) =
                        self.prompt_and_execute("重命名主枝", "请输入新名称：", &cur)
                    {
                        self.data.rename_branch(bid, name);
                        self.save_data();
                        self.refresh_current_view();
                    }
                }
                BranchRef::SubBranch(sid) => {
                    let cur = self
                        .data
                        .branches
                        .iter()
                        .flat_map(|b| b.sub_branches.iter())
                        .find(|sb| sb.id == sid)
                        .map(|sb| sb.name.clone())
                        .unwrap_or_default();
                    if let Some(name) =
                        self.prompt_and_execute("重命名小枝", "请输入新名称：", &cur)
                    {
                        self.data.rename_sub_branch(sid, name);
                        self.save_data();
                        self.refresh_current_view();
                    }
                }
                BranchRef::Trunk => {}
            },
            MenuAction::DeleteBranch(nr) => {
                let changed = match nr {
                    BranchRef::MainBranch(bid) => self.data.delete_branch(bid),
                    BranchRef::SubBranch(sid) => self.data.delete_sub_branch(sid),
                    BranchRef::Trunk => false,
                };
                if changed {
                    self.save_data();
                    self.refresh_current_view();
                }
            }
            MenuAction::AddFilesTo(target) => {
                self.modal_open = true;
                let picked = rfd::FileDialog::new().pick_files();
                self.modal_open = false;
                if let Some(files) = picked {
                    let mut count = 0usize;
                    let mut skipped = 0usize;
                    let mut last_dup: Option<(String, String)> = None;
                    for p in files {
                        match self
                            .data
                            .add_item_to_target_checked(&p.to_string_lossy(), target)
                        {
                            AddItemResult::Added(_) => count += 1,
                            AddItemResult::Duplicate {
                                existing_name,
                                branch_label,
                                ..
                            } => {
                                skipped += 1;
                                last_dup = Some((existing_name, branch_label));
                            }
                            AddItemResult::InvalidTarget => {}
                        }
                    }
                    if count > 0 {
                        self.save_data();
                        self.refresh_current_view();
                    }
                    if count > 0 && skipped > 0 {
                        self.show_toast(format!("已添加 {} 项，跳过 {} 项重复", count, skipped));
                    } else if count > 0 {
                        self.show_toast(format!("已添加 {} 项", count));
                    } else if skipped == 1 {
                        if let Some((ename, blabel)) = last_dup {
                            self.show_toast(format!(
                                "已存在相同快捷方式「{}」（位于「{}」），已跳过",
                                ename, blabel
                            ));
                        }
                    } else if skipped > 1 {
                        self.show_toast(format!("已存在相同快捷方式，跳过 {} 项", skipped));
                    }
                }
            }
            MenuAction::AddFolderTo(target) => {
                self.modal_open = true;
                let picked = rfd::FileDialog::new().pick_folder();
                self.modal_open = false;
                if let Some(folder) = picked {
                    match self
                        .data
                        .add_item_to_target_checked(&folder.to_string_lossy(), target)
                    {
                        AddItemResult::Added(_) => {
                            self.save_data();
                            self.refresh_current_view();
                            self.show_toast("已添加文件夹");
                        }
                        AddItemResult::Duplicate {
                            existing_name,
                            branch_label,
                            ..
                        } => {
                            self.show_toast(format!(
                                "已存在相同快捷方式「{}」（位于「{}」），已跳过",
                                existing_name, branch_label
                            ));
                        }
                        AddItemResult::InvalidTarget => {}
                    }
                }
            }
            MenuAction::RefreshImport => {
                let summary = import_shortcuts(&mut self.data);
                self.save_data();
                self.refresh_current_view();
                let added = summary.added_desktop + summary.added_start_menu;
                if added > 0 || summary.missing_count > 0 {
                    self.show_toast(format!(
                        "刷新导入：新增 {} 项，失效 {} 项",
                        added, summary.missing_count
                    ));
                } else {
                    self.show_toast("已是最新，无新增快捷方式");
                }
            }
            MenuAction::PruneWithered => {
                let pruned = self.data.prune_withered();
                if pruned > 0 {
                    self.save_data();
                    self.refresh_current_view();
                    self.show_toast(format!("已清理 {} 片失效枯叶", pruned));
                }
            }
            MenuAction::ClearIgnored => {
                let n = self.data.clear_ignored();
                self.save_data();
                if n > 0 {
                    self.show_toast(format!("已清空 {} 条忽略记录", n));
                }
            }
            MenuAction::SetMode(m) => {
                self.data.settings.trigger_mode = m;
                self.save_data();
            }
            MenuAction::SetTheme(tid) => {
                self.data.settings.theme = tid;
                self.save_data();
                self.paint();
            }
            MenuAction::SetStarThreshold(n) => {
                self.data.settings.star_threshold = n;
                self.save_data();
                self.refresh_current_view();
                if n == 0 {
                    self.show_toast("星果阈值已设为：不限");
                } else {
                    self.show_toast(format!("星果阈值已设为：超过 {} 项", n));
                }
            }
            MenuAction::PromptStarThreshold => {
                let default_val = self.data.settings.star_threshold.to_string();
                if let Some(raw) = self.prompt_and_execute(
                    "自定义星果阈值",
                    "单枝超过多少项时聚合成星果？（填 0 表示不限）",
                    &default_val,
                ) {
                    if let Ok(parsed) = raw.trim().parse::<usize>() {
                        let val = parsed.min(999);
                        self.data.settings.star_threshold = val;
                        self.save_data();
                        self.refresh_current_view();
                        if val == 0 {
                            self.show_toast("星果阈值已设为：不限");
                        } else {
                            self.show_toast(format!("星果阈值已设为：超过 {} 项", val));
                        }
                    } else {
                        self.show_toast("请输入非负整数（0 表示不限）");
                    }
                }
            }
            MenuAction::ToggleCloseOnLaunch => {
                self.data.settings.close_on_launch = !self.data.settings.close_on_launch;
                self.save_data();
            }
            MenuAction::ToggleBranchLabels => {
                self.data.settings.show_branch_labels = !self.data.settings.show_branch_labels;
                let visible = self.data.settings.show_branch_labels;
                self.save_data();
                self.refresh_current_view();
                self.show_toast(if visible {
                    "已显示枝干名称"
                } else {
                    "已隐藏枝干名称（悬停枝干可查看）"
                });
            }
            MenuAction::ToggleLockSeed => {
                self.data.settings.lock_seed_pos = !self.data.settings.lock_seed_pos;
                self.save_data();
            }
            MenuAction::ToggleAutoStart => {
                let next = !is_auto_start_enabled();
                if set_auto_start(next) {
                    self.data.settings.auto_start = next;
                    self.save_data();
                }
            }
            MenuAction::OpenConfig => {
                self.save_data();
                shell_open(&self.config_path.to_string_lossy(), "open");
            }
            MenuAction::OpenItem(id) => {
                self.launch_item(id);
            }
            MenuAction::OpenContainingFolder(id) => {
                if let Some(it) = self.data.find_item(id).cloned() {
                    open_containing_folder(&it.path);
                }
            }
            MenuAction::RunAsAdmin(id) => {
                if let Some(it) = self.data.find_item(id).cloned() {
                    self.last_launch_at = Some(Instant::now());
                    shell_open(&it.path, "runas");
                    if self.data.settings.close_on_launch {
                        self.retract_tree();
                    }
                }
            }
            MenuAction::MoveItem(id, target) => {
                if self.data.move_item(id, target) {
                    self.save_data();
                    self.refresh_current_view();
                }
            }
            MenuAction::RenameItem(id) => {
                if let Some(cur) = self.data.find_item(id).map(|i| i.name.clone()) {
                    if let Some(name) =
                        self.prompt_and_execute("重命名别名", "请输入显示名称：", &cur)
                    {
                        self.data.rename_item(id, name);
                        self.save_data();
                        self.refresh_current_view();
                    }
                }
            }
            MenuAction::RemoveItem(id) => {
                if self.data.remove_item(id) {
                    self.save_data();
                    self.refresh_current_view();
                }
            }
            MenuAction::OpenStarSky(target) => {
                self.open_star_sky(target);
            }
            MenuAction::SummonOrCollapse => {
                if self.mode == Mode::Seed {
                    self.expand_tree(true);
                } else {
                    self.retract_tree();
                }
            }
            MenuAction::ResetSeedPos => {
                self.data.settings.seed_x = None;
                self.data.settings.seed_y = None;
                self.save_data();
                if self.mode == Mode::Seed {
                    let sz = self.seed_px_size();
                    let (sx, sy) = self.current_seed_px_pos();
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            Some(HWND_BOTTOM),
                            sx,
                            sy,
                            sz,
                            sz,
                            SWP_SHOWWINDOW | SWP_NOACTIVATE,
                        );
                    }
                    self.paint();
                }
            }
            MenuAction::Quit => unsafe {
                PostQuitMessage(0);
            },
        }
    }

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_TIMER => {
                let id = wparam.0;
                if id == TIMER_ANIM {
                    self.on_anim_tick();
                } else if id == TIMER_HOVER {
                    self.stop_hover_timer();
                    if self.mode == Mode::Seed
                        && self.data.settings.trigger_mode == TriggerMode::Hover
                        && Instant::now() >= self.hover_cool_until
                        && !self.context_menu_open
                        && !self.modal_open
                        && !self.seed_dragging
                    {
                        let mut pt = POINT::default();
                        let mut rc = RECT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                            let _ = GetWindowRect(self.hwnd, &mut rc);
                        }
                        if pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top && pt.y <= rc.bottom
                        {
                            self.expand_tree(true);
                        }
                    }
                } else if id == TIMER_OUTSIDE_WATCH {
                    if !matches!(self.mode, Mode::Tree | Mode::StarSky { .. }) {
                        self.stop_outside_watch_timer();
                        return Some(LRESULT(0));
                    }
                    let lbtn_down =
                        unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                    let rbtn_down =
                        unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                    let esc_down =
                        unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
                    let lbtn_edge = lbtn_down && !self.prev_lbtn_down;
                    let rbtn_edge = rbtn_down && !self.prev_rbtn_down;
                    let esc_edge = esc_down && !self.prev_esc_down;
                    self.prev_lbtn_down = lbtn_down;
                    self.prev_rbtn_down = rbtn_down;
                    self.prev_esc_down = esc_down;

                    if self.context_menu_open || self.modal_open || self.external_drag {
                        return Some(LRESULT(0));
                    }
                    if esc_edge {
                        let fg = unsafe { GetForegroundWindow() };
                        if fg != self.hwnd {
                            match &mut self.mode {
                                Mode::StarSky { target, search, .. } => {
                                    if !search.is_empty() {
                                        search.clear();
                                        let t = *target;
                                        self.sky_layout = build_sky_layout(&self.data, t, "");
                                        self.paint();
                                    } else {
                                        self.mode = Mode::Tree;
                                        self.anim_time = self.layout.total_dur;
                                        self.paint();
                                    }
                                }
                                Mode::Tree => self.retract_tree(),
                                _ => {}
                            }
                            return Some(LRESULT(0));
                        }
                    }
                    if (lbtn_edge || rbtn_edge)
                        && self.expanded_at.elapsed() > Duration::from_millis(180)
                    {
                        let mut pt = POINT::default();
                        let mut rc = RECT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut pt);
                            let _ = GetWindowRect(self.hwnd, &mut rc);
                        }
                        let inside_win =
                            pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom;
                        if !inside_win {
                            self.retract_tree();
                        } else if lbtn_edge && matches!(self.mode, Mode::Tree) {
                            let lx = (pt.x - rc.left) as f32 / self.scale.max(1.0);
                            let ly = (pt.y - rc.top) as f32 / self.scale.max(1.0);
                            if !self.is_point_on_tree(lx, ly) {
                                self.retract_tree();
                            }
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_APP_ICON_READY => {
                for icon in self.icon_loader.drain_ready() {
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.upload_icon(&icon.path, &icon.bgra, icon.width, icon.height);
                    }
                    self.icon_pixels
                        .insert(icon.path, (icon.bgra, icon.width, icon.height));
                }
                self.paint();
                Some(LRESULT(0))
            }
            WM_APP_DRAG => {
                self.handle_drag_events();
                Some(LRESULT(0))
            }
            WM_APP_TRAY => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP {
                    if self.mode == Mode::Seed {
                        self.expand_tree(true);
                    } else {
                        self.retract_tree();
                    }
                } else if ev == WM_RBUTTONUP {
                    self.show_tray_menu();
                }
                Some(LRESULT(0))
            }
            _ if self.taskbar_created_msg != 0 && msg == self.taskbar_created_msg => {
                self.tray.re_add();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                if new_dpi > 0.0 {
                    self.scale = new_dpi / 96.0;
                    if self.mode == Mode::Seed {
                        let sz = self.seed_px_size();
                        let (sx, sy) = self.current_seed_px_pos();
                        unsafe {
                            let _ = SetWindowPos(
                                self.hwnd,
                                None,
                                sx,
                                sy,
                                sz,
                                sz,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        self.paint();
                    } else if self.mode == Mode::Tree {
                        self.refresh_current_view();
                    }
                }
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE => {
                if let (Some(sx), Some(sy)) = (self.data.settings.seed_x, self.data.settings.seed_y) {
                    let sz = self.seed_px_size();
                    let (nx, ny) = clamp_seed_to_virtual_screen(sx.round() as i32, sy.round() as i32, sz, sz);
                    self.data.settings.seed_x = Some(nx as f32);
                    self.data.settings.seed_y = Some(ny as f32);
                    self.save_data();
                }
                if self.mode == Mode::Seed {
                    self.paint();
                } else if matches!(self.mode, Mode::Tree | Mode::StarSky { .. }) {
                    self.refresh_current_view();
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let cursor_id = if self.seed_dragging || self.dragging_leaf.is_some() || self.sky_pan_drag {
                        IDC_SIZEALL
                    } else {
                        match self.mode {
                            Mode::Seed => IDC_HAND,
                            Mode::Tree => {
                                if self.hovered_leaf.is_some()
                                    || self.hovered_star.is_some()
                                    || self.hovered_branch.is_some()
                                {
                                    IDC_HAND
                                } else {
                                    IDC_ARROW
                                }
                            }
                            Mode::StarSky { .. } => {
                                if self.sky_hovered_star.is_some() || self.sky_hover_back {
                                    IDC_HAND
                                } else {
                                    IDC_ARROW
                                }
                            }
                            Mode::Retracting => IDC_ARROW,
                        }
                    };
                    unsafe {
                        if let Ok(cur) = LoadCursorW(None, cursor_id) {
                            SetCursor(Some(cur));
                        }
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_APP_SUMMON => {
                if self.mode == Mode::Seed {
                    self.expand_tree(true);
                } else {
                    unsafe {
                        let _ = SetForegroundWindow(self.hwnd);
                    }
                }
                Some(LRESULT(0))
            }
            WM_HOTKEY => {
                if wparam.0 as i32 == HOTKEY_ID {
                    if self.mode == Mode::Seed {
                        self.expand_tree(true);
                    } else {
                        self.retract_tree();
                    }
                }
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                let active_state = (wparam.0 & 0xFFFF) as u32;
                let suppress_for_launch = !self.data.settings.close_on_launch
                    && self
                        .last_launch_at
                        .map(|t| t.elapsed() < Duration::from_millis(1600))
                        .unwrap_or(false);
                if active_state == WA_INACTIVE
                    && !suppress_for_launch
                    && matches!(self.mode, Mode::Tree | Mode::StarSky { .. })
                    && !self.context_menu_open
                    && !self.modal_open
                    && !self.external_drag
                    && self.expanded_at.elapsed() > Duration::from_millis(180)
                {
                    self.retract_tree();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 as i16) as f32 / self.scale;
                let ly = ((lparam.0 >> 16) as i16) as f32 / self.scale;
                match &mut self.mode {
                    Mode::Seed => {
                        if !self.seed_hovered {
                            self.seed_hovered = true;
                            unsafe {
                                let mut tme = TRACKMOUSEEVENT {
                                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_LEAVE,
                                    hwndTrack: self.hwnd,
                                    dwHoverTime: 0,
                                };
                                let _ = TrackMouseEvent(&mut tme);
                            }
                            if self.data.settings.trigger_mode == TriggerMode::Hover
                                && Instant::now() >= self.hover_cool_until
                                && self.pressed_leaf != Some(u64::MAX)
                            {
                                self.start_hover_timer();
                            }
                            self.start_anim_timer();
                        }
                        if self.pressed_leaf == Some(u64::MAX) && !self.data.settings.lock_seed_pos {
                            let mut cur = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut cur);
                            }
                            let dx = cur.x - self.seed_down_screen.x;
                            let dy = cur.y - self.seed_down_screen.y;
                            if !self.seed_dragging && (dx * dx + dy * dy) > 16 {
                                self.seed_dragging = true;
                                self.stop_hover_timer();
                            }
                            if self.seed_dragging {
                                let sz = self.seed_px_size();
                                let (nx, ny) = clamp_seed_to_virtual_screen(
                                    self.seed_origin_px.x + dx,
                                    self.seed_origin_px.y + dy,
                                    sz,
                                    sz,
                                );
                                self.seed_drag_pos = Some((nx, ny));
                                self.paint();
                            }
                        }
                    }
                    Mode::Tree => {
                        if self.trunk_drag_pending {
                            let mut cur = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut cur);
                            }
                            let dx = cur.x - self.seed_down_screen.x;
                            let dy = cur.y - self.seed_down_screen.y;
                            if (dx * dx + dy * dy) > 36 {
                                self.trunk_drag_pending = false;
                                self.trunk_clicked = false;
                                let (sx, sy) = self.current_seed_px_pos();
                                self.finish_collapse_to_seed();
                                self.seed_origin_px = POINT { x: sx, y: sy };
                                self.seed_dragging = true;
                                self.pressed_leaf = Some(u64::MAX);
                                let sz = self.seed_px_size();
                                let (nx, ny) = clamp_seed_to_virtual_screen(sx + dx, sy + dy, sz, sz);
                                self.seed_drag_pos = Some((nx, ny));
                                unsafe {
                                    SetCapture(self.hwnd);
                                }
                                self.paint();
                                return Some(LRESULT(0));
                            }
                        }
                        if let Some(_lid) = self.pressed_leaf {
                            let dx = lx - self.leaf_down_pt.0;
                            let dy = ly - self.leaf_down_pt.1;
                            if self.dragging_leaf.is_none() && (dx * dx + dy * dy) > 49.0 {
                                self.dragging_leaf = self.pressed_leaf;
                                self.start_anim_timer();
                            }
                            if self.dragging_leaf.is_some() {
                                self.drag_cursor = (lx, ly);
                                self.paint();
                                return Some(LRESULT(0));
                            }
                        }
                        let new_leaf = self.hit_leaf(lx, ly);
                        let new_star = if new_leaf.is_none() {
                            self.hit_star_fruit(lx, ly)
                        } else {
                            None
                        };
                        let new_branch = if new_leaf.is_none() && new_star.is_none() {
                            self.hit_branch(lx, ly)
                        } else {
                            None
                        };
                        if new_leaf != self.hovered_leaf
                            || new_star != self.hovered_star
                            || new_branch != self.hovered_branch
                        {
                            self.hovered_leaf = new_leaf;
                            self.hovered_star = new_star;
                            self.hovered_branch = new_branch;
                            self.start_anim_timer();
                            self.paint();
                        }
                    }
                    Mode::StarSky {
                        pan_x,
                        pan_y,
                        zoom,
                        ..
                    } => {
                        if self.sky_pan_drag {
                            *pan_x = self.sky_pan_origin.0 + (lx - self.sky_pan_start.0) / *zoom;
                            *pan_y = self.sky_pan_origin.1 + (ly - self.sky_pan_start.1) / *zoom;
                            self.paint();
                        } else {
                            let hov_back = lx < 185.0 && ly < 56.0;
                            let hov_star = if hov_back {
                                None
                            } else {
                                self.sky_hit_star(lx, ly)
                            };
                            if hov_back != self.sky_hover_back || hov_star != self.sky_hovered_star {
                                self.sky_hover_back = hov_back;
                                self.sky_hovered_star = hov_star;
                                self.paint();
                            }
                        }
                    }
                    Mode::Retracting => {}
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if self.mode == Mode::Seed {
                    self.seed_hovered = false;
                    self.stop_hover_timer();
                    self.paint();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 as i16) as f32 / self.scale;
                let ly = ((lparam.0 >> 16) as i16) as f32 / self.scale;
                match self.mode {
                    Mode::Seed => {
                        self.stop_hover_timer();
                        let mut cur = POINT::default();
                        unsafe {
                            let _ = GetCursorPos(&mut cur);
                            SetCapture(self.hwnd);
                        }
                        let (sx, sy) = self.seed_drag_pos.unwrap_or_else(|| self.current_seed_px_pos());
                        self.seed_down_screen = cur;
                        self.seed_origin_px = POINT { x: sx, y: sy };
                        self.seed_dragging = false;
                        self.pressed_leaf = Some(u64::MAX);
                    }
                    Mode::Tree => {
                        if let Some(lid) = self.hit_leaf(lx, ly) {
                            self.pressed_leaf = Some(lid);
                            self.leaf_down_pt = (lx, ly);
                            self.drag_cursor = (lx, ly);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        } else if self.hit_star_fruit(lx, ly).is_none()
                            && (self.is_point_near_trunk_root(lx, ly)
                                || self.hit_branch(lx, ly) == Some(BranchRef::Trunk))
                        {
                            self.trunk_clicked = true;
                            if !self.data.settings.lock_seed_pos {
                                let mut cur = POINT::default();
                                unsafe {
                                    let _ = GetCursorPos(&mut cur);
                                    SetCapture(self.hwnd);
                                }
                                self.seed_down_screen = cur;
                                self.trunk_drag_pending = true;
                            }
                        }
                    }
                    Mode::StarSky { pan_x, pan_y, .. } => {
                        if lx < 185.0 && ly < 56.0 {
                            self.mode = Mode::Tree;
                            self.anim_time = self.layout.total_dur;
                            self.paint();
                        } else if self.sky_hit_star(lx, ly).is_none() {
                            self.sky_pan_drag = true;
                            self.sky_pan_start = (lx, ly);
                            self.sky_pan_origin = (pan_x, pan_y);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        }
                    }
                    Mode::Retracting => {}
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let lx = (lparam.0 as i16) as f32 / self.scale;
                let ly = ((lparam.0 >> 16) as i16) as f32 / self.scale;
                unsafe {
                    let _ = ReleaseCapture();
                }
                match self.mode {
                    Mode::Seed => {
                        let was_drag = self.seed_dragging;
                        let final_pos = self.seed_drag_pos.take();
                        self.seed_dragging = false;
                        self.pressed_leaf = None;
                        if was_drag {
                            if let Some((nx, ny)) = final_pos {
                                self.data.settings.seed_x = Some(nx as f32);
                                self.data.settings.seed_y = Some(ny as f32);
                            } else {
                                let mut rc = RECT::default();
                                unsafe {
                                    let _ = GetWindowRect(self.hwnd, &mut rc);
                                }
                                self.data.settings.seed_x = Some(rc.left as f32);
                                self.data.settings.seed_y = Some(rc.top as f32);
                            }
                            self.save_data();
                            self.paint();
                        } else if self.data.settings.trigger_mode == TriggerMode::Click {
                            self.expand_tree(true);
                        }
                    }
                    Mode::Tree => {
                        self.trunk_drag_pending = false;
                        let was_trunk_click = self.trunk_clicked;
                        self.trunk_clicked = false;
                        let dragged = self.dragging_leaf.take();
                        let pressed = self.pressed_leaf.take();
                        if let Some(lid) = dragged {
                            if let Some((nr, _, _)) = self.nearest_drop_target(lx, ly, false) {
                                if let Some(target) = Self::drop_target_from_ref(nr) {
                                    self.data.move_item(lid, target);
                                    self.save_data();
                                    self.refresh_current_view();
                                    return Some(LRESULT(0));
                                }
                            }
                            self.paint();
                        } else if let Some(lid) = pressed {
                            self.launch_item(lid);
                        } else if let Some(sidx) = self.hit_star_fruit(lx, ly) {
                            if let Some(sf) = self.layout.star_fruits.get(sidx).cloned() {
                                self.open_star_sky(sf.target);
                            }
                        } else if was_trunk_click {
                            self.retract_tree();
                        } else if let Some(BranchRef::MainBranch(bid)) = self.hit_branch(lx, ly) {
                            self.data.toggle_branch_collapsed(bid);
                            self.save_data();
                            self.refresh_current_view();
                        } else if self.hit_branch(lx, ly).is_none() {
                            self.retract_tree();
                        }
                    }
                    Mode::StarSky { .. } => {
                        if self.sky_pan_drag {
                            self.sky_pan_drag = false;
                        } else if let Some(sid) = self.sky_hit_star(lx, ly) {
                            self.launch_item(sid);
                        }
                    }
                    Mode::Retracting => {}
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let lx = (lparam.0 as i16) as f32 / self.scale;
                let ly = ((lparam.0 >> 16) as i16) as f32 / self.scale;
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                match self.mode {
                    Mode::Seed => {
                        self.stop_hover_timer();
                        self.show_seed_or_trunk_menu(pt.x, pt.y);
                    }
                    Mode::Tree => {
                        if let Some(lid) = self.hit_leaf(lx, ly) {
                            self.show_item_menu(pt.x, pt.y, lid);
                        } else if let Some(sidx) = self.hit_star_fruit(lx, ly) {
                            if let Some(sf) = self.layout.star_fruits.get(sidx).cloned() {
                                self.open_star_sky(sf.target);
                            }
                        } else if let Some(nr) = self.hit_branch(lx, ly) {
                            self.show_branch_menu(pt.x, pt.y, nr);
                        } else {
                            self.show_seed_or_trunk_menu(pt.x, pt.y);
                        }
                    }
                    Mode::StarSky { .. } => {
                        if let Some(sid) = self.sky_hit_star(lx, ly) {
                            self.show_item_menu(pt.x, pt.y, sid);
                        }
                    }
                    Mode::Retracting => {}
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                if let Mode::StarSky {
                    target,
                    pan_x,
                    pan_y,
                    zoom,
                    search,
                } = self.mode.clone()
                {
                    let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                    let factor = if delta > 0.0 { 1.14 } else { 1.0 / 1.14 };
                    let next_zoom = (zoom * factor).clamp(0.45, 2.6);

                    let screen_x = (lparam.0 as i16) as i32;
                    let screen_y = ((lparam.0 >> 16) as i16) as i32;
                    let lx = (screen_x - self.work_px.left) as f32 / self.scale;
                    let ly = (screen_y - self.work_px.top) as f32 / self.scale;
                    let logical_w = (self.work_px.right - self.work_px.left) as f32 / self.scale;
                    let logical_h = (self.work_px.bottom - self.work_px.top) as f32 / self.scale;
                    let wx = (lx - logical_w * 0.5) / zoom - pan_x;
                    let wy = (ly - (logical_h * 0.5 + 24.0)) / zoom - pan_y;
                    let next_pan_x = (lx - logical_w * 0.5) / next_zoom - wx;
                    let next_pan_y = (ly - (logical_h * 0.5 + 24.0)) / next_zoom - wy;

                    self.mode = Mode::StarSky {
                        target,
                        pan_x: next_pan_x,
                        pan_y: next_pan_y,
                        zoom: next_zoom,
                        search,
                    };
                    self.paint();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                match &mut self.mode {
                    Mode::Tree => {
                        if vk == VK_ESCAPE.0 {
                            self.retract_tree();
                        } else if vk == b'F' as u16
                            && unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
                        {
                            self.open_star_sky(StarSkyTarget::AllBranches);
                        }
                    }
                    Mode::StarSky { target, search, .. } => {
                        if vk == VK_ESCAPE.0 {
                            if !search.is_empty() {
                                search.clear();
                                let t = *target;
                                self.sky_layout = build_sky_layout(&self.data, t, "");
                                self.paint();
                            } else {
                                self.mode = Mode::Tree;
                                self.anim_time = self.layout.total_dur;
                                self.paint();
                            }
                        } else if vk == VK_BACK.0 {
                            if search.pop().is_some() {
                                let t = *target;
                                let q = search.clone();
                                self.sky_layout = build_sky_layout(&self.data, t, &q);
                                self.paint();
                            }
                        } else if vk == VK_RETURN.0 {
                            if let Some(first) =
                                self.sky_layout.stars.iter().find(|s| s.matches_search)
                            {
                                let id = first.item_id;
                                self.launch_item(id);
                            }
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                let ch = std::char::from_u32(wparam.0 as u32);
                if let Some(c) = ch {
                    if !c.is_control() {
                        match &mut self.mode {
                            Mode::StarSky { target, search, .. } => {
                                search.push(c);
                                let t = *target;
                                let q = search.clone();
                                self.sky_layout = build_sky_layout(&self.data, t, &q);
                                self.paint();
                            }
                            Mode::Tree if self.dragging_leaf.is_none() && !self.modal_open => {
                                self.open_star_sky_with_query(
                                    StarSkyTarget::AllBranches,
                                    c.to_string(),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_ID);
                let _ = RevokeDragDrop(self.hwnd);
                PostQuitMessage(0);
                Some(LRESULT(0))
            },
            _ => None,
        }
    }
}

enum MenuItemSpec {
    Separator,
    Command {
        label: String,
        checked: bool,
        action: MenuAction,
    },
    SubMenu {
        label: String,
        children: Vec<MenuItemSpec>,
    },
}

fn seg_dist(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let denom = dx * dx + dy * dy;
    let t = if denom <= 0.0001 {
        0.0
    } else {
        (((px - x1) * dx + (py - y1) * dy) / denom).clamp(0.0, 1.0)
    };
    ((px - (x1 + t * dx)).powi(2) + (py - (y1 + t * dy)).powi(2)).sqrt()
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if !ptr.is_null() {
        if let Some(res) = (*ptr).handle_message(msg, wparam, lparam) {
            return res;
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run_app() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);

        let mutex_name = w!("Local\\CanopyDesktopTreeSingleInstance");
        let _mutex = CreateMutexW(None, false, mutex_name);
        if windows::Win32::Foundation::GetLastError()
            == windows::Win32::Foundation::ERROR_ALREADY_EXISTS
        {
            if let Ok(existing) = FindWindowW(w!("CanopyTreeWindowClass"), None) {
                if !existing.is_invalid() {
                    let _ = PostMessageW(Some(existing), WM_APP_SUMMON, WPARAM(0), LPARAM(0));
                }
            }
            OleUninitialize();
            return;
        }

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let cls = w!("CanopyTreeWindowClass");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let config_path = resolve_config_path();
        let (mut data, is_first_run, deduped) = AppData::load_from_with_info(&config_path);
        if is_first_run {
            import_shortcuts(&mut data);
            let _ = data.save_to(&config_path);
        } else if deduped > 0 {
            let _ = data.save_to(&config_path);
        }

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls,
            w!("Canopy"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            112,
            112,
            None,
            None,
            Some(hinst),
            None,
        )
        .expect("failed to create Canopy window");

        let scale = window_scale(hwnd);
        let seed_surface = SeedSurface::new();
        let icon_loader = IconLoader::spawn(hwnd);
        let tray = TrayIcon::new(hwnd);
        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));

        let (drag_tx, drag_rx) = mpsc::channel::<DragEvent>();
        let drop_target: windows::Win32::System::Ole::IDropTarget =
            CanopyDropTarget::new(hwnd, drag_tx).into();
        let _ = RegisterDragDrop(hwnd, &drop_target);

        let _ = RegisterHotKey(
            Some(hwnd),
            HOTKEY_ID,
            HOT_KEY_MODIFIERS(data.settings.hotkey_mod | 0x4000),
            data.settings.hotkey_vk,
        );

        let (work_px, _) = monitor_work_from_point(POINT { x: 0, y: 0 });
        let mut app = Box::new(App {
            hwnd,
            config_path,
            data,
            seed_surface,
            renderer: None,
            icon_pixels: HashMap::new(),
            icon_loader,
            drag_rx,
            tray,
            taskbar_created_msg,
            mode: Mode::Seed,
            layout: TreeLayout::default(),
            sky_layout: SkyLayout::default(),
            work_px,
            scale,
            seed_hovered: false,
            seed_dragging: false,
            seed_down_screen: POINT::default(),
            seed_origin_px: POINT::default(),
            seed_drag_pos: None,
            trunk_drag_pending: false,
            trunk_clicked: false,
            hover_cool_until: Instant::now(),
            anim_time: 0.0,
            wall_time: 0.0,
            last_tick: Instant::now(),
            expanded_at: Instant::now(),
            last_launch_at: None,
            hovered_leaf: None,
            hovered_star: None,
            hovered_branch: None,
            leaf_scales: HashMap::new(),
            leaf_vel: HashMap::new(),
            pressed_leaf: None,
            leaf_down_pt: (0.0, 0.0),
            dragging_leaf: None,
            drag_cursor: (0.0, 0.0),
            external_drag: false,
            sky_pan_drag: false,
            sky_pan_start: (0.0, 0.0),
            sky_pan_origin: (0.0, 0.0),
            sky_hovered_star: None,
            sky_hover_back: false,
            toast: None,
            context_menu_open: false,
            modal_open: false,
            anim_timer_on: false,
            hover_timer_on: false,
            outside_timer_on: false,
            prev_lbtn_down: false,
            prev_rbtn_down: false,
            prev_esc_down: false,
        });

        let sz = app.seed_px_size();
        let (sx, sy) = app.current_seed_px_pos();
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            sx,
            sy,
            sz,
            sz,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );

        let app_ptr = &mut *app as *mut App;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);
        app.paint();
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
        drop(app);
        OleUninitialize();
    }
}

pub fn export_preview(out_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    unsafe {
        let _ = OleInitialize(None);
    }

    let mut data = AppData::default();
    let desktop_id = data.ensure_inbox_branch(crate::model::InboxSource::Desktop);
    let start_menu_id = data.ensure_inbox_branch(crate::model::InboxSource::StartMenu);
    let work_id = data.add_branch("工作");
    let dev_sub = data.add_sub_branch(work_id, "开发").unwrap();
    let docs_sub = data.add_sub_branch(work_id, "文档").unwrap();

    let samples = [
        (r"C:\Windows\notepad.exe", DropTargetNode::MainBranch(desktop_id), "记事本"),
        (r"C:\Windows\explorer.exe", DropTargetNode::MainBranch(desktop_id), "文件资源管理器"),
        (r"C:\Windows\System32\cmd.exe", DropTargetNode::SubBranch(dev_sub), "命令提示符"),
        (r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", DropTargetNode::SubBranch(dev_sub), "PowerShell"),
        (r"C:\Windows\System32\calc.exe", DropTargetNode::MainBranch(desktop_id), "计算器"),
        (r"C:\Windows\regedit.exe", DropTargetNode::MainBranch(desktop_id), "注册表"),
        (r"C:\Windows\System32\drivers\etc\hosts", DropTargetNode::SubBranch(docs_sub), "hosts 配置"),
        (r"C:\Windows", DropTargetNode::SubBranch(docs_sub), "Windows 目录"),
        (r"C:\NonExistent\BrokenApp.exe", DropTargetNode::MainBranch(desktop_id), "已失效快捷方式"),
    ];
    for (p, target, alias) in samples {
        if let Some(id) = data.add_item_to_target(p, target) {
            data.rename_item(id, alias);
        }
    }

    // Add 18 shortcuts into 开始菜单 main branch to demonstrate the Star Fruit + Starry Sky constellation view
    let star_names = [
        ("VS Code", r"C:\Windows\System32\notepad.exe"),
        ("Windows Terminal", r"C:\Windows\System32\cmd.exe"),
        ("PowerShell 7", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
        ("Control Panel", r"C:\Windows\System32\control.exe"),
        ("Task Manager", r"C:\Windows\System32\taskmgr.exe"),
        ("Registry Editor", r"C:\Windows\regedit.exe"),
        ("Snipping Tool", r"C:\Windows\System32\SnippingTool.exe"),
        ("Remote Desktop", r"C:\Windows\System32\mstsc.exe"),
        ("Paint", r"C:\Windows\System32\mspaint.exe"),
        ("Calculator", r"C:\Windows\System32\calc.exe"),
        ("Device Manager", r"C:\Windows\System32\devmgmt.msc"),
        ("Services", r"C:\Windows\System32\services.msc"),
        ("Resource Monitor", r"C:\Windows\System32\perfmon.exe"),
        ("System Info", r"C:\Windows\System32\msinfo32.exe"),
        ("Character Map", r"C:\Windows\System32\charmap.exe"),
        ("Disk Cleanup", r"C:\Windows\System32\cleanmgr.exe"),
        ("Magnifier", r"C:\Windows\System32\magnify.exe"),
        ("Narrator", r"C:\Windows\System32\narrator.exe"),
    ];
    for (i, (label, real_path)) in star_names.iter().enumerate() {
        let id = data.alloc_id();
        if let Some(sm_branch) = data.branches.iter_mut().find(|b| b.id == start_menu_id) {
            sm_branch.items.push(LeafItem {
                id,
                name: label.to_string(),
                path: format!("{}#{}", real_path, i),
                kind: ItemKind::AppShortcut,
                missing: false,
            });
        }
    }
    data.refresh_missing_flags();
    // Fix missing flag on synthetic star paths whose real base path exists
    for b in &mut data.branches {
        for it in &mut b.items {
            if let Some((base, _)) = it.path.split_once('#') {
                it.missing = !Path::new(base).exists();
            }
        }
        for sb in &mut b.sub_branches {
            for it in &mut sb.items {
                if let Some((base, _)) = it.path.split_once('#') {
                    it.missing = !Path::new(base).exists();
                }
            }
        }
    }

    let mut seed_surface = SeedSurface::new();
    let mut renderer = Renderer::new().map_err(|e| format!("{e:?}"))?;
    // Preload real shell icons
    let mut loaded_paths = std::collections::HashSet::new();
    for (p, _, _) in samples {
        if loaded_paths.insert(p.to_string()) {
            if let Some((bgra, w, h)) = extract_icon_bgra(p, 64) {
                renderer.upload_icon(p, &bgra, w, h);
            }
        }
    }
    for (i, (_, real_path)) in star_names.iter().enumerate() {
        let key = format!("{}#{}", real_path, i);
        if let Some((bgra, w, h)) = extract_icon_bgra(real_path, 64) {
            renderer.upload_icon(&key, &bgra, w, h);
        }
    }

    let pal = palette_for(data.settings.theme);

    // 1. seed.png (rendered via pure-Rust SeedSurface)
    seed_surface.render_seed(None, 0, 0, SEED_LOGICAL, 1.0, &pal, 0.8, true);
    seed_surface
        .save_png(&out_dir.join("seed.png"))
        .map_err(|e| e.to_string())?;

    // 2. Multi-scenario tree previews (bottom-right, top-left, compact 960x600)
    let scenarios = [
        ("tree_br.png", 1440.0_f32, 900.0_f32, 1440.0 - 160.0, 900.0 - 72.0),
        ("tree_tl.png", 1440.0_f32, 900.0_f32, 86.0, 78.0),
        ("tree_compact.png", 960.0_f32, 600.0_f32, 960.0 - 72.0, 600.0 - 54.0),
    ];
    for (fname, w, h, ax, ay) in scenarios {
        let layout = build_tree_layout(&data, w, h, ax, ay);
        let mut leaf_scales = HashMap::new();
        for l in &layout.leaves {
            leaf_scales.insert(l.item_id, 1.0);
        }
        let hov_leaf = layout.leaves.first().map(|l| l.item_id);
        if let Some(hid) = hov_leaf {
            leaf_scales.insert(hid, 1.22);
        }
        renderer.render_tree(
            None,
            0,
            0,
            &TreeRenderState {
                layout: &layout,
                palette: &pal,
                anim_time: layout.total_dur + 0.1,
                wall_time: 1.2,
                hovered_leaf: hov_leaf,
                hovered_star: None,
                hovered_branch: None,
                leaf_scales: &leaf_scales,
                external_drag: false,
                drag_visual: None,
                scale: 1.0,
                logical_w: w,
                logical_h: h,
                toast: if fname == "tree_br.png" {
                    Some(("已整理 9 项快捷方式与文件", 0.92))
                } else {
                    None
                },
            },
        );
        renderer
            .save_png(&out_dir.join(fname))
            .map_err(|e| e.to_string())?;
    }

    // 3. starsky.png
    let w = 1440.0_f32;
    let h = 900.0_f32;
    let sky = build_sky_layout(&data, StarSkyTarget::MainBranch(start_menu_id), "");
    let hov_star = sky.stars.first().map(|s| s.item_id);
    renderer.render_star_sky(
        None,
        0,
        0,
        &SkyRenderState {
            sky: &sky,
            palette: &pal,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            hovered_star: hov_star,
            hover_back: false,
            search_query: "",
            scale: 1.0,
            logical_w: w,
            logical_h: h,
            wall_time: 1.2,
            toast: None,
        },
    );
    renderer
        .save_png(&out_dir.join("starsky.png"))
        .map_err(|e| e.to_string())?;

    unsafe {
        OleUninitialize();
    }
    Ok(())
}
