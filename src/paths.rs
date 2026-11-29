use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};

pub const DATA_DIR_ENV: &str = "HOJA_DATA_DIR";

const MAX_DATA_ROOT_BYTES: usize = 1024;
const MAX_TMP_ATTEMPTS: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataRoot {
    Default,
    Custom(PathBuf),
}

pub fn resolve_data_root(raw: Option<&OsStr>) -> Result<DataRoot> {
    let Some(raw) = raw else {
        return Ok(DataRoot::Default);
    };
    let bytes = raw.as_encoded_bytes();
    if bytes.is_empty() || bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(DataRoot::Default);
    }
    if bytes.len() > MAX_DATA_ROOT_BYTES {
        bail!(
            "{DATA_DIR_ENV} is {} bytes; maximum is {MAX_DATA_ROOT_BYTES}",
            bytes.len()
        );
    }
    if bytes.contains(&0) {
        bail!("{DATA_DIR_ENV} contains a NUL byte");
    }
    let path = PathBuf::from(raw);
    if bytes[0] == b'~' {
        bail!("{DATA_DIR_ENV} must not start with '~'; use an absolute path");
    }
    if !path.is_absolute() {
        bail!(
            "{DATA_DIR_ENV} must be an absolute path: {}",
            path.display()
        );
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        bail!("{DATA_DIR_ENV} must not contain '..': {}", path.display());
    }
    Ok(DataRoot::Custom(path))
}

pub fn data_root() -> Result<DataRoot> {
    resolve_data_root(std::env::var_os(DATA_DIR_ENV).as_deref())
}

pub fn ensure_private_dir(path: &Path) -> Result<()> {
    check_existing_path(path)?;
    check_private_ancestors(path)?;
    create_private_dir(path)?;
    verify_private_dir(path)
}

fn check_existing_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                bail!("directory must not be a symlink: {}", path.display());
            }
            if !file_type.is_dir() {
                bail!("data dir is not a directory: {}", path.display());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("could not inspect {}", path.display()));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn check_private_ancestors(path: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    for ancestor in path.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        let Ok(meta) = fs::metadata(ancestor) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let mode = meta.mode();
        if mode & 0o002 != 0 && mode & 0o1000 == 0 {
            bail!(
                "parent directory is world-writable without sticky bit: {}",
                ancestor.display()
            );
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private_ancestors(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn verify_private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let dir = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .with_context(|| format!("could not open data dir {}", path.display()))?;
    let meta = dir
        .metadata()
        .with_context(|| format!("could not inspect data dir {}", path.display()))?;
    if !meta.is_dir() {
        bail!("data dir is not a directory: {}", path.display());
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        bail!(
            "data dir {} is not owned by the current user",
            path.display()
        );
    }
    if meta.mode() & 0o022 != 0 {
        bail!(
            "data dir {} is group or world writable; run chmod 700",
            path.display()
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_private_dir(path: &Path) -> Result<()> {
    let meta = fs::metadata(path)
        .with_context(|| format!("could not inspect data dir {}", path.display()))?;
    if !meta.is_dir() {
        bail!("data dir is not a directory: {}", path.display());
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder
            .create(path)
            .with_context(|| format!("could not create data dir {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
            .with_context(|| format!("could not create data dir {}", path.display()))?;
    }
    Ok(())
}

pub fn annotations_root() -> Result<PathBuf> {
    match data_root()? {
        DataRoot::Custom(root) => {
            ensure_private_dir(&root)?;
            let dir = root.join("annotations");
            ensure_private_dir(&dir)?;
            Ok(dir)
        }
        DataRoot::Default => {
            let base = dirs::data_local_dir()
                .or_else(dirs::cache_dir)
                .context("could not determine local data directory")?;
            Ok(base.join("hoja").join("annotations"))
        }
    }
}

pub fn state_root() -> Result<PathBuf> {
    match data_root()? {
        DataRoot::Custom(root) => {
            ensure_private_dir(&root)?;
            let dir = root.join("state");
            ensure_private_dir(&dir)?;
            Ok(dir)
        }
        DataRoot::Default => {
            let base = dirs::cache_dir().context("could not determine cache directory")?;
            Ok(base.join("hoja").join("state"))
        }
    }
}

pub fn stacks_root() -> Result<PathBuf> {
    match data_root()? {
        DataRoot::Custom(root) => {
            ensure_private_dir(&root)?;
            let dir = root.join("stacks");
            ensure_private_dir(&dir)?;
            Ok(dir)
        }
        DataRoot::Default => {
            let base = dirs::cache_dir().context("could not determine cache directory")?;
            Ok(base.join("hoja").join("stacks"))
        }
    }
}

pub fn describe_data_root() -> String {
    match data_root() {
        Ok(DataRoot::Default) => "default".to_string(),
        Ok(DataRoot::Custom(root)) => format!("custom ({})", root.display()),
        Err(err) => format!("invalid ({err:#})"),
    }
}

pub fn write_private_file(dest: &Path, bytes: &[u8], overwrite: bool) -> Result<PathBuf> {
    check_destination(dest, overwrite)?;

    let parent = match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)
        .with_context(|| format!("could not create {}", parent.display()))?;

    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .context("destination path has no file name")?;
    let pid = std::process::id();
    for attempt in 0..MAX_TMP_ATTEMPTS {
        let tmp = dest.with_file_name(format!("{name}.tmp.{pid}.{attempt}"));
        let mut file = match open_private_file(&tmp) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("could not create temporary file {}", tmp.display()));
            }
        };
        let prepared = file
            .write_all(bytes)
            .and_then(|()| set_private_mode(&file))
            .and_then(|()| file.sync_all())
            .with_context(|| format!("could not write {}", tmp.display()));
        drop(file);
        if let Err(err) = prepared {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        let placed = if overwrite {
            fs::rename(&tmp, dest).with_context(|| format!("could not replace {}", dest.display()))
        } else {
            fs::hard_link(&tmp, dest).with_context(|| {
                format!(
                    "refusing to overwrite existing file {} (use --force)",
                    dest.display()
                )
            })
        };
        let _ = fs::remove_file(&tmp);
        placed?;
        return Ok(fs::canonicalize(dest).unwrap_or_else(|_| dest.to_path_buf()));
    }
    bail!(
        "could not write {} after {MAX_TMP_ATTEMPTS} attempts",
        dest.display()
    )
}

fn check_destination(dest: &Path, overwrite: bool) -> Result<()> {
    match fs::symlink_metadata(dest) {
        Ok(meta) => {
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                bail!("refusing to write through symlink: {}", dest.display());
            }
            if file_type.is_dir() {
                bail!("refusing to overwrite directory: {}", dest.display());
            }
            if !overwrite {
                bail!(
                    "refusing to overwrite existing file {} (use --force)",
                    dest.display()
                );
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("could not inspect {}", dest.display()));
        }
    }
    Ok(())
}

fn open_private_file(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

#[cfg(unix)]
fn set_private_mode(file: &fs::File) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    if unsafe { libc::fchmod(file.as_raw_fd(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_private_mode(_file: &fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hoja-paths-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn resolve_data_root_defaults() {
        assert_eq!(resolve_data_root(None).expect("none"), DataRoot::Default);
        assert_eq!(
            resolve_data_root(Some(OsStr::new(""))).expect("empty"),
            DataRoot::Default
        );
        assert_eq!(
            resolve_data_root(Some(OsStr::new("   \t"))).expect("blank"),
            DataRoot::Default
        );
    }

    #[test]
    fn resolve_data_root_rejects_bad_paths() {
        assert!(resolve_data_root(Some(OsStr::new("rel"))).is_err());
        assert!(resolve_data_root(Some(OsStr::new("~/x"))).is_err());
        assert!(resolve_data_root(Some(OsStr::new("/a/../b"))).is_err());
        assert!(resolve_data_root(Some(OsStr::new("/a\0b"))).is_err());

        let long = OsString::from(format!("/{}", "a".repeat(2000)));
        assert!(resolve_data_root(Some(long.as_os_str())).is_err());
    }

    #[test]
    fn resolve_data_root_accepts_absolute_path() {
        assert_eq!(
            resolve_data_root(Some(OsStr::new("/tmp/hoja-data"))).expect("absolute"),
            DataRoot::Custom(PathBuf::from("/tmp/hoja-data"))
        );
    }

    #[test]
    fn ensure_private_dir_creates_and_accepts_private_dir() {
        let tmp = temp_dir("ensure");
        let dir = tmp.join("nested").join("private");
        ensure_private_dir(&dir).expect("create private dir");
        assert!(dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ensure_private_dir_rejects_world_writable_and_files() {
        let tmp = temp_dir("rejects");
        let open = tmp.join("open");
        fs::create_dir_all(&open).expect("mkdir");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).expect("chmod");
        }
        let err = ensure_private_dir(&open).expect_err("world writable rejected");
        assert!(format!("{err:#}").contains("writable"), "{err:#}");

        let file = tmp.join("file");
        fs::write(&file, b"x").expect("file");
        assert!(ensure_private_dir(&file).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_rejects_symlinked_dir() {
        let tmp = temp_dir("dir-symlink");
        let real = tmp.join("real");
        fs::create_dir_all(&real).expect("mkdir");
        let link = tmp.join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");

        let err = ensure_private_dir(&link).expect_err("symlinked dir rejected");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_rejects_world_writable_parent_without_sticky() {
        let tmp = temp_dir("open-parent");
        let open = tmp.join("open");
        fs::create_dir_all(&open).expect("mkdir");
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).expect("chmod");
        }
        let err = ensure_private_dir(&open.join("child")).expect_err("open parent rejected");
        assert!(format!("{err:#}").contains("sticky"), "{err:#}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_allows_sticky_parent() {
        let tmp = temp_dir("sticky-parent");
        let shared = tmp.join("shared");
        fs::create_dir_all(&shared).expect("mkdir");
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).expect("chmod");
        }
        ensure_private_dir(&shared.join("child")).expect("sticky parent allowed");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_private_file_refuses_overwrite_without_force() {
        let tmp = temp_dir("no-overwrite");
        let dest = tmp.join("note.md");
        write_private_file(&dest, b"first", false).expect("first write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let err = write_private_file(&dest, b"second", false).expect_err("no overwrite");
        assert!(format!("{err:#}").contains("use --force"), "{err:#}");
        assert_eq!(fs::read(&dest).expect("read"), b"first");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn write_private_file_refuses_symlink_even_with_overwrite() {
        let tmp = temp_dir("symlink");
        let target = tmp.join("target");
        fs::write(&target, b"target").expect("target");
        let link = tmp.join("link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let err = write_private_file(&link, b"evil", true).expect_err("symlink rejected");
        assert!(format!("{err:#}").contains("symlink"), "{err:#}");
        assert_eq!(fs::read(&target).expect("read target"), b"target");

        let loose = tmp.join("loose");
        fs::remove_file(&link).expect("unlink");
        std::os::unix::fs::symlink(&loose, &link).expect("dangling symlink");
        assert!(write_private_file(&link, b"evil", false).is_err());
        assert!(!loose.exists());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_private_file_overwrites_regular_file_with_mode_0600() {
        let tmp = temp_dir("overwrite");
        let dest = tmp.join("nested").join("out.md");
        let first = write_private_file(&dest, b"one", false).expect("first");
        assert_eq!(first, fs::canonicalize(&dest).expect("canonical"));
        write_private_file(&dest, b"two", true).expect("overwrite");
        assert_eq!(fs::read(&dest).expect("read"), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let leftovers: Vec<_> = fs::read_dir(dest.parent().expect("parent"))
            .expect("read dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_private_file_refuses_directory_destination() {
        let tmp = temp_dir("dir-dest");
        let dir = tmp.join("dir");
        fs::create_dir_all(&dir).expect("mkdir");
        let err = write_private_file(&dir, b"x", true).expect_err("directory rejected");
        assert!(format!("{err:#}").contains("directory"), "{err:#}");
        let _ = fs::remove_dir_all(&tmp);
    }
}
