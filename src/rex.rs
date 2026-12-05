use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

const PLUGIN_LUA: &str = include_str!("../lua/hoja/init.lua");
const MARKER_START: &str = "-- >>> hoja rex plugin >>>";
const MARKER_END: &str = "-- <<< hoja rex plugin <<<";

fn rex_config_file() -> Result<PathBuf> {
    let home = dirs::home_dir().context("could not determine home directory")?;
    Ok(home.join(".config").join("rex").join("init.lua"))
}

fn plugin_install_file() -> Result<PathBuf> {
    let data = dirs::data_local_dir().context("could not determine local data directory")?;
    Ok(data.join("hoja").join("rex").join("init.lua"))
}

fn upsert_managed_block(existing: &str, block: &str) -> String {
    let cleaned = remove_managed_block(existing);
    if cleaned.trim().is_empty() {
        format!("{block}\n")
    } else {
        format!("{}\n\n{block}\n", cleaned.trim_end())
    }
}

fn remove_managed_block(existing: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in existing.lines() {
        if line.trim() == MARKER_START {
            skipping = true;
            continue;
        }
        if line.trim() == MARKER_END {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push(line);
        }
    }
    let joined = out.join("\n");
    if joined.trim().is_empty() {
        String::new()
    } else {
        format!("{}\n", joined.trim_end())
    }
}

fn render_loader_block(plugin_path: &Path, bin_path: &Path) -> String {
    let p = plugin_path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let b = bin_path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "{MARKER_START}\ndofile(\"{p}\").setup({{ bin = {{ \"{b}\" }} }})\n{MARKER_END}"
    )
}

fn find_rex_cli() -> Option<PathBuf> {
    if let Ok(out) = Command::new("which").arg("rex").output()
        && out.status.success()
    {
        let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(data_dir) = dirs::data_local_dir() {
        let bundled = data_dir
            .join("com.superlogical.rex")
            .join("RexServer")
            .join("Versions")
            .join("Current")
            .join("Rex Server.app")
            .join("Contents")
            .join("MacOS")
            .join("rex");
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    for candidate in [
        "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex",
        "/Applications/Rex Beta.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn check_and_reload_rex(config_path: &Path) -> Result<bool> {
    let Some(rex_bin) = find_rex_cli() else {
        return Ok(false);
    };
    let check = Command::new(&rex_bin)
        .args(["config", "check"])
        .arg(config_path)
        .output()
        .context("failed to run rex config check")?;
    if !check.status.success() {
        let stderr = String::from_utf8_lossy(&check.stderr);
        bail!("rex config check failed: {}", stderr.trim());
    }
    let reload = Command::new(&rex_bin)
        .args(["config", "reload"])
        .output()
        .context("failed to run rex config reload")?;
    Ok(reload.status.success())
}

pub fn install_rex_plugin() -> Result<()> {
    let plugin_path = plugin_install_file()?;
    if let Some(parent) = plugin_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&plugin_path, PLUGIN_LUA)?;

    let bin_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hoja"));
    let rex_init = rex_config_file()?;
    if let Some(parent) = rex_init.parent() {
        fs::create_dir_all(parent)?;
    }

    let existing = fs::read_to_string(&rex_init).unwrap_or_default();
    let block = render_loader_block(&plugin_path, &bin_path);
    let updated = upsert_managed_block(&existing, &block);
    fs::write(&rex_init, &updated)?;

    match check_and_reload_rex(&rex_init) {
        Ok(true) => {
            println!("installed Rex plugin at {}", plugin_path.display());
            println!("registered and reloaded in {}", rex_init.display());
            println!("press Cmd+Shift+P in Rex and search 'Hoja'.");
        }
        Ok(false) => {
            println!("installed Rex plugin at {}", plugin_path.display());
            println!("registered in {}", rex_init.display());
            println!("reload Rex config or restart Rex, then press Cmd+Shift+P and search 'Hoja'.");
        }
        Err(err) => {
            let _ = fs::write(&rex_init, existing);
            return Err(err);
        }
    }
    Ok(())
}

pub fn uninstall_rex_plugin() -> Result<()> {
    let rex_init = rex_config_file()?;
    if rex_init.is_file() {
        let existing = fs::read_to_string(&rex_init)?;
        let updated = remove_managed_block(&existing);
        fs::write(&rex_init, updated)?;
        let _ = check_and_reload_rex(&rex_init);
        println!("removed hoja loader from {}", rex_init.display());
    }

    let plugin_path = plugin_install_file()?;
    if plugin_path.is_file() {
        fs::remove_file(&plugin_path)?;
        println!("removed {}", plugin_path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_block_upsert_is_idempotent_and_removable() {
        let block = render_loader_block(Path::new("/a/init.lua"), Path::new("/b/hoja"));
        let initial = "local x = 1\n";
        let once = upsert_managed_block(initial, &block);
        let twice = upsert_managed_block(&once, &block);
        assert_eq!(once, twice);
        assert!(once.contains("local x = 1"));
        assert!(once.contains("dofile(\"/a/init.lua\").setup({ bin = { \"/b/hoja\" } })"));

        let removed = remove_managed_block(&twice);
        assert_eq!(removed, "local x = 1\n");
    }
}
