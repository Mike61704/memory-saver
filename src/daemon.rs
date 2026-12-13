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

// default sacred patterns (name substrings / path prefixes), matched case-insensitive.
const SACRED_NAMES: &[&str] = &["strata", "llama", "comfyui", "python", "hermes", "vnc-vm"];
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
    if SYSTEM_PROCESSES.iter().any(|s| lower_name == *s || lower_name == format!("{s}.exe")) {
        return (Tier::Sacred, "windows system process");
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
    // M2 first cut: everything else is gray until idle heuristics land.
    (Tier::Gray, "not yet idle-classified")
}
