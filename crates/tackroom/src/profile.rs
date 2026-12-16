use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};
use std::{fs, io};

use serde_json::{Map, Value, json};

use crate::install::{locate, remove_dir, uninstall};
use crate::scan::read_versions;
use crate::{Detected, Harness, Install, InstallError, Scope, Source, harness, install};

const INDEX: &str = "profiles.json";

const VERSIONS: &str = "versions.json";

const VERSION_TIMEOUT: Duration = Duration::from_secs(10);

static VERSIONS_LOCK: Mutex<()> = Mutex::new(());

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
    #[error("{} is not empty. Pick an empty or new folder", .0.display())]
    NotEmpty(PathBuf),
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
    versions: PathBuf,
}

impl Profile {
    pub fn id(&self) -> String {
        format!("{}@{}", self.harness.id, self.name)
    }

    pub fn install(&self, version: Option<&str>) -> Result<Detected, InstallError> {
        let scope = Scope::Portable(self.prefix.clone());
        let installed = install(self.harness, scope, version)?;
        self.remember(&installed);

        Ok(installed.probe(Source::Tackroom))
    }

    pub fn detect(&self) -> Option<Detected> {
        self.read(false)
    }

    pub fn refresh(&self) -> Option<Detected> {
        self.read(true)
    }

    fn read(&self, fresh: bool) -> Option<Detected> {
        let mut install = locate(self.harness, &self.prefix).ok()?;
        let cached = self.recall(&install.bin);

        if fresh || cached.is_none() {
            read_versions([&mut install], VERSION_TIMEOUT);
            self.remember(&install);
        }
        install.version = install.version.or(cached);

        Some(install.probe(Source::Tackroom))
    }

    fn recall(&self, bin: &Path) -> Option<String> {
        let _held = VERSIONS_LOCK.lock().ok()?;
        let cached = read_cache(&self.versions).remove(&key(bin))?;

        if cached["stamp"] != stamp(bin)? {
            return None;
        }

        cached["version"].as_str().map(str::to_owned)
    }

    fn remember(&self, install: &Install) {
        let (Some(version), Some(stamp)) = (&install.version, stamp(&install.bin)) else {
            return;
        };
        let Ok(_held) = VERSIONS_LOCK.lock() else {
            return;
        };
        let mut cache = read_cache(&self.versions);
        cache.retain(|bin, _| Path::new(bin).exists());
        cache.insert(
            key(&install.bin),
            json!({ "stamp": stamp, "version": version }),
        );

        if let Ok(text) = serde_json::to_string_pretty(&cache) {
            let _ = fs::write(&self.versions, text);
        }
    }
}

fn key(bin: &Path) -> String {
    bin.to_string_lossy().into_owned()
}

fn stamp(bin: &Path) -> Option<Value> {
    let meta = fs::metadata(bin).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;

    Some(json!([
        modified.as_secs(),
        modified.subsec_nanos(),
        meta.len()
    ]))
}

fn read_cache(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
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

        let versions = self.root.join(VERSIONS);

        entries
            .iter()
            .filter_map(|value| entry(value, &versions))
            .collect()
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
        if let Some(dir) = prefix.as_deref().filter(|dir| occupied(dir)) {
            return Err(ProfileError::NotEmpty(dir.to_path_buf()));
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
            versions: self.root.join(VERSIONS),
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

fn entry(value: &Value, versions: &Path) -> Option<Profile> {
    Some(Profile {
        name: value["name"].as_str()?.to_owned(),
        harness: harness(value["harness"].as_str()?)?,
        prefix: PathBuf::from(value["path"].as_str()?),
        custom: value["custom"].as_bool().unwrap_or(false),
        versions: versions.to_path_buf(),
    })
}

fn occupied(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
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
