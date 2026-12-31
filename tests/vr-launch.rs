//! Drives the real shim, invoked as `gamescope`, with a stand-in for the game.

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use tempfile::TempDir;

#[path = "support/app_info_shard.rs"]
mod app_info_shard;
use app_info_shard::{shard, Node};

const APP_ID: &str = "615120";

struct Launch {
    /// The command line the game was started with, pre_command included.
    ran: String,
    log: String,
}

struct Host {
    home: TempDir,
}

impl Host {
    fn new(global: &str, game: &str) -> Self {
        let host = Self {
            home: TempDir::new().unwrap(),
        };
        let config = host.path(".config/steam-command-runner");
        fs::create_dir_all(config.join("games")).unwrap();
        fs::write(config.join("config.toml"), global).unwrap();
        fs::write(config.join(format!("games/{APP_ID}.toml")), game).unwrap();

        // <name>_Data beside <name>.exe is how a Unity game is recognised.
        fs::create_dir_all(host.path("game/Compound_Data")).unwrap();
        fs::write(host.path("game/Compound.exe"), "MZ").unwrap();

        host.script("record", "echo \"$@\" > \"$HOME/ran\"");
        host.script("vr-wrapper", "exec \"$HOME/record\" vr-wrapper \"$@\"");
        host.script("flat-wrapper", "exec \"$HOME/record\" flat-wrapper \"$@\"");
        symlink(
            env!("CARGO_BIN_EXE_steam-command-runner"),
            host.path("gamescope"),
        )
        .unwrap();
        host
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.home.path().join(relative)
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.path(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn with_steam_metadata(self, info: Vec<(&'static str, Node)>) -> Self {
        let cache = self.path(".steam/steam/appcache/appinfo");
        fs::create_dir_all(&cache).unwrap();
        fs::write(
            cache.join("appinfo_00.vdf"),
            shard(vec![(APP_ID.parse().unwrap(), Node::Map(info))]),
        )
        .unwrap();
        self
    }

    fn launch_into_a_vr_stream(&self) -> Launch {
        self.launch_with(&[])
    }

    fn launch_with(&self, arguments: &[&str]) -> Launch {
        let status = Command::new(self.path("gamescope"))
            .arg("--")
            .arg(self.path("game/Compound.exe"))
            .args(arguments)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home.path())
            .env("SteamAppId", APP_ID)
            .env("StreamForOpenVR", "1")
            .env("SteamStreamingMaximumResolution", "1280x720")
            .status()
            .unwrap();
        let read = |name| fs::read_to_string(self.path(name)).unwrap_or_default();
        let launch = Launch {
            ran: read("ran"),
            log: read(".steam-command-runner-shim.log"),
        };
        assert!(status.success(), "shim failed: {status}\n{}", launch.log);
        launch
    }
}

const WRAPPERS: &str = r#"
pre_command = "sh -c 'exec \"$HOME/flat-wrapper\" \"$@\"' sh"
[vr]
pre_command = "sh -c 'exec \"$HOME/vr-wrapper\" \"$@\"' sh"
"#;

#[test]
fn a_vr_game_gets_the_vr_wrapper_and_no_desktop_resolution() {
    let launch = Host::new(WRAPPERS, "game_type = \"vr\"").launch_into_a_vr_stream();

    assert!(launch.ran.starts_with("vr-wrapper "), "{}", launch.ran);
    assert!(
        launch.ran.trim_end().ends_with("Compound.exe"),
        "a VR game must get no resolution arguments: {}",
        launch.ran
    );
    assert!(launch.log.contains("VR game"), "{}", launch.log);
}

#[test]
fn a_flat_game_in_the_same_stream_is_launched_as_before() {
    let launch = Host::new(WRAPPERS, "game_type = \"flat\"").launch_into_a_vr_stream();

    assert!(launch.ran.starts_with("flat-wrapper "), "{}", launch.ran);
    assert!(launch.ran.contains("-screen-width 1280"), "{}", launch.ran);
    assert!(launch.log.contains("flat game"), "{}", launch.log);
}

#[test]
fn a_vr_only_game_is_recognised_without_configuration_or_steamvr() {
    let launch = Host::new(WRAPPERS, "")
        .with_steam_metadata(vec![(
            "common",
            Node::Map(vec![("onlyvrsupport", Node::Number(1))]),
        )])
        .launch_into_a_vr_stream();

    assert!(launch.ran.starts_with("vr-wrapper "), "{}", launch.ran);
    assert!(launch.log.contains("only runs in VR"), "{}", launch.log);
}

#[test]
fn a_mixed_game_is_told_by_the_launch_entry_steam_used() {
    let entry = |arguments, kind| {
        Node::Map(vec![
            ("executable", Node::Text("Compound.exe")),
            ("arguments", Node::Text(arguments)),
            ("type", Node::Text(kind)),
        ])
    };
    let launch = Node::Map(vec![("0", entry("", "default")), ("1", entry("-vr", "vr"))]);
    let host = Host::new(WRAPPERS, "")
        .with_steam_metadata(vec![("config", Node::Map(vec![("launch", launch)]))]);

    let vr = host.launch_with(&["-vr"]);
    assert!(vr.ran.starts_with("vr-wrapper "), "{}", vr.log);
    let flat = host.launch_with(&[]);
    assert!(flat.ran.starts_with("flat-wrapper "), "{}", flat.log);
}

#[test]
fn unreadable_metadata_is_named_in_the_log() {
    let host = Host::new(WRAPPERS, "").with_steam_metadata(vec![]);
    let cache = host.path(".steam/steam/appcache/appinfo/appinfo_00.vdf");
    fs::write(
        cache,
        "a newer format, longer than the forty-four byte header",
    )
    .unwrap();
    let launch = host.launch_into_a_vr_stream();

    assert!(launch.ran.starts_with("flat-wrapper "), "{}", launch.ran);
    assert!(launch.log.contains("appinfo_00.vdf"), "{}", launch.log);
}
