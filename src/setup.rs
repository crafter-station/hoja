use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tar::Archive;

struct PdfiumAsset {
    url: &'static str,
    sha256: &'static str,
    lib_name: &'static str,
}

fn current_asset() -> Result<PdfiumAsset> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => Ok(PdfiumAsset {
            url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-mac-arm64.tgz",
            sha256: "44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46",
            lib_name: "libpdfium.dylib",
        }),
        ("macos", "x86_64") => Ok(PdfiumAsset {
            url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-mac-x64.tgz",
            sha256: "b29bbfe37efcad5b443fa3556c0485ec96fc1992d5b19d84df49d48fbed1d0d2",
            lib_name: "libpdfium.dylib",
        }),
        ("linux", "x86_64") => Ok(PdfiumAsset {
            url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-linux-x64.tgz",
            sha256: "b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b",
            lib_name: "libpdfium.so",
        }),
        ("linux", "aarch64") => Ok(PdfiumAsset {
            url: "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-linux-arm64.tgz",
            sha256: "18bb6d568257b28d14f6c3b8bfb48caf73d4615b319ca4d43b424c2a03431d9f",
            lib_name: "libpdfium.so",
        }),
        (os, arch) => bail!("unsupported platform: {os}/{arch}"),
    }
}

pub fn cache_lib_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().context("could not determine cache directory")?;
    Ok(base.join("hoja").join("lib"))
}

pub fn find_pdfium_lib() -> Option<PathBuf> {
    let lib_name = current_asset().ok()?.lib_name;

    if let Ok(explicit) = env::var("HOJA_PDFIUM_PATH") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
        let joined = p.join(lib_name);
        if joined.is_file() {
            return Some(joined);
        }
    }

    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for candidate in [dir.join(lib_name), dir.join("..").join("lib").join(lib_name)] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Ok(dir) = cache_lib_dir() {
        let p = dir.join(lib_name);
        if p.is_file() {
            return Some(p);
        }
    }

    for sys in ["/opt/homebrew/lib", "/usr/local/lib", "/usr/lib"] {
        let p = Path::new(sys).join(lib_name);
        if p.is_file() {
            return Some(p);
        }
    }

    None
}

pub fn run_setup(force: bool) -> Result<PathBuf> {
    let asset = current_asset()?;
    let lib_dir = cache_lib_dir()?;
    fs::create_dir_all(&lib_dir)?;
    let target = lib_dir.join(asset.lib_name);

    if target.is_file() && !force {
        println!("pdfium already installed at {}", target.display());
        return Ok(target);
    }

    println!("downloading {} ...", asset.url);
    let mut response = ureq::get(asset.url)
        .call()
        .with_context(|| format!("failed to download {}", asset.url))?;

    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .read_to_end(&mut bytes)
        .context("failed to read pdfium archive")?;

    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual = format!("{:x}", hasher.finalize());
    if actual != asset.sha256 {
        bail!(
            "sha256 mismatch for pdfium archive: expected {}, got {}",
            asset.sha256,
            actual
        );
    }

    let decoder = GzDecoder::new(io::Cursor::new(bytes));
    let mut archive = Archive::new(decoder);
    let mut extracted = false;

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if path.file_name().and_then(|n| n.to_str()) == Some(asset.lib_name) {
            let tmp = lib_dir.join(format!("{}.tmp", asset.lib_name));
            let mut out = File::create(&tmp)?;
            io::copy(&mut entry, &mut out)?;
            fs::rename(&tmp, &target)?;
            extracted = true;
            break;
        }
    }

    if !extracted {
        bail!("{} not found inside downloaded archive", asset.lib_name);
    }

    println!("installed {} (sha256 verified)", target.display());
    Ok(target)
}
