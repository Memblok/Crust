fn main() {
    // Embed Windows icon when building on Windows.
    #[cfg(target_os = "windows")]
    {
        let rc = "assets/cjoxdu.rc";
        if std::path::Path::new(rc).exists() {
            println!("cargo:rerun-if-changed={rc}");
            println!("cargo:rerun-if-changed=assets/cjoxdu.ico");
            // Try llvm-rc/windres/rc via cc-style manual compile is heavy; use simple rc.exe if present.
            let rc_exe = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe";
            if std::path::Path::new(rc_exe).exists() {
                let out = std::env::var("OUT_DIR").unwrap();
                let res = format!("{out}\\cjoxdu.res");
                let status = std::process::Command::new(rc_exe)
                    .args(["/nologo", "/fo", &res, rc])
                    .status();
                if let Ok(s) = status {
                    if s.success() {
                        println!("cargo:rustc-link-arg={res}");
                    } else {
                        println!("cargo:warning=rc.exe failed to compile icon resource");
                    }
                }
            } else {
                println!("cargo:warning=rc.exe not found; building without embedded icon");
            }
        }
    }
}
