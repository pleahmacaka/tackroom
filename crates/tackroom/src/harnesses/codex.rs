use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

use crate::usage::{fetch, now, parse_timestamp};
use crate::{Account, Detected, Endpoint, Install, Usage, UsageWindow, WindowKind};

const API_KEY_VAR: &str = "TACKROOM_CODEX_API_KEY";
const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";

pub(super) fn endpoint(endpoint: &Endpoint, install: &mut Install) {
    let overrides = [
        ("model_provider", "tackroom"),
        ("model_providers.tackroom.name", "tackroom"),
        ("model_providers.tackroom.base_url", &endpoint.base_url),
        ("model_providers.tackroom.env_key", API_KEY_VAR),
        ("model_providers.tackroom.wire_api", "responses"),
        ("model", &endpoint.model),
    ];

    for (key, value) in overrides {
        install.arg("-c", format!("{key}={}", Value::from(value)));
    }

    install.set(API_KEY_VAR, &endpoint.api_key);
}

pub(super) fn account(detected: &Detected) -> Option<Account> {
    let path = detected.state_dir.as_ref()?.join("auth.json");
    let auth: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    let token = auth["tokens"]["id_token"].as_str()?;
    let payload = URL_SAFE_NO_PAD
        .decode(token.split('.').nth(1)?.trim_end_matches('='))
        .ok()?;
    let claims: Value = serde_json::from_slice(&payload).ok()?;
    let plan = claims["https://api.openai.com/auth"]["chatgpt_plan_type"]
        .as_str()
        .map(capitalized);

    Account::of(claims["email"].as_str(), plan.as_deref())
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();

    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

pub(super) fn usage(detected: &Detected) -> Option<Usage> {
    let state = detected.state_dir.as_ref()?;

    live(state).or_else(|| recorded(state))
}

fn live(state: &Path) -> Option<Usage> {
    let auth: Value =
        serde_json::from_str(&fs::read_to_string(state.join("auth.json")).ok()?).ok()?;
    let token = auth["tokens"]["access_token"].as_str()?;
    let account = auth["tokens"]["account_id"].as_str()?;

    let usage = fetch(USAGE_URL, token, ("ChatGPT-Account-Id", account))?;

    let main = live_windows(&usage["rate_limit"]);
    let scoped = usage["additional_rate_limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|extra| Some((extra["limit_name"].as_str()?, &extra["rate_limit"])))
        .flat_map(|(name, limit)| {
            live_windows(limit)
                .into_iter()
                .filter(|window| window.kind == WindowKind::Weekly)
                .map(|window| UsageWindow {
                    kind: WindowKind::WeeklyModel(name.to_owned()),
                    ..window
                })
        });
    Usage::polled(main.into_iter().chain(scoped).collect())
}

fn live_windows(limit: &Value) -> Vec<UsageWindow> {
    ["primary_window", "secondary_window"]
        .into_iter()
        .filter_map(|key| {
            let window = &limit[key];

            Some(UsageWindow {
                kind: WindowKind::from_minutes(window["limit_window_seconds"].as_u64()? / 60),
                used_percent: window["used_percent"].as_f64()? as f32,
                resets_at: window["reset_at"].as_i64(),
            })
        })
        .collect()
}

fn recorded(state: &Path) -> Option<Usage> {
    let mut rollouts = Vec::new();
    collect_rollouts(&state.join("sessions"), &mut rollouts);
    rollouts.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    rollouts.iter().find_map(|path| last_rate_limits(path))
}

fn collect_rollouts(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();

        if path.is_dir() {
            collect_rollouts(&path, found);
        } else if name.starts_with("rollout-") && name.ends_with(".jsonl") {
            found.push(path);
        }
    }
}

fn last_rate_limits(path: &Path) -> Option<Usage> {
    let text = fs::read_to_string(path).ok()?;

    text.lines().rev().find_map(|line| {
        let event: Value = serde_json::from_str(line).ok()?;
        let limits = &event["payload"]["rate_limits"];
        let windows: Vec<UsageWindow> = ["primary", "secondary"]
            .into_iter()
            .filter_map(|key| window(&limits[key]))
            .collect();

        let fetched_at = event["timestamp"].as_str().and_then(parse_timestamp);

        (!windows.is_empty()).then(|| Usage {
            windows,
            cost: None,
            fetched_at: fetched_at.unwrap_or_else(now),
        })
    })
}

fn window(limit: &Value) -> Option<UsageWindow> {
    let used = limit["used_percent"].as_f64()?;
    let kind = WindowKind::from_minutes(limit["window_minutes"].as_u64()?);
    let resets_at = limit["resets_at"].as_i64();
    let expired = resets_at.is_some_and(|at| at <= now());

    Some(UsageWindow {
        kind,
        used_percent: if expired { 0.0 } else { used as f32 },
        resets_at: resets_at.filter(|_| !expired),
    })
}
