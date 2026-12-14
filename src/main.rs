// Memory Saver — M1.5: modernized state-A window per Mike's 12-12 feedback:
// bigger right-hand text, centered "Free up" label, less bare (gradient bar with
// glow, quartile ticks, rounded card, live dot). Design ref: docs/mockups/mockups.html.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod daemon;
mod tray;
use daemon::{classify, Overrides, ProcInfo, Tier};
use eframe::egui;
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

// LWA_COLORKEY hole color. (254,0,254) not (255,0,255): egui AA edge pixels blend toward
// the black clear and can land on pure fuchsia mid-blend, which would punch speckle holes;
// 254,0,254 is unreachable from any blend of our palette with black.
const KEY: egui::Color32 = egui::Color32::from_rgb(254, 0, 254);

struct AppState {
    btn_t: f32,
    hover_timer: std::time::Instant,
    show_preview: bool,
    freeup_flash: Option<std::time::Instant>,
    free_msg: Option<String>,
    force_until: Option<std::time::Instant>,
    free_taps: Option<std::time::Instant>,
    // M4+ (Mike 12-13): blue-only reclaims pennies on 128 GB; AGGRESSIVE mode
    // also WM_CLOSEs windowed Gray apps untouched for idle_secs (busy or not).
    aggr: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // M4 results feedback (Mike 12-13): every click explains itself on the card
    // AND persists as a "last run" line in the preview.
    free_note: std::sync::Arc<std::sync::Mutex<String>>,
    // preview window IPC (borderless rewrite 12-13): its own ✕, EMERGENCY arm/fire
    pv_close: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // pin-to-card fires once per open, not every repaint (per-second re-pin
    // was teleporting the window back mid-drag, 12-13)
    pv_pin: bool,
    pv_rounded: std::sync::Arc<std::sync::atomic::AtomicBool>,
    emg_request: std::sync::Arc<std::sync::atomic::AtomicBool>,
    emg_armed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    emg_state: std::sync::Arc<std::sync::Mutex<(usize, u64, Option<std::time::Instant>)>>,
    procs: Vec<ProcInfo>,
    overrides: daemon::Overrides,
    toggles: std::sync::Arc<std::sync::Mutex<Vec<(String, bool)>>>,
    // idle detector state (M2 close-out 12-13)
    psys: System,
    fg_last: std::collections::HashMap<u32, std::time::Instant>,
    // smoothed cpu (ema, percent) per pid: instant cpu flickers over the idle
    // floor when apps do periodic background work (chrome fetch, updaters) —
    // blue must require SUSTAINED quiet (M4 click-test 12-13).
    cpu_ema: std::collections::HashMap<u32, f32>,
    boot: std::time::Instant,
    last_sig: String,
    used_gb: f64,
    total_gb: f64,
    shown_frac: f32,
    last_refresh: std::time::Instant,
    // physical-px offset from window outer top-left to the cursor, fixed at grab time
    grab_offset: Option<egui::Vec2>,
    // one-shot Win32 transparency/corner fix (needs a UI thread + visible window)
    hwnd_fixed: bool,
}

impl AppState {
    fn new() -> Self {
        let mut app = Self {
            btn_t: 0.0,
            show_preview: false,
            freeup_flash: None,
            free_msg: None,
            force_until: None,
            free_taps: None,
            aggr: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(load_aggressive())),
            free_note: std::sync::Arc::new(std::sync::Mutex::new(String::new())),
            pv_close: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            pv_pin: false,
            pv_rounded: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            emg_request: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            emg_armed: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            emg_state: std::sync::Arc::new(std::sync::Mutex::new((0, 0, None))),
            procs: Vec::new(),
            overrides: daemon::Overrides::load(),
            toggles: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            psys: System::new_with_specifics(
                RefreshKind::nothing()
                    .with_processes(sysinfo::ProcessRefreshKind::nothing().with_memory().with_cpu()),
            ),
            fg_last: std::collections::HashMap::new(),
            cpu_ema: std::collections::HashMap::new(),
            boot: std::time::Instant::now(),
            last_sig: String::new(),
            hover_timer: std::time::Instant::now(),
            used_gb: 0.0,
            total_gb: 1.0,
            shown_frac: 0.0,
            last_refresh: std::time::Instant::now() - std::time::Duration::from_secs(1),
            grab_offset: None,
            hwnd_fixed: false,
        };
        app.sample();
        app.shown_frac = (app.used_gb / app.total_gb) as f32;
        app
    }

    /// M4 action: WM_CLOSE every Killable-idle app. The 0.5 GB floor is the
    /// blueprint's min-reclaim line (12-12); a second click inside 5 s overrides it.
    fn free_up(&mut self) {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        const MIN_RECLAIM_GB: f64 = 0.5;
        // floor->force confirmation lives on the CARD: a freshly-opened preview
        // window steals foreground and eats the confirming second click
        // (M4 click-test 12-13) — so preview opens only when closings fire.
        let now = std::time::Instant::now();
        let now = std::time::Instant::now();
        if self.free_taps.map_or(true, |t| now.duration_since(t).as_secs_f64() > 5.0) {
            self.free_taps = Some(now); // first tap of a possible confirm sequence
        }
        use std::sync::atomic::Ordering;
        log_click_line();
        let aggr = self.aggr.load(Ordering::Relaxed);
        let idle_gate = daemon::idle_secs();
        // blue tier always; aggressive adds windowed Gray that has been UNFOCUSED
        // past the idle line (CPU no longer a gate — "you haven't touched it" wins)
        let blue: Vec<(u32, String, u64)> = self
            .procs
            .iter()
            .filter(|p| {
                p.tier == Tier::KillableIdle
                    || (aggr
                        && p.tier == Tier::Gray
                        && p.has_window
                        && p.idle_for_secs >= idle_gate)
            })
            .map(|p| (p.pid, p.name.clone(), p.private_bytes))
            .collect();
        let tot_gb: f64 = blue.iter().map(|b| b.2 as f64 / GB).sum();
        // context counts so "nothing happened" always explains WHY (12-13)
        let bg = self.procs.iter().filter(|p| p.tier == Tier::Gray && !p.has_window);
        let (bg_n, bg_gb) = {
            let v: Vec<_> = bg.collect();
            (
                v.len(),
                v.iter().map(|p| p.private_bytes as f64 / GB).sum::<f64>(),
            )
        };
        let recent_n = self
            .procs
            .iter()
            .filter(|p| p.tier == Tier::Gray && p.has_window)
            .count();
        if blue.is_empty() {
            let msg = format!(
                "Nothing idle - {} bg apps off-limits, {} windows in use",
                bg_n, recent_n
            );
            self.set_free_msg(msg, now);
            self.force_until = None;
            return;
        }
        if tot_gb < MIN_RECLAIM_GB && self.force_until.map_or(true, |t| now > t) {
            self.force_until = Some(now + std::time::Duration::from_secs(5));
            self.free_taps = Some(now);
            self.set_free_msg(
                format!("Only {:.2} GB idle - click again to force", tot_gb),
                now,
            );
            return;
        }
        self.force_until = None;
        self.free_taps = None;
        self.show_preview = true;
        let wins = windowed_pids();
        let mut closed = 0usize;
        for (pid, name, bytes) in &blue {
            let mut posted = false;
            if let Some(list) = wins.get(pid) {
                for &hwnd in list {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd as *mut core::ffi::c_void),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    posted = true;
                }
            }
            log_free_line(name, *pid, *bytes, posted);
            if posted {
                closed += 1;
            }
        }
        self.set_free_msg(
            format!(
                "Closing {} apps · {:.1} GB ({} bg apps stay by design)",
                closed, tot_gb, bg_n
            ),
            now,
        );
    }

    /// EMERGENCY tier (Mike 12-13): last-resort sweep of every non-Sacred process.
    /// Windowed apps still get graceful WM_CLOSE; headless ones (no window to ask)
    /// are terminated outright — that is what "emergency" means here.
    fn free_emergency(&mut self) {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        log_click_line();
        let now = std::time::Instant::now();
        let wins = windowed_pids();
        let cands: Vec<(String, u32, u64)> = self
            .procs
            .iter()
            .filter(|p| p.tier != Tier::Sacred)
            .map(|p| (p.name.clone(), p.pid, p.private_bytes))
            .collect();
        let mut closed = 0usize;
        let mut terminated = 0usize;
        let mut tot = 0u64;
        for (name, pid, bytes) in &cands {
            if let Some(list) = wins.get(pid) {
                let mut posted = false;
                for &hwnd in list {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd as *mut core::ffi::c_void),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    posted = true;
                }
                log_free_line2(name, *pid, *bytes, if posted { "emergency_wm_close" } else { "no_window_skipped" });
                if posted {
                    closed += 1;
                    tot += *bytes;
                }
            } else if terminate_pid(*pid) {
                log_free_line2(name, *pid, *bytes, "emergency_terminated");
                terminated += 1;
                tot += *bytes;
            } else {
                log_free_line2(name, *pid, *bytes, "no_action_access_denied");
            }
        }
        let msg = format!(
            "EMERGENCY: {} closed, {} terminated - {:.1} GB",
            closed,
            terminated,
            tot as f64 / GB
        );
        self.set_free_msg(msg, now);
    }

    /// one funnel for all Free-up feedback: card flash + preview "last run" line
    fn set_free_msg(&mut self, msg: String, now: std::time::Instant) {
        self.free_msg = Some(msg.clone());
        self.freeup_flash = Some(now);
        *self.free_note.lock().unwrap() = msg;
    }

    fn sample(&mut self) {
        use sysinfo::{ProcessesToUpdate, ProcessRefreshKind};
        let sys = System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        );
        self.total_gb = sys.total_memory() as f64 / GB;
        self.used_gb = sys.used_memory() as f64 / GB;

        // persistent process System so cpu_usage() has real deltas between ticks
        self.psys
            .refresh_processes(ProcessesToUpdate::All, true);

        // who owns the foreground window right now (idle detector input)
        let fgpid = foreground_pid();
        let now = std::time::Instant::now();
        let windowed = windowed_pids();

        let mut procs = Vec::new();
        {
            let me = sysinfo::Pid::from_u32(std::process::id());
            for (pid, p) in self.psys.processes() {
                // blueprint self-invisibility (locked 12-12): filter own pid entirely
                if *pid == me {
                    continue;
                }
                let pidu = pid.as_u32();
                let idle_for = self
                    .fg_last
                    .get(&pidu)
                    .map(|t| now.duration_since(*t).as_secs())
                    .unwrap_or_else(|| now.duration_since(self.boot).as_secs());
                let raw_cpu = p.cpu_usage();
                let prev_cpu = self.cpu_ema.get(&pidu).copied().unwrap_or(raw_cpu);
                // ~5-tick half-life; burst-aware, gap-proof
                let ema = prev_cpu * 0.65 + raw_cpu * 0.35;
                self.cpu_ema.insert(pidu, ema);
                let exe = p.exe().map(|s| s.to_string_lossy().into_owned());
                let name = p.name().to_string_lossy().into_owned();
                // blueprint metric of record: PRIVATE bytes (GetProcessMemoryInfo);
                // working set flatters reclaim because shared pages never come back.
                let pb = private_bytes(pidu).unwrap_or_else(|| p.memory());
                let pi = ProcInfo {
                    pid: pidu,
                    name,
                    exe_path: exe,
                    private_bytes: pb,
                    tier: Tier::Gray,
                    reason: "",
                    cpu: ema,
                    idle_for_secs: idle_for,
                    has_window: windowed.contains_key(&pidu),
                };
                let (tier, reason) = classify(&pi, &self.overrides);
                procs.push(ProcInfo { tier, reason, ..pi });
            }
        }
        // remember foreground ownership for next tick; prune dead pids
        if fgpid != 0 {
            self.fg_last.insert(fgpid, now);
        }
        let live: std::collections::HashSet<u32> =
            self.psys.processes().keys().map(|k| k.as_u32()).collect();
        self.fg_last.retain(|k, _| live.contains(k));
        self.cpu_ema.retain(|k, _| live.contains(k));

        // Sacred first, then the rest — each group biggest-memory-first (Mike 12-13).
        procs.sort_by(|a, b| {
            let rank = |t: &Tier| match t {
                Tier::Sacred => 0u8,
                Tier::KillableIdle => 1,
                Tier::Gray => 2,
            };
            rank(&a.tier).cmp(&rank(&b.tier)).then(b.private_bytes.cmp(&a.private_bytes))
        });

        // log-on-change only (was every tick: ~1 MB/min of identical noise)
        // signature = unique name+tier pairs, sorted: chrome spawning its 500th
        // renderer churn shouldn't trigger a dump, a classification change must.
        let mut uniq: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for p in &procs {
            uniq.insert(format!("{}:{}", p.name, p.reason));
        }
        let sig: String = uniq.into_iter().collect::<Vec<_>>().join(";");
        if sig != self.last_sig {
            log_decisions(&procs, "tier-change");
            self.last_sig = sig;
        }
        self.procs = procs;
        self.last_refresh = std::time::Instant::now();
    }

    fn status_line(&self) -> &'static str {
        let frac = self.used_gb / self.total_gb;
        if frac > 0.92 {
            "Running hot — click Free up when ready"
        } else if frac > 0.75 {
            "Getting busy — idle apps available to free"
        } else {
            "Healthy — plenty of headroom"
        }
    }
}

/// click diagnostics: did free_up even run? (scripted-click debugging 12-13)
fn log_click_line() {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(settings_path().with_file_name("clicks.log"))
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "CLICK\t{}", now);
    }
}

/// aggressive-mode pref persists across restarts (same dir as overrides.json)
fn settings_path() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let dir = std::path::PathBuf::from(base).join("memory-saver");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("settings.json")
}
fn load_aggressive() -> bool {
    std::fs::read_to_string(settings_path())
        .map(|s| s.replace(' ', "").contains("\"aggressive\":true"))
        .unwrap_or(false)
}
fn save_aggressive(v: bool) {
    let _ = std::fs::write(settings_path(), format!("{{\"aggressive\":{}}}", v));
}

/// M4: every close attempt is logged (blueprint: log every decision).
fn log_free_line(name: &str, pid: u32, bytes: u64, posted: bool) {
    log_free_line2(
        name,
        pid,
        bytes,
        if posted { "wm_close_posted" } else { "no_window_skipped" },
    );
}

fn log_free_line2(name: &str, pid: u32, bytes: u64, result: &str) {
    use std::io::Write;
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let dir = std::path::PathBuf::from(base).join("memory-saver");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("decisions.log"))
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(
            f,
            "FREEUP\t{}\t{}\t{}\t{}\t{}",
            now,
            name,
            pid,
            bytes,
            result
        );
    }
}

/// pid owning the current foreground window (0 = none/desktop)
fn foreground_pid() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let hw = GetForegroundWindow();
        if hw.is_invalid() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hw, Some(&mut pid));
        pid
    }
}

/// all pids that own at least one VISIBLE, TITLED, non-cloaked top-level window.
/// (the "could a human Alt+F4 this?" test — headless workers stay Gray)
fn windowed_pids() -> std::collections::HashMap<u32, Vec<usize>> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    let mut set: std::collections::HashMap<u32, Vec<usize>> = std::collections::HashMap::new();
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let set = &mut *(l.0 as *mut std::collections::HashMap<u32, Vec<usize>>);
        if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 {
            let mut cloaked: u32 = 0;
            let _ = DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
            if cloaked == 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != 0 {
                    set.entry(pid).or_default().push(h.0 as usize);
                }
            }
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

/// Private bytes = memory that actually returns to the OS when the process exits.
/// blueprint metric of record; falls back to None on access-denied (caller uses sysinfo).
fn private_bytes(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        // EX variant: the API only fills PrivateUsage when cb advertises the EX layout
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let ok = GetProcessMemoryInfo(
            h,
            // GetProcessMemoryInfo takes the EX struct via the base type in windows-rs
            &mut c as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
        .is_ok();
        let _ = CloseHandle(h);
        ok.then(|| c.PrivateUsage as u64)
    }
}

/// Append the current tier decisions to %APPDATA%\memory-saver\decisions.log
/// (blueprint: every decision logged; newest dump is the last block in the file).
fn log_decisions(procs: &[ProcInfo], tag: &str) {
    use std::io::Write;
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    let dir = std::path::PathBuf::from(base).join("memory-saver");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("decisions.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "=== {} {} · {} procs ===", tag, now, procs.len());
        for p in procs.iter().take(400) {
            let _ = writeln!(
                f,
                "{:?}	{}	{}	{}\t{}",
                p.tier,
                p.name,
                p.private_bytes,
                p.reason,
                p.exe_path.clone().unwrap_or_default()
            );
        }
    }
}

/// Horizontal two-stop gradient across a rect, ends rounded.
fn paint_gradient(ui: &egui::Ui, rect: egui::Rect, radius: f32, a: egui::Color32, b: egui::Color32) {
    let painter = ui.painter();
    let steps = 48;
    let w = rect.width() / steps as f32;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let col = egui::Color32::from_rgb(
            (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
            (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
            (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
        );
        let x0 = rect.min.x + i as f32 * w;
        let seg = egui::Rect::from_min_max(
            egui::pos2(x0, rect.min.y),
            egui::pos2((x0 + w + 1.0).min(rect.max.x), rect.max.y),
        );
        if i == 0 {
            painter.rect_filled(seg, egui::CornerRadius { nw: radius as u8, sw: radius as u8, ne: 0, se: 0 }, col);
        } else if i == steps - 1 {
            painter.rect_filled(seg, egui::CornerRadius { nw: 0, sw: 0, ne: radius as u8, se: radius as u8 }, col);
        } else {
            painter.rect_filled(seg, 0.0, col);
        }
    }
}

fn lerp_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let ta = t.clamp(0.0, 1.0);
    let ar = a.r() as f32;
    let ag = a.g() as f32;
    let ab = a.b() as f32;
    let aa = a.a() as f32;
    let br = b.r() as f32;
    let bg = b.g() as f32;
    let bb = b.b() as f32;
    let ba = b.a() as f32;
    egui::Color32::from_rgba_premultiplied(
        (ar + (br - ar) * ta).round() as u8,
        (ag + (bg - ag) * ta).round() as u8,
        (ab + (bb - ab) * ta).round() as u8,
        (aa + (ba - aa) * ta).round() as u8,
    )
}

impl eframe::App for AppState {
    // winit 0.30 accepts `transparent` but never applies WS_EX_LAYERED on Windows, so a
    // zero-alpha clear just renders black. While the HWND is un-fixed, clear with a barely
    // translucent dark (eframe default trick); once fix_hwnd enables per-pixel alpha we
    // switch to a fully transparent clear and the GL alpha does real rounded corners.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.hwnd_fixed {
            // Opaque card color: the DWM clip does the rounding; nothing else is visible.
            let c = egui::Color32::from_rgb(0x1b, 0x1d, 0x22);
            [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
        } else {
            egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // winit 0.30 never applies `transparent` on Windows (no SetLayeredWindowAttributes
        // anywhere), so the GL alpha is ignored and the cleared corners composite black.
        // fix_hwnd() was already called pre-paint from the app callback; this flag just
        // switches clear_color to transparent, with a retry in case the HWND wasn't up yet.
        if !self.hwnd_fixed {
            if let Some(h) = unsafe { find_own_hwnd() } {
                // first frame composited with the dark placeholder clear; now apply the DWM
                // rounding and repaint with the transparent clear. RedrawWindow with
                // RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN forces DWM to re-capture
                // the redirected surface immediately — without it the stale first frame (all
                // black corners) keeps showing on screen.
                fix_hwnd(h.0 as isize);
                self.hwnd_fixed = true;
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::Graphics::Gdi::{
                        RedrawWindow, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW,
                    };
                    let _ = RedrawWindow(
                        HWND(h.0 as *mut core::ffi::c_void),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
                    );
                }
                ctx.request_repaint();
            }
        }
        if self.last_refresh.elapsed().as_secs_f64() >= 1.0 {
            self.sample();
        }
        let target = (self.used_gb / self.total_gb).clamp(0.0, 1.0) as f32;
        let diff = target - self.shown_frac;
        if diff.abs() > 0.0004 {
            self.shown_frac += diff * 0.25;
        } else {
            self.shown_frac = target;
        }
        let frac = self.shown_frac;

        ctx.set_visuals({
            let mut v = egui::Visuals::dark();
            v.panel_fill = egui::Color32::from_rgb(0x15, 0x17, 0x1b);
            v.window_fill = egui::Color32::from_rgb(0x15, 0x17, 0x1b);
            v.extreme_bg_color = egui::Color32::from_rgb(0x24, 0x27, 0x2d);
            v.faint_bg_color = egui::Color32::from_rgb(0x1b, 0x1e, 0x23);
            v
        });

        // Background layer: opaque full-bleed card fill. Rounding comes from DWM's
        // system corner clip (DWMWCP_ROUND in fix_hwnd) — the SAME native ~8 px AA round
        // every Windows 11 app gets: the clip is the window boundary itself, so there is
        // no plate, no key color, no alpha plane, and no "black square" can ever appear.
        // A 1 px inset outline at matched radius traces the clipped arc for definition.
        {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::background());
            painter.rect_filled(screen, 0.0, egui::Color32::from_rgb(0x1b, 0x1d, 0x22));
            painter.rect_stroke(
                screen.shrink(1.5),
                7.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(0x2c, 0x2f, 0x36)),
                egui::StrokeKind::Inside,
            );
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    // bg layer paints card fill + punches rounded corners; frame is clear
                    .fill(egui::Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::symmetric(20, 18)),
            )
            .show(ctx, |ui| {
                // Whole-card drag to move (added first so the X and Free up widgets,
                // laid out later, still get clicks). Manual move via OuterPosition:
                // grab offset is captured once at press from GLOBAL cursor vs outer
                // rect, so the window can't drift or rubber-band mid-drag.
                let panel_rect = ui.max_rect();
                let bg = ui.interact(
                    panel_rect,
                    egui::Id::new("bg_drag"),
                    egui::Sense::drag().union(egui::Sense::click()),
                )
                    .on_hover_cursor(egui::CursorIcon::Grab);
                if bg.is_pointer_button_down_on() {
                    ctx.request_repaint(); // full-rate loop while dragging = smooth tracking
                } else if bg.hovered() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
                let resp_rightclick = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary));
                let scale = ctx.pixels_per_point();
                if bg.is_pointer_button_down_on() {
                    // UNIT FACT (clicks.log forensics 12-13): inner_rect/outer_rect
                    // AND hover are all LOGICAL on this stack; the old *scale math
                    // made the card run at 2x the cursor. Pure logical now.
                    let _ = scale;
                    let curs = ctx.input(|i| {
                        let hover = i.pointer.hover_pos()?;
                        let inner = i.viewport().inner_rect?;
                        Some(egui::pos2(inner.min.x + hover.x, inner.min.y + hover.y))
                    });
                    let outer = ctx.input(|i| i.viewport().outer_rect.map(|r| r.min));
                    if let (Some(c), Some(o)) = (curs, outer) {
                        if bg.drag_started_by(egui::PointerButton::Primary) {
                            self.grab_offset = Some(c - o);
                        }
                        if let Some(off) = self.grab_offset {
                            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(c - off));
                        }
                    }
                } else {
                    self.grab_offset = None;
                }

                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, egui::Color32::from_rgb(0x3d, 0xdc, 0x84));
                    ui.label(
                        egui::RichText::new("MEMORY SAVER")
                            .small()
                            .strong()
                            .color(egui::Color32::from_rgb(0x9a, 0x9f, 0xa9)),
                    );
                    // window is borderless, so we own the close button (far right)
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("✕").size(13.0).color(egui::Color32::from_rgb(0x9a, 0x9f, 0xa9)),
                                )
                                .fill(egui::Color32::TRANSPARENT)
                                .corner_radius(6.0)
                                .min_size(egui::vec2(22.0, 18.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        // v0.4.3: "a button to the left of the close button that
                        // would minimize the program to the tray" (Mike). In this
                        // right_to_left row, adding it AFTER the ✕ places it left.
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("\u{2212}").size(13.0).color(egui::Color32::from_rgb(0x9a, 0x9f, 0xa9)),
                                )
                                .fill(egui::Color32::TRANSPARENT)
                                .corner_radius(6.0)
                                .min_size(egui::vec2(22.0, 18.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("minimize to system tray")
                            .clicked()
                        {
                            tray::minimize(self.show_preview);
                        }
                    });
                });
                // Right-click anywhere on the card toggles the M2 Preview list.
                if resp_rightclick {
                    self.show_preview = !self.show_preview;
                    if self.show_preview {
                        self.pv_pin = true;
                    }
                }
                // child viewports persist across close/open, keeping their old
                // (possibly offscreen) position — so re-pin preview beside the card
                // on every open. OuterPosition takes LOGICAL points; inner_rect is
                // physical px on this stack (divide by scale or it lands at 2x).
                if self.show_preview && self.pv_pin {
                    self.pv_pin = false;
                    // all coords on this stack are LOGICAL points (proven by
                    // clicks.log forensics 12-13: root inner_rect=[147..527] while
                    // GetWindowRect reports [294..1054] at pp=2)
                    if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                        ctx.send_viewport_cmd_to(
                            egui::ViewportId::from_hash_of("preview"),
                            egui::ViewportCommand::OuterPosition(egui::emath::pos2(
                                r.right() + 24.0,
                                r.top(),
                            )),
                        );
                    }
                }

                ui.add_space(14.0);

                let avail = self.total_gb - self.used_gb;
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.1}", self.used_gb))
                                .size(40.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                        );
                        ui.label(
                            egui::RichText::new("GB in use")
                                .size(13.0)
                                .color(egui::Color32::from_rgb(0x8b, 0x8f, 0x98)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.0} GB total", self.total_gb))
                                .size(18.0)
                                .color(egui::Color32::from_rgb(0xb8, 0xbd, 0xc7)),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.1} GB free", avail))
                            .size(15.0)
                            .color(egui::Color32::from_rgb(0x6d, 0xc8, 0x8f)),
                    );
                });
                ui.add_space(10.0);

                let bar_h = 14.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), bar_h), egui::Sense::hover());
                ui.painter().rect_filled(rect, 7.0, egui::Color32::from_rgb(0x24, 0x27, 0x2d));

                let (ca, cb) = if frac < 0.6 {
                    (egui::Color32::from_rgb(0x34, 0xd3, 0x99), egui::Color32::from_rgb(0xa3, 0xe6, 0xa1))
                } else if frac < 0.85 {
                    (egui::Color32::from_rgb(0xf0, 0xb4, 0x29), egui::Color32::from_rgb(0xfb, 0xbf, 0x24))
                } else {
                    (egui::Color32::from_rgb(0xf9, 0x73, 0x16), egui::Color32::from_rgb(0xef, 0x44, 0x44))
                };
                let fill = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * frac, rect.height()));
                if fill.width() > 2.0 {
                    paint_gradient(ui, fill, 7.0, ca, cb);
                    let glow = egui::Rect::from_min_max(
                        egui::pos2(fill.max.x - 3.0, rect.min.y - 2.0),
                        egui::pos2(fill.max.x + 3.0, rect.max.y + 2.0),
                    );
                    ui.painter().rect_filled(glow, 4.0, cb.linear_multiply(0.35));
                }
                for q in [0.25f32, 0.5, 0.75] {
                    let x = rect.min.x + rect.width() * q;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(x - 0.5, rect.min.y + 3.0),
                            egui::pos2(x + 0.5, rect.max.y - 3.0),
                        ),
                        0.0,
                        egui::Color32::from_rgba_premultiplied(0x15, 0x17, 0x1b, 160),
                    );
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(self.status_line())
                        .size(13.0)
                        .color(egui::Color32::from_rgb(0x8b, 0x8f, 0x98)),
                );
                ui.add_space(14.0);

                let btn_h = 44.0;
                let (btn_rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), btn_h), egui::Sense::click());
                if resp.clicked() {
                    // M4 (wired 12-13): Free up gracefully closes the Killable-idle
                    // tier via WM_CLOSE only — never TerminateProcess. Sacred/Gray
                    // are untouchable by this button. Preview opens to show results.
                    self.free_up();
                    ctx.request_repaint();
                }
                // Hover state is tweened (t ~ 12 fps steps over ~150 ms) so the effect
                // fades in/out instead of snapping — Mike's "offset / square under it"
                // complaint was the old version drawing a translucent halo that only peeked
                // 3 px past an OPAQUE base: mid-halo read as a misaligned ghost with a hard
                // square button underneath. Now the visible button itself grows and brightens.
                let dt = self.hover_timer.elapsed().as_secs_f32();
                self.hover_timer = std::time::Instant::now();
                let step = (dt / 0.15).clamp(0.0, 1.0); // ~150 ms transition
                let ht = if resp.hovered() || resp.is_pointer_button_down_on() {
                    (self.btn_t + step).min(1.0)
                } else {
                    (self.btn_t - step).max(0.0)
                };
                if (ht - self.btn_t).abs() > f32::EPSILON {
                    self.btn_t = ht;
                    ctx.request_repaint(); // keep the tween loop alive while animating
                }

                // No halo/glow AT ALL (third iteration's verdict, Mike's screenshots):
                // any translucent band around a flat card reads as a fuzzy line on top and
                // bottom edges whose rounded offsets make it stop short of the corners.
                // Hover feedback = the face growing + brightening alone.
                // The button face itself lifts: scale up slightly and brighten the gradient
                // toward a lighter blue on hover, so there is no "base square" left visible
                // outside the new fill — it IS the animation.
                let grow = 2.0 * ht;
                let face_rect = btn_rect.expand(grow);
                let c_top = lerp_color(
                    egui::Color32::from_rgb(0x3b, 0x82, 0xf6),
                    egui::Color32::from_rgb(0x60, 0xa5, 0xfa),
                    ht,
                );
                let c_bot = lerp_color(
                    egui::Color32::from_rgb(0x25, 0x63, 0xd1),
                    egui::Color32::from_rgb(0x3b, 0x82, 0xf6),
                    ht,
                );
                paint_gradient(ui, face_rect, 12.0 + grow, c_top, c_bot);
                let galley = ctx.fonts(|f| {
                    f.layout_no_wrap("Free up".to_owned(), egui::FontId::proportional(16.0), egui::Color32::WHITE)
                });
                ui.painter().galley(
                    btn_rect.center() - 0.5 * galley.size(),
                    galley,
                    egui::Color32::WHITE,
                );

                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(
                        if self.freeup_flash.map_or(true, |t| t.elapsed().as_secs_f32() > 4.0) {
                            if self.aggr.load(std::sync::atomic::Ordering::Relaxed) {
                                "M4 · AGGRESSIVE — idle windowed apps too · click a tier to pin/unpin"
                            } else {
                                "M4 · Free up closes idle apps · click a tier to pin/unpin"
                            }
                        } else {
                            self.free_msg.as_deref().unwrap_or("M4 · Free up closes idle apps")
                        },
                    )
                        .small()
                        .color(egui::Color32::from_rgb(0x5c, 0x61, 0x6a)),
                );
            });

        // M2 Preview: read-only tiered list, own OS window (egui 0.31 Window is
        // in-viewport only; deferred viewport gives a real second native window).
        // borderless preview: native DWM rounded clip once its HWND exists
        if self.show_preview && !self.pv_rounded.load(std::sync::atomic::Ordering::Relaxed) {
            if round_pv_hwnd() {
                self.pv_rounded.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // preview housekeeping: run BEFORE rendering so emg labels are current
        {
            use std::sync::atomic::Ordering as O;
            // emergency census = everything the Sacred wall does not protect
            let cand: Vec<&ProcInfo> =
                self.procs.iter().filter(|p| p.tier != Tier::Sacred).collect();
            let cbytes: u64 = cand.iter().map(|p| p.private_bytes).sum();
            let mut st = self.emg_state.lock().unwrap();
            // disarm after 5 s of no second click
            let disarmed = st.2.map_or(false, |t| t.elapsed().as_secs_f64() > 5.0);
            if disarmed {
                self.emg_armed.store(false, O::Relaxed);
                st.2 = None;
            }
            st.0 = cand.len();
            st.1 = cbytes;
            drop(st);
            if self.emg_request.swap(false, O::Relaxed) {
                self.free_emergency();
            }
            if self.pv_close.swap(false, O::Relaxed) {
                self.show_preview = false;
                self.pv_rounded.store(false, O::Relaxed); // fresh hwnd next open
            }
        }
        if self.show_preview {
            let procs = self.procs.clone();
            let toggles: std::sync::Arc<std::sync::Mutex<Vec<(String, bool)>>> =
                self.toggles.clone();
            let aggr_arc = self.aggr.clone();
            let free_note = self.free_note.clone();
            let pv_close = self.pv_close.clone();
            let emg_request = self.emg_request.clone();
            let emg_armed = self.emg_armed.clone();
            let emg_state = self.emg_state.clone();
            ctx.show_viewport_deferred(
                egui::ViewportId::from_hash_of("preview"),
                egui::ViewportBuilder::default()
                    .with_inner_size([420.0, 600.0])
                    .with_title("Preview — process tiers")
                    // borderless like the card (Mike 12-13): own ✕ + grab-drag header,
                    // native DWM corner rounding applied once from fix_pv_hwnd()
                    .with_decorations(false)
                    .with_resizable(false)
                    .with_icon(app_icon())
                    .with_position({
                        let r = ctx.input(|i| i.viewport().inner_rect);
                        match r {
                            Some(r) => egui::emath::pos2(r.right() + 24.0, r.top()),
                            None => egui::emath::pos2(420.0, 60.0),
                        }
                    }),
                move |ctx, _class| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        // ---- custom title bar: grab title to drag (card-proven
                        // grab-offset pattern), ✕ closes via pv_close flag ----
                        let mut close_hit = false;
                        let title_resp = ui.horizontal(|ui| {
                            let t = ui.add(
                                egui::Label::new(
                                    egui::RichText::new("Preview \u{2014} process tiers")
                                        .size(16.0)
                                        .strong()
                                        .color(egui::Color32::from_rgb(0xae, 0xb4, 0xbf)),
                                )
                                .sense(egui::Sense::click_and_drag()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let x = ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("\u{2715}")
                                                    .size(15.0)
                                                    .color(egui::Color32::from_rgb(
                                                        0xc0, 0xc5, 0xcd,
                                                    )),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .corner_radius(6.0),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if x.clicked() {
                                        close_hit = true;
                                    }
                                },
                            );
                            t
                        });
                        if close_hit {
                            pv_close.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        // All coordinates on this eframe stack are LOGICAL points
                        // (root inner_rect proved it 12-13) — drag math stays logical.
                        if title_resp.inner.drag_started() {
                            if let (Some(h), Some(o)) = (
                                ctx.input(|ii| ii.pointer.interact_pos()),
                                ctx.input(|ii| ii.viewport().outer_rect),
                            ) {
                                log_units(&format!(
                                    "pv drag_started hover={:?} outer={:?} pp={}",
                                    h,
                                    o,
                                    ctx.pixels_per_point()
                                ));
                            }
                            // grab = GLOBAL cursor pos (outer.min + window-local hover,
                            // borderless so inner==outer). Absolute-cursor pattern,
                            // identical to the card's proven bg_drag code.
                            if let (Some(h), Some(o)) = (
                                ctx.input(|ii| ii.pointer.interact_pos()),
                                ctx.input(|ii| ii.viewport().outer_rect),
                            ) {
                                // grab = cursor-to-origin OFFSET (what the card's
                                // (c - o) means); sending (o.min + h) - grab keeps
                                // the grab point under the cursor 1:1
                                ctx.data_mut(|d| d.insert_temp(egui::Id::new("pv_grab"), h));
                            }
                        }
                        if title_resp.inner.dragged() {
                            if let (Some(h), Some(o)) = (
                                ctx.input(|ii| ii.pointer.interact_pos()),
                                ctx.input(|ii| ii.viewport().outer_rect),
                            ) {
                                let grab: egui::Pos2 = ctx.data(|d| {
                                    d.get_temp(egui::Id::new("pv_grab")).unwrap_or(o.min)
                                });
                                let cur = o.min + h.to_vec2();
                                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                                    egui::emath::pos2(cur.x - grab.x, cur.y - grab.y),
                                ));
                                ctx.request_repaint();
                            }
                        }
                        ui.separator();
                        let mut aggr =
                            aggr_arc.load(std::sync::atomic::Ordering::Relaxed);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut aggr, egui::RichText::new("AGGRESSIVE — also close idle windowed apps").size(13.5)).changed() {
                                aggr_arc.store(aggr, std::sync::atomic::Ordering::Relaxed);
                                save_aggressive(aggr);
                            }
                        });
                        // results feedback + honest scope readout (Mike 12-13)
                        let note = free_note.lock().unwrap().clone();
                        if !note.is_empty() {
                            ui.label(
                                egui::RichText::new(format!("Last Free up: {}", note))
                                    .size(13.5)
                                    .color(egui::Color32::from_rgb(0x9a, 0xd1, 0xa0)),
                            );
                        }
                        let bg: Vec<&ProcInfo> = procs
                            .iter()
                            .filter(|p| p.tier == Tier::Gray && !p.has_window)
                            .collect();
                        let bg_gb: f64 = bg.iter().map(|p| p.private_bytes as f64 / GB).sum();
                        ui.label(
                            egui::RichText::new(format!(
                                "{} headless procs \u{00b7} {:.1} GB \u{2014} no window, off-limits unless EMERGENCY",
                                bg.len(),
                                bg_gb
                            ))
                            .size(13.5)
                            .color(egui::Color32::GRAY),
                        );
                        // ---- EMERGENCY button: two-click arm/fire (Mike 12-13:
                        // "something in an emergency... try the 4 GB of headless too")
                        let (n, byts, armed) = {
                            let st = emg_state.lock().unwrap();
                            (st.0, st.1, st.2)
                        };
                        let tot = byts as f64 / GB;
                        let is_armed = armed.map_or(false, |t| t.elapsed().as_secs_f64() <= 5.0);
                        let label = if is_armed {
                            format!("\u{26a0} CLICK AGAIN \u{2014} force-close ALL {} non-sacred (\u{2248} {:.1} GB)", n, tot)
                        } else {
                            format!("EMERGENCY \u{2014} close ALL non-sacred ({} procs \u{00b7} {:.1} GB)", n, tot)
                        };
                        let ebtn = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(14.5)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(if is_armed {
                                    egui::Color32::from_rgb(0xdc, 0x26, 0x26)
                                } else {
                                    egui::Color32::from_rgb(0x99, 0x1b, 0x1b)
                                })
                                .corner_radius(8.0)
                                .min_size(egui::vec2(ui.available_width(), 34.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Sacred is never touched. Windowed apps get a graceful WM_CLOSE; headless apps are terminated. Nothing else comes back until restart.");
                        if ebtn.clicked() {
                            use std::sync::atomic::Ordering as O2;
                            if emg_armed.swap(false, O2::Relaxed) || is_armed {
                                emg_request.store(true, O2::Relaxed);
                            } else {
                                emg_armed.store(true, O2::Relaxed);
                                *emg_state.lock().unwrap() = (n, byts, Some(std::time::Instant::now()));
                            }
                            ctx.request_repaint_after(std::time::Duration::from_millis(100));
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!("{} processes", procs.len()))
                                .size(13.0)
                                .color(egui::Color32::GRAY),
                        );
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let group_of = |p: &ProcInfo| -> &'static str {
                                match p.tier {
                                    Tier::Sacred => match p.reason {
                                        // OS-owned protected processes: exact list,
                                        // known services, and binaries living under
                                        // C:\Windows all belong under System — NOT in
                                        // the AI catch-all (that misfiled MsMpEng,
                                        // NisSrv, PhoneExperienceHost).
                                        "windows system process"
                                        | "windows service"
                                        | "windows OS binary" => "System",
                                        "pinned sacred by user" => "Pinned by you",
                                        _ => "AI",
                                    },
                                    Tier::KillableIdle => "Killable idle",
                                    Tier::Gray => match p.reason {
                                        "pinned not sacred by user" => "Pinned by you",
                                        _ => "Not sacred",
                                    },
                                }
                            };
                            let order = ["AI", "Pinned by you", "Killable idle", "System", "Not sacred"];
                            let mut rows = |ui: &mut egui::Ui, items: &[ProcInfo]| {
                                for p in items {
                                    let col = match p.tier {
                                        Tier::Sacred => egui::Color32::from_rgb(0x3d, 0xdc, 0x84),
                                        Tier::KillableIdle => egui::Color32::from_rgb(0x60, 0xa5, 0xfa),
                                        Tier::Gray => egui::Color32::from_rgb(0xf5, 0x9e, 0x0b),
                                    };
                                    ui.horizontal(|ui| {
                                        let btn = ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(format!("{:?}", p.tier))
                                                        .size(14.5)
                                                        .color(col),
                                                )
                                                .fill(egui::Color32::TRANSPARENT)
                                                .corner_radius(4.0),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "click to pin/unpin \u{00b7} {}",
                                                p.reason
                                            ));
                                        if btn.clicked() {
                                            toggles.lock().unwrap().push((p.name.clone(), false));
                                        }
                                        let gb = p.private_bytes as f64 / GB;
                                        let size = if gb >= 0.05 {
                                            format!("{:.1} GB", gb)
                                        } else {
                                            format!("{:.0} MB", gb * 1024.0)
                                        };
                                        let pinned = p.reason.contains("pinned");
                                        ui.label(
                                            egui::RichText::new(format!("{} \u{00b7} {}", p.name, size))
                                                .size(14.5),
                                        );
                                        // v0.4.3 (Mike: "I cannot un-pin something"):
                                        // the pin used to be paint-only label text.
                                        // It is now a button: click = drop the pin
                                        // override entirely; the row falls back to
                                        // whatever its automatic category is.
                                        if pinned {
                                            let pin = ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("\u{1f4cc}").size(13.0),
                                                    )
                                                    .fill(egui::Color32::TRANSPARENT)
                                                    .corner_radius(4.0),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text("un-pin — row returns to its automatic category");
                                            if pin.clicked() {
                                                toggles.lock().unwrap().push((p.name.clone(), true));
                                            }
                                        }
                                    });
                                }
                            };
                            for g in order {
                                let members: Vec<ProcInfo> =
                                    procs.iter().filter(|p| group_of(p) == g).cloned().collect();
                                if members.is_empty() {
                                    continue;
                                }
                                let tot: f64 =
                                    members.iter().map(|p| p.private_bytes as f64 / GB).sum();
                                let hdr = egui::CollapsingHeader::new(
                                    egui::RichText::new(format!(
                                        "{} \u{00b7} {} procs \u{00b7} {:.1} GB",
                                        g,
                                        members.len(),
                                        tot
                                    ))
                                    .size(15.5),
                                )
                                // NB: id_source is REQUIRED for sane expand state.
                                // Without it the header's egui Id is hashed from its
                                // label text — which embeds live proc counts and GB —
                                // so every refresh minted a new Id and the section
                                // snapped back to default_open (auto-collapse). With a
                                // stable Id, AI/System start collapsed on launch (the
                                // open state lives in egui memory, which resets with
                                // the process) and stay open once the user expands them.
                                .id_source(g)
                                .default_open(g == "Not sacred" || g == "Killable idle");
                                hdr.show(ui, |ui| rows(ui, &members));
                            }
                        });
                        // child viewports get NO repaints without OS input events —
                        // without this self-tick the list froze and the EMERGENCY
                        // auto-disarm never repainted (pixel-proven 12-13)
                        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
                    });
                },
            );
            // drain pending pin toggles from the preview window and persist
            {
                let pending: Vec<(String, bool)> = self.toggles.lock().unwrap().drain(..).collect();
                if !pending.is_empty() {
                    for (name, unpin) in pending {
                        if unpin {
                            self.overrides.remove(&name);
                        } else {
                            let now_sacred = self.procs.iter().any(|p| {
                                p.name.eq_ignore_ascii_case(&name) && p.tier == Tier::Sacred
                            });
                            self.overrides.toggle(&name, now_sacred);
                        }
                    }
                    self.overrides.save();
                    log_decisions(&self.procs, "after-pin-toggle");
                    // re-classify in place so the list re-sorts immediately
                    for p in self.procs.iter_mut() {
                        let (t, r) = classify(p, &self.overrides);
                        p.tier = t;
                        p.reason = r;
                    }
                    self.procs.sort_by(|a, b| {
                        let rank = |t: &Tier| match t {
                            Tier::Sacred => 0u8,
                            Tier::KillableIdle => 1,
                            Tier::Gray => 2,
                        };
                        rank(&a.tier)
                            .cmp(&rank(&b.tier))
                            .then(b.private_bytes.cmp(&a.private_bytes))
                    });
                }
            }
        }

        let animating = (target - self.shown_frac).abs() > 0.0004
            || self.freeup_flash.map_or(false, |t| t.elapsed().as_secs_f32() < 1.3);
        ctx.request_repaint_after(std::time::Duration::from_millis(if animating { 33 } else { 1000 }));
    }
}

/// append a debug line to clicks.log (unit-forensics 12-13)
fn log_units(s: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(settings_path().with_file_name("clicks.log"))
    {
        let _ = writeln!(f, "{}", s);
    }
}

fn terminate_pid(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, TerminateProcess, PROCESS_TERMINATE,
    };
    unsafe {
        match OpenProcess(PROCESS_TERMINATE, false, pid) {
            Ok(h) => {
                let ok = TerminateProcess(h, 1).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// Win32 surgery on our own HWND: layered per-pixel alpha + DWM rounded corners.
/// winit 0.30 accepts `transparent` but never applies it on Windows (no WS_EX_LAYERED,
/// no SetLayeredWindowAttributes anywhere), so the GL surface's alpha is ignored and
/// cleared-transparent pixels composite as black squares at the window corners.
/// find our Preview viewport's HWND (pid + title starts 'Preview') and round it.
fn round_pv_hwnd() -> bool {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };
    let pid = std::process::id();
    let mut found: Option<HWND> = None;
    unsafe extern "system" fn cb(
        h: HWND,
        lparam: LPARAM,
    ) -> BOOL {
        let (pid, out) = &mut *(lparam.0 as *mut (u32, Option<HWND>));
        let mut wpid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut wpid));
        if wpid != *pid || !IsWindowVisible(h).as_bool() {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(h);
        if len < 7 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(h, &mut buf);
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title.starts_with("Preview") {
            *out = Some(h);
            return BOOL(0);
        }
        BOOL(1)
    }
    unsafe {
        let mut data: (u32, Option<windows::Win32::Foundation::HWND>) = (pid, None);
        EnumWindows(Some(cb), LPARAM(&mut data as *mut _ as isize));
        if let Some(h) = data.1 {
            fix_hwnd(h.0 as isize);
            found = Some(h);
        }
    }
    found.is_some()
}

fn fix_hwnd(hwnd: isize) {
    use windows::Win32::Foundation::HWND;


    let h = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        // Native system rounding of the window rect (AA'd, shadow handled by DWM itself).
        // NOTE from this project's hard road: on this wgl stack, LWA_ALPHA composites the
        // GL surface fully opaque (black corners), LWA_COLORKEY works but DWM's shadow
        // band around the rect reads as a "black square", and SetWindowRgn CLEARS the GL
        // window's content entirely. Plain DWMWCP_ROUND on an opaque window is the only
        // artifact-free rounding available.
        let mode = windows::Win32::Graphics::Dwm::DWMWCP_ROUND;
        let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            h,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            &mode as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&mode) as u32,
        );
        set_win_icons(h);
    }
}

/// Alt-tab/taskbar/preview icon from the exact-size raw-RGBA assets (same
/// geometry as assets/icon.ico), built into HICONs via CreateIconIndirect
/// (32bpp DIB + 1bpp AND mask). eframe's own setter only ever covers the MAIN
/// window and only once GetActiveWindow() points at it, so we set every window
/// ourselves here; whoever writes last wins, and both writers write the gauge.
// RGBA8 top-down -> HICON via 32bpp BGRA bottom-up DIB + 1bpp AND mask from alpha.
// Module-level since v0.4.3 so tray.rs can mint the tray HICON from the same bytes.
pub(crate) fn hicon_from_rgba(
    rgba: &[u8],
    w: usize,
) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};
    let mut bgra = vec![0u8; w * w * 4];
    for y in 0..w {
        let sy = w - 1 - y; // bottom-up
        for x in 0..w {
            let si = (sy * w + x) * 4;
            let di = (y * w + x) * 4;
            bgra[di] = rgba[si + 2];
            bgra[di + 1] = rgba[si + 1];
            bgra[di + 2] = rgba[si];
            bgra[di + 3] = rgba[si + 3];
        }
    }
    let mrow = (w + 31) / 32 * 4;
    let mut mask = vec![0u8; mrow * w]; // bit set = transparent pixel
    for y in 0..w {
        let sy = w - 1 - y;
        for x in 0..w {
            if rgba[(sy * w + x) * 4 + 3] < 128 {
                mask[y * mrow + x / 8] |= 1 << (7 - x % 8);
            }
        }
    }
    unsafe {
        let color = CreateBitmap(w as i32, w as i32, 1, 32, Some(bgra.as_ptr() as *const _));
        let and = CreateBitmap(w as i32, w as i32, 1, 1, Some(mask.as_ptr() as *const _));
        if color.is_invalid() || and.is_invalid() {
            if !color.is_invalid() { let _ = DeleteObject(color); }
            if !and.is_invalid() { let _ = DeleteObject(and); }
            return None;
        }
        let ii = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: HBITMAP(and.0),
            hbmColor: HBITMAP(color.0),
        };
        let ic = CreateIconIndirect(&ii);
        let _ = DeleteObject(color);
        let _ = DeleteObject(and);
        ic.ok()
    }
}

/// Tray-icon pixels: the gauge at 16 px, same bin the window icon uses.
pub(crate) const TRAY_ICON_RGBA: &[u8] = include_bytes!("../assets/icon-16-rgba.bin");
/// Runs once per window from fix_hwnd(); WM_SETICON returns the previous HICON,
/// which we DestroyIcon, so re-entry stays leak-free.
fn set_win_icons(h: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::{BOOL, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, GetSystemMetrics, SendMessageW, HICON, ICONINFO,
        ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    const BIN16: &[u8] = include_bytes!("../assets/icon-16-rgba.bin");
    const BIN24: &[u8] = include_bytes!("../assets/icon-24-rgba.bin");
    const BIN32: &[u8] = include_bytes!("../assets/icon-32-rgba.bin");
    const BIN48: &[u8] = include_bytes!("../assets/icon-48-rgba.bin");
    const BIN64: &[u8] = include_bytes!("../assets/icon-64-rgba.bin");

    // pick the asset closest to each system icon metric (no blurry rescaling)
    unsafe {
        let pick = |want: i32, base: usize| -> (&'static [u8], usize) {
            let sizes = [(16usize, BIN16), (24, BIN24), (32, BIN32), (48, BIN48), (64, BIN64)];
            let want = (want.max(1) as usize).clamp(base, 64);
            let mut best = (BIN64, 64usize);
            for (s, bin) in sizes {
                if s >= want {
                    best = (bin, s);
                    break;
                }
            }
            best
        };
        const ICON_SMALL2: usize = 2; // system-cached copy alt-tab consults
        let sm = GetSystemMetrics(SM_CXSMICON);
        let (bin, w) = pick(sm, 16);
        if let Some(ic) = hicon_from_rgba(bin, w) {
            for slot in [ICON_SMALL as usize, ICON_SMALL2] {
                let prev = SendMessageW(h, WM_SETICON, WPARAM(slot), LPARAM(ic.0 as isize));
                if prev.0 != 0 {
                    let _ = DestroyIcon(HICON(prev.0 as *mut core::ffi::c_void));
                }
            }
            std::mem::forget(ic); // the window owns it now
        }
        let bg = GetSystemMetrics(SM_CXICON);
        let (bin, w) = pick(bg, 32);
        if let Some(ic) = hicon_from_rgba(bin, w) {
            SendMessageW(h, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(ic.0 as isize));
            std::mem::forget(ic);
        }
    }
}
/// Find this process's top-level window whose title is exactly "Memory Saver".
unsafe fn find_own_hwnd() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId};
    let pid = std::process::id();
    let mut found: Option<HWND> = None;
    unsafe extern "system" fn cb(h: HWND, lparam: LPARAM) -> BOOL {
        // field 1 is a RAW pointer to the caller's Option<HWND>. It used to be typed
        // (u32, Option<HWND>) while the caller passed (u32, &mut Option<HWND>) — the
        // Some(h) write then clobbered the reference slot instead of the target, so
        // this function returned None FOREVER (icon/DWM-rounding never applied).
        let (pid, out) = &mut *(lparam.0 as *mut (u32, *mut Option<HWND>));
        let mut wpid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut wpid));
        if wpid != *pid {
            return true.into();
        }
        let len = GetWindowTextLengthW(h);
        if len == 0 {
            return true.into();
        }
        let mut buf = [0u16; 64];
        let n = GetWindowTextW(h, &mut buf);
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        // Match our UI windows BY TITLE, not by IsWindowVisible: while the workstation
        // is locked, DWM cloaks every window and IsWindowVisible reports false to the
        // owning process too — gating on visibility meant fix_hwnd never ran until the
        // session unlocked (icon included). Title match is unambiguous here: it skips
        // the invisible GL/IME plumbing windows (__wglDummyWindowFodder, NVOGLDC
        // invisible, MSCTFIME UI, Default IME — all titled, all never ours).
        if title == "Memory Saver" || title == "Preview \u{2014} process tiers" {
            **out = Some(h);
            return false.into();
        }
        true.into()
    }
    let pair = (pid, std::ptr::addr_of_mut!(found));
    let lp = LPARAM(&pair as *const _ as isize);
    // NB: EnumWindows returns FALSE when our callback stopped it early — windows-rs
    // maps that to Err(()). Using `.ok()?` here turned every SUCCESS into None.
    // (This is why the icon/rounding branch never fired for the longest time:
    // found-window => Err => bail.) Ignore the return; `found` is the answer.
    let _ = EnumWindows(Some(cb), lp);
    found
}

fn bytemuck_cast(v: &[f32]) -> &[u8] {
    // SAFETY: f32 slice -> byte slice; alignment fine, length * 4
    unsafe {
        std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * std::mem::size_of::<f32>())
    }
}

/// App icon — the gauge logo. Raw 64x64 RGBA8 (generated by the asset factory that
/// also writes assets/icon.ico); the EXE's *file* icon is embedded separately by build.rs.
fn app_icon() -> egui::IconData {
    static RGBA: &[u8] = include_bytes!("../assets/icon-64-rgba.bin");
    egui::IconData { rgba: RGBA.to_vec(), width: 64, height: 64 }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([380.0, 288.0])
            .with_resizable(false)
            .with_decorations(false) // borderless: the rounded card IS the window
            .with_transparent(true)  // ask glutin for an RGBA (alpha-plane) GL config
            .with_always_on_top()    // keep our own window on top so screen scrapes see it
            .with_icon(app_icon())   // eframe's one-shot setter uses this once the window
                                     // is active; set_win_icons() covers us before that
                                     // and for windows eframe never touches (preview)
            .with_title("Memory Saver"),
        // ask for sRGB-free default config; alpha comes from the surface, not the config
        ..Default::default()
    };
    tray::spawn(); // gauge icon in the notification area from launch on
    eframe::run_native(
        "Memory Saver",
        opts,
        Box::new(move |_cc| Ok(Box::new(AppState::new()))),
    )
}
