use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::{Harness, join};

impl Harness {
    pub fn takes_skills(&self) -> bool {
        self.skills.is_some()
    }

    pub fn mount_skills(&self, skills: &[PathBuf], stage: &Path) -> io::Result<Vec<PathBuf>> {
        if stage.exists() {
            fs::remove_dir_all(stage)?;
        }

        let Some(root) = self.skills.filter(|_| !skills.is_empty()) else {
            return Ok(Vec::new());
        };
        let shelf = join(stage.to_path_buf(), root);

        for skill in skills {
            if let Some(name) = skill.file_name() {
                copy_dir(skill, &shelf.join(name))?;
            }
        }

        Ok(vec![stage.to_path_buf()])
    }
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;

    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        let target = to.join(name);

        if path.is_dir() {
            copy_dir(&path, &target)?;
        } else {
            fs::copy(&path, target)?;
        }
    }

    Ok(())
}
