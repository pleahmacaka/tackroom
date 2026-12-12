use std::fs;

use serde_json::Value;

use crate::{Account, Detected};

pub(super) fn account(detected: &Detected) -> Option<Account> {
    let path = detected.state_dir.as_ref()?.join("google_accounts.json");
    let accounts: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;

    Account::of(accounts["active"].as_str(), None)
}
