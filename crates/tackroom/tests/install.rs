use std::fs;
use std::path::{Path, PathBuf};

use tackroom::{InstallError, Scope, Source, harness, install, open, uninstall};
use tempfile::tempdir;

use crate::common::{long, path_with};

#[cfg(windows)]
fn fake_npm(dir: &Path) {
    let script = [
        "@echo off",
        "if not \"%1\"==\"--prefix\" exit /b 9",
        "mkdir \"%~2\" 2>nul",
        ">> \"%~2\\npm-calls.txt\" echo %3 %5",
        "if \"%3\"==\"install\" (",
        "  > \"%~2\\pi.cmd\" echo @echo 1.2.3",
        "  exit /b 0",
        ")",
        "if \"%3\"==\"uninstall\" (",
        "  del \"%~2\\pi.cmd\"",
        "  exit /b 0",
        ")",
        "exit /b 9",
    ];

    fs::write(dir.join("npm.cmd"), script.join("\r\n")).unwrap();
}

#[cfg(unix)]
fn fake_npm(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let script = r#"#!/bin/sh
[ "$1" = --prefix ] || exit 9
mkdir -p "$2/bin"
echo "$3 $5" >> "$2/npm-calls.txt"
case "$3" in
  install) printf '#!/bin/sh\necho 1.2.3\n' > "$2/bin/pi"; chmod +x "$2/bin/pi" ;;
  uninstall) rm -f "$2/bin/pi" ;;
  *) exit 9 ;;
esac
"#;

    let path = dir.join("npm");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn with_fake_npm<T>(run: impl FnOnce() -> T) -> T {
    let tools = tempdir().unwrap();
    fake_npm(tools.path());
    let registry = tools.path().join("registry.json");
    let adapter =
        r#"{"agents":[{"id":"pi-acp","distribution":{"npx":{"package":"pi-acp@1.0.0"}}}]}"#;
    fs::write(&registry, adapter).unwrap();

    temp_env::with_vars(
        [
            ("PATH", Some(path_with(tools.path()))),
            ("TACKROOM_ACP_REGISTRY", Some(registry.into_os_string())),
        ],
        run,
    )
}

#[test]
fn portable_install_reopens_and_uninstall_cleans_up() {
    let prefix = tempdir().unwrap();
    let pi = harness("pi").unwrap();
    let calls = || fs::read_to_string(prefix.path().join("npm-calls.txt")).unwrap();

    with_fake_npm(|| {
        let scope = Scope::Portable(prefix.path().to_path_buf());
        let installed = install(pi, scope.clone(), Some("1.2.3")).unwrap();
        let home = prefix.path().join("home");

        assert_eq!(installed.scope, scope);
        assert_eq!(installed.version.as_deref(), Some("1.2.3"));
        assert_eq!(
            installed.env.get("PI_CODING_AGENT_DIR").map(PathBuf::from),
            Some(long(&home))
        );
        assert!(installed.bin.starts_with(prefix.path()));
        assert!(calls().contains("install @earendil-works/pi-coding-agent@1.2.3"));
        assert!(prefix.path().join("acp").exists());

        let reopened = open(pi, prefix.path()).unwrap();

        assert_eq!(reopened.source, Source::Tackroom);
        assert_eq!(reopened.install.scope, scope);
        assert_eq!(reopened.install.bin, installed.bin);
        assert_eq!(reopened.state_dir, Some(long(&home)));
        assert_eq!(reopened.install.version.as_deref(), Some("1.2.3"));

        uninstall(&reopened.install, true).unwrap();

        assert!(calls().contains("uninstall @earendil-works/pi-coding-agent"));
        assert!(!home.exists());
        assert!(!prefix.path().join("acp").exists());
        assert!(matches!(
            open(pi, prefix.path()),
            Err(InstallError::BinMissing(_))
        ));
    });
}

#[test]
fn uninstall_keeps_state_by_default() {
    let prefix = tempdir().unwrap();
    let auth = prefix.path().join("home").join("auth.json");

    with_fake_npm(|| {
        let scope = Scope::Portable(prefix.path().to_path_buf());
        let installed = install(harness("pi").unwrap(), scope, None).unwrap();
        fs::write(&auth, "{}").unwrap();

        uninstall(&installed, false).unwrap();
    });

    assert!(auth.exists());
}

#[test]
fn missing_npm_is_reported() {
    let empty = tempdir().unwrap();

    let result = temp_env::with_var("PATH", Some(empty.path()), || {
        install(
            harness("pi").unwrap(),
            Scope::Portable(empty.path().join("prefix")),
            None,
        )
    });

    assert!(matches!(result, Err(InstallError::ToolMissing("npm"))));
}
