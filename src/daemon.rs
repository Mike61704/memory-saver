// M2 classifier core: enumerate processes, classify sacred / killable-idle / gray.
// Rules seeded from docs/BLUEPRINT.md requirements pass v1 (locked 12-12).
// User pins (preview-window clicks) override pattern rules both ways.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tier {
    Sacred,
    KillableIdle,
    Gray,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub private_bytes: u64,
    pub tier: Tier,
    pub reason: &'static str,
    // idle-detector inputs (M2 close-out, 12-13): per-process CPU percent,
    // seconds since last seen as foreground owner, owns a visible titled window.
    pub cpu: f32,
    pub idle_for_secs: u64,
    pub has_window: bool,
}

// Windows-protected system processes: not closable in practice (instant respawn)
// and killing them mid-work causes OS-level damage or churn. Sacred by rule.
// (Mike 12-13: "is Memory Compression part of hermes?" — no, it's the OS.)
const SYSTEM_PROCESSES: &[&str] = &[
    "system", "registry", "memory compression", "secure system", "idle",
    "smss", "csrss", "wininit", "services", "lsass", "svchost", "winlogon",
    "dwm", "fontdrvhost", "session manager", "wmiprvse", "sihclient",
    "explorer",
];

// Windows service processes that lack a ".service" name suffix and so need the
// explicit list. Everything ELSE service-ish is caught by the name-suffix and
// image-path rules in classify() (audit 12-13: MsMpEng/ctfmon/audiodg/LogonUI/
// spoolsv/rdpclip/vmware-authd et al. were sitting in Gray — too risky).
const WIN_SERVICES: &[&str] = &[
    "mpcmdrun", "mpdefender", "mpdefendercoreservice", "nisrv", "defenderaiplatformhost",
    "defendersessionhelper", "microsoftsecurityapp", "securityhealthservice", "securityhealthhost",
    "ctfmon", "tabtip", "textinputhost", "vctip", "inputapp", "chsime", "useroobebroker", "appactions",
    "audiodg", "rtkaudioservice64", "audiosrv",
    "logonui", "logontask", "ngciso", "lsaiso",
    "spoolsv", "searchprotocolhost", "searchfilterhost", "dashost", "wmiprvse", "unsecapp",
    "wmiapsrv",  "mctray", "schedule",
    "rdpclip", "rdpinput", "rdpdriveshare", "termservice", "umrsv",
    "vmware-authd", "vmware-usbarbitrator64", "vmnat", "vmnetdhcp", "vmware-vmx", "vmware-tray",
    "runtimebroker", "backgroundtaskhost", "taskhostw",
    // audit pass 2 (12-13): MsMpEng was the scarcest miss in the Gray list.
    "msmpeng", "nissrv", "wudfhost", "searchindexer", "aggregatorhost", "dllhost", "conhost",
    "rtkauduservice", "wlanext", "wmiregistrationservice", "wmiapsrv", "schedul2",
    "widget", "xbox", "gaming", "crossdevice", "yourphone", "startmenu", "microsoftstart",
    "phoneexperience", "surfacebroker", "officeclicktorun", "gameinput",
    // NVIDIA display driver host: killing it blacks the screen for seconds while
    // the driver stack reloads. Vendor, but not something a "Free up" should do silently.
    "nvdisplay", "nvcontainer",
];

// default sacred patterns (name substrings / path prefixes), matched case-insensitive.
const SACRED_NAMES: &[&str] = &["strata", "llama", "comfyui", "python", "hermes", "vnc-vm", "cua-driver"];
const SACRED_PATH_PREFIXES: &[&str] = &[
    r"C:\AI\lane27b",
    r"C:\AI\llama2070",
    r"C:\AI\neuralcompanion",
];

// user pins from the preview window, stored lowercase for stable matching.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Overrides {
    #[serde(default)]
    pub sacred: Vec<String>,
    #[serde(default)]
    pub not_sacred: Vec<String>,
}

impl Overrides {
    pub fn path() -> PathBuf {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
        PathBuf::from(base).join("memory-saver").join("overrides.json")
    }
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(dir) = Self::path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }
    fn has(list: &[String], name_lower: &str) -> bool {
        list.iter().any(|s| s.eq_ignore_ascii_case(name_lower))
    }
    /// Every click visibly flips the row's CURRENT state (Mike 12-13: clicking an
    /// auto-Sacred row must drop it, not re-pin it identically). `is_sacred_now` is the
    /// row's displayed tier; pinned rows flip their pin, auto rows gain the opposite pin.
    pub fn toggle(&mut self, name: &str, is_sacred_now: bool) {
        let lower = name.to_lowercase();
        self.sacred.retain(|s| !s.eq_ignore_ascii_case(&lower));
        self.not_sacred.retain(|s| !s.eq_ignore_ascii_case(&lower));
        if is_sacred_now {
            self.not_sacred.push(lower);
        } else {
            self.sacred.push(lower);
        }
    }
}

/// 10 minutes unfocused; MS_IDLE_SECS env lets us test without waiting all day
pub fn idle_secs() -> u64 {
    static V: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("MS_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(600)
    })
}
pub const IDLE_CPU: f32 = 0.5; // percent of one core; above this it's "doing something"

pub fn classify(p: &ProcInfo, ov: &Overrides) -> (Tier, &'static str) {
    let lower_name = p.name.to_lowercase();
    // user clicks always win (M5 "sacred this" landed early, Mike 12-13)
    if Overrides::has(&ov.sacred, &lower_name) {
        return (Tier::Sacred, "pinned sacred by user");
    }
    if Overrides::has(&ov.not_sacred, &lower_name) {
        return (Tier::Gray, "pinned not sacred by user");
    }
    // exact-name system process check BEFORE everything else (no substring slop)
    let stem = lower_name.trim_end_matches(".exe");
    if SYSTEM_PROCESSES.iter().any(|s| stem == *s) {
        return (Tier::Sacred, "windows system process");
    }
    if WIN_SERVICES.iter().any(|s| stem.starts_with(s)) {
        return (Tier::Sacred, "windows service");
    }
    if stem.ends_with(".service") || stem.ends_with("service") || stem.ends_with("svc")
        || stem.ends_with("services")
    {
        return (Tier::Sacred, "windows service");
    }
    if let Some(path) = &p.exe_path {
        let lp = path.to_lowercase();
        if lp.starts_with(r"c:\windows\") && !lp.starts_with(r"c:\windows\temp") {
            return (Tier::Sacred, "windows OS binary");
        }
    }
    if let Some(path) = &p.exe_path {
        let lp = path.to_lowercase();
        for pref in SACRED_PATH_PREFIXES {
            if lp.starts_with(&pref.to_lowercase()) {
                return (Tier::Sacred, "path under sacred root");
            }
        }
    }
    for s in SACRED_NAMES {
        if lower_name.contains(s) {
            return (Tier::Sacred, "name matches sacred pattern");
        }
    }
    // M2 idle heuristic (blueprint rules locked 12-12): a WINDOWED app nobody has
    // focused in 10 minutes and that is CPU-quiet is a Free-up candidate.
    // Headless workers (cloudflared, tunnels, launchers) intentionally stay Gray —
    // low CPU alone does not make a background worker safe to close.
    if p.has_window && p.idle_for_secs >= idle_secs() && p.cpu < IDLE_CPU {
        return (Tier::KillableIdle, "window idle >= 10 min, CPU sustained quiet");
    }
    (Tier::Gray, "background / recently used")
}
