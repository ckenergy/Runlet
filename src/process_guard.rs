use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use tokio::process::Command;

static TRACKED_PGIDS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashSet<u32>> {
    TRACKED_PGIDS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Put spawned child in its own Unix process group so killing `-pgid` terminates
/// the entire subprocess tree (`flutter` script -> `dart` -> `gradlew` / `adb`).
pub fn configure_isolated_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

pub fn register_child(pid: Option<u32>) {
    if let Some(id) = pid
        && let Ok(mut set) = registry().lock()
    {
        set.insert(id);
    }
}

pub fn unregister_child(pid: Option<u32>) {
    if let Some(id) = pid
        && let Ok(mut set) = registry().lock()
    {
        set.remove(&id);
    }
}

pub fn kill_process_tree(pid: Option<u32>) {
    let Some(id) = pid else { return };
    unregister_child(Some(id));

    #[cfg(unix)]
    {
        let pgid = id as libc::pid_t;
        if pgid > 1 {
            unsafe {
                // Send SIGTERM to the entire process group first, then SIGKILL fallback
                let _ = libc::kill(-pgid, libc::SIGTERM);
                let _ = libc::kill(pgid, libc::SIGTERM);
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            unsafe {
                let _ = libc::kill(-pgid, libc::SIGKILL);
                let _ = libc::kill(pgid, libc::SIGKILL);
            }
        }
    }

    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &id.to_string(), "/T", "/F"])
            .status();
    }
}

/// Force-terminate every tracked child process group (used on app exit / Drop).
pub fn kill_all_tracked_children() {
    let pids: Vec<u32> = registry()
        .lock()
        .map(|mut set| set.drain().collect())
        .unwrap_or_default();

    if pids.is_empty() {
        return;
    }

    #[cfg(unix)]
    {
        for &id in &pids {
            let pgid = id as libc::pid_t;
            if pgid > 1 {
                unsafe {
                    let _ = libc::kill(-pgid, libc::SIGTERM);
                    let _ = libc::kill(pgid, libc::SIGTERM);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
        for &id in &pids {
            let pgid = id as libc::pid_t;
            if pgid > 1 {
                unsafe {
                    let _ = libc::kill(-pgid, libc::SIGKILL);
                    let _ = libc::kill(pgid, libc::SIGKILL);
                }
            }
        }
    }

    #[cfg(windows)]
    {
        for id in pids {
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &id.to_string(), "/T", "/F"])
                .status();
        }
    }
}
