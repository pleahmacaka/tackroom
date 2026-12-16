use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::{env, fs};

use bzip2::read::BzDecoder;
use flate2::read::GzDecoder;
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};

use crate::{Harness, InstallError};

const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

pub(crate) struct Release {
    pub version: String,
    pub archive: String,
    pub cmd: String,
    pub checksum: Option<Checksum>,
}

pub(crate) enum Checksum {
    Sha256(String),
    Sha512(String),
}

enum Format {
    Zip,
    TarGz,
    TarBz2,
}

pub(crate) enum Adapter {
    Npm(String),
    Binary(Release),
}

pub(crate) fn registry_release(harness: &Harness, agent_id: &str) -> Result<Release, InstallError> {
    binary_release(harness, &registry_agent(harness, agent_id)?)
}

pub(crate) fn registry_adapter(harness: &Harness, agent_id: &str) -> Result<Adapter, InstallError> {
    let agent = registry_agent(harness, agent_id)?;

    match text(&agent["distribution"]["npx"]["package"]) {
        Some(package) => Ok(Adapter::Npm(package)),
        None => binary_release(harness, &agent).map(Adapter::Binary),
    }
}

fn registry_platform() -> String {
    let os = if OS == "macos" { "darwin" } else { OS };

    format!("{os}-{ARCH}")
}

fn no_build(harness: &Harness) -> InstallError {
    InstallError::NoBuild {
        harness: harness.id,
        platform: registry_platform(),
    }
}

fn registry_agent(harness: &Harness, agent_id: &str) -> Result<Value, InstallError> {
    let source = env::var("TACKROOM_ACP_REGISTRY").unwrap_or_else(|_| REGISTRY_URL.to_owned());
    let mut registry = fetch_json(&source)?;
    let agents = registry["agents"]
        .as_array_mut()
        .ok_or_else(|| no_build(harness))?;
    let index = agents
        .iter()
        .position(|agent| agent["id"] == agent_id)
        .ok_or_else(|| no_build(harness))?;

    Ok(agents.swap_remove(index))
}

fn binary_release(harness: &Harness, agent: &Value) -> Result<Release, InstallError> {
    let no_build = || no_build(harness);
    let build = &agent["distribution"]["binary"][registry_platform()];

    Ok(Release {
        version: text(&agent["version"]).unwrap_or_default(),
        archive: text(&build["archive"]).ok_or_else(no_build)?,
        cmd: text(&build["cmd"]).ok_or_else(no_build)?,
        checksum: text(&build["sha256"]).map(Checksum::Sha256),
    })
}

pub(crate) fn manifest_release(
    harness: &Harness,
    base: &str,
    member: &str,
) -> Result<Release, InstallError> {
    let os = if OS == "macos" { "darwin" } else { OS };
    let arch = if ARCH == "aarch64" { "arm64" } else { "amd64" };
    let musl = if cfg!(target_env = "musl") {
        "_musl"
    } else {
        ""
    };
    let platform = format!("{os}_{arch}{musl}");

    let base = env::var("TACKROOM_MANIFEST_BASE").unwrap_or_else(|_| base.to_owned());
    let manifest = fetch_json(&format!("{base}/manifests/{platform}.json"))?;
    let archive = text(&manifest["url"]).ok_or(InstallError::NoBuild {
        harness: harness.id,
        platform,
    })?;

    let cmd = match Format::of(&archive) {
        Some(_) => member.to_owned(),
        None => format!("{}{EXE_SUFFIX}", harness.bins[0]),
    };

    Ok(Release {
        version: text(&manifest["version"]).unwrap_or_default(),
        archive,
        cmd,
        checksum: text(&manifest["sha512"]).map(Checksum::Sha512),
    })
}

pub(crate) fn unpack(release: &Release, dir: &Path) -> Result<PathBuf, InstallError> {
    let bytes = fetch(&release.archive)?;
    let verified = match &release.checksum {
        Some(Checksum::Sha256(expected)) => {
            hex(&Sha256::digest(&bytes)).eq_ignore_ascii_case(expected)
        }
        Some(Checksum::Sha512(expected)) => {
            hex(&Sha512::digest(&bytes)).eq_ignore_ascii_case(expected)
        }
        None => true,
    };

    if !verified {
        return Err(InstallError::ChecksumMismatch);
    }

    let bin = dir.join(release.cmd.trim_start_matches("./"));

    match Format::of(&release.archive) {
        Some(Format::Zip) => zip::ZipArchive::new(Cursor::new(&bytes))
            .and_then(|mut zip| zip.extract(dir))
            .map_err(io::Error::other)?,
        Some(Format::TarGz) => tar::Archive::new(GzDecoder::new(&bytes[..])).unpack(dir)?,
        Some(Format::TarBz2) => tar::Archive::new(BzDecoder::new(&bytes[..])).unpack(dir)?,
        None => {
            fs::write(&bin, &bytes)?;
            make_executable(&bin)?;
        }
    }

    if !bin.exists() {
        return Err(InstallError::BinMissing(bin));
    }

    Ok(bin)
}

impl Format {
    fn of(url: &str) -> Option<Format> {
        let path = url
            .split('?')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();

        if path.ends_with(".zip") {
            Some(Format::Zip)
        } else if path.ends_with(".tar.gz") || path.ends_with(".tgz") {
            Some(Format::TarGz)
        } else if path.ends_with(".tar.bz2") {
            Some(Format::TarBz2)
        } else {
            None
        }
    }
}

fn fetch(source: &str) -> Result<Vec<u8>, InstallError> {
    if !source.starts_with("http://") && !source.starts_with("https://") {
        return Ok(fs::read(source)?);
    }

    let mut bytes = Vec::new();
    io::copy(
        &mut ureq::get(source).call()?.body_mut().as_reader(),
        &mut bytes,
    )?;

    Ok(bytes)
}

fn fetch_json(source: &str) -> Result<Value, InstallError> {
    Ok(serde_json::from_slice(&fetch(source)?).map_err(io::Error::other)?)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}
