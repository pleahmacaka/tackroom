use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::scan::{finish, spawn};
use crate::usage::now;
use crate::{Cost, Detected, Endpoint, Install, Usage, home_join};

const STATS_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn set_config(
    install: &mut Install,
    var: &str,
    package: &str,
    base_url: String,
    endpoint: &Endpoint,
) {
    let provider = json!({
        "npm": package,
        "options": { "baseURL": base_url, "apiKey": endpoint.api_key },
        "models": { (endpoint.model.clone()): {} },
    });

    let config = json!({
        "provider": { "tackroom": provider },
        "model": format!("tackroom/{}", endpoint.model),
    });

    install.set(var, config.to_string());
}

pub(super) fn state_dir(install: &Install) -> Option<PathBuf> {
    let data = install
        .var("XDG_DATA_HOME")
        .or_else(|| home_join(".local/share"))?;

    Some(data.join("opencode"))
}

pub(super) fn config_dir(install: &Install) -> Option<PathBuf> {
    let config = install
        .var("XDG_CONFIG_HOME")
        .or_else(|| home_join(".config"))?;

    Some(config.join("opencode"))
}

pub(super) fn usage(detected: &Detected) -> Option<Usage> {
    let mut command = detected.install.command();
    let child = spawn(command.args(["stats", "--json", "--days", "30"]))?;
    let stdout = finish(child, Instant::now() + STATS_TIMEOUT)?;

    let stats: Value = serde_json::from_slice(&stdout).ok()?;
    let tokens = ["input", "output", "reasoning"]
        .iter()
        .filter_map(|kind| stats["tokens"][kind].as_u64())
        .sum();

    let cost = Cost {
        usd: stats["cost"].as_f64()?,
        tokens,
        since: stats["range"]["from"].as_i64()? / 1000,
    };

    Some(Usage {
        windows: Vec::new(),
        cost: Some(cost),
        fetched_at: now(),
    })
}
