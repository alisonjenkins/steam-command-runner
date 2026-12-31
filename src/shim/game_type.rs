use super::launch_entry::launched_as;
use crate::config::{GameTypeSetting, MergedConfig};
use crate::steam::{app_info, vr_app_ids};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::Path;

/// SteamVR is up, and will take a game, once both of these run.
const STEAMVR_PROCESSES: [&str; 2] = ["vrserver", "vrcompositor"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameType {
    Vr,
    Flat,
}

/// What a launch is, and why, for the decision line in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub game_type: GameType,
    pub reason: String,
}

impl Decision {
    fn new(game_type: GameType, reason: impl Into<String>) -> Self {
        Self {
            game_type,
            reason: reason.into(),
        }
    }
}

/// What Steam's cached metadata says about a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metadata {
    pub vr_only: bool,
    /// The kind of launch entry the command came from, when it can be told.
    pub launched_as: Option<GameType>,
}

/// What `auto` goes by.
#[derive(Debug, Clone)]
pub struct Signals {
    /// What Steam's metadata says about the launch, or why it says nothing.
    pub metadata: Result<Metadata, String>,
    /// The game was asked to run flat with `-vrmode none`.
    pub flat_requested: bool,
    /// Whether Steam lists the game as a VR title, or why that is unknown.
    pub listed_as_vr: Result<bool, String>,
    pub steamvr_running: bool,
    /// The launch comes from a Remote Play client, which shows a flat screen.
    pub remote_play: bool,
}

impl Signals {
    fn read(app_id: Option<u32>, command: &[String]) -> Self {
        let app_id = app_id.ok_or_else(|| "no SteamAppId in the environment".to_string());
        Self {
            metadata: app_id
                .clone()
                .and_then(|id| app_info(id).map_err(|e| e.to_string()))
                .map(|info| Metadata {
                    vr_only: info.vr_only,
                    launched_as: launched_as(&info.launch, command),
                }),
            flat_requested: requests_flat(command),
            listed_as_vr: app_id.and_then(|id| {
                vr_app_ids()
                    .map(|ids| ids.contains(&id))
                    .map_err(|e| e.to_string())
            }),
            steamvr_running: steamvr_running(Path::new("/proc")),
            remote_play: env::var("SteamStreaming").is_ok_and(|v| v == "1"),
        }
    }
}

/// Decide whether this launch is a VR launch.
pub fn detect(config: Option<&MergedConfig>, app_id: Option<u32>, command: &[String]) -> Decision {
    match config.map(|c| c.game_type).unwrap_or_default() {
        GameTypeSetting::Vr => Decision::new(GameType::Vr, "game_type is set"),
        GameTypeSetting::Flat => Decision::new(GameType::Flat, "game_type is set"),
        GameTypeSetting::Auto => decide(&Signals::read(app_id, command)),
    }
}

/// `auto`: Steam's metadata decides where it can, and otherwise a VR launch
/// needs a VR title and a running SteamVR.
///
/// Anything unclear is flat, which launches the game as it always was.
/// SteamVR is never started on a guess.
fn decide(signals: &Signals) -> Decision {
    let metadata = signals.metadata.as_ref().ok();
    let launched_as = metadata.and_then(|m| m.launched_as);
    if metadata.is_some_and(|m| m.vr_only) {
        return Decision::new(GameType::Vr, "it only runs in VR");
    }
    if signals.flat_requested {
        return Decision::new(GameType::Flat, "-vrmode none in the command");
    }
    if launched_as == Some(GameType::Flat) {
        return Decision::new(GameType::Flat, "started from a flat launch entry");
    }
    if launched_as == Some(GameType::Vr) && !signals.remote_play {
        return Decision::new(GameType::Vr, "started from a VR launch entry");
    }
    let mut decision = decide_from_steamvr(signals);
    if let Err(e) = &signals.metadata {
        decision.reason += &format!("; Steam's metadata is unknown: {e}");
    }
    decision
}

fn decide_from_steamvr(signals: &Signals) -> Decision {
    match &signals.listed_as_vr {
        Err(e) => return Decision::new(GameType::Flat, format!("VR titles unknown: {e}")),
        Ok(false) => return Decision::new(GameType::Flat, "not in Steam's list of VR titles"),
        Ok(true) => {}
    }
    if signals.remote_play {
        return Decision::new(GameType::Flat, "VR title, but streamed by Remote Play");
    }
    if !signals.steamvr_running {
        return Decision::new(GameType::Flat, "VR title, but SteamVR is not running");
    }
    Decision::new(GameType::Vr, "VR title, and SteamVR is running")
}

fn requests_flat(command: &[String]) -> bool {
    command.windows(2).any(|pair| {
        matches!(pair, [flag, value]
            if flag.eq_ignore_ascii_case("-vrmode") && value.eq_ignore_ascii_case("none"))
    })
}

/// Read from the process list, because an OpenVR client could start SteamVR.
fn steamvr_running(proc: &Path) -> bool {
    let Ok(entries) = fs::read_dir(proc) else {
        return false;
    };
    let running: HashSet<String> = entries
        .flatten()
        .filter_map(|entry| fs::read_to_string(entry.path().join("comm")).ok())
        .map(|name| name.trim_end().to_string())
        .collect();
    STEAMVR_PROCESSES.iter().all(|name| running.contains(*name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(vr_only: bool, launched_as: Option<GameType>) -> Result<Metadata, String> {
        Ok(Metadata {
            vr_only,
            launched_as,
        })
    }

    /// Nothing but Steam's metadata points at VR.
    fn flat_launch() -> Signals {
        Signals {
            listed_as_vr: Err("could not read x".to_string()),
            steamvr_running: false,
            ..vr_launch()
        }
    }

    fn vr_launch() -> Signals {
        Signals {
            metadata: metadata(false, None),
            flat_requested: false,
            listed_as_vr: Ok(true),
            steamvr_running: true,
            remote_play: false,
        }
    }

    #[test]
    fn metadata_decides_before_steamvr_does() {
        let vr = Some(GameType::Vr);
        let flat = Some(GameType::Flat);
        let with = |metadata, signals: Signals| Signals {
            metadata,
            ..signals
        };
        let streamed = |signals: Signals| Signals {
            remote_play: true,
            ..signals
        };
        let cases = [
            (
                with(metadata(true, None), streamed(flat_launch())),
                GameType::Vr,
                "only runs in VR",
            ),
            (
                with(metadata(false, vr), flat_launch()),
                GameType::Vr,
                "VR launch entry",
            ),
            (
                with(metadata(false, vr), streamed(vr_launch())),
                GameType::Flat,
                "Remote Play",
            ),
            (
                with(metadata(false, flat), vr_launch()),
                GameType::Flat,
                "flat launch entry",
            ),
            (
                Signals {
                    flat_requested: true,
                    ..with(metadata(false, vr), vr_launch())
                },
                GameType::Flat,
                "-vrmode none",
            ),
            (
                with(Err("bad shard".to_string()), vr_launch()),
                GameType::Vr,
                "SteamVR is running; Steam's metadata is unknown: bad shard",
            ),
        ];
        for (signals, game_type, reason) in cases {
            let decision = decide(&signals);
            assert_eq!(decision.game_type, game_type, "{signals:?}");
            assert!(decision.reason.contains(reason), "{}", decision.reason);
        }
    }

    #[test]
    fn auto_is_vr_only_when_every_signal_agrees() {
        let cases = [
            (vr_launch(), GameType::Vr, "SteamVR is running"),
            (
                Signals {
                    flat_requested: true,
                    ..vr_launch()
                },
                GameType::Flat,
                "-vrmode none",
            ),
            (
                Signals {
                    listed_as_vr: Ok(false),
                    ..vr_launch()
                },
                GameType::Flat,
                "not in Steam's list",
            ),
            (
                Signals {
                    listed_as_vr: Err("could not read x".to_string()),
                    ..vr_launch()
                },
                GameType::Flat,
                "could not read x",
            ),
            (
                Signals {
                    remote_play: true,
                    ..vr_launch()
                },
                GameType::Flat,
                "Remote Play",
            ),
            (
                Signals {
                    steamvr_running: false,
                    ..vr_launch()
                },
                GameType::Flat,
                "SteamVR is not running",
            ),
        ];
        for (signals, game_type, reason) in cases {
            let decision = decide(&signals);
            assert_eq!(decision.game_type, game_type, "{signals:?}");
            assert!(decision.reason.contains(reason), "{}", decision.reason);
        }
    }

    fn command(args: &str) -> Vec<String> {
        args.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn only_vrmode_none_asks_for_flat() {
        assert!(requests_flat(&command("game.exe -silent -vrmode none")));
        assert!(requests_flat(&command("game.exe -VRMode None -x")));
        assert!(!requests_flat(&command("game.exe -vrmode openvr")));
        assert!(!requests_flat(&command("game.exe none -vrmode")));
        assert!(!requests_flat(&command("game.exe")));
    }

    fn proc_with(names: &[&str]) -> tempfile::TempDir {
        let proc = tempfile::TempDir::new().unwrap();
        for (pid, name) in names.iter().enumerate() {
            let dir = proc.path().join(pid.to_string());
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("comm"), format!("{name}\n")).unwrap();
        }
        proc
    }

    #[test]
    fn steamvr_runs_once_server_and_compositor_do() {
        let up = proc_with(&["steam", "vrserver", "vrcompositor"]);
        let starting = proc_with(&["steam", "vrserver"]);
        let closing = proc_with(&["vrcompositor"]);
        let launcher_only = proc_with(&["vrserver", "vrcompositor-la"]);
        assert!(steamvr_running(up.path()));
        assert!(!steamvr_running(starting.path()));
        assert!(!steamvr_running(closing.path()));
        assert!(!steamvr_running(launcher_only.path()));
        assert!(!steamvr_running(Path::new("/nonexistent")));
    }
}
