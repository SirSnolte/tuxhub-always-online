//! Keeps Discord, Steam and other apps from setting you to away while you are
//! at the computer, by sending a harmless input event at a fixed interval.

use tuxhub_tool_kit::{Text, Tool};

pub mod access;
pub mod backup;
pub mod config;
pub mod daemon;
pub mod engine;
pub mod impulse;
pub mod live;
pub mod schedule;

pub static TOOL: Tool = Tool {
    id: "always-online",
    exe: "tuxhub-always-online",
    app_id: "io.github.sirsnolte.TuxhubAlwaysOnline",
    name: "Always Online",
    version: env!("CARGO_PKG_VERSION"),
    source_dir: env!("CARGO_MANIFEST_DIR"),
    generic_name: Text {
        en: "Stay online",
        de: "Online bleiben",
    },
    comment: Text {
        en: "Keeps Discord, Steam and other apps from setting you to away",
        de: "Hält Discord, Steam und andere Programme davon ab, dich auf Abwesend zu setzen",
    },
    categories: "Utility;Game;",
    keywords: "discord;steam;away;idle;afk;online;status;",
    install_folder: None,
};

#[cfg(test)]
mod tests {
    use super::TOOL;

    #[test]
    fn the_names_follow_the_conventions() {
        assert_eq!(TOOL.exe, "tuxhub-always-online");
        assert_eq!(TOOL.app_id, "io.github.sirsnolte.TuxhubAlwaysOnline");
        assert_eq!(TOOL.id, "always-online");
        assert!(TOOL.config_dir().unwrap().ends_with(TOOL.exe));
    }
}
