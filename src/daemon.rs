// M2 classifier core: enumerate processes, classify sacred / killable-idle / gray.
// Rules seeded from docs/BLUEPRINT.md requirements pass v1 (locked 12-12).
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

// default sacred patterns (name substrings / path prefixes), matched case-insensitive.
const SACRED_NAMES: &[&str] = &["strata", "llama", "comfyui", "python", "hermes", "vnc-vm"];
const SACRED_PATH_PREFIXES: &[&str] = &[
    r"C:\AI\lane27b",
    r"C:\AI\llama2070",
    r"C:\AI\neuralcompanion",
];

pub fn classify(p: &ProcInfo) -> (Tier, &'static str) {
    let lower_name = p.name.to_lowercase();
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

// load/merge user-edited sacred.toml overrides (TBD).
pub fn load_sacred_toml(_dir: &PathBuf) -> Vec<String> {
    vec![]
}
