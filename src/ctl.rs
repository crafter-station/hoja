use std::cell::Cell;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::shelf;

pub const MAX_FRAME_BYTES: usize = 64 * 1024;
pub const IO_TIMEOUT_MS: u64 = 500;
const POLL_ACCEPT_ATTEMPTS: u8 = 4;
pub const REQUEST_TIMEOUT_MS: u64 = 2_000;
pub const SEARCH_TIMEOUT_MS: u64 = 6_000;

const RUN_DIR_MODE: u32 = 0o700;
const PRIVATE_FILE_MODE: u32 = 0o600;
const INDEX_FILE: &str = "index.json";
const INDEX_LOCK: &str = "index.lock";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveReaderEntry {
    pub pid: u32,
    pub sock_path: String,
    pub stack_key: String,
    pub stack_name: String,
    pub repo_root: String,
    pub cwd: String,
    pub rex_block: Option<String>,
    pub anchor_block: Option<String>,
    pub active_title: String,
    pub doc_count: usize,
    pub started_ms: u64,
    pub last_focus_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum CtlRequest {
    Ping,
    Status,
    Open {
        target: String,
        #[serde(default)]
        focus: bool,
        #[serde(default)]
        page: Option<i32>,
        #[serde(default)]
        find: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    Switch {
        query: String,
    },
    Close {
        query: Option<String>,
    },
    Goto {
        page: i32,
        #[serde(default)]
        y: Option<f32>,
        #[serde(default)]
        doc: Option<String>,
    },
    Peek {
        mode: String,
        #[serde(default)]
        out: Option<String>,
    },
    ReloadAnnotations {
        #[serde(default)]
        doc_key: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    Search {
        query: String,
        #[serde(default)]
        limit: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CtlResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl CtlResponse {
    pub fn ok(data: serde_json::Value) -> Self {
        Self {
            ok: true,
            error: None,
            data: Some(data),
        }
    }

    #[allow(dead_code)]
    pub fn done() -> Self {
        Self {
            ok: true,
            error: None,
            data: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            data: None,
        }
    }
}

pub fn run_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    let dir = base.join("hoja").join("run");
    create_private_dir(&dir)?;
    Ok(dir)
}

pub fn socket_path_for_pid(run_dir: &Path, pid: u32) -> PathBuf {
    run_dir.join(format!("{pid}.sock"))
}

pub struct CtlServer {
    listener: UnixListener,
    sock_path: PathBuf,
    run_dir: PathBuf,
    pid: u32,
}

impl CtlServer {
    pub fn start(run_dir: &Path, entry: LiveReaderEntry) -> Result<Self> {
        create_private_dir(run_dir)?;
        let pid = std::process::id();
        let sock_path = socket_path_for_pid(run_dir, pid);
        let _ = fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path)
            .with_context(|| format!("could not bind control socket {}", sock_path.display()))?;
        set_private_mode(&sock_path, PRIVATE_FILE_MODE)?;
        listener.set_nonblocking(true)?;
        let server = Self {
            listener,
            sock_path: sock_path.clone(),
            run_dir: run_dir.to_path_buf(),
            pid,
        };
        let mut entry = entry;
        entry.pid = pid;
        entry.sock_path = sock_path.to_string_lossy().to_string();
        register_entry(run_dir, entry)?;
        Ok(server)
    }

    pub fn update_index(&self, update: impl FnOnce(&mut LiveReaderEntry)) -> Result<()> {
        with_index(&self.run_dir, |entries| {
            if let Some(entry) = entries.iter_mut().find(|entry| entry.pid == self.pid) {
                update(entry);
            }
        })
    }

    pub fn poll_one(&self) -> Option<(CtlRequest, PendingReply)> {
        for _attempt in 0..POLL_ACCEPT_ATTEMPTS {
            let stream = match self.listener.accept() {
                Ok((stream, _addr)) => stream,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return None,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            let _ = stream.set_nonblocking(false);
            if let Err(err) = verify_peer_uid(&stream) {
                let _ = write_response(
                    &stream,
                    &CtlResponse::err(format!("peer rejected: {err:#}")),
                );
                continue;
            }
            let _ = stream.set_read_timeout(Some(Duration::from_millis(IO_TIMEOUT_MS)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(IO_TIMEOUT_MS)));
            let frame = match read_bounded_frame(&stream, Duration::from_millis(IO_TIMEOUT_MS)) {
                Ok(frame) => frame,
                Err(err) => {
                    let _ =
                        write_response(&stream, &CtlResponse::err(format!("bad frame: {err:#}")));
                    continue;
                }
            };
            match serde_json::from_slice::<CtlRequest>(&frame) {
                Ok(request) => {
                    return Some((
                        request,
                        PendingReply {
                            stream,
                            replied: Cell::new(false),
                        },
                    ));
                }
                Err(err) => {
                    let _ =
                        write_response(&stream, &CtlResponse::err(format!("bad request: {err}")));
                }
            }
        }
        None
    }
}

impl Drop for CtlServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.sock_path);
        let _ = with_index(&self.run_dir, |entries| {
            entries.retain(|entry| entry.pid != self.pid);
        });
    }
}

pub struct PendingReply {
    stream: UnixStream,
    replied: Cell<bool>,
}

impl PendingReply {
    pub fn send(&self, response: &CtlResponse) -> Result<()> {
        self.replied.set(true);
        write_response(&self.stream, response)
    }
}

impl Drop for PendingReply {
    fn drop(&mut self) {
        if !self.replied.get() {
            let _ = write_response(&self.stream, &CtlResponse::err("request was not handled"));
        }
    }
}

pub fn list_live_readers(run_dir: &Path) -> Vec<LiveReaderEntry> {
    let mut entries = with_index(run_dir, |entries| entries.clone()).unwrap_or_default();
    for entry in &mut entries {
        entry.sock_path = socket_path_for_pid(run_dir, entry.pid)
            .to_string_lossy()
            .to_string();
    }
    entries
}

pub fn resolve_target_reader(
    run_dir: &Path,
    pid: Option<u32>,
    block: Option<&str>,
    cwd: &Path,
) -> Option<LiveReaderEntry> {
    let readers = list_live_readers(run_dir);
    if readers.is_empty() {
        return None;
    }

    if let Some(pid) = pid {
        return readers.into_iter().find(|reader| reader.pid == pid);
    }

    if let Some(block) = block.map(str::trim).filter(|block| !block.is_empty()) {
        return pick_most_recent(readers.iter().filter(|reader| matches_block(reader, block)));
    }

    if let Some(env_block) = env_block() {
        let anchored = readers
            .iter()
            .filter(|reader| reader.anchor_block.as_deref() == Some(env_block.as_str()));
        if let Some(reader) = pick_most_recent(anchored) {
            return Some(reader);
        }
    }

    let repo_root = shelf::detect_repo_root(cwd).to_string_lossy().to_string();
    let in_repo = readers
        .iter()
        .filter(|reader| reader.repo_root == repo_root);
    if let Some(reader) = pick_most_recent(in_repo) {
        return Some(reader);
    }

    readers.into_iter().next()
}

pub fn send_request(sock_path: &Path, request: &CtlRequest) -> Result<CtlResponse> {
    send_request_with_timeout(
        sock_path,
        request,
        Duration::from_millis(REQUEST_TIMEOUT_MS),
    )
}

pub fn send_request_with_timeout(
    sock_path: &Path,
    req: &CtlRequest,
    timeout: Duration,
) -> Result<CtlResponse> {
    let mut payload = serde_json::to_vec(req).context("could not encode control request")?;
    if payload.len() > MAX_FRAME_BYTES {
        bail!("control request exceeds {MAX_FRAME_BYTES} bytes");
    }
    payload.push(b'\n');

    if sock_path.exists() {
        verify_socket_path(sock_path)?;
    }
    let mut stream = connect_with_timeout(sock_path, timeout)?;
    verify_peer_uid(&stream)
        .with_context(|| format!("refusing to talk to {}", sock_path.display()))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.set_read_timeout(Some(timeout))?;
    stream
        .write_all(&payload)
        .with_context(|| format!("could not write to {}", sock_path.display()))?;
    stream
        .flush()
        .with_context(|| format!("could not flush {}", sock_path.display()))?;
    let frame = read_bounded_frame(&stream, timeout)
        .with_context(|| format!("could not read reply from {}", sock_path.display()))?;
    serde_json::from_slice(&frame)
        .with_context(|| format!("could not decode reply from {}", sock_path.display()))
}

pub fn send_request_to_pid(run_dir: &Path, pid: u32, request: &CtlRequest) -> Result<CtlResponse> {
    send_request(&socket_path_for_pid(run_dir, pid), request)
}

pub fn notify_reload_all(run_dir: &Path, doc_key: Option<&str>, by: Option<&str>) {
    let request = CtlRequest::ReloadAnnotations {
        doc_key: doc_key.map(str::to_string),
        by: by.map(str::to_string),
    };
    for reader in list_live_readers(run_dir) {
        let _ = send_request_to_pid(run_dir, reader.pid, &request);
    }
}

#[allow(clippy::needless_return)]
pub fn verify_peer_uid(stream: &UnixStream) -> Result<()> {
    let fd = stream.as_raw_fd();
    let own_uid = unsafe { libc::geteuid() };

    #[cfg(target_os = "macos")]
    {
        let mut peer_uid: libc::uid_t = libc::uid_t::MAX;
        let mut peer_gid: libc::gid_t = libc::gid_t::MAX;
        let rc = unsafe { libc::getpeereid(fd, &mut peer_uid, &mut peer_gid) };
        if rc != 0 {
            return Err(io::Error::last_os_error()).context("could not read peer credentials");
        }
        if peer_uid != own_uid {
            bail!("peer uid {peer_uid} does not match reader uid {own_uid}");
        }
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut libc::ucred as *mut libc::c_void,
                &mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error()).context("could not read peer credentials");
        }
        if cred.uid != own_uid {
            bail!("peer uid {} does not match reader uid {own_uid}", cred.uid);
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (fd, own_uid);
        bail!("control plane peer checks are unsupported on this platform");
    }
}

fn pick_most_recent<'a>(
    candidates: impl Iterator<Item = &'a LiveReaderEntry>,
) -> Option<LiveReaderEntry> {
    candidates
        .max_by_key(|entry| (entry.last_focus_ms, entry.pid))
        .cloned()
}

fn matches_block(entry: &LiveReaderEntry, block: &str) -> bool {
    entry.anchor_block.as_deref() == Some(block) || entry.rex_block.as_deref() == Some(block)
}

fn env_block() -> Option<String> {
    std::env::var("REX_BLOCK")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn with_index<T>(run_dir: &Path, update: impl FnOnce(&mut Vec<LiveReaderEntry>) -> T) -> Result<T> {
    create_private_dir(run_dir)?;
    let _lock = FileLock::acquire(&run_dir.join(INDEX_LOCK))?;
    let mut entries = read_index(run_dir);
    entries.retain(|entry| pid_is_alive(entry.pid));
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_focus_ms));
    let output = update(&mut entries);
    entries.retain(|entry| !entry.sock_path.is_empty() && pid_is_alive(entry.pid));
    write_index(run_dir, &entries)?;
    Ok(output)
}

fn read_index(run_dir: &Path) -> Vec<LiveReaderEntry> {
    let Ok(raw) = fs::read_to_string(run_dir.join(INDEX_FILE)) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<LiveReaderEntry>>(&raw).unwrap_or_default()
}

fn write_index(run_dir: &Path, entries: &[LiveReaderEntry]) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(entries).context("could not encode reader index")?;
    write_private_atomic(&run_dir.join(INDEX_FILE), &bytes)
}

fn register_entry(run_dir: &Path, entry: LiveReaderEntry) -> Result<()> {
    with_index(run_dir, |entries| {
        entries.retain(|existing| existing.pid != entry.pid);
        entries.push(entry);
    })
}

fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if rc == 0 {
        return true;
    }
    matches!(io::Error::last_os_error().raw_os_error(), Some(libc::EPERM))
}

fn connect_with_timeout(sock_path: &Path, timeout: Duration) -> Result<UnixStream> {
    let deadline = Instant::now() + timeout;
    loop {
        match UnixStream::connect(sock_path) {
            Ok(stream) => return Ok(stream),
            Err(err) => {
                let retryable = matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::ConnectionRefused
                        | io::ErrorKind::NotFound
                        | io::ErrorKind::ConnectionReset
                );
                if !retryable || Instant::now() >= deadline {
                    return Err(err)
                        .with_context(|| format!("could not connect to {}", sock_path.display()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn read_bounded_frame(stream: &UnixStream, deadline: Duration) -> Result<Vec<u8>> {
    let started = Instant::now();
    let mut reader = stream;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    loop {
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            bail!("frame not complete within {deadline:?}");
        }
        let _ = stream.set_read_timeout(Some(remaining));
        let read = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            Err(err) if err.kind() == io::ErrorKind::TimedOut => {
                bail!("frame not complete within {deadline:?}");
            }
            Err(err) => return Err(err).context("could not read control frame"),
        };
        let (take, complete) = match chunk[..read].iter().position(|byte| *byte == b'\n') {
            Some(pos) => (pos, true),
            None => (read, false),
        };
        if buf.len() + take > MAX_FRAME_BYTES {
            bail!("frame exceeds {MAX_FRAME_BYTES} bytes");
        }
        buf.extend_from_slice(&chunk[..take]);
        if complete {
            return Ok(buf);
        }
    }
    if buf.is_empty() {
        bail!("empty control frame");
    }
    Ok(buf)
}

fn write_response(stream: &UnixStream, response: &CtlResponse) -> Result<()> {
    let mut payload = serde_json::to_vec(response).context("could not encode control response")?;
    if payload.len() > MAX_FRAME_BYTES {
        bail!("control response exceeds {MAX_FRAME_BYTES} bytes");
    }
    payload.push(b'\n');
    let mut writer = stream;
    writer
        .write_all(&payload)
        .context("could not write control response")?;
    writer.flush().context("could not flush control response")
}

fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let meta = fs::symlink_metadata(dir)
        .with_context(|| format!("could not inspect {}", dir.display()))?;
    verify_private_dir(dir, &meta)?;
    set_private_mode(dir, RUN_DIR_MODE)
}

fn set_private_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .with_context(|| format!("could not set permissions on {}", path.display()))
}

fn verify_owner(path: &Path, meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid {
        bail!(
            "{} is owned by uid {} but hoja runs as uid {euid}",
            path.display(),
            meta.uid()
        );
    }
    Ok(())
}

fn verify_private_dir(path: &Path, meta: &fs::Metadata) -> Result<()> {
    if meta.file_type().is_symlink() {
        bail!("{} is a symlink; refusing to use it", path.display());
    }
    if !meta.is_dir() {
        bail!("{} is not a directory", path.display());
    }
    verify_owner(path, meta)
}

fn verify_private_file(path: &Path, meta: &fs::Metadata) -> Result<()> {
    if meta.file_type().is_symlink() {
        bail!("{} is a symlink; refusing to use it", path.display());
    }
    if !meta.is_file() {
        bail!("{} is not a regular file", path.display());
    }
    verify_owner(path, meta)
}

fn verify_socket_path(path: &Path) -> Result<()> {
    use std::os::unix::fs::FileTypeExt;
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("could not inspect {}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("{} is a symlink; refusing to use it", path.display());
    }
    if !meta.file_type().is_socket() {
        bail!("{} is not a unix socket", path.display());
    }
    verify_owner(path, &meta)
}

struct FileLock {
    file: fs::File,
}

impl FileLock {
    fn acquire(path: &Path) -> Result<Self> {
        let file = open_lock_file(path)?;
        let fd = file.as_raw_fd();
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
            if rc == 0 {
                break;
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err).with_context(|| format!("could not lock {}", path.display()));
            }
        }
        Ok(Self { file })
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn open_lock_file(path: &Path) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    match fs::symlink_metadata(path) {
        Ok(meta) => verify_private_file(path, &meta)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("could not inspect {}", path.display()));
        }
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(PRIVATE_FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .with_context(|| format!("could not open lock file {}", path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("could not inspect {}", path.display()))?;
    verify_private_file(path, &meta)?;
    set_private_mode(path, PRIVATE_FILE_MODE)?;
    Ok(file)
}

fn open_private_exclusive(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PRIVATE_FILE_MODE)
        .open(path)?;
    let _ = set_private_mode(path, PRIVATE_FILE_MODE);
    Ok(file)
}

fn write_private_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("index.json");
    let pid = std::process::id();
    for attempt in 0..16u32 {
        let tmp = dest.with_file_name(format!("{name}.tmp.{pid}.{attempt}"));
        let mut file = match open_private_exclusive(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("could not create temporary file {}", tmp.display()));
            }
        };
        let result = (|| -> Result<()> {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, dest)?;
            set_private_mode(dest, PRIVATE_FILE_MODE)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    bail!("could not write {} atomically", dest.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-ctl-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn sample_entry(stack_name: &str, repo: &Path) -> LiveReaderEntry {
        let repo_root = fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
        LiveReaderEntry {
            pid: 0,
            sock_path: String::new(),
            stack_key: format!("key-{stack_name}"),
            stack_name: stack_name.to_string(),
            repo_root: repo_root.to_string_lossy().to_string(),
            cwd: repo.to_string_lossy().to_string(),
            rex_block: None,
            anchor_block: None,
            active_title: "paper.pdf".to_string(),
            doc_count: 1,
            started_ms: shelf::now_ms(),
            last_focus_ms: shelf::now_ms(),
        }
    }

    fn response_for(request: &CtlRequest, entry: &LiveReaderEntry) -> CtlResponse {
        match request {
            CtlRequest::Ping => CtlResponse::ok(serde_json::json!({"pong": true})),
            CtlRequest::Status => CtlResponse::ok(serde_json::json!({
                "pid": entry.pid,
                "stack_key": entry.stack_key,
                "doc_count": entry.doc_count,
            })),
            other => CtlResponse::err(format!("unexpected request {other:?}")),
        }
    }

    #[test]
    fn socket_roundtrip_ping_and_status() {
        let tmp = temp_dir("roundtrip");
        let run = tmp.join("run");
        let server = CtlServer::start(&run, sample_entry("kai", &tmp)).expect("server");
        let entry = list_live_readers(&run)
            .into_iter()
            .find(|reader| reader.pid == std::process::id())
            .expect("registered entry");
        let sock = server.sock_path.clone();

        let client = std::thread::spawn(move || {
            let ping = send_request(&sock, &CtlRequest::Ping).expect("ping");
            let status = send_request(&sock, &CtlRequest::Status).expect("status");
            (ping, status)
        });

        let mut handled = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while handled.len() < 2 {
            assert!(Instant::now() < deadline, "timed out handling requests");
            match server.poll_one() {
                Some((request, reply)) => {
                    reply.send(&response_for(&request, &entry)).expect("reply");
                    handled.push(request);
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert_eq!(handled, vec![CtlRequest::Ping, CtlRequest::Status]);

        let (ping, status) = client.join().expect("client thread");
        assert!(ping.ok);
        let ping_data = ping.data.expect("ping data");
        assert_eq!(ping_data["pong"].clone(), serde_json::json!(true));
        assert!(status.ok);
        let data = status.data.expect("status data");
        assert_eq!(data["stack_key"].clone(), serde_json::json!("key-kai"));
        assert_eq!(data["pid"].as_u64(), Some(u64::from(std::process::id())));

        let _ = fs::remove_dir_all(&tmp);
    }

    fn oversized_frame_error(server: &CtlServer) -> Option<String> {
        let sock = server.sock_path.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Vec<u8>>();

        let client = std::thread::spawn(move || {
            let mut stream = UnixStream::connect(&sock).expect("connect");
            let _ = stream.set_read_timeout(Some(Duration::from_millis(REQUEST_TIMEOUT_MS)));
            let payload = vec![b'a'; MAX_FRAME_BYTES + 1024];
            stream.write_all(&payload[..8192]).expect("prime the frame");
            ready_tx.send(()).expect("signal ready");
            let _ = stream.write_all(&payload[8192..]);
            let _ = stream.write_all(b"\n");

            let mut response = Vec::new();
            let mut chunk = [0u8; 512];
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline && !response.contains(&b'\n') {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => response.extend_from_slice(&chunk[..read]),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = done_tx.send(response);
        });

        ready_rx.recv_timeout(Duration::from_secs(5)).ok()?;

        let mut unexpected = Vec::new();
        let mut received = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while received.is_none() && Instant::now() < deadline {
            if let Some((request, reply)) = server.poll_one() {
                unexpected.push(request);
                let _ = reply.send(&CtlResponse::err("unexpected request"));
            }
            if let Ok(response) = done_rx.try_recv() {
                received = Some(response);
            }
        }
        client.join().expect("client thread");
        assert!(unexpected.is_empty(), "oversized frame was executed");

        let text = String::from_utf8(received?).ok()?;
        let line = text.lines().next()?;
        let response: CtlResponse = serde_json::from_str(line).ok()?;
        assert!(!response.ok);
        response.error
    }

    #[test]
    fn socket_rejects_oversized_frame_over_64kb() {
        let tmp = temp_dir("oversized");
        let run = tmp.join("run");
        let server = CtlServer::start(&run, sample_entry("kai", &tmp)).expect("server");

        // A client thread starved past the 500ms read window yields a timeout
        // reply, which is a test scheduling artifact, so retry the exchange.
        let mut last = String::from("no response");
        for _ in 0..5 {
            let Some(error) = oversized_frame_error(&server) else {
                continue;
            };
            if error.contains("frame exceeds") {
                assert!(error.contains(&MAX_FRAME_BYTES.to_string()), "{error}");
                let _ = fs::remove_dir_all(&tmp);
                return;
            }
            last = error;
        }
        panic!("server never rejected the oversized frame: {last}");
    }

    #[test]
    fn resolve_target_reader_prefers_anchor_block_then_repo_root_then_recent() {
        let tmp = temp_dir("resolve");
        let run = tmp.join("run");
        let repo_a = tmp.join("repo-a");
        let repo_b = tmp.join("repo-b");
        let outside = tmp.join("outside");
        for dir in [&repo_a, &repo_b, &outside] {
            fs::create_dir_all(dir).expect("dir");
        }
        fs::create_dir_all(repo_a.join(".git")).expect("git a");
        fs::create_dir_all(repo_b.join(".git")).expect("git b");
        let inside_a = repo_a.join("crates").join("inner");
        fs::create_dir_all(&inside_a).expect("inside a");

        let mut anchor_child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .expect("spawn anchor child");
        let mut repo_child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .expect("spawn repo child");

        let block = format!("hoja-ctl-block-{}", std::process::id());
        fs::create_dir_all(&run).expect("run dir");

        let mut anchored = sample_entry("anchored", &repo_b);
        anchored.pid = anchor_child.id();
        anchored.sock_path = run.join("anchored.sock").to_string_lossy().to_string();
        anchored.anchor_block = Some(block.clone());
        anchored.last_focus_ms = 100;
        anchored.rex_block = None;

        let mut in_repo = sample_entry("in-repo", &repo_a);
        in_repo.pid = repo_child.id();
        in_repo.sock_path = run.join("in-repo.sock").to_string_lossy().to_string();
        in_repo.last_focus_ms = 200;

        let mut recent = sample_entry("recent", &repo_b);
        recent.pid = std::process::id();
        recent.sock_path = run.join("recent.sock").to_string_lossy().to_string();
        recent.last_focus_ms = 900;

        write_index(&run, &[anchored.clone(), in_repo.clone(), recent.clone()])
            .expect("seed index");

        let readers = list_live_readers(&run);
        assert_eq!(readers.len(), 3);
        assert_eq!(
            readers[0].pid,
            std::process::id(),
            "index is sorted by recency"
        );

        let by_block =
            resolve_target_reader(&run, None, Some(&block), &inside_a).expect("by block");
        assert_eq!(by_block.pid, anchored.pid);

        let by_pid =
            resolve_target_reader(&run, Some(in_repo.pid), None, &outside).expect("by pid");
        assert_eq!(by_pid.pid, in_repo.pid);

        let by_repo = resolve_target_reader(&run, None, None, &inside_a).expect("by repo root");
        assert_eq!(by_repo.pid, in_repo.pid);
        assert_eq!(by_repo.stack_key, "key-in-repo");

        let by_recency = resolve_target_reader(&run, None, None, &outside).expect("by recency");
        assert_eq!(by_recency.pid, std::process::id());

        let _ = anchor_child.kill();
        let _ = anchor_child.wait();
        let _ = repo_child.kill();
        let _ = repo_child.wait();
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn index_prunes_dead_pid_and_drop_cleans_socket() {
        let tmp = temp_dir("prune");
        let run = tmp.join("run");
        fs::create_dir_all(&run).expect("run dir");

        let dead_pid = {
            let mut child = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg("exit 0")
                .spawn()
                .expect("spawn dead child");
            let pid = child.id();
            let _ = child.wait();
            pid
        };
        assert!(!pid_is_alive(dead_pid));

        let mut dead = sample_entry("dead", &tmp);
        dead.pid = dead_pid;
        dead.sock_path = run
            .join(format!("{dead_pid}.sock"))
            .to_string_lossy()
            .to_string();
        dead.last_focus_ms = 5_000;
        write_index(&run, &[dead]).expect("seed dead entry");

        let server = CtlServer::start(&run, sample_entry("live", &tmp)).expect("server");
        let readers = list_live_readers(&run);
        assert_eq!(readers.len(), 1);
        assert_eq!(readers[0].pid, std::process::id());

        let sock = server.sock_path.clone();
        assert!(sock.exists());
        drop(server);
        assert!(!sock.exists());
        assert!(list_live_readers(&run).is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn socket_and_dir_permissions_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = temp_dir("perms");
        let run = tmp.join("run");
        let server = CtlServer::start(&run, sample_entry("kai", &tmp)).expect("server");

        let dir_mode = fs::metadata(&run)
            .expect("run dir meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, RUN_DIR_MODE);

        let sock_mode = fs::metadata(&server.sock_path)
            .expect("socket meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(sock_mode, PRIVATE_FILE_MODE);

        let index_mode = fs::metadata(run.join(INDEX_FILE))
            .expect("index meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(index_mode, PRIVATE_FILE_MODE);

        let lock_mode = fs::metadata(run.join(INDEX_LOCK))
            .expect("lock meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(lock_mode, PRIVATE_FILE_MODE);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn client_verifies_peer_uid_and_rejects_symlinked_socket() {
        let (mine, theirs) = UnixStream::pair().expect("socket pair");
        verify_peer_uid(&mine).expect("client sees our uid");
        verify_peer_uid(&theirs).expect("server sees our uid");

        let tmp = temp_dir("peer-check");
        let run = tmp.join("run");
        let _server = CtlServer::start(&run, sample_entry("kai", &tmp)).expect("server");

        let linked_pid = 999_991;
        let link = socket_path_for_pid(&run, linked_pid);
        let decoy = tmp.join("decoy.sock");
        fs::write(&decoy, b"not a socket").expect("decoy");
        std::os::unix::fs::symlink(&decoy, &link).expect("socket symlink");
        let err = send_request(&link, &CtlRequest::Ping).expect_err("symlink rejected");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");

        let err = send_request_to_pid(&run, linked_pid, &CtlRequest::Ping)
            .expect_err("derived path rejected");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");
        assert_eq!(
            socket_path_for_pid(&run, 42),
            run.join("42.sock"),
            "socket path is derived from pid"
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn run_dir_rejects_symlink_and_lock_symlink() {
        let tmp = temp_dir("run-link");
        let real = tmp.join("real-run");
        fs::create_dir_all(&real).expect("real dir");
        let link = tmp.join("run");
        std::os::unix::fs::symlink(&real, &link).expect("dir symlink");
        let err = match CtlServer::start(&link, sample_entry("kai", &tmp)) {
            Ok(_) => panic!("symlinked run dir was accepted"),
            Err(err) => err,
        };
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");
        assert!(
            !real.join(INDEX_FILE).exists(),
            "nothing may be written through a symlinked run dir"
        );

        let ok_run = tmp.join("run-ok");
        let server = CtlServer::start(&ok_run, sample_entry("kai", &tmp)).expect("server");
        drop(server);
        let lock = ok_run.join(INDEX_LOCK);
        fs::remove_file(&lock).expect("remove lock");
        let target = tmp.join("elsewhere.lock");
        fs::write(&target, b"x").expect("lock target");
        std::os::unix::fs::symlink(&target, &lock).expect("lock symlink");
        let err = with_index(&ok_run, |_| ()).expect_err("symlinked lock rejected");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn search_request_roundtrips_through_json() {
        for limit in [None, Some(25usize)] {
            let request = CtlRequest::Search {
                query: "attention".to_string(),
                limit,
            };
            let encoded = serde_json::to_string(&request).expect("encode search");
            assert!(
                encoded.contains("\"cmd\":\"search\""),
                "unexpected encoding {encoded}"
            );
            let decoded: CtlRequest = serde_json::from_str(&encoded).expect("decode search");
            assert_eq!(decoded, request);
        }

        let bare: CtlRequest = serde_json::from_str(r#"{"cmd":"search","query":"attention"}"#)
            .expect("decode search without limit");
        assert_eq!(
            bare,
            CtlRequest::Search {
                query: "attention".to_string(),
                limit: None,
            }
        );
    }

    #[test]
    fn poll_one_bounds_bad_peers_per_tick() {
        let tmp = temp_dir("poll-bounded");
        let run = tmp.join("run");
        let server = CtlServer::start(&run, sample_entry("kai", &tmp)).expect("server");
        let sock = server.sock_path.clone();

        let mut bad = Vec::new();
        for _ in 0..POLL_ACCEPT_ATTEMPTS {
            let mut stream = UnixStream::connect(&sock).expect("connect");
            stream.write_all(b"not a request\n").expect("write garbage");
            let _ = stream.set_read_timeout(Some(Duration::from_millis(IO_TIMEOUT_MS)));
            bad.push(stream);
        }
        assert!(
            server.poll_one().is_none(),
            "a tick must stop after {POLL_ACCEPT_ATTEMPTS} bad peers"
        );

        let mut good = UnixStream::connect(&sock).expect("connect");
        let mut frame = serde_json::to_vec(&CtlRequest::Ping).expect("frame");
        frame.push(b'\n');
        good.write_all(&frame).expect("write ping");
        let (request, reply) = server.poll_one().expect("ping handled on the next tick");
        assert_eq!(request, CtlRequest::Ping);
        reply
            .send(&CtlResponse::ok(serde_json::json!({"pong": true})))
            .expect("reply");

        drop(bad);
        drop(good);
        let _ = fs::remove_dir_all(&tmp);
    }
}
