mod account;
mod binary;
mod config;
mod endpoint;
mod harnesses;
mod install;
mod profile;
mod scan;
mod skills;
mod usage;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

pub use account::Account;
pub use config::{ConfigFile, ConfigFormat};
pub use endpoint::{Api, Endpoint, Route, Unsupported};
pub use harnesses::{Acp, HARNESSES, Harness, Login, harness};
pub use install::{InstallError, Package, install, open, uninstall};
pub use profile::{Profile, ProfileError, Profiles, split};
pub use scan::scan;
pub use usage::{Cost, Usage, UsageWindow, WindowKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Global,
    Portable(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Tackroom,
    Path,
    Known(&'static str),
}

#[derive(Debug, Clone)]
pub struct Install {
    pub harness: &'static Harness,
    pub scope: Scope,
    pub bin: PathBuf,
    pub version: Option<String>,
    pub env: BTreeMap<String, String>,
    pub args: Vec<String>,
}

impl Install {
    pub fn new(harness: &'static Harness, bin: PathBuf) -> Self {
        Install {
            harness,
            scope: Scope::Global,
            bin,
            version: None,
            env: BTreeMap::new(),
            args: Vec::new(),
        }
    }

    pub fn var(&self, name: &str) -> Option<PathBuf> {
        let own = self.env.get(name).filter(|value| !value.is_empty());

        own.map(PathBuf::from).or_else(|| env_path(name))
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.bin);
        command.envs(&self.env).args(&self.args);

        command
    }

    pub fn state_dir(&self) -> Option<PathBuf> {
        let harness = self.harness;

        if let Some(find) = harness.state_dir {
            return find(self);
        }

        if harness.state_home.is_empty() {
            return None;
        }

        let from_var = harness.state_var.and_then(|var| self.var(var));
        let from_home = harness
            .home_var
            .and_then(|var| self.var(var))
            .map(|home| join(home, harness.state_home));

        from_var
            .or(from_home)
            .or_else(|| home_join(harness.state_home))
    }

    pub fn probe(self, source: Source) -> Detected {
        let state_dir = self.state_dir();
        let logged_in = state_dir
            .as_deref()
            .and_then(|dir| logged_in(self.harness.login, dir));
        let adapter = match self.harness.acp {
            Acp::Adapter { bin, registry, .. } => {
                own_adapter(&self.scope, bin).or_else(|| find_adapter(bin, registry))
            }
            _ => None,
        };

        Detected {
            install: self,
            source,
            state_dir,
            logged_in,
            adapter,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Detected {
    pub install: Install,
    pub source: Source,
    pub state_dir: Option<PathBuf>,
    pub logged_in: Option<bool>,
    pub adapter: Option<PathBuf>,
}

impl Detected {
    pub fn acp_command(&self) -> Option<Command> {
        let install = &self.install;

        match install.harness.acp {
            Acp::Native { args, env } => {
                let mut command = install.command();
                command.args(args).envs(env.iter().copied());

                Some(command)
            }
            Acp::Adapter { bin_var, .. } => {
                let mut command = Command::new(self.adapter.as_ref()?);
                command.envs(&install.env).args(&install.args);

                if let Some(var) = bin_var {
                    command.env(var, &install.bin);
                }

                Some(command)
            }
            Acp::None => None,
        }
    }

    pub fn usage(&self) -> Option<Usage> {
        self.install.harness.usage.and_then(|read| read(self))
    }

    pub fn account(&self) -> Option<Account> {
        self.install.harness.account.and_then(|read| read(self))
    }
}

fn logged_in(login: Login, state_dir: &Path) -> Option<bool> {
    match login {
        Login::Unknown => None,
        Login::File(file) => Some(state_dir.join(file).exists()),
        Login::Hint(file) => state_dir.join(file).exists().then_some(true),
    }
}

fn env_path(var: &str) -> Option<PathBuf> {
    env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home_join(relative: &str) -> Option<PathBuf> {
    Some(join(dirs::home_dir()?, relative))
}

fn join(base: PathBuf, relative: &str) -> PathBuf {
    relative.split('/').fold(base, |path, part| path.join(part))
}

fn own_adapter(scope: &Scope, bin: &str) -> Option<PathBuf> {
    match scope {
        Scope::Portable(prefix) => install::adapter_bin(prefix, bin),
        Scope::Global => None,
    }
}

fn find_adapter(bin: &str, registry_id: &str) -> Option<PathBuf> {
    which::which(bin)
        .ok()
        .or_else(|| zed_adapter(bin, registry_id))
}

fn zed_adapter(bin: &str, registry_id: &str) -> Option<PathBuf> {
    let zed = if cfg!(target_os = "linux") {
        "zed"
    } else {
        "Zed"
    };
    let registry = dirs::data_local_dir()?
        .join(zed)
        .join("external_agents")
        .join("registry");

    let mut dirs: Vec<PathBuf> = fs::read_dir(registry.join(registry_id))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();

    dirs.push(
        registry
            .join("npx")
            .join(registry_id)
            .join("node_modules")
            .join(".bin"),
    );
    dirs.sort_by_key(|dir| Reverse(dir.metadata().and_then(|m| m.modified()).ok()));

    which::which_in(bin, Some(env::join_paths(dirs).ok()?), &registry).ok()
}
