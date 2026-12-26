//! The one step that needs the password: giving the user access to
//! `/dev/uinput`, and removing what that step installed.
//!
//! Each password prompt has its own polkit action, so the system window says
//! what the password is for. pkexec starts a fixed helper that takes no
//! arguments. The helpers and the policy are written by the first setup: until
//! then the prompt can only show the standard text, so the first setup runs a
//! fixed bootstrap script that installs the helper and runs it. The interface
//! says before every prompt what it is for.

use crate::impulse::UDEV_RULE;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const SETUP_ACTION: &str = "io.github.sirsnolte.tuxhub.always-online.input-access";
pub const REMOVE_ACTION: &str = "io.github.sirsnolte.tuxhub.always-online.remove";
pub const POLICY_PATH: &str =
    "/usr/share/polkit-1/actions/io.github.sirsnolte.tuxhub.always-online.policy";
pub const HELPER_DIR: &str = "/usr/local/libexec/tuxhub-always-online";
pub const SETUP_HELPER: &str = "/usr/local/libexec/tuxhub-always-online/input-access";
pub const REMOVE_HELPER: &str = "/usr/local/libexec/tuxhub-always-online/remove";
const PKEXEC: &str = "/usr/bin/pkexec";

/// Tests set this to a folder that stands in for `/`: the files are looked up
/// there and `usr/bin/pkexec` there is started, so no test reaches polkit.
pub const TEST_ROOT_ENV: &str = "TUXHUB_ALWAYS_ONLINE_TEST_ROOT";

pub const POLICY: &str =
    include_str!("../assets/polkit/io.github.sirsnolte.tuxhub.always-online.policy");
const SETUP_TEMPLATE: &str = include_str!("../assets/polkit/input-access.sh");
pub const REMOVE_SCRIPT: &str = include_str!("../assets/polkit/remove.sh");

/// Run by the standard pkexec action as long as the helper is missing or
/// outdated: installs the helper read from standard input and runs it. Fixed
/// text, nothing is interpolated into it.
pub const BOOTSTRAP: &str = "set -eu; umask 022; \
    d=/usr/local/libexec/tuxhub-always-online; mkdir -p \"$d\"; \
    cat > \"$d/input-access.new\"; chmod 0755 \"$d/input-access.new\"; \
    mv -f \"$d/input-access.new\" \"$d/input-access\"; exec \"$d/input-access\"";

/// The setup helper with the files it writes.
pub fn setup_script() -> String {
    let body = |s: &str| s.trim_end_matches('\n').to_owned();
    SETUP_TEMPLATE
        .replace("@UDEV_RULE@", &body(UDEV_RULE))
        .replace("@REMOVE@", &body(REMOVE_SCRIPT))
        .replace("@POLICY@", &body(POLICY))
}

/// Which system window comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    /// The own text of the action.
    Known,
    /// The standard text with the command, before the helper is installed.
    First,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The password window was closed; nothing changed.
    Cancelled,
}

/// The system the setup works on: `/`, or a folder in tests.
pub struct System {
    root: PathBuf,
}

impl System {
    pub fn current() -> Self {
        let root = std::env::var_os(TEST_ROOT_ENV)
            .filter(|r| !r.is_empty())
            .map_or_else(|| PathBuf::from("/"), PathBuf::from);
        Self { root }
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, absolute: &str) -> PathBuf {
        self.root.join(absolute.trim_start_matches('/'))
    }

    /// The window the next setup shows: the own text once the policy and the
    /// current helper are in place.
    pub fn prompt(&self) -> Prompt {
        let current =
            std::fs::read(self.path(SETUP_HELPER)).is_ok_and(|h| h == setup_script().as_bytes());
        if current && self.path(POLICY_PATH).is_file() {
            Prompt::Known
        } else {
            Prompt::First
        }
    }

    /// Whether the setup left files that `remove` takes away.
    pub fn installed(&self) -> bool {
        self.path(REMOVE_HELPER).is_file()
    }

    /// Writes the udev rule; asks for the password.
    pub fn setup(&self) -> io::Result<Outcome> {
        match self.prompt() {
            Prompt::Known => self.pkexec(&[SETUP_HELPER], b""),
            Prompt::First => self.pkexec(
                &["/bin/sh", "-c", BOOTSTRAP, "sh"],
                setup_script().as_bytes(),
            ),
        }
    }

    /// Whether the shared udev rule is there.
    pub fn has_rule(&self) -> bool {
        self.path(crate::impulse::UDEV_RULE_PATH).exists()
    }

    /// Removes the policy, the helpers and, unless Autoclicker needs it, the
    /// udev rule; `None` if the setup left nothing. Asks for the password.
    pub fn remove(&self) -> io::Result<Option<Outcome>> {
        if !self.installed() {
            return Ok(None);
        }
        // The helper of an earlier version keeps the udev rule.
        let current =
            std::fs::read(self.path(REMOVE_HELPER)).is_ok_and(|h| h == REMOVE_SCRIPT.as_bytes());
        if current {
            self.pkexec(&[REMOVE_HELPER], b"").map(Some)
        } else {
            self.pkexec(&["/bin/sh", "-c", REMOVE_SCRIPT, "sh"], b"")
                .map(Some)
        }
    }

    fn pkexec(&self, args: &[&str], input: &[u8]) -> io::Result<Outcome> {
        let mut child = Command::new(self.path(PKEXEC))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        {
            // Closing standard input ends what the helper reads.
            let mut stdin = child.stdin.take().expect("stdin is piped");
            if let Err(e) = stdin.write_all(input)
                && e.kind() != io::ErrorKind::BrokenPipe
            {
                return Err(e);
            }
        }
        let mut errors = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut errors);
        }
        let status = child.wait()?;
        outcome(status.code(), errors.trim())
    }
}

/// pkexec ends with 126 when the window was closed and 127 when the
/// authorization failed; the helpers never use these codes.
fn outcome(code: Option<i32>, errors: &str) -> io::Result<Outcome> {
    match code {
        Some(0) => Ok(Outcome::Done),
        Some(126 | 127) => Ok(Outcome::Cancelled),
        code => {
            let code = code.map_or_else(|| "a signal".into(), |c| format!("code {c}"));
            let detail = errors.lines().last().unwrap_or_default();
            Err(io::Error::other(if detail.is_empty() {
                format!("the setup failed (exit {code})")
            } else {
                format!("the setup failed (exit {code}): {detail}")
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("tuxhub-tao-access-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
            Self(dir)
        }

        /// A pkexec that records its arguments and input and ends with `code`.
        fn pkexec(&self, code: i32) {
            let log = self.0.join("log");
            let script = format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{0}/args'\n\
                 cat > '{0}/input'\necho 'some detail' >&2\nexit {code}\n",
                log.display()
            );
            std::fs::create_dir_all(&log).unwrap();
            let path = self.0.join("usr/bin/pkexec");
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn args(&self) -> Vec<String> {
            std::fs::read_to_string(self.0.join("log/args"))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn input(&self) -> String {
            std::fs::read_to_string(self.0.join("log/input")).unwrap()
        }

        fn called(&self) -> bool {
            self.0.join("log/args").exists()
        }

        fn write(&self, absolute: &str, text: &str) {
            let path = self.0.join(absolute.trim_start_matches('/'));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn install(&self) {
            self.write(SETUP_HELPER, &setup_script());
            self.write(REMOVE_HELPER, REMOVE_SCRIPT);
            self.write(POLICY_PATH, POLICY);
        }

        fn system(&self) -> System {
            System::at(&self.0)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_first_setup_installs_the_helper_through_the_bootstrap() {
        let root = Root::new("first");
        root.pkexec(0);
        let system = root.system();
        assert_eq!(system.prompt(), Prompt::First);
        assert_eq!(system.setup().unwrap(), Outcome::Done);
        assert_eq!(root.args(), ["/bin/sh", "-c", BOOTSTRAP, "sh"]);
        assert_eq!(root.input(), setup_script());
    }

    #[test]
    fn once_installed_the_setup_runs_the_helper_alone() {
        let root = Root::new("known");
        root.pkexec(0);
        root.install();
        let system = root.system();
        assert_eq!(system.prompt(), Prompt::Known);
        assert_eq!(system.setup().unwrap(), Outcome::Done);
        assert_eq!(root.args(), [SETUP_HELPER]);
        assert_eq!(root.input(), "");
    }

    #[test]
    fn an_outdated_helper_or_a_missing_policy_means_the_bootstrap_again() {
        let root = Root::new("outdated");
        root.install();
        root.write(SETUP_HELPER, "#!/bin/sh\n# an older version\n");
        assert_eq!(root.system().prompt(), Prompt::First);

        let root = Root::new("no-policy");
        root.install();
        std::fs::remove_file(root.0.join(POLICY_PATH.trim_start_matches('/'))).unwrap();
        assert_eq!(root.system().prompt(), Prompt::First);
    }

    #[test]
    fn closing_the_password_window_is_no_error() {
        for code in [126, 127] {
            let root = Root::new(&format!("cancel-{code}"));
            root.pkexec(code);
            assert_eq!(root.system().setup().unwrap(), Outcome::Cancelled);
        }
    }

    #[test]
    fn a_failing_helper_is_an_error_with_its_last_message() {
        let root = Root::new("fail");
        root.pkexec(1);
        let e = root.system().setup().unwrap_err().to_string();
        assert_eq!(e, "the setup failed (exit code 1): some detail");
    }

    #[test]
    fn remove_asks_only_when_something_is_installed() {
        let root = Root::new("remove-none");
        root.pkexec(0);
        assert_eq!(root.system().remove().unwrap(), None);
        assert!(!root.called(), "no password prompt without files");

        let root = Root::new("remove");
        root.pkexec(0);
        root.install();
        assert_eq!(root.system().remove().unwrap(), Some(Outcome::Done));
        assert_eq!(root.args(), [REMOVE_HELPER]);

        // The helper of an earlier version would keep the udev rule.
        root.write(REMOVE_HELPER, "#!/bin/sh\n# an older version\n");
        assert_eq!(root.system().remove().unwrap(), Some(Outcome::Done));
        assert_eq!(
            root.args().join("\n"),
            format!("/bin/sh\n-c\n{REMOVE_SCRIPT}\nsh")
        );

        let root = Root::new("remove-cancel");
        root.pkexec(126);
        root.install();
        assert_eq!(root.system().remove().unwrap(), Some(Outcome::Cancelled));
    }

    #[test]
    fn a_missing_pkexec_is_an_error() {
        let root = Root::new("no-pkexec");
        assert!(root.system().setup().is_err());
    }

    #[test]
    fn the_test_root_comes_from_the_environment_only_when_set() {
        // Read only: changing the environment would race other tests.
        let expected = std::env::var_os(TEST_ROOT_ENV)
            .filter(|r| !r.is_empty())
            .map_or_else(|| PathBuf::from("/"), PathBuf::from);
        assert_eq!(System::current().root, expected);
    }

    #[test]
    fn the_setup_script_holds_its_files_verbatim() {
        let script = setup_script();
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(!script.contains('@'), "a placeholder is left:\n{script}");
        for (delimiter, text) in [
            ("RULE", UDEV_RULE),
            ("REMOVE", REMOVE_SCRIPT),
            ("POLICY", POLICY),
        ] {
            let block = format!("<<'{delimiter}'\n{text}{delimiter}\n");
            assert!(script.contains(&block), "{delimiter} is not verbatim");
            // A line equal to the delimiter would end the block early.
            assert!(!text.lines().any(|l| l == delimiter), "{delimiter}");
        }
    }

    fn sh(args: &[&str]) -> std::process::Output {
        Command::new("/bin/sh").args(args).output().unwrap()
    }

    #[test]
    fn the_scripts_are_valid_shell() {
        let dir = Root::new("syntax");
        for (name, text) in [("setup", setup_script()), ("remove", REMOVE_SCRIPT.into())] {
            let path = dir.0.join(name);
            std::fs::write(&path, text).unwrap();
            let out = sh(&["-n", path.to_str().unwrap()]);
            assert!(out.status.success(), "{name}: {out:?}");
        }
        let out = sh(&["-n", "-c", BOOTSTRAP]);
        assert!(out.status.success(), "bootstrap: {out:?}");
    }

    #[test]
    fn the_helpers_refuse_any_argument_before_doing_anything() {
        let dir = Root::new("arguments");
        for (name, text) in [("setup", setup_script()), ("remove", REMOVE_SCRIPT.into())] {
            let path = dir.0.join(name);
            std::fs::write(&path, text).unwrap();
            for args in [&["x"][..], &["--purge"], &["a", "b"]] {
                let mut all = vec![path.to_str().unwrap()];
                all.extend_from_slice(args);
                let out = sh(&all);
                assert_eq!(out.status.code(), Some(2), "{name} {args:?}: {out:?}");
                assert!(String::from_utf8_lossy(&out.stderr).contains("takes no arguments"));
            }
        }
    }

    #[test]
    fn removing_the_access_takes_the_shared_rule_unless_the_other_tool_is_there() {
        // Runs the real script with its fixed paths moved into a scratch
        // folder and stand-ins for udevadm and getent.
        let other_helper = "usr/local/libexec/tuxhub-autoclicker/x";
        let other_launcher =
            "home/.local/share/applications/io.github.sirsnolte.TuxhubAutoclicker.desktop";
        for (name, other, stays) in [
            ("alone", None, false),
            ("other-helper", Some(other_helper), true),
            ("other-launcher", Some(other_launcher), true),
        ] {
            let root =
                std::env::temp_dir().join(format!("tuxhub-tao-rule-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let put = |path: &str, text: &str| {
                let path = root.join(path.trim_start_matches('/'));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, text).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            };
            let r = root.display();
            put(
                "bin/udevadm",
                &format!("#!/bin/sh\necho \"$*\" >>'{r}/udevadm.log'\n"),
            );
            put(
                "bin/getent",
                &format!(
                    "#!/bin/sh\n[ \"$*\" = 'passwd 1000' ] && echo 'u:x:1000:1000::{r}/home:/bin/sh'\n"
                ),
            );
            for path in [
                crate::impulse::UDEV_RULE_PATH,
                POLICY_PATH,
                SETUP_HELPER,
                REMOVE_HELPER,
            ] {
                put(path, "");
            }
            if let Some(other) = other {
                put(other, "");
            }
            let script = REMOVE_SCRIPT
                .replace("/usr/local/", &format!("{r}/usr/local/"))
                .replace("/usr/share/", &format!("{r}/usr/share/"))
                .replace("/etc/", &format!("{r}/etc/"))
                .replace("PATH=/usr/sbin", &format!("PATH={r}/bin:/usr/sbin"));
            let out = Command::new("sh")
                .args(["-c", &script])
                .env("PKEXEC_UID", "1000")
                .output()
                .unwrap();
            assert!(out.status.success(), "{name}: {out:?}");
            let there = |path: &str| root.join(path.trim_start_matches('/')).exists();
            assert_eq!(there(crate::impulse::UDEV_RULE_PATH), stays, "{name}");
            assert!(!there(POLICY_PATH) && !there(HELPER_DIR), "{name}");
            let log = std::fs::read_to_string(root.join("udevadm.log")).unwrap_or_default();
            let reloaded = "control --reload-rules\ntrigger --name-match=uinput\n";
            assert_eq!(log, if stays { "" } else { reloaded }, "{name}");
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn the_helpers_never_end_with_the_codes_of_pkexec() {
        for script in [setup_script(), REMOVE_SCRIPT.to_owned()] {
            assert!(!script.contains("exit 126") && !script.contains("exit 127"));
        }
    }

    #[test]
    fn the_policy_is_valid_and_every_action_says_what_it_is_for() {
        let dir = Root::new("policy");
        let path = dir.0.join("policy.xml");
        std::fs::write(&path, POLICY).unwrap();
        let xmllint = Command::new("xmllint").arg("--noout").arg(&path).output();
        match xmllint {
            Ok(out) => assert!(out.status.success(), "{out:?}"),
            Err(e) => panic!("xmllint is needed for this test: {e}"),
        }
        let xpath = |expr: &str| {
            let out = Command::new("xmllint")
                .args(["--xpath", expr])
                .arg(&path)
                .output()
                .unwrap();
            assert!(out.status.success(), "{expr}: {out:?}");
            String::from_utf8(out.stdout)
                .unwrap()
                .trim_end_matches('\n')
                .to_owned()
        };
        assert_eq!(xpath("count(//action)").trim(), "2");
        for (id, helper) in [(SETUP_ACTION, SETUP_HELPER), (REMOVE_ACTION, REMOVE_HELPER)] {
            let action = format!("//action[@id='{id}']");
            let en = xpath(&format!("string({action}/message[not(@xml:lang)])"));
            let de = xpath(&format!("string({action}/message[@xml:lang='de'])"));
            assert!(!en.trim().is_empty() && !de.trim().is_empty(), "{id}");
            assert_ne!(en, de, "{id}");
            let exec = xpath(&format!(
                "string({action}/annotate[@key='org.freedesktop.policykit.exec.path'])"
            ));
            assert_eq!(exec, helper);
            for kind in ["allow_any", "allow_inactive", "allow_active"] {
                assert_eq!(
                    xpath(&format!("string({action}/defaults/{kind})")),
                    "auth_admin"
                );
            }
        }
        assert_eq!(
            xpath(&format!(
                "string(//action[@id='{SETUP_ACTION}']/message[not(@xml:lang)])"
            )),
            "Allow your programs to click and type, so that Always Online can keep you shown as online"
        );
    }

    #[test]
    fn the_paths_belong_together() {
        assert_eq!(
            Path::new(SETUP_HELPER).parent(),
            Some(Path::new(HELPER_DIR))
        );
        assert_eq!(
            Path::new(REMOVE_HELPER).parent(),
            Some(Path::new(HELPER_DIR))
        );
        for text in [&setup_script(), REMOVE_SCRIPT, BOOTSTRAP] {
            assert!(text.contains(HELPER_DIR));
        }
        assert!(setup_script().contains(POLICY_PATH));
        assert!(REMOVE_SCRIPT.contains(POLICY_PATH));
        assert!(setup_script().contains(crate::impulse::UDEV_RULE_PATH));
        assert!(POLICY_PATH.ends_with(&format!(
            "{}.policy",
            "io.github.sirsnolte.tuxhub.always-online"
        )));
    }
}
