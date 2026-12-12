use std::fs;
use std::time::Duration;

use serde_json::Value;

use crate::usage::{now, parse_timestamp};
use crate::{Account, Detected, Usage, UsageWindow, WindowKind, home_join};

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const USAGE_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn account(detected: &Detected) -> Option<Account> {
    let config = match detected.install.var("CLAUDE_CONFIG_DIR") {
        Some(dir) => dir.join(".claude.json"),
        None => home_join(".claude.json")?,
    };
    let state: Value = serde_json::from_str(&fs::read_to_string(config).ok()?).ok()?;
    let oauth = &state["oauthAccount"];

    Account::of(
        oauth["emailAddress"].as_str(),
        oauth["planDisplayName"].as_str(),
    )
}

pub(super) fn usage(detected: &Detected) -> Option<Usage> {
    let path = detected.state_dir.as_ref()?.join(".credentials.json");
    let credentials: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    let oauth = &credentials["claudeAiOauth"];
    let token = oauth["accessToken"].as_str()?;

    if oauth["expiresAt"]
        .as_i64()
        .is_some_and(|at| at / 1000 <= now())
    {
        return None;
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(USAGE_TIMEOUT))
        .build()
        .into();
    let limits: Value = agent
        .get(USAGE_URL)
        .header("Authorization", format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;

    let idle = limits
        .get("five_hour")
        .is_some_and(Value::is_null)
        .then_some(UsageWindow {
            kind: WindowKind::Session,
            used_percent: 0.0,
            resets_at: None,
        });
    let session = window(&limits["five_hour"], WindowKind::Session).or(idle);
    let weekly = window(&limits["seven_day"], WindowKind::Weekly);
    let scoped = limits["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|limit| limit["kind"] == "weekly_scoped")
        .filter_map(|limit| {
            let model = limit["scope"]["model"]["display_name"].as_str()?;
            window(limit, WindowKind::WeeklyModel(model.to_owned()))
        });
    let windows: Vec<UsageWindow> = session.into_iter().chain(weekly).chain(scoped).collect();

    (!windows.is_empty()).then(|| Usage {
        windows,
        cost: None,
        fetched_at: now(),
    })
}

fn window(limit: &Value, kind: WindowKind) -> Option<UsageWindow> {
    let used = [
        "utilization_precise",
        "percent_precise",
        "utilization",
        "percent",
    ]
    .into_iter()
    .find_map(|key| limit[key].as_f64())?;

    Some(UsageWindow {
        kind,
        used_percent: used as f32,
        resets_at: limit["resets_at"].as_str().and_then(parse_timestamp),
    })
}
