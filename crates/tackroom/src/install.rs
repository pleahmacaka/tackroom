use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;
use std::{env, fs, io};

use crate::binary::{self, Adapter, Release};
use crate::scan::read_versions;
use crate::{Acp, Detected, Harness, Install, Scope, Source};

const ADAPTER_DIR: &str = "acp";

const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

const XDG_DIRS: [(&str, &str); 4] = [
    ("XDG_DATA_HOME", "data"),
    ("XDG_CONFIG_HOME", "config"),
    ("XDG_STATE_HOME", "state"),
    ("XDG_CACHE_HOME", "cache"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    Npm(&'static str),
    Uv(&'static str),
    Registry(&'static str),
    Manifest {
        base: &'static str,
        member: &'static str,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("no {harness} build for {platform}")]
    NoBuild {
        harness: &'static str,
        platform: String,
    },
    #[error("only the latest {harness} release, {latest}, can be installed")]
    VersionUnavailable {
        harness: &'static str,
        latest: String,
    },
    #[error("{0} is not on PATH")]
    ToolMissing(&'static str),
    #[error("{tool} failed with {status}")]
    Failed {
        tool: &'static str,
        status: ExitStatus,
    },
    #[error("download failed: {0}")]
    Download(#[from] ureq::Error),
    #[error("downloaded file does not match its checksum")]
    ChecksumMismatch,
    #[error("installed binary not found at {}", .0.display())]
    BinMissing(PathBuf),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub fn install(
    harness: &'static Harness,
    scope: Scope,
    version: Option<&str>,
) -> Result<Install, InstallError> {
    let env = match &scope {
        Scope::Portable(prefix) => isolation(harness, prefix)?,
        Scope::Global => BTreeMap::new(),
    };

    let bin = match harness.package {
        Package::Npm(package) => {
            let spec = versioned(package, "@", version);
            run(
                npm(&scope)?.envs(&env).args(["install", "--global", &spec]),
                "npm",
            )?;

            find_bin(harness, &npm_bin_dir(&scope)?)?
        }
        Package::Uv(package) => {
            let spec = versioned(package, "==", version);
            run(
                uv(&scope)?
                    .envs(&env)
                    .args(["tool", "install", "--force", &spec]),
                "uv",
            )?;

            find_bin(harness, &uv_bin_dir(&scope)?)?
        }
        Package::Registry(agent) => place(
            binary::registry_release(harness, agent)?,
            harness,
            &scope,
            version,
        )?,
        Package::Manifest { base, member } => place(
            binary::manifest_release(harness, base, member)?,
            harness,
            &scope,
            version,
        )?,
    };

    let mut install = match &scope {
        Scope::Portable(prefix) => {
            install_adapter(harness, prefix, &env)?;

            Install {
                scope: scope.clone(),
                env,
                ..Install::new(harness, bin)
            }
        }
        Scope::Global => Install::new(harness, bin),
    };

    read_versions([&mut install], VERSION_TIMEOUT);

    Ok(install)
}

pub fn open(harness: &'static Harness, prefix: &Path) -> Result<Detected, InstallError> {
    let mut install = locate(harness, prefix)?;
    read_versions([&mut install], VERSION_TIMEOUT);

    Ok(install.probe(Source::Tackroom))
}

pub(crate) fn locate(harness: &'static Harness, prefix: &Path) -> Result<Install, InstallError> {
    let scope = Scope::Portable(prefix.to_path_buf());
    let bin = match harness.package {
        Package::Npm(_) => find_bin(harness, &npm_bin_dir(&scope)?)?,
        Package::Uv(_) => find_bin(harness, &uv_bin_dir(&scope)?)?,
        Package::Registry(_) | Package::Manifest { .. } => {
            let dir = package_dir(&scope, harness.id)?;

            find_nested_bin(harness, &dir, 3).ok_or(InstallError::BinMissing(dir))?
        }
    };

    Ok(Install {
        scope,
        env: isolation(harness, prefix)?,
        ..Install::new(harness, bin)
    })
}

pub(crate) fn adapter_bin(prefix: &Path, bin: &str) -> Option<PathBuf> {
    let dir = prefix.join(ADAPTER_DIR);
    let dirs = env::join_paths([dir.join("bin"), dir.clone()]).ok()?;

    which::which_in(bin, Some(dirs), &dir).ok()
}

pub fn uninstall(install: &Install, purge_state: bool) -> Result<(), InstallError> {
    let scope = &install.scope;

    match install.harness.package {
        Package::Npm(package) => run(npm(scope)?.args(["uninstall", "--global", package]), "npm")?,
        Package::Uv(package) => run(uv(scope)?.args(["tool", "uninstall", package]), "uv")?,
        Package::Registry(_) | Package::Manifest { .. } => {
            remove_dir(&package_dir(scope, install.harness.id)?)?
        }
    }

    if let Scope::Portable(prefix) = scope {
        remove_dir(&prefix.join(ADAPTER_DIR))?;
    }

    if purge_state {
        let state = match scope {
            Scope::Portable(prefix) => Some(prefix.join("home")),
            Scope::Global => install.state_dir(),
        };

        if let Some(dir) = state {
            remove_dir(&dir)?;
        }
    }

    Ok(())
}

pub(crate) fn global_package_bin(harness: &Harness) -> Option<PathBuf> {
    match harness.package {
        Package::Registry(_) | Package::Manifest { .. } => {
            find_nested_bin(harness, &package_dir(&Scope::Global, harness.id).ok()?, 3)
        }
        Package::Npm(_) | Package::Uv(_) => None,
    }
}

fn isolation(harness: &Harness, prefix: &Path) -> io::Result<BTreeMap<String, String>> {
    let home = prefix.join("home");
    let mut env = BTreeMap::new();

    if let Some(var) = harness.state_var.or(harness.home_var) {
        env.insert(var.to_owned(), real_dir(&home)?);
    } else if harness.xdg_state {
        for (var, sub) in XDG_DIRS {
            env.insert(var.to_owned(), real_dir(&home.join(sub))?);
        }
    }

    Ok(env)
}

fn install_adapter(
    harness: &Harness,
    prefix: &Path,
    env: &BTreeMap<String, String>,
) -> Result<(), InstallError> {
    let Acp::Adapter { registry, .. } = harness.acp else {
        return Ok(());
    };
    let dir = prefix.join(ADAPTER_DIR);

    match binary::registry_adapter(harness, registry)? {
        Adapter::Npm(spec) => run(
            npm(&Scope::Portable(dir))?
                .envs(env)
                .args(["install", "--global", &spec]),
            "npm",
        ),
        Adapter::Binary(release) => {
            remove_dir(&dir)?;
            fs::create_dir_all(&dir)?;

            binary::unpack(&release, &dir).map(drop)
        }
    }
}

// long form: libuv file watchers in node harnesses assert on 8.3 short names such as PLEAHM~1
fn real_dir(dir: &Path) -> io::Result<String> {
    fs::create_dir_all(dir)?;

    Ok(dunce::canonicalize(dir)?.to_string_lossy().into_owned())
}

fn place(
    release: Release,
    harness: &Harness,
    scope: &Scope,
    version: Option<&str>,
) -> Result<PathBuf, InstallError> {
    if version.is_some_and(|wanted| wanted != release.version) {
        return Err(InstallError::VersionUnavailable {
            harness: harness.id,
            latest: release.version,
        });
    }

    let dir = package_dir(scope, harness.id)?;
    remove_dir(&dir)?;
    fs::create_dir_all(&dir)?;

    binary::unpack(&release, &dir).inspect_err(|_| {
        let _ = fs::remove_dir_all(&dir);
    })
}

fn find_bin(harness: &Harness, dir: &Path) -> Result<PathBuf, InstallError> {
    harness
        .bins
        .iter()
        .find_map(|name| which::which_in(name, Some(dir), dir).ok())
        .ok_or_else(|| InstallError::BinMissing(dir.to_path_buf()))
}

fn find_nested_bin(harness: &Harness, dir: &Path, depth: usize) -> Option<PathBuf> {
    if let Ok(bin) = find_bin(harness, dir) {
        return Some(bin);
    }

    let subdirs = fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path());

    subdirs
        .filter(|path| depth > 0 && path.is_dir())
        .find_map(|path| find_nested_bin(harness, &path, depth - 1))
}

fn package_dir(scope: &Scope, id: &str) -> io::Result<PathBuf> {
    match scope {
        Scope::Portable(prefix) => Ok(prefix.join("pkg")),
        Scope::Global => dirs::data_local_dir()
            .map(|dir| dir.join("tackroom").join("packages").join(id))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no local data directory")),
    }
}

pub(crate) fn remove_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn versioned(package: &str, separator: &str, version: Option<&str>) -> String {
    match version {
        Some(version) => format!("{package}{separator}{version}"),
        None => package.to_owned(),
    }
}

fn tool(name: &'static str) -> Result<Command, InstallError> {
    let path = which::which(name).map_err(|_| InstallError::ToolMissing(name))?;

    Ok(Command::new(path))
}

fn npm(scope: &Scope) -> Result<Command, InstallError> {
    let mut command = tool("npm")?;

    if let Scope::Portable(prefix) = scope {
        command.arg("--prefix").arg(prefix);
    }

    Ok(command)
}

fn npm_bin_dir(scope: &Scope) -> Result<PathBuf, InstallError> {
    let prefix = match scope {
        Scope::Portable(prefix) => prefix.clone(),
        Scope::Global => capture(tool("npm")?.args(["prefix", "--global"]), "npm")?,
    };

    Ok(if cfg!(windows) {
        prefix
    } else {
        prefix.join("bin")
    })
}

fn uv(scope: &Scope) -> Result<Command, InstallError> {
    let mut command = tool("uv")?;

    if let Scope::Portable(prefix) = scope {
        command.env("UV_TOOL_DIR", prefix.join("uv-tools"));
        command.env("UV_TOOL_BIN_DIR", prefix.join("bin"));
    }

    Ok(command)
}

fn uv_bin_dir(scope: &Scope) -> Result<PathBuf, InstallError> {
    match scope {
        Scope::Portable(prefix) => Ok(prefix.join("bin")),
        Scope::Global => capture(tool("uv")?.args(["tool", "dir", "--bin"]), "uv"),
    }
}

fn run(command: &mut Command, tool: &'static str) -> Result<(), InstallError> {
    let status = command.status()?;

    if !status.success() {
        return Err(InstallError::Failed { tool, status });
    }

    Ok(())
}

fn capture(command: &mut Command, tool: &'static str) -> Result<PathBuf, InstallError> {
    let output = command.stderr(Stdio::inherit()).output()?;

    if !output.status.success() {
        return Err(InstallError::Failed {
            tool,
            status: output.status,
        });
    }

    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}
