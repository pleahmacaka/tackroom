use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::install::global_package_bin;
use crate::{Detected, Harness, Install, Source};

const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

pub fn scan(harnesses: impl IntoIterator<Item = &'static Harness>) -> Vec<Detected> {
    let mut found = candidates(harnesses);
    read_versions(
        found.iter_mut().map(|(install, _)| install),
        VERSION_TIMEOUT,
    );

    found
        .into_iter()
        .map(|(install, source)| install.probe(source))
        .collect()
}

fn candidates(harnesses: impl IntoIterator<Item = &'static Harness>) -> Vec<(Install, Source)> {
    let dirs = bin_dirs();
    let mut seen = HashSet::new();
    let mut found = Vec::new();

    for harness in harnesses {
        let from_tackroom =
            global_package_bin(harness).map(|bin| (Install::new(harness, bin), Source::Tackroom));

        let discovered = harness.bins.iter().flat_map(|name| {
            let on_path = which::which_all(name)
                .into_iter()
                .flatten()
                .map(|bin| (bin, Source::Path));

            let known = dirs.iter().filter_map(|(label, dir)| {
                let bin = which::which_in(name, Some(dir), dir).ok()?;

                Some((bin, Source::Known(label)))
            });

            on_path
                .chain(known)
                .map(|(bin, source)| (Install::new(harness, bin), source))
                .collect::<Vec<_>>()
        });

        for (install, source) in from_tackroom.into_iter().chain(discovered) {
            let real = fs::canonicalize(&install.bin).unwrap_or_else(|_| install.bin.clone());

            if seen.insert(real) {
                found.push((install, source));
            }
        }
    }

    found
}

fn bin_dirs() -> Vec<(&'static str, PathBuf)> {
    let mut dirs = Vec::new();

    if let Some(home) = dirs::home_dir() {
        dirs.push(("local-bin", home.join(".local").join("bin")));
        dirs.push(("bun", home.join(".bun").join("bin")));
        dirs.push(("nix", home.join(".nix-profile").join("bin")));
        dirs.push(("opencode", home.join(".opencode").join("bin")));
    }

    if cfg!(windows) {
        dirs.extend(dirs::data_dir().map(|roaming| ("npm", roaming.join("npm"))));
    } else {
        dirs.push(("homebrew", PathBuf::from("/opt/homebrew/bin")));
        dirs.push(("usr-local", PathBuf::from("/usr/local/bin")));
    }

    dirs
}

pub(crate) fn read_versions<'a>(
    installs: impl IntoIterator<Item = &'a mut Install>,
    timeout: Duration,
) {
    let deadline = Instant::now() + timeout;
    let running: Vec<_> = installs
        .into_iter()
        .map(|install| {
            let child = spawn(install.command().arg("--version"));

            (install, child)
        })
        .collect();

    for (install, child) in running {
        let stdout = child.and_then(|child| finish(child, deadline));

        install.version = stdout.and_then(|stdout| parse_version(&stdout));
    }
}

// a harness can block on an update check or a login prompt, hence null stdin and a deadline
pub(crate) fn spawn(command: &mut Command) -> Option<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

pub(crate) fn finish(mut child: Child, deadline: Instant) -> Option<Vec<u8>> {
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = sender.send(stdout.read_to_end(&mut bytes).map(|_| bytes));
    });
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return None;
        }

        thread::sleep(Duration::from_millis(20));
    };
    let wait = deadline.saturating_duration_since(Instant::now());
    let bytes = receiver.recv_timeout(wait).ok()?.ok()?;

    status.success().then_some(bytes)
}

fn parse_version(stdout: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stdout)
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned)
}
