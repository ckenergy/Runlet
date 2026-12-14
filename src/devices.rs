use crate::model::{Device, DevicePlatform, DeviceState, ResolvedProjectSdk, SdkCatalog};
use crate::process_guard::{configure_isolated_process_group, register_child, unregister_child};
use crate::sdk::build_process_env;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Deserialize)]
struct FlutterDeviceJson {
    id: String,
    name: String,
    #[serde(rename = "targetPlatform")]
    target_platform: Option<String>,
    #[serde(default)]
    emulator: bool,
    sdk: Option<String>,
}

pub async fn discover_devices(
    catalog: SdkCatalog,
    resolved_sdk: Option<ResolvedProjectSdk>,
    include_flutter: bool,
) -> Vec<Device> {
    let env = build_process_env(&catalog, resolved_sdk.as_ref());
    let mut connected: Vec<Device> = Vec::new();
    let mut connected_ids: HashSet<String> = HashSet::new();
    let mut running_avds: HashSet<String> = HashSet::new();

    // 1. Query `adb devices -l`
    if let Some(adb) = &catalog.adb_path {
        ensure_adb_server_detached(adb, &env).await;
        if let Ok(out) = run_short_cmd(adb.to_string_lossy().as_ref(), &["devices", "-l"], &env, 5).await {
            for dev in parse_adb_devices(&out) {
                if dev.is_emulator
                    && let Ok(avd_out) = run_short_cmd(
                        adb.to_string_lossy().as_ref(),
                        &["-s", &dev.id, "emu", "avd", "name"],
                        &env,
                        2,
                    )
                    .await
                    && let Some(avd) = avd_out.lines().next().map(str::trim).filter(|s| !s.is_empty() && *s != "OK")
                {
                    running_avds.insert(avd.to_string());
                }
                connected_ids.insert(dev.id.clone());
                connected.push(dev);
            }
        }
    }

    // 2. Query `flutter devices --machine` when Flutter SDK is available
    if include_flutter {
        let flutter_bin = resolved_sdk
            .as_ref()
            .and_then(|r| r.flutter.as_ref())
            .or_else(|| catalog.flutter_sdks.first())
            .map(|f| f.flutter_bin());

        if let Some(flutter) = flutter_bin
            && let Ok(out) = run_short_cmd(
                flutter.to_string_lossy().as_ref(),
                &["devices", "--machine"],
                &env,
                10,
            )
            .await
            {
                for dev in parse_flutter_devices_json(&out) {
                    if let Some(existing) = connected.iter_mut().find(|d| d.id == dev.id) {
                        // Prefer Flutter's richer display name if adb only had raw model
                        if !dev.name.is_empty() {
                            existing.name = dev.name;
                        }
                        if existing.detail.is_none() {
                            existing.detail = dev.detail;
                        }
                    } else if connected_ids.insert(dev.id.clone()) {
                        connected.push(dev);
                    }
                }
            }
    }

    // Sort connected devices: physical Android/iOS first, then emulators, then macOS, then Chrome
    connected.sort_by_key(|d| match (d.platform, d.is_emulator) {
        (DevicePlatform::Android, false) => 0,
        (DevicePlatform::Ios, false) => 1,
        (DevicePlatform::Android, true) => 2,
        (DevicePlatform::Ios, true) => 3,
        (DevicePlatform::MacOs, _) => 4,
        (DevicePlatform::Web, _) => 5,
        _ => 6,
    });

    let mut all_devices = connected;

    // 3. Bootable iOS Simulator (macOS only, when Flutter is enabled)
    if include_flutter && cfg!(target_os = "macos")
        && let Some(ios_bootable) = detect_bootable_ios_simulator(&env).await {
            all_devices.push(ios_bootable);
        }

    // 4. Bootable offline Android Emulators (`emulator -list-avds`)
    if let Some(emulator) = &catalog.emulator_path
        && let Ok(out) = run_short_cmd(emulator.to_string_lossy().as_ref(), &["-list-avds"], &env, 5).await {
            for line in out.lines() {
                let avd = line.trim();
                if avd.is_empty() || avd.starts_with("INFO") || avd.starts_with("WARNING") {
                    continue;
                }
                if running_avds.contains(avd) {
                    continue;
                }
                all_devices.push(Device {
                    id: format!("avd:{avd}"),
                    name: avd.replace('_', " "),
                    platform: DevicePlatform::Android,
                    state: DeviceState::BootableAndroidAvd,
                    is_emulator: true,
                    is_wireless: false,
                    detail: Some(avd.to_string()),
                    avd_name: Some(avd.to_string()),
                });
            }
        }

    all_devices
}

pub fn parse_adb_devices(output: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    for line in output.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(status) = parts.next() else { continue };
        if status != "device" {
            continue;
        }

        let mut kv = HashMap::new();
        for token in parts {
            if let Some((k, v)) = token.split_once(':') {
                kv.insert(k, v);
            }
        }

        let model = kv
            .get("model")
            .copied()
            .map(|m| m.replace('_', " "))
            .unwrap_or_else(|| serial.to_string());
        let is_emulator = serial.starts_with("emulator-");
        let is_wireless = serial.contains(':') && !is_emulator;

        devices.push(Device {
            id: serial.to_string(),
            name: model,
            platform: DevicePlatform::Android,
            state: DeviceState::Connected,
            is_emulator,
            is_wireless,
            detail: Some(serial.to_string()),
            avd_name: None,
        });
    }
    devices
}

pub fn parse_flutter_devices_json(output: &str) -> Vec<Device> {
    // Flutter may print status messages before the JSON array; locate `[`..`]`
    let Some(start) = output.find('[') else {
        return Vec::new();
    };
    let Some(end) = output.rfind(']') else {
        return Vec::new();
    };
    let slice = &output[start..=end];
    let Ok(parsed) = serde_json::from_str::<Vec<FlutterDeviceJson>>(slice) else {
        return Vec::new();
    };

    parsed
        .into_iter()
        .map(|d| {
            let tp = d.target_platform.as_deref().unwrap_or("").to_lowercase();
            let platform = if tp.starts_with("android") {
                DevicePlatform::Android
            } else if tp.starts_with("ios") {
                DevicePlatform::Ios
            } else if tp.starts_with("darwin") || d.id == "macos" {
                DevicePlatform::MacOs
            } else if tp.contains("web") || d.id == "chrome" || d.id == "edge" {
                DevicePlatform::Web
            } else {
                DevicePlatform::Other
            };
            let is_wireless = platform == DevicePlatform::Android
                && d.id.contains(':')
                && !d.id.starts_with("emulator-");

            let name = match platform {
                DevicePlatform::Web if !d.name.to_lowercase().contains("web") => {
                    format!("{} (web)", d.name)
                }
                DevicePlatform::MacOs if !d.name.to_lowercase().contains("desktop") => {
                    format!("{} (desktop)", d.name)
                }
                _ => d.name,
            };

            Device {
                id: d.id,
                name,
                platform,
                state: DeviceState::Connected,
                is_emulator: d.emulator,
                is_wireless,
                detail: d.sdk,
                avd_name: None,
            }
        })
        .collect()
}

async fn detect_bootable_ios_simulator(env: &[(String, String)]) -> Option<Device> {
    let out = run_short_cmd("xcrun", &["simctl", "list", "devices", "available", "-j"], env, 4)
        .await
        .ok()?;
    let val: serde_json::Value = serde_json::from_str(&out).ok()?;
    let devices_map = val.get("devices")?.as_object()?;
    let mut has_ios_sim = false;
    let mut any_booted = false;
    let mut sample_name = String::from("iOS Simulator");

    for (runtime, list) in devices_map {
        if !runtime.contains("iOS") {
            continue;
        }
        if let Some(arr) = list.as_array() {
            for item in arr {
                let available = item
                    .get("isAvailable")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !available {
                    continue;
                }
                has_ios_sim = true;
                if item.get("state").and_then(|v| v.as_str()) == Some("Booted") {
                    any_booted = true;
                } else if let Some(n) = item.get("name").and_then(|v| v.as_str())
                    && n.contains("iPhone") {
                        sample_name = n.to_string();
                    }
            }
        }
    }

    if has_ios_sim && !any_booted {
        Some(Device {
            id: "ios-simulator".to_string(),
            name: sample_name,
            platform: DevicePlatform::Ios,
            state: DeviceState::BootableIosSimulator,
            is_emulator: true,
            is_wireless: false,
            detail: Some("iOS Simulator".to_string()),
            avd_name: None,
        })
    } else {
        None
    }
}

pub async fn launch_android_emulator(catalog: SdkCatalog, avd_name: String) -> Result<String, String> {
    let emulator = catalog
        .emulator_path
        .clone()
        .ok_or_else(|| "未找到 Android emulator 可执行文件".to_string())?;
    let env = build_process_env(&catalog, None);

    // On macOS, launch via `launchctl submit` so the emulator runs outside Runlet.app's
    // macOS coalition (preventing Dock from showing "Running in Background" after quitting Runlet).
    #[cfg(target_os = "macos")]
    {
        let label = format!(
            "com.runlet.avd.{}",
            avd_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>()
        );
        let _ = Command::new("launchctl")
            .args(["remove", &label])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        let mut lcmd = Command::new("launchctl");
        lcmd.args([
            "submit",
            "-l",
            &label,
            "--",
            emulator.to_string_lossy().as_ref(),
            "-avd",
            &avd_name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        for (k, v) in &env {
            lcmd.env(k, v);
        }
        if lcmd.status().await.is_ok_and(|s| s.success()) {
            return Ok(format!(
                "正在启动 Android 模拟器: {avd_name}（启动完成后将自动出现在设备列表中）"
            ));
        }
    }

    let mut cmd = Command::new(&emulator);
    cmd.arg("-avd")
        .arg(&avd_name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }

    cmd.spawn()
        .map_err(|e| format!("启动模拟器 {avd_name} 失败: {e}"))?;
    Ok(format!("正在启动 Android 模拟器: {avd_name}（启动完成后将自动出现在设备列表中）"))
}

pub async fn launch_ios_simulator() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .args(["-a", "Simulator"])
            .status()
            .await
            .map_err(|e| format!("启动 iOS Simulator 失败: {e}"))?;
        if status.success() {
            Ok("正在启动 iOS Simulator（启动完成后将自动出现在设备列表中）".to_string())
        } else {
            Err("未能打开 iOS Simulator，请确认已安装 Xcode".to_string())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("iOS Simulator 仅支持在 macOS 上运行".to_string())
    }
}

pub async fn restart_flutter_daemon(catalog: SdkCatalog, resolved_sdk: Option<ResolvedProjectSdk>) -> Result<String, String> {
    let env = build_process_env(&catalog, resolved_sdk.as_ref());
    // Gracefully terminate stale flutter daemon processes if any, and restart adb detached
    #[cfg(unix)]
    let _ = run_short_cmd("pkill", &["-f", "flutter_tools.*daemon"], &env, 3).await;
    if let Some(adb) = &catalog.adb_path {
        ensure_adb_server_detached(adb, &env).await;
    }
    Ok("已重置 Flutter Daemon 并刷新设备服务".to_string())
}

/// On macOS, if `adb` server isn't listening on `127.0.0.1:5037`, start it via `launchctl submit`
/// so `adb fork-server` runs under `launchd` instead of inside `Runlet.app`'s macOS coalition.
/// Otherwise macOS Dock keeps showing Runlet as "Running in Background" (`exited-with-subordinates`)
/// even after `runlet` has completely exited.
async fn ensure_adb_server_detached(adb: &std::path::Path, env: &[(String, String)]) {
    #[cfg(target_os = "macos")]
    {
        if std::net::TcpStream::connect_timeout(
            &"127.0.0.1:5037".parse().unwrap(),
            Duration::from_millis(60),
        )
        .is_ok()
        {
            return;
        }
        let label = "com.runlet.adb-server";
        let _ = Command::new("launchctl")
            .args(["remove", label])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        let mut cmd = Command::new("launchctl");
        cmd.args(["submit", "-l", label, "--", adb.to_string_lossy().as_ref(), "start-server"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), cmd.status()).await;
        // Wait briefly for port 5037 to come up, then remove the transient launchd job label
        for _ in 0..15 {
            if std::net::TcpStream::connect_timeout(
                &"127.0.0.1:5037".parse().unwrap(),
                Duration::from_millis(40),
            )
            .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = Command::new("launchctl")
            .args(["remove", label])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (adb, env);
    }
}

pub async fn adb_connect_wireless(catalog: SdkCatalog, address: String) -> Result<String, String> {
    let adb = catalog
        .adb_path
        .clone()
        .ok_or_else(|| "未找到 adb".to_string())?;
    let env = build_process_env(&catalog, None);
    let out = run_short_cmd(adb.to_string_lossy().as_ref(), &["connect", address.trim()], &env, 8).await?;
    if out.to_lowercase().contains("connected") {
        Ok(out.trim().to_string())
    } else {
        Err(out.trim().to_string())
    }
}

pub async fn adb_pair_wireless(
    catalog: SdkCatalog,
    address: String,
    code: String,
) -> Result<String, String> {
    let adb = catalog
        .adb_path
        .clone()
        .ok_or_else(|| "未找到 adb".to_string())?;
    let env = build_process_env(&catalog, None);
    let out = run_short_cmd(
        adb.to_string_lossy().as_ref(),
        &["pair", address.trim(), code.trim()],
        &env,
        10,
    )
    .await?;
    if out.to_lowercase().contains("successfully paired") {
        Ok(out.trim().to_string())
    } else {
        Err(out.trim().to_string())
    }
}

pub async fn adb_disconnect_wireless(catalog: SdkCatalog, address: String) -> Result<String, String> {
    let adb = catalog
        .adb_path
        .clone()
        .ok_or_else(|| "未找到 adb".to_string())?;
    let env = build_process_env(&catalog, None);
    let out = run_short_cmd(adb.to_string_lossy().as_ref(), &["disconnect", address.trim()], &env, 5).await?;
    Ok(out.trim().to_string())
}

pub async fn adb_uninstall_app(
    catalog: SdkCatalog,
    device_id: String,
    package_id: String,
) -> Result<String, String> {
    let adb = catalog
        .adb_path
        .clone()
        .ok_or_else(|| "未找到 adb".to_string())?;
    let env = build_process_env(&catalog, None);
    let out = run_short_cmd(
        adb.to_string_lossy().as_ref(),
        &["-s", &device_id, "uninstall", &package_id],
        &env,
        15,
    )
    .await?;
    if out.contains("Success") {
        Ok(format!("已从 {device_id} 卸载 {package_id}"))
    } else {
        Err(format!("卸载失败: {}", out.trim()))
    }
}

pub async fn adb_clear_app_data(
    catalog: SdkCatalog,
    device_id: String,
    package_id: String,
) -> Result<String, String> {
    let adb = catalog
        .adb_path
        .clone()
        .ok_or_else(|| "未找到 adb".to_string())?;
    let env = build_process_env(&catalog, None);
    let out = run_short_cmd(
        adb.to_string_lossy().as_ref(),
        &["-s", &device_id, "shell", "pm", "clear", &package_id],
        &env,
        10,
    )
    .await?;
    if out.contains("Success") {
        Ok(format!("已清除 {device_id} 上 {package_id} 的应用数据"))
    } else {
        Err(format!("清除数据失败: {}", out.trim()))
    }
}

pub async fn list_installed_packages(catalog: SdkCatalog, device_id: String) -> Vec<String> {
    let Some(adb) = &catalog.adb_path else {
        return Vec::new();
    };
    let env = build_process_env(&catalog, None);
    let Ok(out) = run_short_cmd(
        adb.to_string_lossy().as_ref(),
        &["-s", &device_id, "shell", "pm", "list", "packages", "-3"],
        &env,
        8,
    )
    .await
    else {
        return Vec::new();
    };

    let mut pkgs: Vec<String> = out
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:").map(ToString::to_string))
        .collect();
    pkgs.sort();
    pkgs
}

async fn run_short_cmd(
    bin: &str,
    args: &[&str],
    env: &[(String, String)],
    timeout_secs: u64,
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_isolated_process_group(&mut cmd);
    for (k, v) in env {
        cmd.env(k, v);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("执行 {bin} 失败: {e}"))?;
    let pid = child.id();
    register_child(pid);

    let res = tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait_with_output()).await;
    unregister_child(pid);

    let output = res
        .map_err(|_| {
            crate::process_guard::kill_process_tree(pid);
            format!("命令超时: {bin}")
        })?
        .map_err(|e| format!("执行 {bin} 失败: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if stdout.trim().is_empty() && !stderr.trim().is_empty() {
        Ok(stderr)
    } else {
        Ok(stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_l() {
        let sample = "List of devices attached\n\
emulator-5554          device product:sdk_gphone64_arm64 model:Pixel_4a_API_33 device:emu64a transport_id:1\n\
192.168.1.50:5555      device product:husky model:Pixel_8_Pro device:husky transport_id:2\n\
offline-123            offline\n";
        let devs = parse_adb_devices(sample);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].id, "emulator-5554");
        assert_eq!(devs[0].name, "Pixel 4a API 33");
        assert!(devs[0].is_emulator);
        assert!(!devs[0].is_wireless);
        assert_eq!(devs[1].id, "192.168.1.50:5555");
        assert!(devs[1].is_wireless);
    }

    #[test]
    fn parses_flutter_devices_machine() {
        let sample = r#"Some flutter warning
[
  {"id":"chrome","name":"Chrome","targetPlatform":"web-javascript","emulator":false,"sdk":"Chrome 130"},
  {"id":"macos","name":"macOS","targetPlatform":"darwin","emulator":false,"sdk":"macOS 15"}
]"#;
        let devs = parse_flutter_devices_json(sample);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].platform, DevicePlatform::Web);
        assert_eq!(devs[0].name, "Chrome (web)");
        assert_eq!(devs[1].platform, DevicePlatform::MacOs);
        assert_eq!(devs[1].name, "macOS (desktop)");
    }
}
