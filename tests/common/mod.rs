//! Runs the tool as separate processes with their own XDG directories, so
//! nothing touches the real session.

// Not every test file needs every helper.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_tuxhub-always-online");

/// Isolated home, XDG directories and a short runtime directory (socket
/// paths are limited to 108 bytes).
pub struct Env {
    pub root: PathBuf,
    pub runtime: PathBuf,
}

impl Env {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tag = format!("{}-{n}", std::process::id());
        let root = std::env::temp_dir().join(format!("tuxhub-tao-{name}-{tag}"));
        let user_run = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
        let runtime = if user_run.is_dir() {
            user_run.join(format!("tao-{tag}"))
        } else {
            root.join("run")
        };
        for dir in [&root, &runtime] {
            let _ = std::fs::remove_dir_all(dir);
            std::fs::create_dir_all(dir).unwrap();
        }
        Self { root, runtime }
    }

    pub fn socket(&self) -> PathBuf {
        self.runtime.join("tuxhub/always-online.sock")
    }

    pub fn command(&self) -> Command {
        let mut cmd = Command::new(EXE);
        cmd.env("HOME", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("TUXHUB_ALWAYS_ONLINE_TEST_ROOT", self.system())
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    pub fn spawn_daemon(&self) -> Guard {
        Guard(self.command().arg("daemon").spawn().unwrap())
    }

    /// Starts the service and waits for its socket.
    pub fn daemon(&self) -> Guard {
        let guard = self.spawn_daemon();
        let deadline = Instant::now() + Duration::from_secs(5);
        while UnixStream::connect(self.socket()).is_err() {
            assert!(Instant::now() < deadline, "the service did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        guard
    }

    pub fn connect(&self) -> Conn {
        let stream = UnixStream::connect(self.socket()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        Conn {
            reader: BufReader::new(stream.try_clone().unwrap()),
            stream,
            next: 0,
            notes: Vec::new(),
        }
    }

    /// Stands in for `/` for the password prompts: no test reaches polkit.
    pub fn system(&self) -> PathBuf {
        self.root.join("system")
    }

    /// A fake pkexec that records its arguments and ends with `code`.
    pub fn fake_pkexec(&self, code: i32) {
        use std::os::unix::fs::PermissionsExt;
        let bin = self.system().join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let log = self.system().join("pkexec.log");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\ncat > /dev/null\nexit {code}\n",
            log.display()
        );
        std::fs::write(bin.join("pkexec"), script).unwrap();
        std::fs::set_permissions(bin.join("pkexec"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }

    /// Arguments of every pkexec call, one per line.
    pub fn pkexec_log(&self) -> String {
        std::fs::read_to_string(self.system().join("pkexec.log")).unwrap_or_default()
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config/tuxhub-always-online/config.json")
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.runtime);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Kills a process that a failed test left running.
pub struct Guard(pub Child);

impl Guard {
    pub fn exits_within(&mut self, timeout: Duration) -> Option<std::process::ExitStatus> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(status) = self.0.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A connection to the service that keeps the notifications it skips.
pub struct Conn {
    pub stream: UnixStream,
    pub reader: BufReader<UnixStream>,
    pub next: u64,
    pub notes: Vec<Value>,
}

impl Conn {
    pub fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap()),
        }
    }

    /// The answer as `Ok(result)` or `Err(error object)`.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.next += 1;
        let id = self.next;
        writeln!(
            self.stream,
            "{}",
            json!({ "id": id, "method": method, "params": params })
        )
        .unwrap();
        loop {
            let msg = self.read().expect("connection closed");
            if msg.get("id") == Some(&json!(id)) {
                return match msg.get("error") {
                    Some(e) => Err(e.clone()),
                    None => Ok(msg["result"].clone()),
                };
            }
            self.notes.push(msg);
        }
    }

    pub fn hello(&mut self) -> Value {
        self.call(
            "hello",
            json!({ "protocol": 1, "client": "test", "locale": "en" }),
        )
        .unwrap()
    }

    /// Notifications named `method` received within `wait`.
    pub fn notes(&mut self, method: &str, wait: Duration) -> Vec<Value> {
        self.stream.set_read_timeout(Some(wait)).unwrap();
        while let Some(msg) = self.read() {
            self.notes.push(msg);
        }
        self.stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        self.notes
            .iter()
            .filter(|n| n["method"] == method)
            .map(|n| n["params"].clone())
            .collect()
    }
}
