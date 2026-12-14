use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::{Value, json};

use crate::install::{remove_dir, uninstall};
use crate::{Detected, Harness, InstallError, Scope, Source, harness, install, open};

const INDEX: &str = "profiles.json";

const NAME_LIMIT: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{0} is not a valid profile name. Use lowercase letters, digits and dashes")]
    Name(String),
    #[error("A profile named {0} already exists. Pick another name")]
    Taken(String),
    #[error("No profile named {0}. Reload the profile list")]
    Missing(String),
    #[error("{0} keeps its settings in one fixed folder, so it cannot have profiles")]
    NotIsolated(&'static str),
    #[error(transparent)]
    Install(#[from] InstallError),
    #[error("Cannot read the profile list: {0}")]
    Index(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub name: String,
    pub harness: &'static Harness,
    pub prefix: PathBuf,
    pub custom: bool,
}

impl Profile {
    pub fn id(&self) -> String {
        format!("{}@{}", self.harness.id, self.name)
    }

    pub fn install(&self, version: Option<&str>) -> Result<Detected, InstallError> {
        let scope = Scope::Portable(self.prefix.clone());

        Ok(install(self.harness, scope, version)?.probe(Source::Tackroom))
    }

    pub fn detect(&self) -> Option<Detected> {
        open(self.harness, &self.prefix).ok()
    }
}

pub fn split(id: &str) -> (&str, Option<&str>) {
    match id.split_once('@') {
        Some((harness, profile)) => (harness, Some(profile)),
        None => (id, None),
    }
}

#[derive(Debug, Clone)]
pub struct Profiles {
    root: PathBuf,
}

impl Profiles {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Profiles { root: root.into() }
    }

    pub fn list(&self) -> Vec<Profile> {
        let Ok(text) = fs::read_to_string(self.root.join(INDEX)) else {
            return Vec::new();
        };
        let Ok(Value::Array(entries)) = serde_json::from_str(&text) else {
            return Vec::new();
        };

        entries.iter().filter_map(entry).collect()
    }

    pub fn get(&self, name: &str) -> Result<Profile, ProfileError> {
        self.list()
            .into_iter()
            .find(|profile| profile.name == name)
            .ok_or_else(|| ProfileError::Missing(name.to_owned()))
    }

    pub fn find(&self, id: &str) -> Result<Profile, ProfileError> {
        self.list()
            .into_iter()
            .find(|profile| profile.id() == id)
            .ok_or_else(|| ProfileError::Missing(id.to_owned()))
    }

    pub fn create(
        &self,
        harness: &'static Harness,
        name: &str,
        prefix: Option<PathBuf>,
    ) -> Result<Profile, ProfileError> {
        if !valid(name) {
            return Err(ProfileError::Name(name.to_owned()));
        }
        if !harness.portable() {
            return Err(ProfileError::NotIsolated(harness.id));
        }
        let mut list = self.list();
        if list.iter().any(|profile| profile.name == name) {
            return Err(ProfileError::Taken(name.to_owned()));
        }

        let custom = prefix.is_some();
        let prefix = prefix.unwrap_or_else(|| self.root.join(name));
        fs::create_dir_all(&prefix)?;
        let prefix = dunce::canonicalize(&prefix)?;
        let profile = Profile {
            name: name.to_owned(),
            harness,
            prefix,
            custom,
        };
        list.push(profile.clone());
        self.save(&list)?;

        Ok(profile)
    }

    pub fn remove(&self, name: &str) -> Result<Profile, ProfileError> {
        let mut list = self.list();
        let index = list
            .iter()
            .position(|profile| profile.name == name)
            .ok_or_else(|| ProfileError::Missing(name.to_owned()))?;
        let profile = list.remove(index);

        if let Some(detected) = profile.detect() {
            uninstall(&detected.install, true)?;
        }
        if profile.custom {
            remove_dir(&profile.prefix.join("home"))?;
            prune(&profile.prefix);
        } else {
            remove_dir(&profile.prefix)?;
        }
        self.save(&list)?;

        Ok(profile)
    }

    fn save(&self, list: &[Profile]) -> Result<(), ProfileError> {
        let entries: Vec<Value> = list
            .iter()
            .map(|profile| {
                json!({
                    "name": profile.name,
                    "harness": profile.harness.id,
                    "path": profile.prefix,
                    "custom": profile.custom,
                })
            })
            .collect();
        fs::create_dir_all(&self.root)?;
        fs::write(
            self.root.join(INDEX),
            serde_json::to_string_pretty(&entries)?,
        )?;

        Ok(())
    }
}

fn entry(value: &Value) -> Option<Profile> {
    Some(Profile {
        name: value["name"].as_str()?.to_owned(),
        harness: harness(value["harness"].as_str()?)?,
        prefix: PathBuf::from(value["path"].as_str()?),
        custom: value["custom"].as_bool().unwrap_or(false),
    })
}

fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            prune(&entry.path());
        }
    }
    let _ = fs::remove_dir(dir);
}

fn valid(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';

    !name.is_empty()
        && name.len() <= NAME_LIMIT
        && !name.starts_with('-')
        && name.chars().all(allowed)
}
