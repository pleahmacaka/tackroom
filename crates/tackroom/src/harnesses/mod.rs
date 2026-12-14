mod catalog;
mod claude;
mod codex;
mod gemini;
mod goose;
mod opencode;

use std::path::PathBuf;

use crate::{Account, ConfigFormat, Detected, Install, Package, Route, Usage};

pub use catalog::HARNESSES;

#[derive(Debug)]
pub struct Harness {
    pub id: &'static str,
    pub bins: &'static [&'static str],
    pub package: Package,
    pub acp: Acp,
    pub(crate) state_var: Option<&'static str>,
    pub(crate) home_var: Option<&'static str>,
    pub(crate) routes: &'static [Route],
    pub(crate) state_home: &'static str,
    pub(crate) login: Login,
    pub(crate) xdg_state: bool,
    pub(crate) state_dir: Option<fn(&Install) -> Option<PathBuf>>,
    pub(crate) usage: Option<fn(&Detected) -> Option<Usage>>,
    pub(crate) account: Option<fn(&Detected) -> Option<Account>>,
    pub(crate) config: &'static [(&'static str, ConfigFormat)],
    pub(crate) config_dir: Option<fn(&Install) -> Option<PathBuf>>,
    pub(crate) skills: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acp {
    None,
    Native {
        args: &'static [&'static str],
        env: &'static [(&'static str, &'static str)],
    },
    Adapter {
        bin: &'static str,
        registry: &'static str,
        bin_var: Option<&'static str>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Unknown,
    File(&'static str),
    Hint(&'static str),
}

impl Harness {
    pub const fn npm(
        id: &'static str,
        bins: &'static [&'static str],
        package: &'static str,
    ) -> Self {
        Self::new(id, bins, Package::Npm(package))
    }

    pub const fn uv(
        id: &'static str,
        bins: &'static [&'static str],
        package: &'static str,
    ) -> Self {
        Self::new(id, bins, Package::Uv(package))
    }

    pub const fn registry(
        id: &'static str,
        bins: &'static [&'static str],
        agent: &'static str,
    ) -> Self {
        Self::new(id, bins, Package::Registry(agent))
    }

    pub const fn manifest(
        id: &'static str,
        bins: &'static [&'static str],
        base: &'static str,
        member: &'static str,
    ) -> Self {
        Self::new(id, bins, Package::Manifest { base, member })
    }

    const fn new(id: &'static str, bins: &'static [&'static str], package: Package) -> Self {
        Harness {
            id,
            bins,
            package,
            acp: Acp::None,
            state_var: None,
            home_var: None,
            routes: &[],
            state_home: "",
            login: Login::Unknown,
            xdg_state: false,
            state_dir: None,
            usage: None,
            account: None,
            config: &[],
            config_dir: None,
            skills: None,
        }
    }

    pub const fn skills(self, root: &'static str) -> Self {
        Harness {
            skills: Some(root),
            ..self
        }
    }

    pub const fn acp(self, args: &'static [&'static str]) -> Self {
        self.acp_env(args, &[])
    }

    pub const fn acp_env(
        self,
        args: &'static [&'static str],
        env: &'static [(&'static str, &'static str)],
    ) -> Self {
        Harness {
            acp: Acp::Native { args, env },
            ..self
        }
    }

    pub const fn adapter(
        self,
        bin: &'static str,
        registry: &'static str,
        bin_var: Option<&'static str>,
    ) -> Self {
        Harness {
            acp: Acp::Adapter {
                bin,
                registry,
                bin_var,
            },
            ..self
        }
    }

    pub const fn state_var(self, var: &'static str) -> Self {
        Harness {
            state_var: Some(var),
            ..self
        }
    }

    pub const fn home_var(self, var: &'static str) -> Self {
        Harness {
            home_var: Some(var),
            ..self
        }
    }

    pub const fn routes(self, routes: &'static [Route]) -> Self {
        Harness { routes, ..self }
    }

    pub const fn state_home(self, state_home: &'static str) -> Self {
        Harness { state_home, ..self }
    }

    pub const fn login(self, login: Login) -> Self {
        Harness { login, ..self }
    }

    pub const fn xdg_state(self) -> Self {
        Harness {
            xdg_state: true,
            ..self
        }
    }

    pub const fn state_dir(self, find: fn(&Install) -> Option<PathBuf>) -> Self {
        Harness {
            state_dir: Some(find),
            ..self
        }
    }

    pub const fn usage(self, read: fn(&Detected) -> Option<Usage>) -> Self {
        Harness {
            usage: Some(read),
            ..self
        }
    }

    pub const fn account(self, read: fn(&Detected) -> Option<Account>) -> Self {
        Harness {
            account: Some(read),
            ..self
        }
    }

    pub const fn config(self, files: &'static [(&'static str, ConfigFormat)]) -> Self {
        Harness {
            config: files,
            ..self
        }
    }

    pub const fn config_dir(self, find: fn(&Install) -> Option<PathBuf>) -> Self {
        Harness {
            config_dir: Some(find),
            ..self
        }
    }
}

impl Harness {
    pub fn portable(&self) -> bool {
        self.state_var.is_some() || self.home_var.is_some() || self.xdg_state
    }
}

pub fn harness(name: &str) -> Option<&'static Harness> {
    HARNESSES
        .iter()
        .find(|h| h.id == name || h.bins.contains(&name))
}
