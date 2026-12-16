use crate::logcat::next_log_seq;
use crate::model::{
    BuildMode, Device, LogLevel, LogLine, ProjectInfo, ProjectKind, RunConfig, RunConfigKind,
    SdkCatalog, SessionStatus,
};
use crate::process_guard::{
    configure_isolated_process_group, kill_process_tree, register_child, unregister_child,
};
use crate::project::{capitalize_first, detect_android_package_id};
use crate::sdk::build_process_env;
use chrono::Local;
use regex::Regex;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceAction {
    FlutterPubGet,
    FlutterClean,
    GradleClean,
}

impl MaintenanceAction {
    pub fn title(self) -> &'static str {
        match self {
            Self::FlutterPubGet => "flutter pub get",
            Self::FlutterClean => "flutter clean",
            Self::GradleClean => "gradlew clean",
        }
    }
}

#[derive(Debug, Clone)]
pub enum RunnerCommand {
    HotReload,
    HotRestart,
    Input(String),
    Stop,
}

#[derive(Debug, Clone)]
pub enum RunnerEvent {
    Lines(Vec<LogLine>),
    Status(SessionStatus),
    DevToolsUrl(String),
    CommandFinished(Option<i32>),
    Exited,
}

#[derive(Clone)]
pub struct RunnerHandle {
    cmd_tx: mpsc::UnboundedSender<RunnerCommand>,
}

impl RunnerHandle {
    pub fn hot_reload(&self) {
        let _ = self.cmd_tx.send(RunnerCommand::HotReload);
    }

    pub fn hot_restart(&self) {
        let _ = self.cmd_tx.send(RunnerCommand::HotRestart);
    }

    pub fn stop(&self) {
        let _ = self.cmd_tx.send(RunnerCommand::Stop);
    }

    pub fn input(&self, value: String) {
        let _ = self.cmd_tx.send(RunnerCommand::Input(value));
    }
}

pub fn make_system_log(text: impl Into<String>, level: LogLevel) -> LogLine {
    let text = text.into();
    LogLine {
        seq: next_log_seq(),
        timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
        level,
        tag: Some("Runlet".to_string()),
        pid: None,
        raw: text.clone(),
        text,
    }
}

pub fn strip_ansi(input: &str) -> String {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    let re = ANSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
    re.replace_all(input, "").to_string()
}

pub fn extract_devtools_url(line: &str) -> Option<String> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_RE.get_or_init(|| Regex::new(r"https?://127\.0\.0\.1:\d+\S*").unwrap());
    let lower = line.to_lowercase();
    if (lower.contains("devtools") || lower.contains("profiler"))
        && let Some(m) = re.find(line) {
            return Some(m.as_str().trim_end_matches(['.', ',', ')']).to_string());
        }
    None
}

pub fn classify_console_line(line: &str, is_stderr: bool) -> LogLevel {
    let lower = line.to_lowercase();
    if lower.contains("fatal exception")
        || lower.contains("unhandled exception")
        || lower.contains("failure: build failed")
        || lower.starts_with("e/")
        || lower.contains("error:")
        || lower.contains("exception caught by")
        || lower.contains("compilation failed")
        || (is_stderr && (lower.contains("error") || lower.contains("failed") || lower.contains("exception")))
    {
        LogLevel::Error
    } else if lower.starts_with("w/")
        || lower.contains("warning:")
        || lower.contains("deprecated")
        || lower.contains("[warn]")
    {
        LogLevel::Warn
    } else if lower.starts_with("d/") {
        LogLevel::Debug
    } else if lower.starts_with("v/") {
        LogLevel::Verbose
    } else {
        LogLevel::Info
    }
}

pub fn spawn_run_session(
    catalog: SdkCatalog,
    project: ProjectInfo,
    config: RunConfig,
    device: Device,
    build_mode: BuildMode,
    event_tx: mpsc::UnboundedSender<RunnerEvent>,
) -> RunnerHandle {
    match config.kind {
        RunConfigKind::Flutter => {
            spawn_flutter_run(catalog, project, config, device, build_mode, event_tx)
        }
        RunConfigKind::Android => {
            spawn_android_run(catalog, project, config, device, build_mode, event_tx)
        }
    }
}

fn spawn_flutter_run(
    catalog: SdkCatalog,
    project: ProjectInfo,
    config: RunConfig,
    device: Device,
    build_mode: BuildMode,
    event_tx: mpsc::UnboundedSender<RunnerEvent>,
) -> RunnerHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RunnerCommand>();

    tokio::spawn(async move {
        let flutter_bin: PathBuf = project
            .resolved_sdk
            .flutter
            .as_ref()
            .or_else(|| catalog.flutter_sdks.first())
            .map(|s| s.flutter_bin())
            .unwrap_or_else(|| PathBuf::from("flutter"));

        let mut args: Vec<String> = vec!["run".to_string(), "-d".to_string(), device.id.clone()];

        if !config.entrypoint.trim().is_empty() {
            args.push("-t".to_string());
            args.push(config.entrypoint.trim().to_string());
        }
        let extra_tokens = shell_words::split(&config.extra_args).unwrap_or_else(|_| {
            config
                .extra_args
                .split_whitespace()
                .map(ToString::to_string)
                .collect()
        });
        let has_flavor_flag = extra_tokens
            .iter()
            .any(|t| t == "--flavor" || t.starts_with("--flavor="));
        if !has_flavor_flag
            && let Some(flavor) = &config.flavor
            && !flavor.trim().is_empty()
        {
            args.push("--flavor".to_string());
            args.push(flavor.trim().to_string());
        }

        let has_mode_flag = extra_tokens
            .iter()
            .any(|t| matches!(t.as_str(), "--debug" | "--profile" | "--release"));
        if !has_mode_flag {
            args.push(build_mode.flutter_flag().to_string());
        }
        args.extend(extra_tokens);

        let env = build_process_env(&catalog, Some(&project.resolved_sdk));
        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Building));
        let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
            format!(
                "[RUN] {} {}  (设备: {} · 模式: {})",
                flutter_bin.display(),
                args.join(" "),
                device.name,
                build_mode.label()
            ),
            LogLevel::System,
        )]));

        let mut cmd = Command::new(&flutter_bin);
        cmd.args(&args)
            .current_dir(&project.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        configure_isolated_process_group(&mut cmd);
        for (k, v) in &env {
            cmd.env(k, v);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("启动 flutter run 失败: {e}");
                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                    msg.clone(),
                    LogLevel::Error,
                )]));
                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(msg)));
                let _ = event_tx.send(RunnerEvent::Exited);
                return;
            }
        };
        let child_pid = child.id();
        register_child(child_pid);

        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(String, bool)>();
        if let Some(out) = stdout {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, false)).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, true)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut batch: Vec<LogLine> = Vec::with_capacity(64);
        let mut flush_tick = tokio::time::interval(Duration::from_millis(60));
        flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                Some(rcmd) = cmd_rx.recv() => {
                    match rcmd {
                        RunnerCommand::HotReload => {
                            if let Some(ref mut inp) = stdin {
                                let _ = inp.write_all(b"r").await;
                                let _ = inp.flush().await;
                                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                                    "[Hot Reload] 触发热重载 (r)...",
                                    LogLevel::System,
                                )]));
                            }
                        }
                        RunnerCommand::HotRestart => {
                            if let Some(ref mut inp) = stdin {
                                let _ = inp.write_all(b"R").await;
                                let _ = inp.flush().await;
                                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                                    "[Hot Restart] 触发热重启 (R)...",
                                    LogLevel::System,
                                )]));
                            }
                        }
                        RunnerCommand::Input(_) => {}
                        RunnerCommand::Stop => {
                            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopping));
                            let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                                "[STOP] 正在停止 Flutter 会话...",
                                LogLevel::System,
                            )]));
                            if let Some(ref mut inp) = stdin {
                                let _ = inp.write_all(b"q").await;
                                let _ = inp.flush().await;
                            }
                            // Wait briefly for clean shutdown, then kill the entire process group
                            let waited = tokio::time::timeout(Duration::from_millis(1200), child.wait()).await;
                            if waited.is_err() {
                                kill_process_tree(child_pid);
                                let _ = child.kill().await;
                                let _ = child.wait().await;
                            } else {
                                unregister_child(child_pid);
                            }
                            if !batch.is_empty() {
                                let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
                            }
                            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
                            let _ = event_tx.send(RunnerEvent::Exited);
                            return;
                        }
                    }
                }
                _ = flush_tick.tick() => {
                    if !batch.is_empty() {
                        let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
                    }
                }
                maybe_line = line_rx.recv() => {
                    match maybe_line {
                        Some((raw, is_stderr)) => {
                            let clean = strip_ansi(&raw);
                            if clean.trim().is_empty() {
                                continue;
                            }
                            // Lifecycle & DevTools detection
                            if let Some(url) = extract_devtools_url(&clean) {
                                let _ = event_tx.send(RunnerEvent::DevToolsUrl(url));
                            }
                            if clean.contains("Installing build/") || clean.contains("Installing ") {
                                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Installing));
                            } else if clean.contains("Flutter run key commands.")
                                || clean.contains("Syncing files to device")
                                || clean.contains("To hot reload changes")
                                || clean.contains("is available at:")
                            {
                                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Running));
                            }

                            let level = classify_console_line(&clean, is_stderr);
                            batch.push(LogLine {
                                seq: next_log_seq(),
                                timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                                level,
                                tag: if is_stderr { Some("stderr".to_string()) } else { None },
                                pid: None,
                                raw: clean.clone(),
                                text: clean,
                            });
                            if batch.len() >= 100 {
                                let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
                            }
                        }
                        None => break,
                    }
                }
            }
        }

        if !batch.is_empty() {
            let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
        }

        let exit_code = child.wait().await.ok().and_then(|s| s.code());
        unregister_child(child_pid);
        if exit_code == Some(0) {
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
        } else {
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(format!(
                "进程异常退出 (code: {:?})",
                exit_code
            ))));
        }
        let _ = event_tx.send(RunnerEvent::Exited);
    });

    RunnerHandle { cmd_tx }
}

fn gradlew_script_name() -> &'static str {
    if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    }
}

fn build_gradle_invocation(gradlew: &std::path::Path, extra_args: Vec<String>) -> (PathBuf, Vec<String>) {
    if cfg!(windows) {
        let mut args = vec!["/C".to_string(), gradlew.to_string_lossy().to_string()];
        args.extend(extra_args);
        (PathBuf::from("cmd"), args)
    } else {
        let mut args = vec![gradlew.to_string_lossy().to_string()];
        args.extend(extra_args);
        (PathBuf::from("/bin/sh"), args)
    }
}

fn spawn_android_run(
    catalog: SdkCatalog,
    project: ProjectInfo,
    config: RunConfig,
    device: Device,
    build_mode: BuildMode,
    event_tx: mpsc::UnboundedSender<RunnerEvent>,
) -> RunnerHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RunnerCommand>();

    tokio::spawn(async move {
        let gw_name = gradlew_script_name();
        let android_dir = if project.kind == ProjectKind::Flutter
            && project.root.join("android").join(gw_name).is_file()
        {
            project.root.join("android")
        } else {
            project.root.clone()
        };

        let gradlew = android_dir.join(gw_name);
        if !gradlew.is_file() {
            let msg = format!("未在 {} 找到 {} 脚本", android_dir.display(), gw_name);
            let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                msg.clone(),
                LogLevel::Error,
            )]));
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(msg)));
            let _ = event_tx.send(RunnerEvent::Exited);
            return;
        }

        let mut cfg_for_variant = config.clone();
        cfg_for_variant.build_mode = build_mode;
        let variant = capitalize_first(&cfg_for_variant.resolved_gradle_variant());
        let task = format!(":{}:install{}", config.module, variant);

        let mut gradle_args = vec![
            task.clone(),
            format!("-Pandroid.injected.device.serial={}", device.id),
        ];
        if let Ok(extra) = shell_words::split(&config.extra_args) {
            gradle_args.extend(extra);
        }
        let (shell_bin, args) = build_gradle_invocation(&gradlew, gradle_args);

        let mut env = build_process_env(&catalog, Some(&project.resolved_sdk));
        // Scope Gradle install strictly to this target device (critical for multi-device runs!)
        env.push(("ANDROID_SERIAL".to_string(), device.id.clone()));

        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Building));
        let jdk_label = project
            .resolved_sdk
            .jdk
            .as_ref()
            .map(|j| j.name.as_str())
            .unwrap_or("默认 JDK");
        let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
            format!(
                "[RUN] ./gradlew {}  (设备: {} · JDK: {})",
                task, device.name, jdk_label
            ),
            LogLevel::System,
        )]));

        let mut cmd = Command::new(&shell_bin);
        cmd.args(&args)
            .current_dir(&android_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        configure_isolated_process_group(&mut cmd);
        for (k, v) in &env {
            cmd.env(k, v);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("启动 Gradle 构建失败: {e}");
                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                    msg.clone(),
                    LogLevel::Error,
                )]));
                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(msg)));
                let _ = event_tx.send(RunnerEvent::Exited);
                return;
            }
        };
        let child_pid = child.id();
        register_child(child_pid);

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(String, bool)>();
        if let Some(out) = stdout {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, false)).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, true)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut batch: Vec<LogLine> = Vec::with_capacity(64);
        let mut flush_tick = tokio::time::interval(Duration::from_millis(60));
        flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                Some(rcmd) = cmd_rx.recv() => {
                    if matches!(rcmd, RunnerCommand::Stop) {
                        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopping));
                        kill_process_tree(child_pid);
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                            "[STOP] 已取消 Gradle 构建",
                            LogLevel::System,
                        )]));
                        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
                        let _ = event_tx.send(RunnerEvent::Exited);
                        return;
                    }
                }
                _ = flush_tick.tick() => {
                    if !batch.is_empty() {
                        let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
                    }
                }
                maybe_line = line_rx.recv() => {
                    match maybe_line {
                        Some((raw, is_stderr)) => {
                            let clean = strip_ansi(&raw);
                            if clean.trim().is_empty() {
                                continue;
                            }
                            if clean.contains(":install") {
                                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Installing));
                            }
                            let level = classify_console_line(&clean, is_stderr);
                            batch.push(LogLine {
                                seq: next_log_seq(),
                                timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                                level,
                                tag: Some("Gradle".to_string()),
                                pid: None,
                                raw: clean.clone(),
                                text: clean,
                            });
                            if batch.len() >= 100 {
                                let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
                            }
                        }
                        None => break,
                    }
                }
            }
        }

        if !batch.is_empty() {
            let _ = event_tx.send(RunnerEvent::Lines(std::mem::take(&mut batch)));
        }

        let status = child.wait().await.ok();
        unregister_child(child_pid);
        if !status.is_some_and(|s| s.success()) {
            let code = status.and_then(|s| s.code());
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(format!(
                "Gradle 构建失败 (code: {:?})",
                code
            ))));
            let _ = event_tx.send(RunnerEvent::Exited);
            return;
        }

        // Launch installed app on device via adb
        let pkg_id = detect_android_package_id(&android_dir, &config.module, config.flavor.as_deref())
            .or_else(|| project.android_package_id.clone());
        let activity = config
            .launch_activity
            .clone()
            .or_else(|| project.android_launch_activity.clone());

        if let (Some(adb), Some(pkg)) = (&catalog.adb_path, &pkg_id) {
            let launched = launch_android_app(adb, &device.id, pkg, activity.as_deref(), &env).await;
            match launched {
                Ok(info) => {
                    let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                        format!("✓ 安装并启动成功: {info}（可切换到「应用 Logcat」查看实时日志）"),
                        LogLevel::System,
                    )]));
                    let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Running));
                }
                Err(err) => {
                    let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                        format!("⚠ APK 已安装，但自动拉起 Activity 失败: {err}"),
                        LogLevel::Warn,
                    )]));
                    let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Running));
                }
            }

            // Stay alive until user presses Stop -> `am force-stop <pkg>`
            while let Some(rcmd) = cmd_rx.recv().await {
                if matches!(rcmd, RunnerCommand::Stop) {
                    let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopping));
                    let _ = Command::new(adb)
                        .args(["-s", &device.id, "shell", "am", "force-stop", pkg])
                        .status()
                        .await;
                    let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                        format!("■ 已停止应用 {pkg}"),
                        LogLevel::System,
                    )]));
                    break;
                }
            }
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
            let _ = event_tx.send(RunnerEvent::Exited);
        } else {
            let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                "✓ APK 安装完成（未检测到 applicationId，请在设备上手动点击图标启动）",
                LogLevel::System,
            )]));
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
            let _ = event_tx.send(RunnerEvent::Exited);
        }
    });

    RunnerHandle { cmd_tx }
}

async fn launch_android_app(
    adb: &std::path::Path,
    device_id: &str,
    package_id: &str,
    activity: Option<&str>,
    env: &[(String, String)],
) -> Result<String, String> {
    if let Some(act) = activity {
        let component = if !act.contains('.') {
            format!("{package_id}/.{act}")
        } else {
            format!("{package_id}/{act}")
        };
        let mut cmd = Command::new(adb);
        cmd.args(["-s", device_id, "shell", "am", "start", "-n", &component]);
        for (k, v) in env {
            cmd.env(k, v);
        }
        if let Ok(out) = cmd.output().await {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            if out.status.success() && !stderr.contains("Error") && !stdout.contains("Error") {
                return Ok(component);
            }
        }
    }

    // Universal launcher fallback via `monkey`
    let mut cmd = Command::new(adb);
    cmd.args([
        "-s",
        device_id,
        "shell",
        "monkey",
        "-p",
        package_id,
        "-c",
        "android.intent.category.LAUNCHER",
        "1",
    ]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().await.map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(package_id.to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn spawn_maintenance_task(
    catalog: SdkCatalog,
    project: ProjectInfo,
    action: MaintenanceAction,
    event_tx: mpsc::UnboundedSender<RunnerEvent>,
) -> RunnerHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RunnerCommand>();

    tokio::spawn(async move {
        let env = build_process_env(&catalog, Some(&project.resolved_sdk));
        let (bin, args, workdir): (PathBuf, Vec<String>, PathBuf) = match action {
            MaintenanceAction::FlutterPubGet => {
                let flutter = project
                    .resolved_sdk
                    .flutter
                    .as_ref()
                    .or_else(|| catalog.flutter_sdks.first())
                    .map(|s| s.flutter_bin())
                    .unwrap_or_else(|| PathBuf::from("flutter"));
                (flutter, vec!["pub".into(), "get".into()], project.root.clone())
            }
            MaintenanceAction::FlutterClean => {
                let flutter = project
                    .resolved_sdk
                    .flutter
                    .as_ref()
                    .or_else(|| catalog.flutter_sdks.first())
                    .map(|s| s.flutter_bin())
                    .unwrap_or_else(|| PathBuf::from("flutter"));
                (flutter, vec!["clean".into()], project.root.clone())
            }
            MaintenanceAction::GradleClean => {
                let gw_name = gradlew_script_name();
                let android_dir = if project.kind == ProjectKind::Flutter
                    && project.root.join("android").join(gw_name).is_file()
                {
                    project.root.join("android")
                } else {
                    project.root.clone()
                };
                let gradlew = android_dir.join(gw_name);
                let (shell_bin, shell_args) = build_gradle_invocation(&gradlew, vec!["clean".into()]);
                (shell_bin, shell_args, android_dir)
            }
        };

        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Building));
        let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
            format!("[TASK] 执行维护命令: {} (目录: {})", action.title(), workdir.display()),
            LogLevel::System,
        )]));

        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .current_dir(&workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        configure_isolated_process_group(&mut cmd);
        for (k, v) in &env {
            cmd.env(k, v);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("执行失败: {e}");
                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                    msg.clone(),
                    LogLevel::Error,
                )]));
                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(msg)));
                let _ = event_tx.send(RunnerEvent::Exited);
                return;
            }
        };
        let child_pid = child.id();
        register_child(child_pid);

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(String, bool)>();
        if let Some(out) = stdout {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, false)).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx.send((line, true)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        loop {
            tokio::select! {
                Some(RunnerCommand::Stop) = cmd_rx.recv() => {
                    kill_process_tree(child_pid);
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
                    let _ = event_tx.send(RunnerEvent::Exited);
                    return;
                }
                maybe_line = line_rx.recv() => {
                    match maybe_line {
                        Some((raw, is_stderr)) => {
                            let clean = strip_ansi(&raw);
                            if !clean.trim().is_empty() {
                                let level = classify_console_line(&clean, is_stderr);
                                let _ = event_tx.send(RunnerEvent::Lines(vec![LogLine {
                                    seq: next_log_seq(),
                                    timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                                    level,
                                    tag: Some(action.title().to_string()),
                                    pid: None,
                                    raw: clean.clone(),
                                    text: clean,
                                }]));
                            }
                        }
                        None => break,
                    }
                }
            }
        }

        let status = child.wait().await.ok();
        unregister_child(child_pid);
        if status.is_some_and(|s| s.success()) {
            let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                format!("✓ {} 执行完成", action.title()),
                LogLevel::System,
            )]));
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
            let _ = event_tx.send(RunnerEvent::Exited);
        } else {
            let code = status.and_then(|s| s.code());
            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(format!(
                "{} 失败 (code: {:?})",
                action.title(),
                code
            ))));
            let _ = event_tx.send(RunnerEvent::Exited);
        }
    });

    RunnerHandle { cmd_tx }
}

/// Run a user-entered shell command in the project's root directory.
pub fn spawn_command_task(
    catalog: SdkCatalog,
    project: ProjectInfo,
    command: String,
    event_tx: mpsc::UnboundedSender<RunnerEvent>,
) -> RunnerHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RunnerCommand>();

    tokio::spawn(async move {
        let env = build_process_env(&catalog, Some(&project.resolved_sdk));
        #[cfg(windows)]
        let (shell, args) = (PathBuf::from("cmd"), vec!["/Q".to_string(), "/D".to_string()]);
        #[cfg(not(windows))]
        let (shell, args) = (PathBuf::from("/bin/sh"), vec!["-s".to_string()]);

        let mut cmd = Command::new(&shell);
        cmd.args(&args)
            .current_dir(&project.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        configure_isolated_process_group(&mut cmd);
        for (key, value) in &env {
            cmd.env(key, value);
        }

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(error) => {
                let message = format!("启动命令失败: {error}");
                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                    message.clone(), LogLevel::Error,
                )]));
                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(message)));
                let _ = event_tx.send(RunnerEvent::Exited);
                return;
            }
        };

        let child_pid = child.id();
        register_child(child_pid);
        let mut stdin = child.stdin.take();
        if let Some(stdin) = stdin.as_mut()
            && let Err(error) = write_shell_command(stdin, &command).await {
                let message = format!("发送命令失败: {error}");
                let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                    message.clone(), LogLevel::Error,
                )]));
                let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Failed(message)));
                kill_process_tree(child_pid);
                let _ = child.kill().await;
                let _ = child.wait().await;
                unregister_child(child_pid);
                let _ = event_tx.send(RunnerEvent::Exited);
                return;
        }
        let _ = event_tx.send(RunnerEvent::Lines(vec![make_command_start(&command)]));
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(String, bool)>();

        if let Some(stdout) = stdout {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send((line, false)).is_err() { break; }
                }
            });
        }
        if let Some(stderr) = stderr {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send((line, true)).is_err() { break; }
                }
            });
        }
        drop(line_tx);

        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Running));

        loop {
            tokio::select! {
                Some(input) = cmd_rx.recv() => {
                    match input {
                        RunnerCommand::Input(line) => {
                            if let Some(stdin) = stdin.as_mut() {
                                if let Err(error) = write_shell_command(stdin, &line).await {
                                    let _ = event_tx.send(RunnerEvent::Lines(vec![make_system_log(
                                        format!("发送命令失败: {error}"), LogLevel::Error,
                                    )]));
                                } else {
                                    let _ = event_tx.send(RunnerEvent::Lines(vec![make_command_start(&line)]));
                                }
                            }
                        }
                        RunnerCommand::Stop => {
                            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopping));
                            kill_process_tree(child_pid);
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            unregister_child(child_pid);
                            let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
                            let _ = event_tx.send(RunnerEvent::Exited);
                            return;
                        }
                        RunnerCommand::HotReload | RunnerCommand::HotRestart => {}
                    }
                }
                maybe_line = line_rx.recv() => {
                    match maybe_line {
                        Some((raw, is_stderr)) => {
                            if !is_stderr
                                && let Some(exit_code) = parse_shell_command_finished(&raw) {
                                    let _ = event_tx.send(RunnerEvent::CommandFinished(exit_code));
                                    continue;
                                }
                            let clean = strip_ansi(&raw);
                            if !clean.trim().is_empty() {
                                let level = classify_console_line(&clean, is_stderr);
                                let line = LogLine {
                                    seq: next_log_seq(),
                                    timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
                                    level,
                                    tag: Some("命令行".to_string()),
                                    pid: None,
                                    raw: clean.clone(),
                                    text: clean,
                                };
                                let _ = event_tx.send(RunnerEvent::Lines(vec![line]));
                            }
                        }
                        None => break,
                    }
                }
            }
        }

        let _ = child.wait().await;
        unregister_child(child_pid);
        let _ = event_tx.send(RunnerEvent::Status(SessionStatus::Stopped));
        let _ = event_tx.send(RunnerEvent::Exited);
    });

    RunnerHandle { cmd_tx }
}

async fn write_shell_command(
    stdin: &mut tokio::process::ChildStdin,
    command: &str,
) -> std::io::Result<()> {
    #[cfg(windows)]
    let wrapped = format!("{command}\necho __RUNLET_DONE__%ERRORLEVEL%\n");
    #[cfg(not(windows))]
    let wrapped = {
        let quoted = format!("'{}'", command.replace('\'', "'\\''"));
        format!("eval {quoted}\nprintf '\\036RUNLET_DONE:%s\\037\\n' \"$?\"\n")
    };
    stdin.write_all(wrapped.as_bytes()).await?;
    stdin.flush().await
}

fn parse_shell_command_finished(line: &str) -> Option<Option<i32>> {
    #[cfg(windows)]
    let code = line.strip_prefix("__RUNLET_DONE__")?;
    #[cfg(not(windows))]
    let code = line.strip_prefix("\u{1e}RUNLET_DONE:")?.strip_suffix('\u{1f}')?;
    Some(code.trim().parse::<i32>().ok())
}

fn make_command_start(command: &str) -> LogLine {
    let display = format!("▶ {command}");
    LogLine {
        seq: next_log_seq(),
        timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
        level: LogLevel::System,
        tag: Some("命令开始".to_string()),
        pid: None,
        raw: display.clone(),
        text: display,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_extracts_devtools() {
        let raw = "\x1b[32mThe Flutter DevTools debugger and profiler on Pixel 4a is available at: http://127.0.0.1:9101?uri=http://127.0.0.1:54321/abc=/\x1b[0m";
        let clean = strip_ansi(raw);
        assert!(!clean.contains('\x1b'));
        let url = extract_devtools_url(&clean);
        assert_eq!(
            url.as_deref(),
            Some("http://127.0.0.1:9101?uri=http://127.0.0.1:54321/abc=/")
        );
    }
}
