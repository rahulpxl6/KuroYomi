//! Optional local Discord Rich Presence over IPC (no user token, silently no-ops if Discord is closed).
use serde_json::json;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
enum Msg {
    Set { client_id: String, title: String, chapter: String },
    Clear,
    Shutdown(mpsc::Sender<()>),
}

static TX: OnceLock<Sender<Msg>> = OnceLock::new();

fn sender() -> &'static Sender<Msg> {
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Msg>();
        std::thread::Builder::new()
            .name("discord-rpc".into())
            .spawn(move || worker(rx))
            .ok();
        tx
    })
}

pub fn update(enabled: bool, client_id: &str, title: &str, chapter: &str) {
    let client_id = client_id.trim();
    if !enabled || client_id.is_empty() {
        clear();
        return;
    }
    let _ = sender().send(Msg::Set {
        client_id: client_id.to_owned(),
        title: title.to_owned(),
        chapter: chapter.to_owned(),
    });
}

pub fn clear() {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Clear);
    }
}

/// Drains queued Clear/activity updates and waits briefly for the worker to exit without hanging Quit.
pub fn flush() {
    let Some(tx) = TX.get() else { return };
    let (done_tx, done_rx) = mpsc::channel();
    if tx.send(Msg::Shutdown(done_tx)).is_ok() {
        let _ = done_rx.recv_timeout(std::time::Duration::from_millis(500));
    }
}

fn frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut buf = Vec::with_capacity(8 + bytes.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf
}

fn send_frame<S: Read + Write>(sock: &mut S, opcode: u32, payload: &str) -> std::io::Result<()> {
    sock.write_all(&frame(opcode, payload))?;
    sock.flush()?;
    let mut hdr = [0u8; 8];
    if sock.read_exact(&mut hdr).is_ok() {
        let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        if len <= 64 * 1024 {
            let mut drain = vec![0u8; len];
            let _ = sock.read_exact(&mut drain);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn connect() -> Option<std::fs::File> {
    use std::fs::OpenOptions;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(path) {
            return Some(file);
        }
    }
    None
}

#[cfg(unix)]
fn connect() -> Option<std::os::unix::net::UnixStream> {
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .or_else(|_| std::env::var("TMPDIR"))
        .or_else(|_| std::env::var("TMP"))
        .unwrap_or_else(|_| "/tmp".into());
    for i in 0..10 {
        let path = format!("{dir}/discord-ipc-{i}");
        if let Ok(stream) = std::os::unix::net::UnixStream::connect(path) {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(500)));
            return Some(stream);
        }
    }
    None
}

fn worker(rx: mpsc::Receiver<Msg>) {
    let mut sock = None;
    let mut active_id = String::new();
    let mut active_key = String::new();
    let mut started_at: u64 = 0;
    let pid = std::process::id();
    let mut nonce = 0u64;
    while let Ok(msg) = rx.recv() {
        if let Msg::Shutdown(done) = msg {
            let _ = done.send(());
            break;
        }
        if matches!(msg, Msg::Clear) && sock.is_none() {
            continue;
        }
        if let Msg::Set { ref client_id, .. } = msg
            && *client_id != active_id
        {
            sock = None;
            active_id = client_id.clone();
        }
        if sock.is_none() {
            if active_id.is_empty() {
                continue;
            }
            let Some(mut s) = connect() else { continue };
            let handshake = json!({ "v": 1, "client_id": active_id }).to_string();
            if send_frame(&mut s, 0, &handshake).is_err() {
                continue;
            }
            sock = Some(s);
        }
        nonce += 1;
        let payload = match msg {
            Msg::Set { title, chapter, .. } => {
                let key = format!("{title}\n{chapter}");
                if key != active_key || started_at == 0 {
                    active_key = key;
                    started_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                }
                json!({
                    "cmd": "SET_ACTIVITY",
                    "args": {
                        "pid": pid,
                        "activity": {
                            "details": title,
                            "state": chapter,
                            "timestamps": { "start": started_at }
                        }
                    },
                    "nonce": nonce.to_string()
                })
            }
            Msg::Clear => {
                active_key.clear();
                started_at = 0;
                json!({
                    "cmd": "SET_ACTIVITY",
                    "args": { "pid": pid, "activity": null },
                    "nonce": nonce.to_string()
                })
            }
            Msg::Shutdown(_) => unreachable!(),
        }
        .to_string();
        if let Some(s) = sock.as_mut()
            && send_frame(s, 1, &payload).is_err()
        {
            sock = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::frame;

    #[test]
    fn encodes_ipc_header_little_endian() {
        let out = frame(1, "{}");
        assert_eq!(&out[..8], &[1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&out[8..], b"{}");
    }
}
