//! Backup contract (`backup.describe/export/import` and the command line),
//! with isolated profiles. No running service is ever switched on here, so
//! no impulse is sent.

mod common;

use common::Env;
use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Settings without any default value except the switch.
fn custom(enabled: bool) -> Value {
    json!({
        "enabled": enabled,
        "interval_s": 60,
        "impulse": "mouse",
        "max_hours": 5,
        "schedule_enabled": true,
        "schedule": vec![json!({ "on": false, "from": "22:00", "to": "06:30" }); 7],
        "start_at_login": false,
    })
}

fn defaults() -> Value {
    json!(tuxhub_always_online::config::Config::default())
}

fn write(path: PathBuf, value: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn private_dir(path: PathBuf) -> PathBuf {
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// A backup as a tool of this version writes it, switched off.
fn backup(env: &Env, name: &str) -> PathBuf {
    let dir = private_dir(env.runtime.join(name));
    write(
        dir.join("settings/format.json"),
        &json!({ "format": 1, "version": "0.2.0", "os": "linux" }),
    );
    write(dir.join("settings/config.json"), &custom(false));
    dir
}

/// Runs the command line; returns success, stdout and stderr.
fn run(env: &Env, args: &[&str]) -> (bool, String, String) {
    let out = env.command().args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn round_trip_into_an_empty_profile() {
    for cfg in [custom(true), custom(false), defaults()] {
        let (a, b) = (Env::new("bk-a"), Env::new("bk-b"));
        write(a.config_file(), &cfg);
        let dir = a.runtime.join("export");
        let dir = dir.to_str().unwrap();
        let (ok, out, err) = run(&a, &["backup", "export", dir]);
        assert!(ok, "{err}");
        assert!(out.contains("Exported to"), "{out}");
        let mode = std::fs::metadata(dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        for _ in 0..2 {
            let (ok, out, err) = run(&b, &["backup", "import", dir]);
            assert!(ok, "{err}");
            assert!(out.contains("Restored: settings"), "{out}");
            assert_eq!(read_json(&b.config_file()), cfg);
        }
        assert!(!b.socket().exists(), "no service was started");
        let files = std::fs::read_dir(b.config_file().parent().unwrap()).unwrap();
        assert_eq!(files.count(), 1, "nothing is left over");
    }
}

#[test]
fn describe_and_export_answer_the_contract() {
    let env = Env::new("bk-export");
    let _service = env.daemon();
    let mut c = env.connect();
    for (locale, label) in [
        ("de", "Einstellungen"),
        ("en", "Settings"),
        ("fr", "Settings"),
    ] {
        let d = c
            .call("backup.describe", json!({ "locale": locale }))
            .unwrap();
        assert_eq!(d["groups"].as_array().unwrap().len(), 1);
        assert_eq!(d["groups"][0]["id"], "settings");
        assert_eq!(d["groups"][0]["label"], label);
        assert_eq!(d["groups"][0]["portable"], true);
    }
    let dir = private_dir(env.runtime.join("out"));
    let r = c
        .call("backup.export", json!({ "dir": dir, "groups": [] }))
        .unwrap();
    assert_eq!(r["groups"], json!([]));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let r = c
        .call(
            "backup.export",
            json!({ "dir": dir, "groups": ["settings"] }),
        )
        .unwrap();
    let bytes: u64 = std::fs::read_dir(dir.join("settings"))
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        r["groups"],
        json!([{ "id": "settings", "files": 2, "bytes": bytes }])
    );
}

#[test]
fn unusable_folders_and_parameters_are_refused() {
    let env = Env::new("bk-dirs");
    let _service = env.daemon();
    let mut c = env.connect();
    let full = backup(&env, "full");
    let empty = private_dir(env.runtime.join("empty"));
    let open = backup(&env, "open");
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
    let link = env.runtime.join("link");
    symlink(&full, &link).unwrap();
    for dir in [
        json!("relative/dir"),
        json!(env.runtime.join("missing")),
        json!(open),
        json!(link),
        json!(null),
    ] {
        for method in ["backup.export", "backup.import"] {
            let e = c.call(method, json!({ "dir": dir })).unwrap_err();
            assert_eq!(e["message"], "backup.bad-dir", "{method} {dir}");
        }
    }
    let e = c.call("backup.export", json!({ "dir": full })).unwrap_err();
    assert_eq!(e["message"], "backup.bad-dir");
    for groups in [
        json!(["../full/settings"]),
        json!(["settings", "nope"]),
        json!([1]),
        json!("settings"),
    ] {
        for (method, dir) in [("backup.export", &empty), ("backup.import", &full)] {
            let e = c
                .call(method, json!({ "dir": dir, "groups": groups }))
                .unwrap_err();
            assert_eq!(e["field"], "groups", "{method} {groups}");
        }
    }
    let e = c
        .call("backup.import", json!({ "dir": full, "source_os": "beos" }))
        .unwrap_err();
    assert_eq!(e["field"], "source_os");
    let r = c
        .call("backup.import", json!({ "dir": full, "groups": [] }))
        .unwrap();
    assert_eq!(r["applied"], json!([]));
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
    assert!(!env.config_file().exists());
}

#[test]
fn damaged_backups_change_nothing() {
    let env = Env::new("bk-damaged");
    write(env.config_file(), &defaults());
    let _service = env.daemon();
    let mut c = env.connect();
    let mut n = 0;
    let mut check = |code: &str, what: &str, damage: &dyn Fn(&Path)| {
        n += 1;
        let dir = backup(&env, &format!("in{n}"));
        damage(&dir.join("settings"));
        let e = c
            .call("backup.import", json!({ "dir": dir, "source_os": "linux" }))
            .expect_err(what);
        assert_eq!(e["message"], code, "{what}");
        assert_eq!(read_json(&env.config_file()), defaults(), "{what}");
    };
    for (file, text) in [
        ("format.json", "{"),
        ("format.json", "{}"),
        ("format.json", r#"{"format":0}"#),
        ("format.json", r#"{"format":"1"}"#),
        ("config.json", ""),
        ("config.json", "[]"),
        ("config.json", r#"{"interval_s":1}"#),
        ("config.json", r#"{"impulse":"text"}"#),
        ("config.json", r#"{"schedule":[]}"#),
        ("config.json", r#"{"enabled":"yes"}"#),
    ] {
        check("backup.invalid:settings", text, &|d| {
            std::fs::write(d.join(file), text).unwrap()
        });
    }
    check("backup.invalid:settings", "missing group", &|d| {
        std::fs::remove_dir_all(d).unwrap()
    });
    check("backup.invalid:settings", "linked group", &|d| {
        std::fs::rename(d, d.with_file_name("elsewhere")).unwrap();
        symlink("elsewhere", d).unwrap();
    });
    check("backup.invalid:settings", "linked file", &|d| {
        std::fs::rename(d.join("config.json"), d.join("other")).unwrap();
        symlink("other", d.join("config.json")).unwrap();
    });
    check("backup.invalid:settings", "huge file", &|d| {
        let text = format!("{{}}{}", " ".repeat(2 << 20));
        std::fs::write(d.join("config.json"), text).unwrap();
    });
    check("backup.too-new", "newer format", &|d| {
        std::fs::write(d.join("format.json"), r#"{"format":2}"#).unwrap();
        std::fs::write(d.join("config.json"), "something new").unwrap();
    });
    assert!(c.notes("config", Duration::from_millis(200)).is_empty());
}

/// Settings a later version adds are ignored, settings an older version did
/// not have get their default.
#[test]
fn unknown_settings_are_ignored_and_missing_ones_get_the_default() {
    let env = Env::new("bk-keys");
    write(env.config_file(), &custom(false));
    let dir = backup(&env, "in");
    write(
        dir.join("settings/config.json"),
        &json!({ "interval_s": 90, "new_setting": { "a": 1 } }),
    );
    let (ok, _, err) = run(&env, &["backup", "import", dir.to_str().unwrap()]);
    assert!(ok, "{err}");
    let mut expected = defaults();
    expected["interval_s"] = json!(90);
    assert_eq!(read_json(&env.config_file()), expected);
}

/// With a running service, the command line goes through it, and every
/// client learns about the new settings.
#[test]
fn import_into_a_running_service_notifies_every_client() {
    let env = Env::new("bk-live");
    let dir = backup(&env, "in");
    let _service = env.daemon();
    let (mut a, mut b) = (env.connect(), env.connect());
    a.hello();
    b.hello();
    let (ok, _, err) = run(&env, &["backup", "import", dir.to_str().unwrap()]);
    assert!(ok, "{err}");
    for c in [&mut a, &mut b] {
        assert_eq!(c.call("config.get", json!({})).unwrap(), custom(false));
        let wait = Duration::from_millis(100);
        assert_eq!(c.notes("config", wait), [custom(false)]);
        let changed = c.notes("changed", wait);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0]["values"]["interval_s"], 60);
    }
    assert_eq!(read_json(&env.config_file()), custom(false));
}
