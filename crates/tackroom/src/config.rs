use std::path::PathBuf;

use crate::Detected;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    Json,
    Jsonc,
    Toml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFile {
    pub path: PathBuf,
    pub format: ConfigFormat,
    pub exists: bool,
}

impl Detected {
    pub fn config_files(&self) -> Vec<ConfigFile> {
        let harness = self.install.harness;
        let dir = match harness.config_dir {
            Some(find) => find(&self.install),
            None => self.state_dir.clone(),
        };
        let Some(dir) = dir else {
            return Vec::new();
        };

        harness
            .config
            .iter()
            .map(|&(name, format)| {
                let path = dir.join(name);
                let exists = path.is_file();

                ConfigFile {
                    path,
                    format,
                    exists,
                }
            })
            .collect()
    }
}
