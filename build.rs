use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-env-changed=OMNIVIEW_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=OMNIVIEW_WINDRES");
    if let Ok(commit) = env::var("OMNIVIEW_BUILD_COMMIT") {
        println!("cargo:rustc-env=OMNIVIEW_BUILD_COMMIT={commit}");
    }
    println!("cargo:rerun-if-changed=assets/omniview.rc");
    let target = env::var("TARGET").unwrap();
    if !target.contains("windows") {
        return;
    }
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("omniview-resource.o");
    let arch = if target.starts_with("i686") {
        "i686"
    } else {
        "x86_64"
    };
    let tools: Vec<String> = match env::var("OMNIVIEW_WINDRES") {
        Ok(tool) => vec![tool],
        Err(_) => vec![format!("{arch}-w64-mingw32-windres"), "windres".into()],
    };
    let mut last_error = String::new();
    let mut compiled = false;
    for tool in tools {
        match Command::new(&tool)
            .args([
                "--codepage=65001",
                "-i",
                "assets/omniview.rc",
                "-O",
                "coff",
                "-o",
            ])
            .arg(&object)
            .status()
        {
            Ok(status) if status.success() => {
                compiled = true;
                break;
            }
            Ok(status) => last_error = format!("{tool} exited with {status}"),
            Err(e) => last_error = format!("{tool}: {e}"),
        }
    }
    assert!(
        compiled,
        "Install LLVM-MinGW (windres is required for Windows version metadata): {last_error}"
    );
    println!("cargo:rustc-link-arg={}", object.display());
}
