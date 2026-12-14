fn main() {
    println!("cargo:rerun-if-changed=assets");
    #[cfg(windows)]
    {
        let mut rc: Option<std::path::PathBuf> = None;
        let kits = std::path::Path::new("C:\\Program Files (x86)\\Windows Kits\\10\\bin");
        if let Ok(rd) = std::fs::read_dir(kits) {
            let mut vers: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
            vers.sort();
            vers.reverse();
            for v in vers {
                let cand = v.join("x64").join("rc.exe");
                if cand.exists() { rc = Some(cand); break; }
            }
        }
        if let Some(rc) = rc {
            let out = std::env::var("OUT_DIR").expect("OUT_DIR");
            let res = std::path::Path::new(&out).join("memory-saver.res");
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
            let status = std::process::Command::new(&rc)
                .arg("/fo").arg(&res).arg("memory-saver.rc")
                .current_dir(&manifest)
                .status();
            if matches!(&status, Ok(s) if s.success()) {
                println!("cargo:rustc-link-arg-bins={}", res.display());
            } else {
                println!("cargo:warning=rc.exe failed ({:?}); shipping without file icon", status);
            }
        } else {
            println!("cargo:warning=rc.exe not found under Windows Kits; no file icon embedded");
        }
    }
}
