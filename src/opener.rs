use std::process::{Command, Stdio};

use anyhow::{Result, bail};

use crate::doc::{LinkTarget, classify_uri};

pub fn open_external_url(url: &str) -> Result<()> {
    if !matches!(classify_uri(url), LinkTarget::Web(_)) {
        bail!("refusing to open non-web link");
    }

    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(url);
        command
    } else if cfg!(target_os = "linux") {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    } else {
        bail!("opening URLs is unsupported on this OS; URL copied");
    };

    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;

    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });

    Ok(())
}
