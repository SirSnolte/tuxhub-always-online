use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use tuxhub_always_online::access::{self, Outcome, Prompt};
use tuxhub_always_online::{backup, client, daemon, integration, window};

/// Keeps Discord, Steam and other apps from setting you to away while you are
/// at the computer, by sending a harmless input event at a fixed interval.
/// Without a command, the window opens.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the background service in the foreground
    Daemon,
    /// Show the current state
    Status,
    /// Start keeping you online
    On,
    /// Stop keeping you online
    Off,
    /// Send one impulse now, whatever the switch and the schedule say
    Test,
    /// Grant access to /dev/uinput once (asks for the administrator password)
    Setup,
    /// Back up or restore the settings
    Backup {
        #[command(subcommand)]
        action: BackupAction,
    },
    /// Install for the current user from the extracted release folder
    Install {
        /// Install even if tuxhub already manages an installation
        #[arg(long)]
        force: bool,
    },
    /// Remove the installation, the launcher and the login entry
    Uninstall {
        /// Also remove the settings
        #[arg(long)]
        purge: bool,
    },
}

#[derive(Subcommand)]
enum BackupAction {
    /// Write the chosen groups into a new or an empty private folder
    Export {
        dir: PathBuf,
        /// Comma-separated groups: only settings exists
        #[arg(long, value_delimiter = ',')]
        groups: Option<Vec<String>>,
    },
    /// Replace the chosen groups with those of a backup folder
    Import {
        dir: PathBuf,
        /// Comma-separated groups: only settings exists
        #[arg(long, value_delimiter = ',')]
        groups: Option<Vec<String>>,
    },
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        None => window::run(),
        Some(cmd) => run(cmd),
    };
    if let Err(e) = result {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn run(cmd: Command) -> io::Result<()> {
    match cmd {
        Command::Daemon => {
            if !daemon::run()? {
                eprintln!("The service is already running.");
            }
            Ok(())
        }
        Command::Status => print_status(),
        Command::On => set(true),
        Command::Off => set(false),
        Command::Test => {
            client::request("impulse.test", Value::Null)?;
            println!("Sent one impulse.");
            Ok(())
        }
        Command::Setup => {
            let system = access::System::current();
            println!(
                "Your system will ask for your password to let Always Online keep you shown as online."
            );
            if system.prompt() == Prompt::First {
                println!("This first time, the window shows a technical command instead.");
            }
            match system.setup()? {
                Outcome::Done => println!("Access to /dev/uinput is set up."),
                Outcome::Cancelled => println!("Cancelled; nothing changed."),
            }
            Ok(())
        }
        Command::Backup { action } => run_backup(action),
        Command::Install { force } => {
            let dir = integration::install(force)?;
            println!("Installed to {}.", dir.display());
            println!("Always Online is in the application menu and starts at login.");
            println!(
                "It stays off until you switch it on; run `{} on` or use the window.",
                integration::EXE_NAME
            );
            println!("tuxhub detects this installation automatically.");
            Ok(())
        }
        Command::Uninstall { purge } => {
            for path in integration::uninstall(purge)? {
                println!("Removed {}", path.display());
            }
            remove_system_files()
        }
    }
}

/// Removes the polkit policy and the helpers the setup installed. The udev
/// rule stays, since the other tuxhub tools share it. A closed password window
/// keeps the files and is no error.
fn remove_system_files() -> io::Result<()> {
    let system = access::System::current();
    if !system.installed() {
        return Ok(());
    }
    println!("Your system will ask for your password to remove the system files of Always Online.");
    match system.remove()? {
        Some(Outcome::Done) => println!("Removed {}", access::HELPER_DIR),
        Some(Outcome::Cancelled) => println!(
            "Cancelled; the system files were kept ({} and {}).",
            access::HELPER_DIR,
            access::POLICY_PATH
        ),
        None => {}
    }
    Ok(())
}

/// Goes through the running service, so that it uses the restored settings
/// at once, and works on the files directly if none runs.
fn run_backup(action: BackupAction) -> io::Result<()> {
    let (method, dir, groups) = match action {
        BackupAction::Export { dir, groups } => ("backup.export", dir, groups),
        BackupAction::Import { dir, groups } => ("backup.import", dir, groups),
    };
    let dir = std::path::absolute(dir)?;
    if method == "backup.export" && !dir.exists() {
        backup::create_private_dir(&dir)?;
    }
    let params = json!({ "dir": dir, "groups": groups });
    let result = match client::connect() {
        Ok(stream) => client::request_on(&stream, method, params)?,
        Err(_) => daemon::backup_offline(method, &params)?,
    };
    if method == "backup.export" {
        println!("Exported to {}.", dir.display());
    } else {
        let applied: Vec<&str> = result["applied"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        println!("Restored: {}", applied.join(", "));
    }
    Ok(())
}

fn set(enabled: bool) -> io::Result<()> {
    client::request("config.set", json!({ "enabled": enabled }))?;
    print_status()
}

fn print_status() -> io::Result<()> {
    let s = client::request("status", Value::Null)?;
    let cfg = client::request("config.get", Value::Null)?;
    let state = s["state"].as_str().unwrap_or("unknown");
    println!("State:     {}", describe(state));
    if let Some(n) = s["next_in_s"].as_u64() {
        println!("Next:      in {}", duration(n));
    }
    if let Some(n) = s["run_elapsed_s"].as_u64() {
        println!("Running:   {}", duration(n));
    }
    println!(
        "Interval:  {}",
        duration(cfg["interval_s"].as_u64().unwrap_or(0))
    );
    println!("Impulse:   {}", cfg["impulse"].as_str().unwrap_or_default());
    match cfg["max_hours"].as_u64() {
        Some(0) | None => println!("Longest:   no limit"),
        Some(h) => println!("Longest:   {h} h"),
    }
    if cfg["schedule_enabled"] == json!(true) {
        match s["schedule_change_in_min"].as_u64() {
            Some(m) if s["schedule_active"] == json!(true) => {
                println!("Schedule:  inside a window, ends in {}", duration(m * 60));
            }
            Some(m) => println!("Schedule:  outside, next window in {}", duration(m * 60)),
            None => println!("Schedule:  never changes"),
        }
    } else {
        println!("Schedule:  off, always");
    }
    println!("Sent:      {}", s["sent"]);
    if let Some(e) = s["last_error"].as_str() {
        println!("Problem:   {e}");
    }
    Ok(())
}

fn describe(state: &str) -> &str {
    match state {
        "off" => "off",
        "outside" => "on, outside the schedule",
        "paused" => "paused, the longest run is over",
        "sending" => "on, sending impulses",
        "no_access" => "on, but no impulse can be sent",
        other => other,
    }
}

/// `4 min 20 s` style text for a number of seconds.
fn duration(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    match (h, m, s) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_durations() {
        assert_eq!(duration(0), "0 s");
        assert_eq!(duration(45), "45 s");
        assert_eq!(duration(240), "4 min");
        assert_eq!(duration(260), "4 min 20 s");
        assert_eq!(duration(3600), "1 h");
        assert_eq!(duration(3600 + 125), "1 h 2 min");
        assert_eq!(duration(5 * 3600 + 30 * 60), "5 h 30 min");
    }

    #[test]
    fn describes_every_state() {
        for s in ["off", "outside", "paused", "sending", "no_access"] {
            assert!(!describe(s).is_empty());
        }
        assert_eq!(describe("something else"), "something else");
    }
}
