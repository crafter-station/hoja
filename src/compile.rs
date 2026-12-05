use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::cancel::CancelToken;

pub const TYPST_TIMEOUT: Duration = Duration::from_secs(90);
pub const TECTONIC_TIMEOUT: Duration = Duration::from_secs(90);
pub const MAX_COMPILE_STDOUT: usize = 8 * 1024 * 1024;
pub const MAX_COMPILE_STDERR: usize = 64 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(50);
const DRAIN_CHUNK: usize = 16 * 1024;
const DRAIN_GRACE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Pdf,
    Tex,
    Markdown,
    Typst,
    Mermaid,
    Dot,
}

pub fn run_with_timeout(
    mut cmd: Command,
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
    cancel: Option<&CancelToken>,
) -> Result<Output> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    isolate_process_group(&mut cmd);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to run `{program}` (is it installed?)"))?;
    let pid = child.id();

    let stdout_drain = child
        .stdout
        .take()
        .map(|pipe| spawn_drain(pipe, max_stdout));
    let stderr_drain = child
        .stderr
        .take()
        .map(|pipe| spawn_drain(pipe, max_stderr));

    let started = Instant::now();
    let status = loop {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            kill_process_group(&mut child);
            join_drain(stdout_drain, pid);
            join_drain(stderr_drain, pid);
            bail!("cancelled");
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(err) => {
                kill_process_group(&mut child);
                join_drain(stdout_drain, pid);
                join_drain(stderr_drain, pid);
                return Err(
                    anyhow::Error::new(err).context(format!("failed to wait for `{program}`"))
                );
            }
        }
        if started.elapsed() >= timeout {
            kill_process_group(&mut child);
            join_drain(stdout_drain, pid);
            join_drain(stderr_drain, pid);
            bail!("command timed out after {}s", timeout.as_secs());
        }
        thread::sleep(POLL_INTERVAL);
    };

    let (stdout, stdout_overflowed) = join_drain(stdout_drain, pid);
    let (stderr, _) = join_drain(stderr_drain, pid);
    if stdout_overflowed {
        bail!("command output exceeded limit of {max_stdout} bytes");
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Puts the child in its own process group so the whole tree can be signalled.
#[cfg(unix)]
fn isolate_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: `setpgid` is async-signal-safe and only touches the child's own
    // process group, so it is sound between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
}

#[cfg(not(unix))]
fn isolate_process_group(_cmd: &mut Command) {}

#[cfg(unix)]
fn kill_group(pid: u32) {
    let pgid = pid as i32;
    if pgid > 0 {
        // SAFETY: signalling the process group created for this child.
        // Missing groups (ESRCH) are expected and ignored.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_pid: u32) {}

fn drain_bounded<R: Read>(mut reader: R, cap: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut chunk = [0u8; DRAIN_CHUNK];
    let mut kept = Vec::new();
    let mut total = 0usize;
    let mut overflowed = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                total = total.saturating_add(read);
                if kept.len() < cap {
                    let room = cap - kept.len();
                    kept.extend_from_slice(&chunk[..read.min(room)]);
                }
                if total > cap {
                    overflowed = true;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok((kept, overflowed))
}

type DrainResult = std::io::Result<(Vec<u8>, bool)>;

/// Reader thread for one pipe. The join handle is detached on purpose: `recv`
/// on the channel tells us the pipe is drained without ever blocking on a
/// descendant that inherited the write end.
struct Drain {
    rx: mpsc::Receiver<DrainResult>,
}

fn spawn_drain<R: Read + Send + 'static>(pipe: R, cap: usize) -> Drain {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(drain_bounded(pipe, cap));
    });
    Drain { rx }
}

fn join_drain(drain: Option<Drain>, pid: u32) -> (Vec<u8>, bool) {
    let Some(Drain { rx }) = drain else {
        return (Vec::new(), false);
    };
    match rx.recv_timeout(DRAIN_GRACE) {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => (Vec::new(), false),
        Err(_) => {
            // A descendant still holds the pipe open. Kill the whole group,
            // wait one short grace period, then give up instead of hanging.
            kill_group(pid);
            match rx.recv_timeout(DRAIN_GRACE) {
                Ok(Ok(result)) => result,
                _ => (Vec::new(), false),
            }
        }
    }
}

/// Kills the child's whole process group, then the child itself.
fn kill_process_group(child: &mut Child) {
    kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

fn first_error_line(stderr: &[u8], fallback: &str) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    crate::term_text::sanitize(
        stderr
            .lines()
            .find(|line| line.contains("error:") || !line.trim().is_empty())
            .unwrap_or(fallback)
            .trim(),
        200,
    )
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|meta| meta.is_file() && (meta.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// Locates an external CLI tool first in `PATH`, then in standard user/Homebrew
/// install locations so GUI-launched panes (such as Rex floating layers with a
/// minimal launchd `PATH`) still find `typst`, `tectonic`, `tmux`, and `defuddle`.
pub fn find_tool(bin: &str) -> Option<PathBuf> {
    if bin.is_empty() {
        return None;
    }
    let raw = Path::new(bin);
    if raw.components().count() > 1 {
        return is_executable_file(raw).then(|| raw.to_path_buf());
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    let mut fallbacks: Vec<PathBuf> = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/local/bin"),
        PathBuf::from("/nix/var/nix/profiles/default/bin"),
    ];
    if let Some(home) = dirs::home_dir() {
        fallbacks.push(home.join(".cargo").join("bin"));
        fallbacks.push(home.join(".local").join("bin"));
        fallbacks.push(home.join(".bun").join("bin"));
        fallbacks.push(home.join(".nix-profile").join("bin"));
    }
    for dir in fallbacks {
        let candidate = dir.join(bin);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn resolve_tool(bin: &str) -> PathBuf {
    find_tool(bin).unwrap_or_else(|| PathBuf::from(bin))
}

pub fn compiled_cache_dir(source_path: &Path) -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    let mut hasher = Sha256::new();
    hasher.update(source_path.to_string_lossy().as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    let dir = base.join("hoja").join("compiled").join(&hex[..16]);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn compile_typst(path: &Path) -> Result<PathBuf> {
    compile_typst_with_cancel(path, None)
}

pub fn compile_typst_with_cancel(path: &Path, cancel: Option<&CancelToken>) -> Result<PathBuf> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let out_dir = compiled_cache_dir(path)?;
    let out_pdf = out_dir.join("document.pdf");

    let mut cmd = Command::new(resolve_tool("typst"));
    cmd.arg("compile")
        .arg("--root")
        .arg(root)
        .arg(path)
        .arg(&out_pdf);
    let output = run_with_timeout(
        cmd,
        TYPST_TIMEOUT,
        MAX_COMPILE_STDOUT,
        MAX_COMPILE_STDERR,
        cancel,
    )?;

    if !output.status.success() {
        bail!(
            "typst: {}",
            first_error_line(&output.stderr, "typst compilation failed")
        );
    }
    if !out_pdf.is_file() {
        bail!("typst finished but {} was not created", out_pdf.display());
    }
    Ok(out_pdf)
}

pub fn compile_tex(tex_path: &Path) -> Result<PathBuf> {
    compile_tex_with_cancel(tex_path, None)
}

pub fn compile_tex_with_cancel(tex_path: &Path, cancel: Option<&CancelToken>) -> Result<PathBuf> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let out_dir = compiled_cache_dir(tex_path)?;
    let mut cmd = Command::new(resolve_tool("tectonic"));
    cmd.arg("-o").arg(&out_dir).arg(tex_path);
    let output = run_with_timeout(
        cmd,
        TECTONIC_TIMEOUT,
        MAX_COMPILE_STDOUT,
        MAX_COMPILE_STDERR,
        cancel,
    )?;

    if !output.status.success() {
        bail!(
            "tectonic: {}",
            first_error_line(&output.stderr, "tectonic compilation failed")
        );
    }

    let stem = tex_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let pdf = out_dir.join(format!("{stem}.pdf"));
    if !pdf.is_file() {
        bail!("tectonic finished but {} was not created", pdf.display());
    }
    Ok(pdf)
}

const SILVER_POINT_TM_THEME: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>name</key>
  <string>Silver Point</string>
  <key>settings</key>
  <array>
    <dict>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#1f1f1f</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>comment, punctuation.definition.comment</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#6b6b6b</string>
        <key>fontStyle</key>
        <string>italic</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>keyword, storage, keyword.control, keyword.operator.logical</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#000000</string>
        <key>fontStyle</key>
        <string>bold</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>entity.name.function, entity.name.class, entity.name.type, entity.name.tag, support.function</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#0c0c0c</string>
        <key>fontStyle</key>
        <string>bold</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>string, constant.numeric, constant.language, constant.character</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#474747</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>variable.language, variable.parameter, entity.other.attribute-name</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#363636</string>
        <key>fontStyle</key>
        <string>italic</string>
      </dict>
    </dict>
    <dict>
      <key>scope</key>
      <string>keyword.operator, punctuation, punctuation.definition.tag</string>
      <key>settings</key>
      <dict>
        <key>foreground</key>
        <string>#595959</string>
      </dict>
    </dict>
  </array>
</dict>
</plist>
"##;

const MERMAID_SITE_CONFIG: &str = r##"#let _merman_site_config = (
  theme: "base",
  themeVariables: (
    fontFamily: "Helvetica Neue, Arial, sans-serif",
    fontSize: "13px",
    background: "#ffffff",
    primaryColor: "#efefef",
    primaryBorderColor: "#c8c8c8",
    primaryTextColor: "#111111",
    secondaryColor: "#f5f5f5",
    tertiaryColor: "#f5f5f5",
    lineColor: "#2e2e2e",
    textColor: "#111111",
    edgeLabelBackground: "#ffffff",
    actorBkg: "#efefef",
    actorBorder: "#c8c8c8",
    actorTextColor: "#111111",
    actorLineColor: "#b8b8b8",
    signalColor: "#242424",
    signalTextColor: "#111111",
    labelBoxBkgColor: "#e6e6e6",
    labelBoxBorderColor: "#c0c0c0",
    labelTextColor: "#111111",
    loopTextColor: "#111111",
    noteBkgColor: "#f2f2f2",
    noteBorderColor: "#c8c8c8",
    noteTextColor: "#111111",
    activationBkgColor: "#e4e4e4",
    activationBorderColor: "#a8a8a8",
  ),
  sequence: (
    wrap: true,
    wrapPadding: 26,
    width: 150,
    height: 44,
    actorMargin: 42,
    messageMargin: 34,
    boxMargin: 10,
    actorFontSize: 12,
    messageFontSize: 12,
    noteFontSize: 11,
    actorFontFamily: "Helvetica Neue, Arial, sans-serif",
    messageFontFamily: "Helvetica Neue, Arial, sans-serif",
    noteFontFamily: "Helvetica Neue, Arial, sans-serif",
    mirrorActors: true,
    useMaxWidth: true,
  ),
  flowchart: (
    wrappingWidth: 200,
    nodeSpacing: 36,
    rankSpacing: 44,
    padding: 12,
  ),
)
"##;

const MERMAID_IMPORT: &str = "#import \"@preview/merman:0.6.0\": mermaid as _merman_mermaid\n";
const DIAGRAPH_IMPORT: &str = "#import \"@preview/diagraph:0.3.8\": render as _diagraph_render\n";
const MAX_STANDALONE_DIAGRAM_BYTES: u64 = 256 * 1024;

fn mermaid_standalone_wrapper() -> String {
    format!(
        r##"#import "@preview/merman:0.6.0": mermaid

#set page(width: auto, height: auto, margin: 22pt)
#set text(font: "New Computer Modern", size: 10.5pt)

{MERMAID_SITE_CONFIG}
#mermaid(
  read("input.mmd"),
  site-config: _merman_site_config,
  error-mode: "placeholder",
)
"##
    )
}

const DOT_STANDALONE_WRAPPER: &str = r##"#import "@preview/diagraph:0.3.8": render

#set page(width: auto, height: auto, margin: 24pt)
#set text(font: "New Computer Modern", size: 10.5pt)

#render(
  read("input.dot"),
  math-mode: "text",
  stretch: false,
)
"##;

const DEFAULT_RAW_BLOCK_RULE: &str = r##"#show raw.where(block: true): it => block(
  width: 100%,
  breakable: true,
  fill: luma(236),
  stroke: 0.6pt + luma(198),
  inset: (x: 11pt, y: 10pt),
  radius: 4.5pt,
  above: 16pt,
  below: 16pt,
  text(size: 8.0pt, it),
)"##;

fn diagram_raw_block_rule(flags: crate::diagram::MarkdownDiagrams, untrusted: bool) -> String {
    let mut branches = String::new();
    let max_guard = if untrusted {
        " and it.text.len() <= 65536"
    } else {
        ""
    };
    if flags.has_mermaid {
        branches.push_str(&format!(
            "  if (lang == \"mermaid\" or lang == \"mmd\"){max_guard} {{\n    set text(font: \"New Computer Modern\", size: 10.5pt)\n    align(center, block(breakable: false, above: 16pt, below: 16pt, width: 100%, _merman_mermaid(it.text, site-config: _merman_site_config, width: 100%, error-mode: \"placeholder\")))\n  }}"
        ));
    }
    if flags.has_dot {
        let kw = if branches.is_empty() { "if" } else { " else if" };
        branches.push_str(&format!(
            "{kw} (lang == \"dot\" or lang == \"graphviz\" or lang == \"gv\"){max_guard} {{\n    set text(font: \"New Computer Modern\", size: 10.5pt)\n    align(center, block(breakable: false, above: 16pt, below: 16pt, width: 100%, _diagraph_render(it.text, math-mode: \"text\", width: 100%, stretch: false)))\n  }}"
        ));
    }
    format!(
        r##"#show raw.where(block: true): it => {{
  let lang = if it.lang != none {{ lower(it.lang) }} else {{ "" }}
{branches} else {{
    block(
      width: 100%,
      breakable: true,
      fill: luma(236),
      stroke: 0.6pt + luma(198),
      inset: (x: 11pt, y: 10pt),
      radius: 4.5pt,
      above: 16pt,
      below: 16pt,
      text(size: 8.0pt, it),
    )
  }}
}}"##
    )
}

fn fallback_diagram_flags(
    initial: crate::diagram::MarkdownDiagrams,
) -> Vec<crate::diagram::MarkdownDiagrams> {
    if initial.has_mermaid && initial.has_dot {
        vec![
            crate::diagram::MarkdownDiagrams {
                has_mermaid: true,
                has_dot: false,
            },
            crate::diagram::MarkdownDiagrams {
                has_mermaid: false,
                has_dot: true,
            },
            crate::diagram::MarkdownDiagrams::default(),
        ]
    } else if initial.any() {
        vec![crate::diagram::MarkdownDiagrams::default()]
    } else {
        Vec::new()
    }
}

fn with_diagram_support(
    base_wrapper: &str,
    flags: crate::diagram::MarkdownDiagrams,
    untrusted: bool,
) -> String {
    if !flags.any() {
        return base_wrapper.to_string();
    }
    let mut prefix = String::new();
    if flags.has_mermaid {
        prefix.push_str(MERMAID_IMPORT);
        prefix.push_str(MERMAID_SITE_CONFIG);
    }
    if flags.has_dot {
        prefix.push_str(DIAGRAPH_IMPORT);
    }
    let rule = diagram_raw_block_rule(flags, untrusted);
    let replaced = base_wrapper.replacen(DEFAULT_RAW_BLOCK_RULE, &rule, 1);
    format!("{prefix}{replaced}")
}

fn typst_compile_error(stderr: &[u8], fallback: &str, mermaid_hint: bool) -> String {
    let raw = String::from_utf8_lossy(stderr);
    if mermaid_hint
        && (raw.contains("requires typst") || raw.contains("0.15"))
        && raw.contains("merman")
    {
        return "Mermaid diagrams require typst >= 0.15.0 (upgrade typst and retry)".to_string();
    }
    first_error_line(stderr, fallback)
}

fn diagram_pdf_cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    let dir = base.join("hoja").join("diagram-pdfs");
    crate::paths::ensure_private_dir(&dir)?;
    Ok(dir)
}

pub fn prune_diagram_cache(max_keep: usize) {
    let Ok(dir) = diagram_pdf_cache_dir() else {
        return;
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if files.len() <= max_keep {
        return;
    }
    files.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    for (_, stale) in files.into_iter().skip(max_keep) {
        let _ = fs::remove_file(stale);
    }
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Result<String> {
    let file =
        File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .with_context(|| format!("failed to read {}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        bail!(
            "{} exceeds the {max_bytes}-byte diagram limit",
            path.display()
        );
    }
    String::from_utf8(buf).with_context(|| format!("{} is not valid UTF-8", path.display()))
}

struct BuildDirGuard(PathBuf);

impl Drop for BuildDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

static DIAGRAM_BUILD_SEQ: AtomicU64 = AtomicU64::new(0);

fn compile_standalone_diagram(
    path: &Path,
    input_name: &str,
    wrapper: &str,
    normalize_mermaid: bool,
    cancel: Option<&CancelToken>,
) -> Result<PathBuf> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let raw = read_bounded_utf8(path, MAX_STANDALONE_DIAGRAM_BYTES)?;
    let prepared = if normalize_mermaid {
        crate::diagram::normalize_mermaid_source(&raw)
    } else {
        raw
    };

    let cache_dir = diagram_pdf_cache_dir()?;
    let mut hasher = Sha256::new();
    hasher.update(input_name.as_bytes());
    hasher.update(b"\0");
    hasher.update(wrapper.as_bytes());
    hasher.update(b"\0");
    hasher.update(prepared.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let cached_pdf = cache_dir.join(format!("{}.pdf", &digest[..16]));

    if cached_pdf.is_file()
        && let Ok(mut f) = File::open(&cached_pdf)
    {
        let mut magic = [0u8; 5];
        if f.read_exact(&mut magic).is_ok() && &magic == b"%PDF-" {
            return Ok(cached_pdf);
        }
    }

    let seq = DIAGRAM_BUILD_SEQ.fetch_add(1, Ordering::Relaxed);
    let build_dir = cache_dir.join(format!("build.{}.{seq}", std::process::id()));
    crate::paths::ensure_private_dir(&build_dir)?;
    let _guard = BuildDirGuard(build_dir.clone());

    crate::paths::write_private_file(&build_dir.join(input_name), prepared.as_bytes(), true)?;
    let wrapper_path = build_dir.join("wrapper.typ");
    crate::paths::write_private_file(&wrapper_path, wrapper.as_bytes(), true)?;

    let tmp_pdf = build_dir.join("document.pdf");
    let mut cmd = Command::new(resolve_tool("typst"));
    cmd.arg("compile")
        .arg("--root")
        .arg(&build_dir)
        .arg(&wrapper_path)
        .arg(&tmp_pdf);
    let output = run_with_timeout(
        cmd,
        TYPST_TIMEOUT,
        MAX_COMPILE_STDOUT,
        MAX_COMPILE_STDERR,
        cancel,
    )?;

    if !output.status.success() {
        bail!(
            "typst: {}",
            typst_compile_error(
                &output.stderr,
                "typst diagram compilation failed",
                normalize_mermaid
            )
        );
    }
    let pdf_bytes = fs::read(&tmp_pdf)
        .with_context(|| format!("typst finished but {} was not created", tmp_pdf.display()))?;
    if !pdf_bytes.starts_with(b"%PDF-") {
        bail!("typst produced an invalid PDF for {}", path.display());
    }
    crate::paths::write_private_file(&cached_pdf, &pdf_bytes, true)?;
    Ok(cached_pdf)
}

pub fn compile_mermaid(path: &Path) -> Result<PathBuf> {
    compile_mermaid_with_cancel(path, None)
}

pub fn compile_mermaid_with_cancel(path: &Path, cancel: Option<&CancelToken>) -> Result<PathBuf> {
    let wrapper = mermaid_standalone_wrapper();
    compile_standalone_diagram(path, "input.mmd", &wrapper, true, cancel)
}

pub fn compile_dot(path: &Path) -> Result<PathBuf> {
    compile_dot_with_cancel(path, None)
}

pub fn compile_dot_with_cancel(path: &Path, cancel: Option<&CancelToken>) -> Result<PathBuf> {
    compile_standalone_diagram(path, "input.dot", DOT_STANDALONE_WRAPPER, false, cancel)
}

pub fn compile_markdown(md_path: &Path) -> Result<PathBuf> {
    compile_markdown_with_cancel(md_path, None)
}

const MARKDOWN_WRAPPER: &str = r##"#import "@preview/cmarker:0.1.10"
#import "@preview/mitex:0.2.7": mitex, mi

#set page(width: 460pt, height: 640pt, margin: (x: 28pt, y: 30pt))
#set text(font: "New Computer Modern", size: 10.5pt)
#set raw(theme: "silver.tmTheme")
#set par(justify: false, leading: 0.86em, spacing: 1.58em)
#set list(indent: 10pt, body-indent: 7pt, spacing: 0.9em)
#set enum(indent: 10pt, body-indent: 7pt, spacing: 0.9em)
#set table(stroke: 0.5pt + luma(140))
#show link: it => underline(stroke: 0.45pt + rgb("#1d5fa7").transparentize(45%), offset: 1.5pt, text(fill: rgb("#1d5fa7"), it))
#show heading.where(level: 1): it => block(above: 26pt, below: 12pt, text(size: 16.5pt, weight: "bold", it.body))
#show heading.where(level: 2): it => block(above: 28pt, below: 11pt, text(size: 13pt, weight: "bold", it.body))
#show heading.where(level: 3): it => block(above: 22pt, below: 9pt, text(size: 11.2pt, weight: "bold", it.body))
#show heading.where(level: 4): it => block(above: 16pt, below: 7pt, text(size: 10.5pt, weight: "bold", it.body))
#show raw.where(block: false): box.with(
  fill: luma(234),
  inset: (x: 4pt, y: 1.5pt),
  outset: (y: 1.5pt),
  radius: 2.5pt,
)
#show raw.where(block: false): set text(size: 9pt)
#show raw.where(block: true): it => block(
  width: 100%,
  breakable: true,
  fill: luma(236),
  stroke: 0.6pt + luma(198),
  inset: (x: 11pt, y: 10pt),
  radius: 4.5pt,
  above: 16pt,
  below: 16pt,
  text(size: 8.0pt, it),
)
#show quote.where(block: true): set pad(x: 0pt)
#show quote.where(block: true): it => block(
  inset: (left: 11pt, y: 5pt),
  above: 16pt,
  below: 16pt,
  stroke: (left: 1.5pt + luma(165)),
  text(size: 9.5pt, fill: luma(75), it.body),
)

#cmarker.render(
  read("input.md"),
  html: (
    figcaption: (attrs, body) => align(center, block(above: 5pt, below: 16pt, width: 90%, text(size: 9pt, fill: luma(85), body))),
    small: (attrs, body) => block(above: -4pt, below: 16pt, text(size: 9pt, fill: luma(105), body)),
  ),
  math: (src, block: false) => if block { mitex(src) } else { mi(src) },
)
"##;

pub fn compile_markdown_with_cancel(
    md_path: &Path,
    cancel: Option<&CancelToken>,
) -> Result<PathBuf> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let out_dir = compiled_cache_dir(md_path)?;
    let input_copy = out_dir.join("input.md");
    let raw_md = fs::read_to_string(md_path)
        .with_context(|| format!("failed to read {}", md_path.display()))?;
    let diagrams = crate::diagram::detect_markdown_diagrams(&raw_md);
    let prepared_md = if diagrams.has_mermaid {
        crate::diagram::preprocess_markdown_mermaid(&raw_md)
    } else {
        raw_md
    };
    fs::write(&input_copy, &prepared_md)
        .with_context(|| format!("failed to write {}", input_copy.display()))?;

    fs::write(out_dir.join("silver.tmTheme"), SILVER_POINT_TM_THEME)?;
    let wrapper_path = out_dir.join("wrapper.typ");
    let out_pdf = out_dir.join("document.pdf");

    let run_once = |flags: crate::diagram::MarkdownDiagrams| -> Result<Output> {
        let wrapper = with_diagram_support(MARKDOWN_WRAPPER, flags, false);
        fs::write(&wrapper_path, wrapper)?;
        let mut cmd = Command::new(resolve_tool("typst"));
        cmd.arg("compile")
            .arg("--root")
            .arg(&out_dir)
            .arg(&wrapper_path)
            .arg(&out_pdf);
        run_with_timeout(
            cmd,
            TYPST_TIMEOUT,
            MAX_COMPILE_STDOUT,
            MAX_COMPILE_STDERR,
            cancel,
        )
    };

    let mut output = run_once(diagrams)?;
    if !output.status.success() && diagrams.any() {
        for flags in fallback_diagram_flags(diagrams) {
            if let Some(token) = cancel {
                token.check()?;
            }
            let retry = run_once(flags)?;
            if retry.status.success() {
                output = retry;
                break;
            }
        }
    }

    if !output.status.success() {
        bail!(
            "typst: {}",
            typst_compile_error(
                &output.stderr,
                "typst compilation failed",
                diagrams.has_mermaid
            )
        );
    }

    if !out_pdf.is_file() {
        bail!("typst finished but {} was not created", out_pdf.display());
    }
    Ok(out_pdf)
}

pub fn recompile(kind: SourceKind, path: &Path) -> Result<PathBuf> {
    match kind {
        SourceKind::Pdf => Ok(path.to_path_buf()),
        SourceKind::Tex => compile_tex(path),
        SourceKind::Markdown => compile_markdown(path),
        SourceKind::Typst => compile_typst(path),
        SourceKind::Mermaid => compile_mermaid(path),
        SourceKind::Dot => compile_dot(path),
    }
}

pub struct UntrustedDoc<'a> {
    pub markdown: &'a str,
    pub title: &'a str,
    pub seamless: bool,
}

const UNTRUSTED_WRAPPER: &str = r##"#import "@preview/cmarker:0.1.10"
#import "@preview/mitex:0.2.7": mitex, mi

#set document(title: sys.inputs.at("title", default: "article"))
#let _seamless = sys.inputs.at("seamless", default: "0") == "1"
#set page(
  width: 460pt,
  height: if _seamless { auto } else { 640pt },
  margin: if _seamless { (x: 28pt, top: 24pt, bottom: 32pt) } else { (x: 28pt, y: 30pt) },
)
#set text(font: "New Computer Modern", size: 10.5pt)
#set raw(theme: "silver.tmTheme")
#set par(justify: false, leading: 0.86em, spacing: 1.58em)
#set list(indent: 10pt, body-indent: 7pt, spacing: 0.9em)
#set enum(indent: 10pt, body-indent: 7pt, spacing: 0.9em)
#set table(stroke: 0.5pt + luma(140))
#show link: it => underline(stroke: 0.45pt + rgb("#1d5fa7").transparentize(45%), offset: 1.5pt, text(fill: rgb("#1d5fa7"), it))
#show heading.where(level: 1): it => block(above: 26pt, below: 12pt, text(size: 16.5pt, weight: "bold", it.body))
#show heading.where(level: 2): it => block(above: 28pt, below: 11pt, text(size: 13pt, weight: "bold", it.body))
#show heading.where(level: 3): it => block(above: 22pt, below: 9pt, text(size: 11.2pt, weight: "bold", it.body))
#show heading.where(level: 4): it => block(above: 16pt, below: 7pt, text(size: 10.5pt, weight: "bold", it.body))
#show raw.where(block: false): box.with(
  fill: luma(234),
  inset: (x: 4pt, y: 1.5pt),
  outset: (y: 1.5pt),
  radius: 2.5pt,
)
#show raw.where(block: false): set text(size: 9pt)
#show raw.where(block: true): it => block(
  width: 100%,
  breakable: true,
  fill: luma(236),
  stroke: 0.6pt + luma(198),
  inset: (x: 11pt, y: 10pt),
  radius: 4.5pt,
  above: 16pt,
  below: 16pt,
  text(size: 8.0pt, it),
)
#show quote.where(block: true): set pad(x: 0pt)
#show quote.where(block: true): it => block(
  inset: (left: 11pt, y: 5pt),
  above: 16pt,
  below: 16pt,
  stroke: (left: 1.5pt + luma(165)),
  text(size: 9.5pt, fill: luma(75), it.body),
)

#let _img_meta = json("img/meta.json")

#let _safe_image(..args) = {
  let pos = args.pos()
  let src = if pos.len() > 0 and type(pos.at(0)) == str { pos.at(0) } else { "" }
  let alt = args.named().at("alt", default: none)
  let allowed = regex("^img/i[0-9]{4}\\.(png|jpg|gif|webp)$")
  if src != "" and src.match(allowed) != none {
    let meta = _img_meta.at(src, default: none)
    let points = if meta != none and "w" in meta and (type(meta.w) == float or type(meta.w) == int) {
      calc.clamp(float(meta.w), 8.0, 404.0)
    } else {
      none
    }
    let figure = if points != none { image(src, width: points * 1pt) } else { image(src) }
    align(center, block(breakable: false, above: 14pt, below: 6pt, figure))
  } else if alt != none and str(alt).trim() != "" {
    [[image: #str(alt)]]
  } else {
    [[image]]
  }
}

#let _safe_math(src, block: false) = {
  let s = str(src)
  let squeezed = s.replace(regex("\\s+"), "")
  let blocked = (
    s.len() > 4096
      or s.contains("#")
      or s.contains("$")
      or squeezed.contains("\\def")
      or squeezed.contains("\\newcommand")
      or squeezed.contains("\\renewcommand")
      or squeezed.contains("\\let")
      or squeezed.contains("\\catcode")
      or squeezed.contains("\\input")
      or squeezed.contains("\\include")
      or squeezed.contains("\\usepackage")
      or squeezed.contains("\\csname")
  )
  if blocked {
    raw(s, block: block)
  } else if block {
    mitex(s)
  } else {
    mi(s)
  }
}

#let _body = cmarker.render(
  read("input.md"),
  raw-typst: false,
  set-document-title: false,
  scope: (image: _safe_image),
  html: (
    img: ("void", attrs => _safe_image(alt: attrs.at("alt", default: none))),
    svg: ("raw-text", (attrs, body) => [[image]]),
    figcaption: (attrs, body) => align(center, block(above: 5pt, below: 16pt, width: 90%, text(size: 9pt, fill: luma(85), body))),
    small: (attrs, body) => block(above: -4pt, below: 16pt, text(size: 9pt, fill: luma(105), body)),
  ),
  math: _safe_math,
)

#_body
"##;

#[cfg(test)]
fn write_untrusted_inputs(doc: &UntrustedDoc<'_>, work_dir: &Path) -> Result<()> {
    let flags = crate::diagram::detect_markdown_diagrams(doc.markdown);
    write_untrusted_inputs_with_flags(doc, work_dir, flags)
}

fn write_untrusted_inputs_with_flags(
    doc: &UntrustedDoc<'_>,
    work_dir: &Path,
    flags: crate::diagram::MarkdownDiagrams,
) -> Result<()> {
    fs::create_dir_all(work_dir)
        .with_context(|| format!("failed to create {}", work_dir.display()))?;
    let prepared = if flags.has_mermaid {
        crate::diagram::preprocess_markdown_mermaid(doc.markdown)
    } else {
        doc.markdown.to_string()
    };
    fs::write(work_dir.join("input.md"), prepared)
        .with_context(|| format!("failed to write markdown in {}", work_dir.display()))?;
    fs::write(work_dir.join("silver.tmTheme"), SILVER_POINT_TM_THEME)
        .with_context(|| format!("failed to write syntax theme in {}", work_dir.display()))?;
    let wrapper = with_diagram_support(UNTRUSTED_WRAPPER, flags, true);
    fs::write(work_dir.join("wrapper.typ"), wrapper)
        .with_context(|| format!("failed to write wrapper in {}", work_dir.display()))?;
    // The wrapper always reads this table; an empty one keeps `json()` happy
    // when the article had no embeddable figures.
    let img_dir = work_dir.join("img");
    fs::create_dir_all(&img_dir)
        .with_context(|| format!("failed to create {}", img_dir.display()))?;
    let meta = img_dir.join("meta.json");
    if !meta.is_file() {
        fs::write(&meta, b"{}\n").with_context(|| format!("failed to write {}", meta.display()))?;
    }
    Ok(())
}

fn sanitized_title(title: &str) -> String {
    let clean = crate::term_text::sanitize(title, 120);
    if clean.is_empty() {
        "article".to_string()
    } else {
        clean
    }
}

pub const SEAMLESS_SLICE_HEIGHT_PT: f32 = 640.0;

const MAX_SLICE_TILES: usize = 256;
const MIN_SLICE_SLIVER_PT: f32 = 8.0;

fn find_bytes(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let mut at = from.min(hay.len());
    while at + needle.len() <= hay.len() {
        if &hay[at..at + needle.len()] == needle {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn rfind_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let mut at = hay.len() - needle.len();
    loop {
        if &hay[at..at + needle.len()] == needle {
            return Some(at);
        }
        if at == 0 {
            return None;
        }
        at -= 1;
    }
}

fn is_pdf_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0c | 0x00)
}

fn skip_pdf_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && is_pdf_space(bytes[at]) {
        at += 1;
    }
    at
}

fn parse_uint_at(bytes: &[u8], at: usize) -> Option<(u64, usize)> {
    let mut i = skip_pdf_space(bytes, at);
    let start = i;
    let mut value = 0u64;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(u64::from(bytes[i] - b'0'))?;
        i += 1;
    }
    if i == start {
        return None;
    }
    Some((value, i))
}

fn parse_real_at(bytes: &[u8], at: usize) -> Option<(f32, usize)> {
    let mut i = skip_pdf_space(bytes, at);
    let start = i;
    if matches!(bytes.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        i += 1;
    }
    if i == start {
        return None;
    }
    let text = std::str::from_utf8(&bytes[start..i]).ok()?;
    let value: f32 = text.parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    Some((value, i))
}

fn skip_literal_string(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.checked_sub(1)?;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_hex_string(bytes: &[u8], open: usize) -> Option<usize> {
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Returns the index just past the `>>` matching the `<<` at `open`.
fn dict_end(bytes: &[u8], open: usize) -> Option<usize> {
    if bytes.get(open..open + 2)? != b"<<" {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'<' if bytes.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 2;
                continue;
            }
            b'>' if bytes.get(i + 1) == Some(&b'>') => {
                depth = depth.checked_sub(1)?;
                i += 2;
                if depth == 0 {
                    return Some(i);
                }
                continue;
            }
            b'(' => {
                i = skip_literal_string(bytes, i)?;
                continue;
            }
            b'<' => {
                i = skip_hex_string(bytes, i)?;
                continue;
            }
            b'%' => {
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                continue;
            }
            _ => i += 1,
        }
    }
    None
}

struct PdfObject<'a> {
    number: u64,
    dict: &'a [u8],
}

fn parse_object_number(bytes: &[u8], obj_at: usize) -> Option<u64> {
    let mut i = obj_at;
    while i > 0 && is_pdf_space(bytes[i - 1]) {
        i -= 1;
    }
    let gen_end = i;
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == gen_end {
        return None;
    }
    while i > 0 && is_pdf_space(bytes[i - 1]) {
        i -= 1;
    }
    let num_end = i;
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == num_end {
        return None;
    }
    if i > 0 && !is_pdf_space(bytes[i - 1]) {
        return None;
    }
    std::str::from_utf8(&bytes[i..num_end]).ok()?.parse().ok()
}

fn scan_objects(bytes: &[u8]) -> Vec<PdfObject<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = find_bytes(bytes, b"obj", at) {
        at = found + 3;
        if !bytes.get(found + 3).is_some_and(|b| is_pdf_space(*b)) {
            continue;
        }
        let Some(number) = parse_object_number(bytes, found) else {
            continue;
        };
        let open = skip_pdf_space(bytes, found + 3);
        let Some(end) = dict_end(bytes, open) else {
            continue;
        };
        if !bytes
            .get(skip_pdf_space(bytes, end)..)
            .is_some_and(|rest| rest.starts_with(b"endobj"))
        {
            continue;
        }
        out.push(PdfObject {
            number,
            dict: &bytes[open..end],
        });
    }
    out
}

fn dict_key_pos(dict: &[u8], key: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = find_bytes(dict, key, at) {
        at = found + key.len();
        let after = dict.get(at).copied();
        match after {
            Some(b']') | Some(b'[') | Some(b'/') | Some(b'<') | Some(b'>') => return Some(found),
            Some(byte) if is_pdf_space(byte) || byte.is_ascii_digit() || byte == b'-' => {
                return Some(found);
            }
            _ => continue,
        }
    }
    None
}

fn dict_has_type(dict: &[u8], want: &[u8]) -> bool {
    let mut at = 0;
    while let Some(found) = find_bytes(dict, b"/Type", at) {
        at = found + 5;
        let name_at = skip_pdf_space(dict, found + 5);
        if dict.get(name_at..name_at + want.len()) != Some(want) {
            continue;
        }
        let after = name_at + want.len();
        if dict.get(after).is_some_and(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        return true;
    }
    false
}

fn dict_uint(dict: &[u8], key: &[u8]) -> Option<u64> {
    let at = dict_key_pos(dict, key)?;
    parse_uint_at(dict, at + key.len()).map(|(value, _)| value)
}

fn dict_ref(dict: &[u8], key: &[u8]) -> Option<(u64, u64)> {
    let at = dict_key_pos(dict, key)?;
    let (number, after_number) = parse_uint_at(dict, at + key.len())?;
    let (generation, after_generation) = parse_uint_at(dict, after_number)?;
    let after_ref = skip_pdf_space(dict, after_generation);
    if dict.get(after_ref) != Some(&b'R') {
        return None;
    }
    Some((number, generation))
}

fn dict_rect(dict: &[u8], key: &[u8]) -> Option<(f32, f32, f32, f32)> {
    let at = dict_key_pos(dict, key)?;
    let mut i = skip_pdf_space(dict, at + key.len());
    if dict.get(i) != Some(&b'[') {
        return None;
    }
    i += 1;
    let (v0, i) = parse_real_at(dict, i)?;
    let (v1, i) = parse_real_at(dict, i)?;
    let (v2, i) = parse_real_at(dict, i)?;
    let (v3, i) = parse_real_at(dict, i)?;
    let close = skip_pdf_space(dict, i);
    if dict.get(close) != Some(&b']') {
        return None;
    }
    Some((v0.min(v2), v1.min(v3), v0.max(v2), v1.max(v3)))
}

fn array_end(bytes: &[u8], open: usize) -> Option<usize> {
    if bytes.get(open) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.checked_sub(1)?;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            b'(' => i = skip_literal_string(bytes, i)?,
            b'<' if bytes.get(i + 1) == Some(&b'<') => i = dict_end(bytes, i)?,
            b'<' => i = skip_hex_string(bytes, i)?,
            _ => i += 1,
        }
    }
    None
}

fn strip_dict_entries(dict: &[u8], keys: &[&[u8]]) -> Vec<u8> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for key in keys {
        let mut search = 0;
        while search < dict.len()
            && let Some(found) = dict_key_pos(&dict[search..], key)
        {
            let found = search + found;
            let value_at = skip_pdf_space(dict, found + key.len());
            search = found + key.len();
            let Some(end) = array_end(dict, value_at) else {
                continue;
            };
            spans.push((found, end));
            search = end;
        }
    }
    spans.sort_unstable();
    let mut out = Vec::with_capacity(dict.len());
    let mut at = 0;
    for (start, end) in spans {
        if start < at || end <= start {
            continue;
        }
        out.extend_from_slice(&dict[at..start]);
        at = end;
    }
    out.extend_from_slice(&dict[at..]);
    out
}

fn pdf_number(value: f32) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Rewrites a single-page Typst PDF into a multi-page document by appending an
/// ISO 32000-1 incremental update whose pages share the original content stream
/// and differ only in their MediaBox/CropBox.
pub(crate) fn slice_tall_single_page_pdf(pdf_bytes: &[u8], slice_h: f32) -> Option<Vec<u8>> {
    if !slice_h.is_finite() || slice_h < 32.0 || !pdf_bytes.starts_with(b"%PDF-") {
        return None;
    }
    let startxref_at = rfind_bytes(pdf_bytes, b"startxref")?;
    let prev_xref = parse_uint_at(pdf_bytes, startxref_at + b"startxref".len())?.0;
    if prev_xref == 0 || prev_xref >= pdf_bytes.len() as u64 {
        return None;
    }
    let trailer_at = rfind_bytes(pdf_bytes, b"trailer")?;
    if trailer_at < startxref_at.saturating_sub(4096) {
        return None;
    }
    let trailer_open = skip_pdf_space(pdf_bytes, trailer_at + b"trailer".len());
    let trailer_end = dict_end(pdf_bytes, trailer_open)?;
    let trailer = &pdf_bytes[trailer_open..trailer_end];
    let next_free = dict_uint(trailer, b"/Size")?.max(2);
    let (root_number, root_generation) = dict_ref(trailer, b"/Root")?;

    let objects = scan_objects(pdf_bytes);
    let mut pages_objects: Vec<&PdfObject<'_>> = Vec::new();
    let mut page_objects: Vec<&PdfObject<'_>> = Vec::new();
    for object in &objects {
        if dict_has_type(object.dict, b"/Pages") {
            pages_objects.push(object);
        } else if dict_has_type(object.dict, b"/Page") {
            page_objects.push(object);
        }
    }
    if page_objects.len() != 1 || pages_objects.len() != 1 {
        return None;
    }
    let page_object = page_objects[0];
    let pages_object = pages_objects[0];
    if dict_ref(page_object.dict, b"/Parent")?.0 != pages_object.number {
        return None;
    }
    let (box_x0, box_y0, box_x1, box_y1) = dict_rect(page_object.dict, b"/MediaBox")?;
    let total_h = box_y1 - box_y0;
    if total_h <= slice_h * 1.05 {
        return None;
    }

    let tile_count = (total_h / slice_h).ceil() as usize;
    let mut tile_h = slice_h;
    let mut tiles = tile_count.clamp(2, MAX_SLICE_TILES);
    if tile_count > MAX_SLICE_TILES {
        tile_h = total_h / MAX_SLICE_TILES as f32;
        tiles = MAX_SLICE_TILES;
    }

    let mut bands: Vec<(f32, f32)> = Vec::with_capacity(tiles);
    for index in 0..tiles {
        let top = box_y1 - index as f32 * tile_h;
        if top <= box_y0 + 0.5 {
            break;
        }
        let bottom = (top - tile_h).max(box_y0);
        if index > 0 && top - bottom < MIN_SLICE_SLIVER_PT {
            if let Some(previous) = bands.last_mut() {
                previous.0 = bottom;
            }
            break;
        }
        bands.push((bottom, top));
    }
    if bands.len() < 2 {
        return None;
    }

    let base_dict = strip_dict_entries(page_object.dict, &[b"/MediaBox", b"/CropBox"]);
    if !base_dict.ends_with(b">>") {
        return None;
    }
    let base_inner = &base_dict[..base_dict.len() - 2];

    let mut next_number = next_free;
    let mut out = Vec::with_capacity(pdf_bytes.len() + bands.len() * 192 + 512);
    out.extend_from_slice(pdf_bytes);
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }

    let mut entries: Vec<(u64, usize)> = Vec::with_capacity(bands.len() + 1);
    let mut kids = String::with_capacity(bands.len() * 8);
    for (bottom, top) in &bands {
        let number = next_number;
        next_number += 1;
        entries.push((number, out.len()));
        let rect = format!(
            "[{} {} {} {}]",
            pdf_number(box_x0),
            pdf_number(*bottom),
            pdf_number(box_x1),
            pdf_number(*top)
        );
        out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        out.extend_from_slice(base_inner);
        out.extend_from_slice(format!(" /MediaBox {rect} /CropBox {rect}>>\nendobj\n").as_bytes());
        kids.push_str(&format!("{number} 0 R "));
    }

    let pages_number = pages_object.number;
    entries.push((pages_number, out.len()));
    out.extend_from_slice(
        format!(
            "{pages_number} 0 obj\n<</Type/Pages/Count {}/Kids[{}]>>\nendobj\n",
            bands.len(),
            kids.trim_end()
        )
        .as_bytes(),
    );
    entries.sort_by_key(|(number, _)| *number);

    let xref_offset = out.len();
    out.extend_from_slice(b"xref\n");
    let mut index = 0;
    while index < entries.len() {
        let first = entries[index].0;
        let mut run = 1;
        while index + run < entries.len() && entries[index + run].0 == first + run as u64 {
            run += 1;
        }
        out.extend_from_slice(format!("{first} {run}\n").as_bytes());
        for offset in &entries[index..index + run] {
            out.extend_from_slice(format!("{:010} 00000 n \n", offset.1).as_bytes());
        }
        index += run;
    }
    out.extend_from_slice(
        format!(
            "trailer\n<</Size {next_number}/Root {root_number} {root_generation} R/Prev {prev_xref}>>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );

    Some(out)
}

/// Replaces a seamless single-page PDF with its incremental slice chain in place.
fn slice_seamless_pdf_in_place(pdf: &Path) -> Result<()> {
    let Ok(bytes) = fs::read(pdf) else {
        return Ok(());
    };
    let Some(sliced) = slice_tall_single_page_pdf(&bytes, SEAMLESS_SLICE_HEIGHT_PT) else {
        return Ok(());
    };
    fs::write(pdf, sliced).with_context(|| format!("failed to rewrite {}", pdf.display()))
}

pub fn compile_untrusted_markdown(
    doc: &UntrustedDoc<'_>,
    work_dir: &Path,
    out_pdf: &Path,
    cancel: Option<&CancelToken>,
) -> Result<()> {
    if let Some(token) = cancel {
        token.check()?;
    }
    let diagrams = crate::diagram::detect_markdown_diagrams(doc.markdown);
    write_untrusted_inputs_with_flags(doc, work_dir, diagrams)?;

    let parent = out_pdf
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    let stem = out_pdf
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("document");
    let tmp_pdf = parent.join(format!("{stem}.tmp.{}.pdf", std::process::id()));

    let run_once = || -> Result<Output> {
        let mut cmd = Command::new(resolve_tool("typst"));
        cmd.arg("compile")
            .arg("--root")
            .arg(work_dir)
            .arg(work_dir.join("wrapper.typ"))
            .arg(format!("--input=title={}", sanitized_title(doc.title)))
            .arg(format!(
                "--input=seamless={}",
                if doc.seamless { "1" } else { "0" }
            ))
            .arg(&tmp_pdf);
        run_with_timeout(
            cmd,
            TYPST_TIMEOUT,
            MAX_COMPILE_STDOUT,
            MAX_COMPILE_STDERR,
            cancel,
        )
    };

    let mut output = match run_once() {
        Ok(output) => output,
        Err(err) => {
            let _ = fs::remove_file(&tmp_pdf);
            return Err(err);
        }
    };

    if !output.status.success() && diagrams.any() {
        for flags in fallback_diagram_flags(diagrams) {
            let _ = fs::remove_file(&tmp_pdf);
            if let Some(token) = cancel {
                token.check()?;
            }
            write_untrusted_inputs_with_flags(doc, work_dir, flags)?;
            let retry = match run_once() {
                Ok(out) => out,
                Err(err) => {
                    let _ = fs::remove_file(&tmp_pdf);
                    return Err(err);
                }
            };
            if retry.status.success() {
                output = retry;
                break;
            }
        }
    }

    if !output.status.success() {
        let _ = fs::remove_file(&tmp_pdf);
        bail!(
            "typst: {}",
            typst_compile_error(
                &output.stderr,
                "typst compilation failed",
                diagrams.has_mermaid
            )
        );
    }
    if !tmp_pdf.is_file() {
        let _ = fs::remove_file(&tmp_pdf);
        bail!("typst finished but {} was not created", tmp_pdf.display());
    }
    if doc.seamless
        && let Err(err) = slice_seamless_pdf_in_place(&tmp_pdf)
    {
        let _ = fs::remove_file(&tmp_pdf);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_pdf, out_pdf) {
        let _ = fs::remove_file(&tmp_pdf);
        return Err(
            anyhow::Error::new(err).context(format!("failed to move pdf to {}", out_pdf.display()))
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawns(program: &str, args: &[&str]) -> bool {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    fn typst_available() -> bool {
        spawns("typst", &["--version"])
    }

    fn sleep_available() -> bool {
        spawns("sleep", &["0"])
    }

    fn temp_work_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-compile-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tiny_png() -> Vec<u8> {
        crate::web_article::TINY_PNG.to_vec()
    }

    fn image_objects(pdf: &[u8]) -> usize {
        let compact = pdf
            .windows(14)
            .filter(|chunk| *chunk == b"/Subtype/Image")
            .count();
        let spaced = pdf
            .windows(15)
            .filter(|chunk| *chunk == b"/Subtype /Image")
            .count();
        compact + spaced
    }

    #[test]
    fn run_with_timeout_kills_slow_child() {
        if !sleep_available() {
            return;
        }
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let started = Instant::now();
        let err = run_with_timeout(
            cmd,
            Duration::from_millis(200),
            MAX_COMPILE_STDOUT,
            MAX_COMPILE_STDERR,
            None,
        )
        .unwrap_err();
        let elapsed = started.elapsed();
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(elapsed < Duration::from_millis(1500), "took {elapsed:?}");
    }

    #[test]
    fn run_with_timeout_kills_on_cancel() {
        if !sleep_available() {
            return;
        }
        let token = CancelToken::new();
        let canceller = token.clone();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            canceller.cancel();
        });
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let started = Instant::now();
        let err = run_with_timeout(
            cmd,
            Duration::from_secs(30),
            MAX_COMPILE_STDOUT,
            MAX_COMPILE_STDERR,
            Some(&token),
        )
        .unwrap_err();
        let _ = handle.join();
        let elapsed = started.elapsed();
        assert!(err.to_string().contains("cancelled"), "{err}");
        assert!(elapsed < Duration::from_millis(1500), "took {elapsed:?}");
    }

    #[test]
    fn untrusted_wrapper_bytes_do_not_depend_on_title() {
        let dir = temp_work_dir("wrapper");
        let calm = UntrustedDoc {
            markdown: "# Report\n",
            title: "Calm Title",
            seamless: false,
        };
        let hostile = UntrustedDoc {
            markdown: "# Report\n",
            title: "Evil #panic() \x1b[31mTitle",
            seamless: true,
        };
        write_untrusted_inputs(&calm, &dir.join("calm")).unwrap();
        write_untrusted_inputs(&hostile, &dir.join("hostile")).unwrap();

        let calm_wrapper = fs::read(dir.join("calm/wrapper.typ")).unwrap();
        let hostile_wrapper = fs::read(dir.join("hostile/wrapper.typ")).unwrap();
        assert_eq!(calm_wrapper, hostile_wrapper);
        assert_eq!(calm_wrapper, UNTRUSTED_WRAPPER.as_bytes());

        let text = String::from_utf8(calm_wrapper).unwrap();
        assert!(text.contains("raw-typst: false"));
        assert!(text.contains("set-document-title: false"));
        assert!(text.contains("scope: (image: _safe_image)"));
        assert!(text.contains("math: _safe_math"));
        assert!(!text.contains("Evil"));
        assert!(!text.contains("panic"));
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains("Calm"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn untrusted_wrapper_bootstraps_image_meta_and_caption_hooks() {
        let dir = temp_work_dir("meta-bootstrap");
        let work = dir.join("work");
        let doc = UntrustedDoc {
            markdown: "# Report\n",
            title: "Report",
            seamless: false,
        };
        write_untrusted_inputs(&doc, &work).expect("write inputs");
        assert_eq!(fs::read(work.join("img/meta.json")).unwrap(), b"{}\n");

        let real_meta = br#"{"img/i0001.png": {"w": 69.1}}"#;
        fs::write(work.join("img/meta.json"), real_meta).unwrap();
        write_untrusted_inputs(&doc, &work).expect("rewrite inputs");
        assert_eq!(
            fs::read(work.join("img/meta.json")).unwrap(),
            real_meta,
            "an existing width table must survive a recompile"
        );

        let text = UNTRUSTED_WRAPPER;
        assert!(text.contains("json(\"img/meta.json\")"));
        assert!(text.contains("figcaption:"));
        assert!(text.contains("small:"));
        assert!(text.contains("seamless"));
        assert!(text.contains("#show heading.where(level: 1):"));
        assert!(text.contains("#show raw.where(block: true):"));
        assert!(text.contains("#show raw.where(block: false):"));
        assert!(text.contains("regex(\"^img/i[0-9]{4}\\\\.(png|jpg|gif|webp)$\")"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_seamless_markdown_with_caption_and_date() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("seamless");
        let work = dir.join("work");
        let out_pdf = dir.join("out").join("document.pdf");
        let doc = UntrustedDoc {
            markdown: "# Title\n\n<small>May 21, 2015</small>\n\nBody text.\n\n<figcaption>\n\nA caption with *emphasis*.\n\n</figcaption>\n\nMore body.\n",
            title: "Title",
            seamless: true,
        };
        compile_untrusted_markdown(&doc, &work, &out_pdf, None).expect("compile seamless markdown");
        let bytes = fs::read(&out_pdf).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert!(bytes.len() > 1000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_with_timeout_does_not_hang_on_background_descendant() {
        if !spawns("sh", &["-c", "true"]) || !sleep_available() {
            return;
        }
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("sleep 5 & exit 0");
        let started = Instant::now();
        let output = run_with_timeout(
            cmd,
            Duration::from_secs(30),
            MAX_COMPILE_STDOUT,
            MAX_COMPILE_STDERR,
            None,
        )
        .expect("run sh with a background descendant");
        let elapsed = started.elapsed();
        assert!(output.status.success(), "{:?}", output.status);
        assert!(elapsed < Duration::from_millis(1500), "took {elapsed:?}");
    }

    #[test]
    fn compiles_untrusted_markdown_without_loading_images_or_mitex_macros() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("untrusted-images");
        let work = dir.join("work");
        let out_pdf = dir.join("out").join("document.pdf");
        let doc = UntrustedDoc {
            markdown: "# Report\n\n![evil $x$](/etc/passwd)\n\n<img src=\"/etc/passwd\" alt=\"secret\">\n\n<svg><rect/></svg>\n\n$$\\def\\x{1}\\x$$\n\n$\\input{/etc/passwd}$\n\n<!--raw-typst #panic()-->\n\nReal math $d_k = 64$ and:\n\n$$\\text{Attention}(Q, K, V) = \\text{softmax}\\left(\\frac{Q K^T}{\\sqrt{d_k}}\\right) V$$\n",
            title: "Report",
            seamless: false,
        };
        compile_untrusted_markdown(&doc, &work, &out_pdf, None).expect("compile hostile markdown");

        let bytes = fs::read(&out_pdf).expect("read compiled pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert!(bytes.len() > 1000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn untrusted_wrapper_embeds_only_sandboxed_image_paths() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("untrusted-sandbox");
        let work = dir.join("work");
        let img_dir = work.join("img");
        fs::create_dir_all(&img_dir).unwrap();
        fs::write(img_dir.join("i0001.png"), tiny_png()).unwrap();

        let embedded = dir.join("out").join("embedded.pdf");
        let doc = UntrustedDoc {
            markdown: "# Figures\n\n![diagram](img/i0001.png)\n\n![evil](/etc/passwd)\n\n![evil](../secret.png)\n\n<img src=\"/etc/passwd\" alt=\"raw\">\n",
            title: "Figures",
            seamless: false,
        };
        compile_untrusted_markdown(&doc, &work, &embedded, None).expect("compile sandboxed images");
        let bytes = fs::read(&embedded).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert_eq!(
            image_objects(&bytes),
            1,
            "only the sandboxed PNG may be embedded"
        );

        let placeholders = dir.join("out").join("placeholders.pdf");
        let doc = UntrustedDoc {
            markdown: "# Figures\n\n![evil](/etc/passwd)\n\n![evil](../secret.png)\n",
            title: "Figures",
            seamless: false,
        };
        compile_untrusted_markdown(&doc, &work, &placeholders, None).expect("compile placeholders");
        let plain = fs::read(&placeholders).expect("read pdf");
        assert_eq!(image_objects(&plain), 0, "host paths must not embed images");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_untrusted_markdown_without_executing_raw_typst() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("untrusted");
        let work = dir.join("work");
        let out_pdf = dir.join("out").join("document.pdf");
        let doc = UntrustedDoc {
            markdown: "# Report\n\n<!--raw-typst #panic()-->\n\nInline `#set text(red)` and $E = mc^2$.\n",
            title: "Evil #panic() \x1b[31mTitle",
            seamless: false,
        };
        compile_untrusted_markdown(&doc, &work, &out_pdf, None)
            .expect("compile untrusted markdown");

        let bytes = fs::read(&out_pdf).expect("read compiled pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert!(bytes.len() > 1000);
        let siblings: Vec<_> = fs::read_dir(out_pdf.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(siblings.len(), 1, "leftover temp files: {siblings:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_typst_source_into_cache_pdf() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("typst");
        let source = dir.join("document.typ");
        fs::write(
            &source,
            "#set page(width: 300pt, height: auto)\nHello from hoja.\n",
        )
        .unwrap();

        let pdf = compile_typst(&source).expect("compile typst");
        let bytes = fs::read(&pdf).expect("read compiled pdf");
        assert!(bytes.starts_with(b"%PDF-"), "not a pdf");
        assert!(bytes.len() > 1000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compiles_markdown_with_latex_when_typst_available() {
        if !typst_available() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("hoja-md-test-{}.md", std::process::id()));
        let md = "# Attention\n\nInline math $d_k = 64$ and display:\n\n$$\\text{Attention}(Q, K, V) = \\text{softmax}\\left(\\frac{Q K^T}{\\sqrt{d_k}}\\right) V$$\n";
        fs::write(&tmp, md).unwrap();
        let pdf = compile_markdown(&tmp).expect("compile markdown");
        assert!(pdf.is_file());
        assert!(fs::metadata(&pdf).unwrap().len() > 1000);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn compiles_tex_when_tectonic_available() {
        if !spawns("tectonic", &["--version"]) {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("hoja-tex-test-{}.tex", std::process::id()));
        let tex = r#"\documentclass{article}
\begin{document}
Hello from hoja: $E = mc^2$.
\end{document}
"#;
        fs::write(&tmp, tex).unwrap();
        let pdf = compile_tex(&tmp).expect("compile tex");
        assert!(pdf.is_file());
        assert!(fs::metadata(&pdf).unwrap().len() > 1000);
        let _ = fs::remove_file(&tmp);
    }

    fn build_synthetic_pdf(objects: &[&str]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn sliced_media_boxes(pdf: &[u8]) -> Vec<(f32, f32, f32, f32)> {
        let mut boxes = Vec::new();
        for object in scan_objects(pdf) {
            if dict_has_type(object.dict, b"/Page")
                && dict_key_pos(object.dict, b"/CropBox").is_some()
                && let Some(rect) = dict_rect(object.dict, b"/MediaBox")
            {
                boxes.push(rect);
            }
        }
        boxes
    }

    #[test]
    fn seamless_wrapper_lays_out_one_infinite_page() {
        let text = UNTRUSTED_WRAPPER;
        assert!(text.contains("height: if _seamless { auto } else { 640pt }"));
        assert!(text.contains("margin: if _seamless { (x: 28pt, top: 24pt, bottom: 32pt) }"));
        assert!(text.contains("#set raw(theme: \"silver.tmTheme\")"));
        assert!(
            !text.contains("dy: -i * slice-h"),
            "no clipped slice emulation"
        );
        assert!(
            !text.contains("measure(width: 460pt"),
            "no measure-based slicing"
        );
        assert!(text.trim_end().ends_with("#_body"));
    }

    #[test]
    fn slice_builds_incremental_tiles_for_a_tall_single_page() {
        let pdf = build_synthetic_pdf(&[
            "<</Type/Pages/Count 1/Kids[2 0 R]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 2000]/Contents 3 0 R>>",
            "<</Length 0>>\nstream\n\nendstream",
        ]);
        let sliced = slice_tall_single_page_pdf(&pdf, 640.0).expect("slice tall page");
        assert!(sliced.starts_with(b"%PDF-"));
        assert!(sliced.ends_with(b"%%EOF\n"));
        assert!(find_bytes(&sliced, b"/Prev ", 0).is_some());
        assert!(find_bytes(&sliced, b"/Count 4/Kids", 0).is_some());
        assert!(find_bytes(&sliced, b"/Size 8/", 0).is_some());

        let boxes = sliced_media_boxes(&sliced);
        assert_eq!(boxes.len(), 4);
        assert_eq!(boxes[0], (0.0, 1360.0, 460.0, 2000.0));
        assert_eq!(boxes[3], (0.0, 0.0, 460.0, 80.0));
        for pair in boxes.windows(2) {
            assert!(
                (pair[0].1 - pair[1].3).abs() < 0.01,
                "slices must tile without gaps: {:?}",
                pair
            );
        }
    }

    #[test]
    fn slice_merges_trailing_slivers_and_rejects_other_documents() {
        let sliver = build_synthetic_pdf(&[
            "<</Type/Pages/Count 1/Kids[2 0 R]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 1284]>>",
        ]);
        let sliced = slice_tall_single_page_pdf(&sliver, 640.0).expect("slice sliver");
        let boxes = sliced_media_boxes(&sliced);
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[1], (0.0, 0.0, 460.0, 644.0));
        assert_eq!(boxes[0], (0.0, 644.0, 460.0, 1284.0));

        let short = build_synthetic_pdf(&[
            "<</Type/Pages/Count 1/Kids[2 0 R]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 500]>>",
        ]);
        assert!(slice_tall_single_page_pdf(&short, 640.0).is_none());

        let multi = build_synthetic_pdf(&[
            "<</Type/Pages/Count 2/Kids[2 0 R 3 0 R]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 2000]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 2000]>>",
        ]);
        assert!(slice_tall_single_page_pdf(&multi, 640.0).is_none());

        let orphan = build_synthetic_pdf(&[
            "<</Type/Pages/Count 1/Kids[2 0 R]>>",
            "<</Type/Page/MediaBox[0 0 460 2000]>>",
        ]);
        assert!(slice_tall_single_page_pdf(&orphan, 640.0).is_none());

        for junk in [
            b"".as_slice(),
            b"%PDF-1.7\n".as_slice(),
            b"not a pdf".as_slice(),
            b"%PDF-1.7\ntrailer\n<</Size 2/Root 1 0 R>>\nstartxref\n99\n%%EOF\n".as_slice(),
        ] {
            assert!(slice_tall_single_page_pdf(junk, 640.0).is_none());
        }

        let tall = build_synthetic_pdf(&[
            "<</Type/Pages/Count 1/Kids[2 0 R]>>",
            "<</Type/Page/Parent 1 0 R/MediaBox[0 0 460 2000]>>",
        ]);
        for take in (0..tall.len()).step_by(37) {
            let _ = slice_tall_single_page_pdf(&tall[..take], 640.0);
        }
        let _ = slice_tall_single_page_pdf(&tall, f32::NAN);
        let _ = slice_tall_single_page_pdf(&tall, 1.0);
    }

    #[test]
    fn slices_tall_seamless_typst_pdf_without_losing_content() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("slice-typst");
        let body = (0..80)
            .map(|index| {
                format!(
                    "Paragraph {index} carries a sentence long enough to wrap across the text measure of the seamless wrapper."
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let source = dir.join("tall.typ");
        fs::write(
            &source,
            format!(
                "#set page(width: 460pt, height: auto, margin: (x: 28pt, top: 24pt, bottom: 32pt))\n#set text(size: 10.5pt)\n{body}\n"
            ),
        )
        .unwrap();
        let raw_path = dir.join("raw.pdf");
        let output = Command::new("typst")
            .arg("compile")
            .arg(&source)
            .arg(&raw_path)
            .output()
            .expect("run typst");
        assert!(
            output.status.success(),
            "typst failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let raw = fs::read(&raw_path).unwrap();
        let sliced = slice_tall_single_page_pdf(&raw, SEAMLESS_SLICE_HEIGHT_PT)
            .expect("tall doc must slice");
        assert!(sliced.starts_with(b"%PDF-"));
        let overhead = sliced.len() - raw.len();
        assert!(
            overhead < 8 * 1024,
            "incremental update is {overhead} bytes"
        );

        let boxes = sliced_media_boxes(&sliced);
        assert!(boxes.len() > 1, "expected several slices");
        let lowest = boxes.iter().map(|b| b.1).fold(f32::MAX, f32::min);
        let highest = boxes.iter().map(|b| b.3).fold(f32::MIN, f32::max);
        assert!(lowest <= 0.5, "slices must reach the page bottom");
        assert!(
            boxes
                .iter()
                .all(|b| (b.3 - b.1) <= SEAMLESS_SLICE_HEIGHT_PT + 0.5),
            "no slice may exceed the tile height"
        );

        let sliced_path = dir.join("sliced.pdf");
        fs::write(&sliced_path, &sliced).unwrap();
        if crate::setup::find_pdfium_lib().is_some() {
            let (_guard, engine) = crate::doc::shared_test_engine();
            let doc = engine
                .open(&sliced_path, None)
                .expect("pdfium opens slices");
            let dims = crate::doc::page_dimensions_pt(&doc);
            assert_eq!(dims.len(), boxes.len());
            for (width, height) in &dims {
                assert!((*width - 460.0).abs() < 1.0, "slice width {width}");
                assert!(
                    *height <= SEAMLESS_SLICE_HEIGHT_PT + 0.5,
                    "slice height {height}"
                );
            }
            let covered: f32 = dims.iter().map(|(_, height)| height).sum();
            assert!(
                (covered - highest).abs() < 1.0,
                "slices must cover the whole page: {covered} vs {highest}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_diagram_support_injects_imports_only_when_needed() {
        let none = with_diagram_support(
            UNTRUSTED_WRAPPER,
            crate::diagram::MarkdownDiagrams::default(),
            true,
        );
        assert_eq!(none, UNTRUSTED_WRAPPER);

        let both = with_diagram_support(
            UNTRUSTED_WRAPPER,
            crate::diagram::MarkdownDiagrams {
                has_mermaid: true,
                has_dot: true,
            },
            true,
        );
        assert!(both.contains("@preview/merman:0.6.0"));
        assert!(both.contains("@preview/diagraph:0.3.8"));
        assert!(both.contains("math-mode: \"text\""));
        assert!(both.contains("it.text.len() <= 65536"));
        assert!(both.contains("raw-typst: false"));
    }

    #[test]
    fn compiles_standalone_mermaid_and_dot_when_typst_available() {
        if !typst_available() {
            return;
        }
        let dir = temp_work_dir("diagrams");
        let mmd = dir.join("seq.mmd");
        fs::write(
            &mmd,
            "sequenceDiagram\n  participant Agent\n  participant Daemon\n  Agent->>Daemon: start '#done'\n  Daemon-->>Agent: ready\n",
        )
        .unwrap();
        let mmd_pdf = compile_mermaid(&mmd).expect("compile mermaid");
        let mmd_bytes = fs::read(&mmd_pdf).unwrap();
        assert!(mmd_bytes.starts_with(b"%PDF-"));

        // Second call hits the content-fresh cache.
        let mmd_pdf_cached = compile_mermaid(&mmd).expect("cached mermaid");
        assert_eq!(mmd_pdf, mmd_pdf_cached);

        let dot = dir.join("graph.dot");
        fs::write(&dot, "digraph G { rankdir=LR; A -> B; }\n").unwrap();
        let dot_pdf = compile_dot(&dot).expect("compile dot");
        assert!(fs::read(&dot_pdf).unwrap().starts_with(b"%PDF-"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dot_pdf).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Regression test (P2): editing a valid DOT file to invalid syntax must fail
        // on EVERY subsequent compile instead of returning a stale cached PDF.
        fs::write(&dot, "digraph G { broken {{{\n").unwrap();
        assert!(compile_dot(&dot).is_err(), "first invalid rebuild must fail");
        assert!(
            compile_dot(&dot).is_err(),
            "second invalid rebuild must also fail and never return stale cache"
        );

        // Markdown with both Mermaid and Graphviz compiles cleanly.
        let md = dir.join("rfc.md");
        fs::write(
            &md,
            "# RFC\n\n```mermaid\nsequenceDiagram\n  A->>B: selector '#done'\n```\n\n```dot\ndigraph { x -> y }\n```\n",
        )
        .unwrap();
        let md_pdf = compile_markdown(&md).expect("compile markdown with diagrams");
        assert!(fs::read(&md_pdf).unwrap().starts_with(b"%PDF-"));

        // Broken DOT snippet inside Markdown degrades gracefully instead of failing the document.
        let broken_md = dir.join("broken-dot.md");
        fs::write(
            &broken_md,
            "# RFC\n\n```dot\nnot valid graphviz {{{{\n```\n",
        )
        .unwrap();
        let fallback_pdf =
            compile_markdown(&broken_md).expect("markdown with broken dot falls back cleanly");
        assert!(fs::read(&fallback_pdf).unwrap().starts_with(b"%PDF-"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_tool_preserves_explicit_paths_and_locates_binaries() {
        assert_eq!(resolve_tool("nonexistent-hoja-tool-xyz"), PathBuf::from("nonexistent-hoja-tool-xyz"));
        assert!(find_tool("nonexistent-hoja-tool-xyz").is_none());
        if Path::new("/opt/homebrew/bin/typst").is_file() {
            assert!(find_tool("typst").is_some());
        }
    }
}
