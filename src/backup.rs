//! The only group of a backup: the settings. An import checks them strictly
//! before anything changes.

use crate::TOOL;
use crate::config::Config;
use serde_json::{Value, json};
use tuxhub_tool_kit::backup::{self, Group};
use tuxhub_tool_kit::{Failure, Text};

pub const GROUPS: [Group; 1] = [Group {
    id: "settings",
    file: "config.json",
    label: Text {
        en: "Settings",
        de: "Einstellungen",
    },
    description: Text {
        en: "Switch, interval, impulse, schedule, longest run and start at login",
        de: "Schalter, Abstand, Impuls, Zeitplan, längste Laufzeit und Start bei der Anmeldung",
    },
    max_bytes: 1 << 20,
}];

/// Answer to `backup.export {dir, groups}`.
pub fn export(cfg: &Config, params: &Value) -> Result<Value, Failure> {
    backup::export(&TOOL, &GROUPS, params, |_| json!(cfg))
}

/// Checks `backup.import {dir, groups, source_os}`. Returns the restored
/// settings, for the caller to save and apply, and the answer to send after
/// that. Without a chosen group there are no settings to apply.
pub fn import(params: &Value) -> Result<(Option<Config>, Value), Failure> {
    let restored = backup::read(&GROUPS, params)?;
    let cfg = restored
        .first()
        .map(|(g, values)| Config::restored(values).map_err(|_| g.invalid()))
        .transpose()?;
    Ok((cfg, backup::applied(&restored)))
}
