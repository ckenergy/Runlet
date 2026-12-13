use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    OpenProject(PathBuf),
    OpenLogcat,
    FocusApp,
}

#[cfg(unix)]
pub fn socket_path() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    PathBuf::from(format!("/tmp/runlet-{user}.sock"))
}

#[cfg(not(unix))]
pub fn socket_path() -> PathBuf {
    std::env::temp_dir().join("runlet-ipc.port")
}

/// Try forwarding a CLI open request to an already-running Runlet instance.
/// Returns `true` if successfully handed off (caller can exit immediately).
#[cfg(unix)]
pub fn try_send_to_existing_instance(req: &IpcRequest) -> bool {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let path = socket_path();
    if !path.exists() {
        return false;
    }
    let Ok(mut stream) = UnixStream::connect(&path) else {
        // Stale socket file from a crashed instance — clean it up
        let _ = std::fs::remove_file(&path);
        return false;
    };
    let Ok(mut payload) = serde_json::to_string(req) else {
        return false;
    };
    payload.push('\n');
    stream.write_all(payload.as_bytes()).is_ok()
}

#[cfg(not(unix))]
pub fn try_send_to_existing_instance(req: &IpcRequest) -> bool {
    use std::io::Write;
    use std::net::TcpStream;

    let path = socket_path();
    let Ok(port_str) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(port) = port_str.trim().parse::<u16>() else {
        let _ = std::fs::remove_file(&path);
        return false;
    };
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        let _ = std::fs::remove_file(&path);
        return false;
    };
    let Ok(mut payload) = serde_json::to_string(req) else {
        return false;
    };
    payload.push('\n');
    stream.write_all(payload.as_bytes()).is_ok()
}

/// Start listening for CLI single-instance requests on the local Unix socket (macOS/Linux).
#[cfg(unix)]
pub fn spawn_ipc_listener(tx: mpsc::UnboundedSender<IpcRequest>) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::net::UnixListener;

    let path = socket_path();
    let _ = std::fs::remove_file(&path);

    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let tx_clone = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).await.is_ok()
                    && let Ok(req) = serde_json::from_str::<IpcRequest>(line.trim())
                {
                    let _ = tx_clone.send(req);
                }
            });
        }
    });
}

/// Start listening for CLI single-instance requests on localhost loopback (Windows).
#[cfg(not(unix))]
pub fn spawn_ipc_listener(tx: mpsc::UnboundedSender<IpcRequest>) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::net::TcpListener;

    let port_file = socket_path();
    tokio::spawn(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        if let Ok(addr) = listener.local_addr() {
            let _ = std::fs::write(&port_file, addr.port().to_string());
        }
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let tx_clone = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).await.is_ok()
                    && let Ok(req) = serde_json::from_str::<IpcRequest>(line.trim())
                {
                    let _ = tx_clone.send(req);
                }
            });
        }
    });
}

pub fn cleanup_socket(path: &Path) {
    let _ = std::fs::remove_file(path);
}
