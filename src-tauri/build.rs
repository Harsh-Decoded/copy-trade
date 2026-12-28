//! Build-time facts for "About this version": the commit and the build time.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().expect("src-tauri sits in the repository root");

    println!("cargo:rustc-env=APP_COMMIT={}", commit(root));
    // To the second: the time this build script last ran, which it does whenever the code, the brand or git changes.
    println!(
        "cargo:rustc-env=APP_BUILT_AT={}",
        jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).expect("now is in range")
    );
    for path in ["brand/brand.json", "crates", ".git/HEAD", ".git/index"] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    println!("cargo:rerun-if-changed=src");
    tauri_build::build();
}

/// The short commit hash, with "-modified" when the working tree differs from it; "unknown" outside git.
fn commit(root: &Path) -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    match git(&["rev-parse", "--short=7", "HEAD"]) {
        Some(hash) if !hash.is_empty() => {
            // --no-optional-locks: status must not rewrite .git/index, which would rerun this script on every build.
            let modified = git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|s| !s.is_empty());
            if modified { format!("{hash}-modified") } else { hash }
        }
        _ => "unknown".to_owned(),
    }
}
