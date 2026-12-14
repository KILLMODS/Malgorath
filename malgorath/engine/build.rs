use std::fs;
use std::path::Path;

fn main() {
    let version_path = Path::new("../VERSION");
    println!("cargo:rerun-if-changed={}", version_path.display());

    let pkg_version = env!("CARGO_PKG_VERSION");
    if let Ok(raw) = fs::read_to_string(version_path) {
        let file_ver = raw.trim();
        if !file_ver.is_empty() && file_ver != pkg_version {
            panic!(
                "Несоответствие версий: VERSION='{}', а CARGO_PKG_VERSION='{}'. Синхронизируйте файлы.",
                file_ver, pkg_version
            );
        }
    }

    #[cfg(windows)]
    {
        let ico_path = Path::new("../assets/malgorath.ico");
        println!("cargo:rerun-if-changed={}", ico_path.display());
        if ico_path.exists() {
            let mut res = winres::WindowsResource::new();
            if let Some(s) = ico_path.to_str() {
                res.set_icon(s);
            }
            let product = format!("Malgorath v{}", pkg_version);
            let desc = format!(
                "Компилятор, виртуальная машина и LSP Malgorath v{}",
                pkg_version
            );
            res.set("ProductName", &product);
            res.set("FileDescription", &desc);
            res.set("ProductVersion", pkg_version);
            res.set("FileVersion", pkg_version);
            let _ = res.compile();
        }
    }
}
