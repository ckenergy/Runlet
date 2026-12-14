mod app;
mod devices;
mod ipc;
mod logcat;
mod model;
mod process_guard;
mod project;
mod runner;
mod sdk;
mod store;
mod theme;
mod ui;

use app::{App, parse_cli_args};
use iced::Font;
use ipc::{IpcRequest, try_send_to_existing_instance};

fn main() -> iced::Result {
    let raw_args: Vec<String> = std::env::args().collect();

    if raw_args.iter().any(|a| a == "--check") {
        run_cli_diagnostics();
        return Ok(());
    }

    let (cli_paths, open_logcat_only) = parse_cli_args(&raw_args);

    // Single-instance handoff: if Runlet is already running, ask it to open the new window(s) and exit
    if open_logcat_only && try_send_to_existing_instance(&IpcRequest::OpenLogcat) {
        return Ok(());
    }
    if !cli_paths.is_empty() {
        let mut forwarded_all = true;
        for p in &cli_paths {
            if !try_send_to_existing_instance(&IpcRequest::OpenProject(p.clone())) {
                forwarded_all = false;
                break;
            }
        }
        if forwarded_all {
            return Ok(());
        }
    }

    #[cfg(unix)]
    {
        extern "C" fn on_process_exit() {
            process_guard::kill_all_tracked_children();
            ipc::cleanup_socket(&ipc::socket_path());
        }
        unsafe {
            libc::atexit(on_process_exit);
        }
    }

    let default_font = init_cjk_fonts();

    let result = iced::daemon(App::title, App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .default_font(default_font)
        .run_with(move || App::new(cli_paths, open_logcat_only));

    // Guarantee all subprocess groups and IPC socket are cleaned up when the GUI loop ends
    process_guard::kill_all_tracked_children();
    ipc::cleanup_socket(&ipc::socket_path());
    result
}

/// Ensure macOS 15+ / 26+ / 27+ (where Apple moved `PingFang.ttc` into `/System/Library/AssetsV2/`)
/// registers `PingFang SC` via mmap (`load_font_file`) so both UI text and monospace logs render
/// crisp CJK glyphs without copying the 75MB TTC into heap RAM.
fn init_cjk_fonts() -> Font {
    #[cfg(target_os = "macos")]
    {
        if let Ok(mut fs) = iced::advanced::graphics::text::font_system().write() {
            let db = fs.raw().db_mut();
            let has_pingfang = db.faces().any(|f| {
                f.families
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("PingFang SC"))
            });

            let mut pingfang_ready = has_pingfang;
            if !pingfang_ready && let Ok(assets) = std::fs::read_dir("/System/Library/AssetsV2") {
                'outer: for entry in assets.flatten() {
                    let dir_name = entry.file_name().to_string_lossy().to_string();
                    if !dir_name.starts_with("com_apple_MobileAsset_Font") {
                        continue;
                    }
                    if let Ok(sub_entries) = std::fs::read_dir(entry.path()) {
                        for sub in sub_entries.flatten() {
                            let candidate = sub.path().join("AssetData").join("PingFang.ttc");
                            if candidate.is_file() && db.load_font_file(&candidate).is_ok() {
                                pingfang_ready = true;
                                break 'outer;
                            }
                        }
                    }
                }
            }

            if pingfang_ready {
                return Font::with_name("PingFang SC");
            }

            // Fallback to Hiragino Sans GB (preinstalled in /System/Library/Fonts)
            let has_hiragino = db.faces().any(|f| {
                f.families
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("Hiragino Sans GB"))
            });
            if has_hiragino {
                return Font::with_name("Hiragino Sans GB");
            }
        }
    }

    Font::DEFAULT
}

fn run_cli_diagnostics() {
    let default_font = init_cjk_fonts();
    let catalog = sdk::discover_sdk_catalog();
    println!("=== Runlet 环境自检 ===");
    println!("Default Font: {:?}", default_font);
    println!("Android SDK : {:?}", catalog.android_sdk);
    println!("adb         : {:?}", catalog.adb_path);
    println!("emulator    : {:?}", catalog.emulator_path);
    println!("Flutter SDK ({}):", catalog.flutter_sdks.len());
    for f in &catalog.flutter_sdks {
        println!("  - {} => {}", f.display_label(), f.root.display());
    }
    println!("JDKs ({}):", catalog.jdks.len());
    for j in &catalog.jdks {
        println!("  - {} => {}", j.display_label(), j.home.display());
    }

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let devs = rt.block_on(devices::discover_devices(
        catalog.clone(),
        None,
        !catalog.flutter_sdks.is_empty(),
    ));
    println!("发现设备与模拟器 ({}):", devs.len());
    for d in &devs {
        println!(
            "  - [{}] {:?} {} (id={})",
            d.platform.icon_label(),
            d.state,
            d.display_label(),
            d.id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn verifies_cjk_font_face_loaded_in_fontdb() {
        let font = init_cjk_fonts();
        let mut fs = iced::advanced::graphics::text::font_system().write().unwrap();
        let pingfang_faces: Vec<String> = fs
            .raw()
            .db()
            .faces()
            .flat_map(|f| f.families.iter().map(|(n, _)| n.clone()))
            .filter(|n| n.contains("PingFang"))
            .collect();
        eprintln!(
            "Default font: {font:?}, PingFang faces ({}): {:?}",
            pingfang_faces.len(),
            &pingfang_faces[..pingfang_faces.len().min(12)]
        );
        assert!(
            pingfang_faces.iter().any(|n| n.eq_ignore_ascii_case("PingFang SC")),
            "PingFang SC was NOT registered! Got: {pingfang_faces:?}"
        );
    }
}
