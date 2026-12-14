use crate::model::{LogLevel, LogLine, SdkCatalog};
use crate::process_guard::{
    configure_isolated_process_group, kill_process_tree, register_child, unregister_child,
};
use crate::sdk::build_process_env;
use chrono::Local;
use regex::Regex;
use std::process::Stdio;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

static NEXT_LOG_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn next_log_seq() -> u64 {
    NEXT_LOG_SEQ.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone)]
pub enum LogcatEvent {
    Lines(Vec<LogLine>),
    PidUpdated(Option<String>),
    Status(String),
    Ended(String),
}

pub struct LogcatHandle {
    stop_tx: watch::Sender<bool>,
}

impl LogcatHandle {
    pub fn stop(&self) {
        let _ = self.stop_tx.send(true);
    }
}

pub fn parse_logcat_line(raw: &str, seq: u64) -> LogLine {
    // `adb logcat -v threadtime` format:
    // `12-13 19:28:12.345  1234  5678 E MyTag   : message text`
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^\d{2}-\d{2}\s+(\d{2}:\d{2}:\d{2}\.\d{3})\s+(\d+)\s+\d+\s+([VDIWEFA])\s+([^:]+?)\s*:\s?(.*)$")
            .unwrap()
    });

    if let Some(caps) = re.captures(raw) {
        let timestamp = caps[1].to_string();
        let pid = Some(caps[2].to_string());
        let level_char = caps[3].chars().next().unwrap_or('I');
        let tag = Some(caps[4].trim().to_string());
        let text = caps[5].to_string();
        return LogLine {
            seq,
            timestamp,
            level: LogLevel::from_logcat_char(level_char),
            tag,
            pid,
            text,
            raw: raw.to_string(),
        };
    }

    LogLine {
        seq,
        timestamp: Local::now().format("%H:%M:%S%.3f").to_string(),
        level: LogLevel::System,
        tag: Some("logcat".to_string()),
        pid: None,
        text: raw.to_string(),
        raw: raw.to_string(),
    }
}

/// Start an async `adb logcat` stream. If `package_filter` is `Some(pkg)`, automatically tracks
/// the live PID of that package (even across app restarts) and only forwards matching lines.
pub fn start_logcat_stream(
    catalog: SdkCatalog,
    device_id: String,
    package_filter: Option<String>,
    event_tx: mpsc::UnboundedSender<LogcatEvent>,
) -> LogcatHandle {
    let (stop_tx, mut stop_rx) = watch::channel(false);

    tokio::spawn(async move {
        let Some(adb) = catalog.adb_path.clone() else {
            let _ = event_tx.send(LogcatEvent::Ended("未找到 adb，无法启动 Logcat".to_string()));
            return;
        };
        let env = build_process_env(&catalog, None);

        // Background PID tracker when filtering by package name
        let (pid_tx, pid_rx) = watch::channel::<Option<String>>(None);
        if let Some(pkg) = package_filter.clone() {
            let adb_pid = adb.clone();
            let dev_pid = device_id.clone();
            let env_pid = env.clone();
            let mut stop_pid = stop_rx.clone();
            let tx_pid_ev = event_tx.clone();
            tokio::spawn(async move {
                let mut last_pid: Option<String> = None;
                loop {
                    let pid = query_pid(&adb_pid, &dev_pid, &pkg, &env_pid).await;
                    if pid != last_pid {
                        last_pid = pid.clone();
                        let _ = pid_tx.send(pid.clone());
                        let _ = tx_pid_ev.send(LogcatEvent::PidUpdated(pid));
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(2000)) => {}
                        _ = stop_pid.changed() => {
                            if *stop_pid.borrow() {
                                break;
                            }
                        }
                    }
                }
            });
        }

        let _ = event_tx.send(LogcatEvent::Status(match &package_filter {
            Some(pkg) => format!("Logcat 已连接 {device_id}（包名过滤: {pkg}）"),
            None => format!("Logcat 已连接 {device_id}（全部进程）"),
        }));

        let mut cmd = Command::new(&adb);
        cmd.args(["-s", &device_id, "logcat", "-v", "threadtime", "-T", "150"])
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
                let _ = event_tx.send(LogcatEvent::Ended(format!("启动 logcat 失败: {e}")));
                return;
            }
        };
        let child_pid = child.id();
        register_child(child_pid);

        let Some(stdout) = child.stdout.take() else {
            let _ = event_tx.send(LogcatEvent::Ended("无法读取 logcat 输出流".to_string()));
            return;
        };

        let mut reader = BufReader::new(stdout).lines();
        let mut batch: Vec<LogLine> = Vec::with_capacity(64);
        let mut flush_tick = tokio::time::interval(Duration::from_millis(80));
        flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        kill_process_tree(child_pid);
                        let _ = child.kill().await;
                        break;
                    }
                }
                _ = flush_tick.tick() => {
                    if !batch.is_empty() {
                        let to_send = std::mem::take(&mut batch);
                        let _ = event_tx.send(LogcatEvent::Lines(to_send));
                    }
                }
                line_res = reader.next_line() => {
                    match line_res {
                        Ok(Some(raw)) => {
                            let parsed = parse_logcat_line(&raw, next_log_seq());
                            if let Some(pkg) = &package_filter {
                                // Ignore our own `pidof -s <pkg>` polling echo from `adbd`
                                if parsed.tag.as_deref() == Some("adbd") && raw.contains("pidof -s") {
                                    continue;
                                }
                                let target_pid = pid_rx.borrow().clone();
                                let matches_pid = target_pid
                                    .as_deref()
                                    .is_some_and(|p| parsed.pid.as_deref() == Some(p));
                                let mentions_pkg = raw.contains(pkg.as_str());
                                if !matches_pid && !mentions_pkg {
                                    continue;
                                }
                            }
                            batch.push(parsed);
                            if batch.len() >= 120 {
                                let to_send = std::mem::take(&mut batch);
                                let _ = event_tx.send(LogcatEvent::Lines(to_send));
                            }
                        }
                        Ok(None) => {
                            if !batch.is_empty() {
                                let _ = event_tx.send(LogcatEvent::Lines(std::mem::take(&mut batch)));
                            }
                            let _ = event_tx.send(LogcatEvent::Ended("Logcat 流已断开".to_string()));
                            break;
                        }
                        Err(e) => {
                            let _ = event_tx.send(LogcatEvent::Ended(format!("Logcat 读取出错: {e}")));
                            break;
                        }
                    }
                }
            }
        }
        let _ = child.wait().await;
        unregister_child(child_pid);
    });

    LogcatHandle { stop_tx }
}

async fn query_pid(
    adb: &std::path::Path,
    device_id: &str,
    package_id: &str,
    env: &[(String, String)],
) -> Option<String> {
    let mut cmd = Command::new(adb);
    cmd.args(["-s", device_id, "shell", "pidof", "-s", package_id])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = tokio::time::timeout(Duration::from_secs(2), cmd.output())
        .await
        .ok()?
        .ok()?;
    let pid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
        None
    } else {
        Some(pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_threadtime_logcat_line() {
        let raw = "12-13 19:28:12.345  4321  4355 E AndroidRuntime: FATAL EXCEPTION: main";
        let line = parse_logcat_line(raw, 1);
        assert_eq!(line.timestamp, "19:28:12.345");
        assert_eq!(line.pid.as_deref(), Some("4321"));
        assert_eq!(line.level, LogLevel::Error);
        assert_eq!(line.tag.as_deref(), Some("AndroidRuntime"));
        assert_eq!(line.text, "FATAL EXCEPTION: main");
    }
}
