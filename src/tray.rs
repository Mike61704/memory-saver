// System tray icon — hand-rolled Win32 Shell_NotifyIcon (v0.4.3, Mike 12-13).
// No new crates: windows-rs was already a dependency, the app stays offline.
//
// UX contract (Mike's words): "a button to the left of the close button that
// would minimize the program to the tray" + it must come back.
//   left-click tray icon  -> restore the window(s) that were open at minimize
//   right-click tray icon -> Open / Quit menu
// Hide/show goes through DIRECT ShowWindow calls, never eframe's
// ViewportCommand::Visible: a hidden window may stop running update(), and a
// command queued into a stalled loop could strand the app in the tray.
// ShowWindow is synchronous and winit re-queries IsWindowVisible live.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumWindows, GetCursorPos, GetMessageW, GetWindowTextW,
    GetWindowThreadProcessId, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    ShowWindow, TrackPopupMenu, TranslateMessage, WNDCLASSEXW, WM_CLOSE, WM_CONTEXTMENU,
    WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, HWND_MESSAGE, MF_STRING, MSG,
    SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNA, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};

const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1
const TRAY_ID: u32 = 0x5A5;
const CARD_TITLE: &str = "Memory Saver";
const PV_TITLE: &str = "Preview \u{2014} process tiers"; // process-tier preview window title

/// which window(s) were visible when we minimized — restore exactly those
static PV_WAS_OPEN: AtomicBool = AtomicBool::new(false);

fn nid_for(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: TRAY_ID,
        ..Default::default()
    }
}

/// Spawn the tray thread. The icon appears at launch and lives as long as the
/// process — the daemon keeps freeing RAM behind the scenes either way.
pub fn spawn() {
    std::thread::spawn(|| unsafe {
        let hmod = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        let hinst = HINSTANCE(hmod.0);
        let cls = w!("MSaveTrayWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: cls,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return;
        }
        // message-only window: invisible, never painted, receives our callback msg
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cls,
            cls,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinst,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };
        // explorer's tray can lag behind process start at boot — retry
        for attempt in 0..5 {
            let mut nid = nid_for(hwnd);
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY;
            let icon = match crate::hicon_from_rgba(crate::TRAY_ICON_RGBA, 16) {
                Some(h) => h,
                None => return,
            };
            nid.hIcon = icon;
            for (i, c) in "Memory Saver — click to open".encode_utf16().take(127).enumerate() {
                nid.szTip[i] = c;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                // v4 gives us NIN_SELECT (clean single-click) instead of the
                // legacy click+dblclick dance that fires show twice
                let mut v = nid_for(hwnd);
                v.uFlags = NIF_MESSAGE;
                v.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                Shell_NotifyIconW(NIM_SETVERSION, &v);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(800 * (attempt + 1)));
        }
        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid_for(hwnd));
        let _ = DestroyWindow(hwnd);
    });
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_TRAY => {
            // NOTIFYICON_VERSION_4 packs the event into LOWORD(lParam) and the
            // cursor X into HIWORD — matching the whole dword (the original
            // bug) made real clicks invisible; only synthetic 0x400 matched.
            // v4 events: NIN_SELECT (left), WM_CONTEXTMENU (right).
            // Legacy fallbacks: the raw mouse messages, also in LOWORD.
            match (lp.0 & 0xFFFF) as u32 {
                NIN_SELECT | WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_windows(),
                WM_CONTEXTMENU | WM_RBUTTONUP => tray_menu(h),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid_for(h));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// EnumWindows that includes hidden windows (FindWindowW skips hidden — our
/// whole point is finding a hidden window). Same title-match + own-pid guard
/// and the same "ignore EnumWindows' Err on early stop" rule as fix_hwnd.
struct Hunt {
    title: &'static str,
    pid: u32,
    out: Option<HWND>,
}
unsafe extern "system" fn hunt_cb(h: HWND, lp: LPARAM) -> BOOL {
    let hunt = &mut *(lp.0 as *mut Hunt);
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid != hunt.pid {
        return BOOL(1);
    }
    let mut buf = [0u16; 64];
    if GetWindowTextW(h, &mut buf) > 0 {
        let s = String::from_utf16_lossy(&buf);
        if s.starts_with(hunt.title) {
            hunt.out = Some(h);
            return BOOL(0); // stop enumerating
        }
    }
    BOOL(1)
}
pub fn find_by_title(title: &'static str) -> Option<HWND> {
    unsafe {
        let mut hunt = Hunt {
            title,
            pid: GetCurrentProcessId(),
            out: None,
        };
        // NB: EnumWindows returns Err when our callback stopped it early —
        // that is SUCCESS here. .ok()? once turned every find into a None.
        let _ = EnumWindows(Some(hunt_cb), LPARAM(&mut hunt as *mut _ as isize));
        hunt.out
    }
}

/// minimize button: hide card (and preview if it was open); tray keeps living
pub fn minimize(hide_preview: bool) {
    PV_WAS_OPEN.store(hide_preview, Relaxed);
    unsafe {
        if let Some(card) = find_by_title(CARD_TITLE) {
            let _ = ShowWindow(card, SW_HIDE);
        }
        if hide_preview {
            if let Some(pv) = find_by_title(PV_TITLE) {
                let _ = ShowWindow(pv, SW_HIDE);
            }
        }
    }
}

unsafe fn show_windows() {
    if let Some(card) = find_by_title(CARD_TITLE) {
        let _ = ShowWindow(card, SW_RESTORE);
        let _ = ShowWindow(card, SW_SHOW);
        let _ = SetForegroundWindow(card);
        if PV_WAS_OPEN.swap(false, Relaxed) {
            if let Some(pv) = find_by_title(PV_TITLE) {
                // SW_SHOWNA: bring the list back without stealing the card's focus
                let _ = ShowWindow(pv, SW_SHOWNA);
            }
        }
    }
}

unsafe fn tray_menu(h: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open Memory Saver"));
    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Quit"));
    // without this the popup sticks around after clicking away (classic tray bug)
    let _ = SetForegroundWindow(h);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    // TPM_RETURNCMD blocks and hands back the picked id — no WM_COMMAND plumbing
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        h,
        None,
    );
    let _ = DestroyMenu(menu);
    match cmd.0 {
        1 => show_windows(),
        2 => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid_for(h));
            if let Some(card) = find_by_title(CARD_TITLE) {
                let _ = PostMessageW(card, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        _ => {}
    }
}
