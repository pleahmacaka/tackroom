mod codex;
mod goose;
mod opencode;

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use tackroom::{Api, HARNESSES, harness};
use tempfile::tempdir;

use crate::common::{
    Fake, assert_same_file, detected, env_value, fake_bin, path_with, probe, stdout_of,
};
use crate::endpoint::endpoint;

#[test]
fn registers_requested_and_registry_harnesses() {
    for id in [
        "claude-code",
        "codex",
        "pi",
        "omp",
        "opencode",
        "goose",
        "gemini",
        "copilot",
        "cursor",
        "minimax",
        "deepagents",
        "fast-agent",
        "aider",
    ] {
        assert!(harness(id).is_some(), "{id} is not registered");
    }
}

#[test]
fn ids_are_unique() {
    let mut seen = HashSet::new();

    for h in HARNESSES {
        assert!(seen.insert(h.id), "{} is registered twice", h.id);
    }
}

#[test]
fn bin_names_are_unique_and_present() {
    let mut seen = HashSet::new();

    for h in HARNESSES {
        assert!(!h.bins.is_empty(), "{} has no bin names", h.id);

        for bin in h.bins {
            assert!(seen.insert(*bin), "{bin} belongs to two harnesses");
        }
    }
}

#[test]
fn looks_up_harness_by_id_or_bin_name() {
    assert_eq!(harness("codex").map(|h| h.id), Some("codex"));
    assert_eq!(harness("claude").map(|h| h.id), Some("claude-code"));
    assert!(harness("unknown").is_none());
}

#[test]
fn portable_needs_a_movable_state_dir() {
    let portable = |id| harness(id).unwrap().portable();

    assert!(portable("codex"));
    assert!(portable("opencode"));
    assert!(!portable("cursor"));
}

#[test]
fn state_dir_follows_home_layout() {
    let antigravity = probe("antigravity").state_dir.unwrap();

    assert!(antigravity.ends_with(Path::new(".gemini").join("antigravity-cli")));
    assert_eq!(probe("devin").state_dir, None);
}

#[test]
fn state_dir_and_login_follow_state_variable() {
    for (id, var) in [("codex", "CODEX_HOME"), ("pi", "PI_CODING_AGENT_DIR")] {
        let state = tempdir().unwrap();

        let found = temp_env::with_var(var, Some(state.path()), || probe(id));

        assert_eq!(found.state_dir.as_deref(), Some(state.path()), "{id}");
        assert_eq!(found.logged_in, Some(false), "{id}");

        fs::write(state.path().join("auth.json"), "{}").unwrap();

        let found = temp_env::with_var(var, Some(state.path()), || probe(id));

        assert_eq!(found.logged_in, Some(true), "{id}");
    }
}

#[test]
fn native_command_runs_bin_with_args() {
    let bins = tempdir().unwrap();
    let gemini = fake_bin(bins.path(), "gemini", Fake::Cli { version: "0.72.0" });

    let command = detected("gemini", &gemini, None).acp_command().unwrap();

    assert_eq!(stdout_of(command), "ARGS --acp");
}

#[test]
fn native_command_sets_required_env() {
    let bins = tempdir().unwrap();
    let vtcode = fake_bin(bins.path(), "vtcode", Fake::PrintsEnv("VT_ACP_ENABLED"));

    let command = detected("vtcode", &vtcode, None).acp_command().unwrap();

    assert_eq!(stdout_of(command), "VT_ACP_ENABLED=1");
}

#[test]
fn adapter_commands_point_at_detected_bin() {
    for (id, var) in [
        ("claude-code", "CLAUDE_CODE_EXECUTABLE"),
        ("codex", "CODEX_PATH"),
        ("pi", "PI_ACP_PI_COMMAND"),
    ] {
        let bins = tempdir().unwrap();
        let adapter = fake_bin(bins.path(), "adapter", Fake::PrintsEnv(var));
        let bin = bins.path().join(id);

        let command = detected(id, &bin, Some(adapter)).acp_command().unwrap();

        assert_eq!(env_value(&stdout_of(command), var), bin, "{id}");
        assert!(detected(id, &bin, None).acp_command().is_none(), "{id}");
    }
}

#[test]
fn probe_finds_adapter_on_path() {
    let bins = tempdir().unwrap();
    let adapter = fake_bin(bins.path(), "amp-acp", Fake::Prints("adapter"));

    let found = temp_env::with_var("PATH", Some(path_with(bins.path())), || probe("amp"));

    assert_same_file(&found.adapter.unwrap(), &adapter);
}

#[test]
fn harness_without_acp_has_no_command() {
    let found = probe("aider");

    assert!(found.acp_command().is_none());
    assert!(found.usage().is_none());
}

#[test]
fn claude_code_reads_config_dir_and_credentials() {
    let state = tempdir().unwrap();
    let probe_state = || {
        temp_env::with_var("CLAUDE_CONFIG_DIR", Some(state.path()), || {
            probe("claude-code")
        })
    };

    let logged_out = if cfg!(target_os = "macos") {
        None
    } else {
        Some(false)
    };

    assert_eq!(probe_state().state_dir.as_deref(), Some(state.path()));
    assert_eq!(probe_state().logged_in, logged_out);

    fs::write(state.path().join(".credentials.json"), "{}").unwrap();

    assert_eq!(probe_state().logged_in, Some(true));
}

#[test]
fn claude_code_points_every_model_alias_at_the_gateway() {
    let mut found = probe("claude-code");

    found
        .install
        .set_endpoint(Api::Anthropic, &endpoint("https://gateway.example"))
        .unwrap();

    let env = &found.install.env;

    assert_eq!(env["ANTHROPIC_BASE_URL"], "https://gateway.example");
    assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "sk-local");
    assert_eq!(env["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "local-model");
    assert_eq!(env["ANTHROPIC_MODEL"], "local-model");
}

#[test]
fn endpoint_args_reach_the_acp_command() {
    let bins = tempdir().unwrap();
    let qwen = fake_bin(bins.path(), "qwen", Fake::Cli { version: "1.0.0" });

    let mut found = detected("qwen", &qwen, None);
    found
        .install
        .set_endpoint(Api::OpenAi, &endpoint("http://localhost:8080/v1"))
        .unwrap();

    assert_eq!(
        found.install.env["OPENAI_BASE_URL"],
        "http://localhost:8080/v1"
    );
    assert_eq!(
        stdout_of(found.acp_command().unwrap()),
        "ARGS --auth-type openai --acp"
    );
}

#[test]
fn versioned_base_url_is_joined_without_double_slash() {
    let mut found = probe("vtcode");

    found
        .install
        .set_endpoint(Api::Anthropic, &endpoint("http://localhost:4000/"))
        .unwrap();

    assert_eq!(
        found.install.env["ANTHROPIC_BASE_URL"],
        "http://localhost:4000/v1"
    );
    assert_eq!(
        found.install.args,
        ["--provider", "anthropic", "--model", "local-model"]
    );
}
