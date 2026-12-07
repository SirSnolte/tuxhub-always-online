//! Backup contract of tuxhub tools (`backup.describe/export/import`).
//!
//! The only group is the folder `<dir>/settings/` with a `format.json` and
//! the settings. An import checks them strictly before anything changes.
//!
//! Errors are codes that the interfaces translate: `backup.bad-dir`,
//! `backup.too-new`, `backup.invalid:<group>`, `backup.write-failed`.

use crate::config::Config;
use crate::live::{Failure, on_field};
use serde_json::{Map, Value, json};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// Format of the group folder. Raised when older versions could not read
/// the data correctly; a new setting that they may ignore does not count.
const FORMAT: u64 = 1;
const FORMAT_FILE: &str = "format.json";
const CONFIG_FILE: &str = "config.json";
const GROUP: &str = "settings";
/// Largest file an import reads.
const MAX_FILE_BYTES: u64 = 1 << 20;

/// Answer to `backup.describe {locale}`, in German for `de` and in English
/// otherwise.
pub fn describe(locale: &str) -> Value {
    let (label, description) = if locale == "de" {
        (
            "Einstellungen",
            "Schalter, Abstand, Impuls, Zeitplan, längste Laufzeit und Start bei der Anmeldung",
        )
    } else {
        (
            "Settings",
            "Switch, interval, impulse, schedule, longest run and start at login",
        )
    };
    json!({ "groups": [{
        "id": GROUP,
        "label": label,
        "description": description,
        "default": true,
        "portable": true,
    }] })
}

/// Creates `dir` as a private folder (mode 0700); the parent must exist.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().mode(0o700).create(dir)
}

/// The folder of a request: an absolute path to a private folder of the user.
fn request_dir(params: &Value) -> Result<PathBuf, Failure> {
    params
        .get("dir")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|dir| {
            dir.is_absolute()
                && std::fs::symlink_metadata(dir).is_ok_and(|m| {
                    m.is_dir()
                        // SAFETY: getuid cannot fail.
                        && m.uid() == unsafe { libc::getuid() }
                        && m.mode() & 0o777 == 0o700
                })
        })
        .ok_or_else(|| "backup.bad-dir".into())
}

/// Whether a request includes the settings: yes if it names no groups.
fn wants_settings(params: &Value) -> Result<bool, Failure> {
    match params.get("groups") {
        None | Some(Value::Null) => Ok(true),
        Some(Value::Array(list)) => match list.iter().find(|id| *id != GROUP) {
            Some(id) => Err(on_field("groups", format!("unknown group {id}"))),
            None => Ok(!list.is_empty()),
        },
        Some(_) => Err(on_field("groups", "expected a list of groups")),
    }
}

/// Answer to `backup.export {dir, groups}`.
pub fn export(cfg: &Config, params: &Value) -> Result<Value, Failure> {
    let dir = request_dir(params)?;
    if !std::fs::read_dir(&dir).is_ok_and(|mut entries| entries.next().is_none()) {
        return Err("backup.bad-dir".into());
    }
    let mut groups = Vec::new();
    if wants_settings(params)? {
        let (files, bytes) = export_settings(cfg, &dir.join(GROUP))
            .map_err(|e| format!("backup.write-failed: {GROUP}: {e}"))?;
        groups.push(json!({ "id": GROUP, "files": files, "bytes": bytes }));
    }
    Ok(json!({ "version": env!("CARGO_PKG_VERSION"), "groups": groups }))
}

/// Writes the settings and returns the number of files and bytes.
fn export_settings(cfg: &Config, dir: &Path) -> io::Result<(usize, usize)> {
    let format = json!({
        "format": FORMAT,
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
    });
    let files = [
        (FORMAT_FILE, format.to_string()),
        (CONFIG_FILE, serde_json::to_string_pretty(cfg)? + "\n"),
    ];
    create_private_dir(dir)?;
    for (name, text) in &files {
        std::fs::write(dir.join(name), text)?;
    }
    Ok((files.len(), files.iter().map(|(_, text)| text.len()).sum()))
}

/// Checks `backup.import {dir, groups, source_os}`. Returns the restored
/// settings, for the caller to save and apply, and the answer to send after
/// that. Without a chosen group there are no settings to apply.
pub fn import(params: &Value) -> Result<(Option<Config>, Value), Failure> {
    let dir = request_dir(params)?;
    let wanted = wants_settings(params)?;
    // Only checked: the settings are the same on every system.
    match &params["source_os"] {
        Value::Null => {}
        Value::String(os) if matches!(os.as_str(), "linux" | "windows") => {}
        _ => return Err(on_field("source_os", "expected \"linux\" or \"windows\"")),
    }
    let cfg = wanted
        .then(|| read_settings(&dir.join(GROUP)))
        .transpose()?;
    let applied: &[&str] = if wanted { &[GROUP] } else { &[] };
    Ok((
        cfg,
        json!({ "applied": applied, "skipped": [], "warnings": [] }),
    ))
}

fn read_settings(dir: &Path) -> Result<Config, Failure> {
    let invalid = || Failure::from(format!("backup.invalid:{GROUP}"));
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(invalid());
    }
    let format = read_object(&dir.join(FORMAT_FILE)).ok_or_else(invalid)?;
    match format.get("format").and_then(Value::as_u64) {
        Some(1..=FORMAT) => {}
        Some(n) if n > FORMAT => return Err("backup.too-new".into()),
        _ => return Err(invalid()),
    }
    let values = read_object(&dir.join(CONFIG_FILE)).ok_or_else(invalid)?;
    Config::restored(&values).map_err(|_| invalid())
}

/// Reads a JSON object from a regular file of limited size, never a link.
fn read_object(path: &Path) -> Option<Map<String, Value>> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
