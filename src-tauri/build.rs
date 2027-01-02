fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    tauri_build::build();
    copy_sherpa_runtime();
}

/// Copy the sherpa-onnx / onnxruntime DLLs next to every built binary.
///
/// `sherpa-onnx-sys` copies the DLLs to `target/<profile>/` when
/// `SHERPA_ONNX_LIB_DIR` is set, but `cargo test` executes the test harness
/// from `target/<profile>/deps/`. Windows resolves the import table from the
/// executable directory, so the test binary needs the DLLs there as well.
/// `tauri build` also runs this script, making the release and debug apps
/// self-contained next to `ielts-lite.exe`.
fn copy_sherpa_runtime() {
    #[cfg(target_os = "windows")]
    {
        use std::env;
        use std::fs;
        use std::path::{Path, PathBuf};

        let native = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("native")
            .join("win-x64");
        let dlls = [
            "sherpa-onnx-c-api.dll",
            "onnxruntime.dll",
            "onnxruntime_providers_shared.dll",
        ];
        for dll in dlls {
            println!("cargo:rerun-if-changed={}", native.join(dll).display());
            println!("cargo:rerun-if-env-changed=SHERPA_ONNX_LIB_DIR");
        }
        let Some(out_dir) = env::var_os("OUT_DIR").map(PathBuf::from) else {
            return;
        };
        // OUT_DIR = <target>/<profile>/build/<crate>-<hash>/out
        let Some(profile_dir) = out_dir.ancestors().nth(3).map(Path::to_path_buf) else {
            return;
        };
        let mut destinations = vec![profile_dir.clone(), profile_dir.join("deps")];
        if profile_dir.file_name().and_then(|name| name.to_str()) == Some("debug") {
            // Tauri debug binaries also look in examples/ (documented by the
            // upstream build script), harmless to keep in sync.
            destinations.push(profile_dir.join("examples"));
        }
        for destination in destinations {
            if fs::create_dir_all(&destination).is_err() {
                continue;
            }
            for dll in dlls {
                let source = native.join(dll);
                let target = destination.join(dll);
                if source.is_file() {
                    if let Err(err) = fs::copy(&source, &target) {
                        println!("cargo:warning=copy {} failed: {err}", source.display());
                    }
                }
            }
        }
    }
}
