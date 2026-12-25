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

static TX: OnceLock<Option<Sender<Msg>>> = OnceLock::new();

fn sender() -> Option<&'static Sender<Msg>> {
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Msg>();
        match std::thread::Builder::new().name("discord-rpc".into()).spawn(move || worker(rx)) {
            Ok(_) => Some(tx),
            Err(e) => {
                tracing::warn!(target: "discord", "could not start discord-rpc thread: {e}");
                None
            }
        }
    })
    .as_ref()
}

pub fn update(enabled: bool, client_id: &str, title: &str, chapter: &str) {
    let client_id = client_id.trim();
    if !enabled || client_id.is_empty() {
        clear();
        return;
    }
    if let Some(tx) = sender() {
        let _ = tx.send(Msg::Set {
            client_id: client_id.to_owned(),
            title: title.to_owned(),
            chapter: chapter.to_owned(),
        });
    }
}

pub fn clear() {
    if let Some(Some(tx)) = TX.get() {
        let _ = tx.send(Msg::Clear);
    }
}

/// Drains queued Clear/activity updates and waits briefly for the worker to exit without hanging Quit.
pub fn flush() {
    let Some(Some(tx)) = TX.get() else { return };
    let (done_tx, done_rx) = mpsc::channel();
    if tx.send(Msg::Shutdown(done_tx)).is_ok() {
        let _ = done_rx.recv_timeout(std::time::Duration::from_millis(500));
    }
}

const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
const MAX_DRAIN_BYTES: usize = 16 * 1024 * 1024;

fn frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut buf = Vec::with_capacity(8 + bytes.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf
}

fn drain_reply<S: Read>(sock: &mut S) -> std::io::Result<()> {
    let mut hdr = [0u8; 8];
    sock.read_exact(&mut hdr)?;
    let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    if len > MAX_DRAIN_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "discord IPC frame too large"));
    }
    let mut rem = len;
    let mut scratch = [0u8; 4096];
    while rem > 0 {
        let take = rem.min(scratch.len());
        sock.read_exact(&mut scratch[..take])?;
        rem -= take;
    }
    Ok(())
}

fn send_frame<S: Read + Write>(sock: &mut S, opcode: u32, payload: &str) -> std::io::Result<()> {
    sock.write_all(&frame(opcode, payload))?;
    sock.flush()?;
    drain_reply(sock)
}

#[cfg(windows)]
struct WinPipe {
    file: std::fs::File,
    deadline: Option<std::time::Instant>,
}

#[cfg(windows)]
impl WinPipe {
    fn reset_deadline(&mut self) {
        self.deadline = Some(std::time::Instant::now() + READ_TIMEOUT);
    }

    fn clear_deadline(&mut self) {
        self.deadline = None;
    }

    fn wait_readable(&self, deadline: std::time::Instant) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn PeekNamedPipe(
                h_named_pipe: *mut std::ffi::c_void,
                lp_buffer: *mut std::ffi::c_void,
                n_buffer_size: u32,
                lp_bytes_read: *mut u32,
                lp_total_bytes_avail: *mut u32,
                lp_bytes_left_this_message: *mut u32,
            ) -> i32;
        }
        let handle = self.file.as_raw_handle();
        loop {
            let mut avail = 0u32;
            let ok = unsafe { PeekNamedPipe(handle, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut avail, std::ptr::null_mut()) };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if avail > 0 {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "discord IPC read timed out"));
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}

#[cfg(windows)]
impl Read for WinPipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let deadline = self.deadline.unwrap_or_else(|| std::time::Instant::now() + READ_TIMEOUT);
        self.wait_readable(deadline)?;
        self.file.read(buf)
    }
}

#[cfg(windows)]
impl Write for WinPipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(windows)]
fn connect() -> Option<WinPipe> {
    use std::fs::OpenOptions;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(path) {
            return Some(WinPipe { file, deadline: None });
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
            let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
            let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
            return Some(stream);
        }
    }
    None
}

trait FrameIo: Read + Write {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
}

#[cfg(windows)]
impl FrameIo for WinPipe {
    fn begin_frame(&mut self) {
        self.reset_deadline();
    }

    fn end_frame(&mut self) {
        self.clear_deadline();
    }
}

#[cfg(unix)]
impl FrameIo for std::os::unix::net::UnixStream {}

fn send_framed<S: FrameIo>(sock: &mut S, opcode: u32, payload: &str) -> std::io::Result<()> {
    sock.begin_frame();
    let res = send_frame(sock, opcode, payload);
    sock.end_frame();
    res
}

fn handshake(client_id: &str) -> Option<impl FrameIo + use<>> {
    let mut s = connect()?;
    let payload = json!({ "v": 1, "client_id": client_id }).to_string();
    if send_framed(&mut s, 0, &payload).is_err() {
        return None;
    }
    Some(s)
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
            sock = handshake(&active_id);
            if sock.is_none() {
                continue;
            }
        }
        nonce += 1;
        let is_clear = matches!(msg, Msg::Clear);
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
        let failed = match sock.as_mut() {
            Some(s) => send_framed(s, 1, &payload).is_err(),
            None => true,
        };
        if failed {
            sock = None;
            // Do not reconnect just to send Clear (closing the socket clears presence and keeps Quit fast).
            if !is_clear
                && let Some(mut fresh) = handshake(&active_id)
                && send_framed(&mut fresh, 1, &payload).is_ok()
            {
                sock = Some(fresh);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{drain_reply, frame};
    use std::io::Cursor;

    #[test]
    fn encodes_ipc_header_little_endian() {
        let out = frame(1, "{}");
        assert_eq!(&out[..8], &[1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&out[8..], b"{}");
    }

    #[test]
    fn drains_large_payload_without_desyncing_next_frame() {
        let big = "x".repeat(96 * 1024);
        let mut wire = frame(1, &big);
        wire.extend_from_slice(&frame(1, "ok"));
        let mut cursor = Cursor::new(wire);
        drain_reply(&mut cursor).unwrap();
        drain_reply(&mut cursor).unwrap();
        assert_eq!(cursor.position() as usize, cursor.get_ref().len());
    }
}
