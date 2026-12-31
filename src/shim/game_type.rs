use crate::config::{GameTypeSetting, MergedConfig};
use crate::steam::vr_app_ids;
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

/// What `auto` goes by.
#[derive(Debug, Clone)]
pub struct Signals {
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
        Self {
            flat_requested: requests_flat(command),
            listed_as_vr: match app_id {
                Some(id) => vr_app_ids()
                    .map(|ids| ids.contains(&id))
                    .map_err(|e| e.to_string()),
                None => Err("no SteamAppId in the environment".to_string()),
            },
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

/// `auto`: a VR launch needs a VR title and a running SteamVR.
///
/// Anything unclear is flat, which launches the game as it always was.
/// SteamVR is never started on a guess.
fn decide(signals: &Signals) -> Decision {
    if signals.flat_requested {
        return Decision::new(GameType::Flat, "-vrmode none in the command");
    }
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

    fn vr_launch() -> Signals {
        Signals {
            flat_requested: false,
            listed_as_vr: Ok(true),
            steamvr_running: true,
            remote_play: false,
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
