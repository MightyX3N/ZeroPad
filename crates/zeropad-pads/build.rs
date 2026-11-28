// SDL is built from source and linked statically. On macOS its `@available` checks need the
// compiler runtime (___isPlatformVersionAtLeast), which rustc's link step leaves out.
fn main() {
    // Android: SDL is its own libSDL3.so; put a copy next to the app's library
    // (target/<triple>/<profile>/), where the Android build picks it up.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rerun-if-env-changed=DEP_SDL3_OUT_DIR");
        if let (Ok(sdl_out), Ok(out)) = (std::env::var("DEP_SDL3_OUT_DIR"), std::env::var("OUT_DIR")) {
            let lib = std::path::Path::new(&sdl_out).join("lib/libSDL3.so");
            // OUT_DIR = target/<triple>/<profile>/build/zeropad-pads-<hash>/out
            if let Some(profile_dir) = std::path::Path::new(&out).ancestors().nth(3) {
                if lib.exists() {
                    let _ = std::fs::copy(&lib, profile_dir.join("libSDL3.so"));
                }
            }
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        if let Ok(out) = std::process::Command::new("xcrun").args(["clang", "--print-resource-dir"]).output() {
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !dir.is_empty() {
                println!("cargo:rustc-link-search=native={dir}/lib/darwin");
                println!("cargo:rustc-link-lib=static=clang_rt.osx");
            }
        }
    }
}
