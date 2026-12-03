//! Copies the unchanged Electron UI (ADR-001) into `ui/` for `frontendDist`, and limits the app's
//! commands to the main window through the capability in `capabilities/`.
use std::{fs, path::Path};

const COMMANDS: &[&str] = &[
    "status",
    "encoders",
    "install_ytdlp",
    "install_ffmpeg",
    "update_ytdlp",
    "youtube_sign_in",
    "youtube_sign_out",
    "pick_folder",
    "open_folder",
    "show_file",
    "set_theme",
    "download",
    "preview",
    "notify",
    "cancel",
    "app_update_state",
    "install_app_update",
];

fn copy(from: &Path, to: &Path) {
    println!("cargo:rerun-if-changed={}", from.display());
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap().flatten() {
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        fs::copy(from, to).unwrap();
    }
}

fn main() {
    let root = Path::new("../..");
    let ui = Path::new("ui");
    let _ = fs::remove_dir_all(ui);
    fs::create_dir_all(ui.join("docs")).unwrap();
    fs::create_dir_all(ui.join("build")).unwrap();
    for file in ["renderer.js", "docs/language.js", "build/icon.svg"] {
        copy(&root.join(file), &ui.join(file));
    }
    copy(&root.join("fonts"), &ui.join("fonts"));
    // The page's own CSP must also let Tauri's IPC through.
    println!("cargo:rerun-if-changed=../../index.html");
    let html = fs::read_to_string(root.join("index.html")).unwrap();
    let patched = html.replace(
        "connect-src 'self';",
        "connect-src 'self' ipc: http://ipc.localhost;",
    );
    assert_ne!(html, patched, "index.html CSP changed: update build.rs");
    fs::write(ui.join("index.html"), patched).unwrap();

    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
