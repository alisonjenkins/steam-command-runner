use super::error::ConfigError;
use super::game::GameConfig;
use super::global::{ExecutionMode, GameTypeSetting, GlobalConfig, HookConfig, OverlayPolicy};
use super::{get_config_path, get_game_config_path};
use crate::shim::resolution::ResolutionRule;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use tracing::debug;

/// Merged configuration for a specific game launch
#[derive(Debug, Clone)]
pub struct MergedConfig {
    /// Steam App ID if known
    pub app_id: Option<u32>,

    /// Game name if configured
    pub name: Option<String>,

    /// Execution mode (native, proton, auto)
    pub mode: ExecutionMode,

    /// Whether launches are VR launches
    pub game_type: GameTypeSetting,

    /// Proton version to use
    pub proton: Option<String>,

    /// Pre-command to prepend
    pub pre_command: Option<String>,

    /// Pre-command for a VR launch, when `vr.pre_command` is configured
    pub vr_pre_command: Option<String>,

    /// Environment variables to set on the process we exec
    pub env: HashMap<String, String>,

    /// Environment variables for the inner game command only, never the compositor
    pub inner_env: HashMap<String, String>,

    /// Additional launch arguments
    pub launch_args: Vec<String>,

    /// Pre-launch hook
    pub pre_launch_hook: Option<HookConfig>,

    /// Post-exit hook
    pub post_exit_hook: Option<HookConfig>,

    /// Whether we're in a Gamescope session
    pub is_gamescope_session: bool,

    /// Gamescope-specific pre_command
    pub gamescope_pre_command: Option<String>,

    /// Skip pre_command in Gamescope
    pub skip_pre_command_in_gamescope: bool,

    /// Arguments to pass to gamescope
    pub gamescope_args: Option<String>,

    /// Whether gamescope is enabled
    pub gamescope_enabled: bool,

    /// Whether shim debug logging is enabled
    pub shim_debug: bool,

    /// Arguments to append to the game command
    pub game_args: Option<String>,

    /// Run the game directly instead of inside gamescope while streaming
    pub stream_bypass_gamescope: bool,

    /// Which Steam overlay builds to keep in `LD_PRELOAD` while streaming
    pub stream_overlay: OverlayPolicy,

    /// Render a streamed game at the client's resolution
    pub stream_set_resolution: bool,

    /// Settings-file rewrites for engines with no resolution argument
    pub stream_resolution_rules: Vec<ResolutionRule>,
}

impl MergedConfig {
    /// Load and merge configuration for a game
    pub fn load(app_id: Option<u32>, config_path: Option<PathBuf>) -> Result<Self, ConfigError> {
        let is_gamescope = is_gamescope_session();
        debug!("Gamescope session: {}", is_gamescope);

        // Load global config
        let global_path = config_path.unwrap_or_else(get_config_path);
        let global = if global_path.exists() {
            debug!("Loading global config from: {}", global_path.display());
            let content = fs::read_to_string(&global_path)?;
            toml::from_str(&content)?
        } else {
            debug!("No global config found, using defaults");
            GlobalConfig::default()
        };

        // Load game-specific config if app_id is provided
        let game = if let Some(id) = app_id {
            let game_path = get_game_config_path(id);
            if game_path.exists() {
                debug!("Loading game config from: {}", game_path.display());
                let content = fs::read_to_string(&game_path)?;
                Some(toml::from_str(&content)?)
            } else {
                debug!("No game config found for app_id: {}", id);
                None
            }
        } else {
            None
        };

        Ok(Self::merge(global, game, is_gamescope, app_id))
    }

    /// Merge global and game configurations
    fn merge(
        global: GlobalConfig,
        game: Option<GameConfig>,
        is_gamescope: bool,
        app_id: Option<u32>,
    ) -> Self {
        let game = game.unwrap_or_default();

        // Merge environment variables (game overrides global)
        let mut env = global.env.clone();
        env.extend(game.env);

        // Same for inner-command env (game overrides global)
        let mut inner_env = global.inner_env.clone();
        inner_env.extend(game.inner_env);

        // Handle pre_command with "inherit" keyword
        let pre_command = inherit(game.pre_command.as_deref(), global.pre_command.as_deref());
        // A gamescope session that skips the flat pre_command skips it here too
        let (vr_base, vr_own) = if is_gamescope && global.gamescope.skip_pre_command {
            (global.gamescope.pre_command.as_deref(), None)
        } else {
            (global.pre_command.as_deref(), game.pre_command.as_deref())
        };
        let vr_pre_command = global.vr.pre_command.as_deref().and_then(|vr| {
            let vr = inherit(Some(vr), vr_base);
            inherit(vr_own, vr.as_deref())
        });

        // Merge hooks (game overrides global)
        let pre_launch_hook = game.hooks.pre_launch.or(global.hooks.pre_launch);
        let post_exit_hook = game.hooks.post_exit.or(global.hooks.post_exit);

        // Gamescope args: game overrides global
        let gamescope_args = game.gamescope_args.or(global.gamescope.args);

        // Gamescope enabled: game overrides global
        let gamescope_enabled = game.gamescope_enabled.unwrap_or(global.gamescope.enabled);

        Self {
            app_id,
            name: game.name,
            mode: game.mode.unwrap_or(global.default_mode),
            game_type: game.game_type,
            proton: game.proton.or(global.default_proton),
            pre_command,
            vr_pre_command,
            env,
            inner_env,
            launch_args: game.launch_args,
            pre_launch_hook,
            post_exit_hook,
            is_gamescope_session: is_gamescope,
            gamescope_pre_command: global.gamescope.pre_command,
            skip_pre_command_in_gamescope: global.gamescope.skip_pre_command,
            gamescope_args,
            gamescope_enabled,
            shim_debug: global.shim_debug,
            game_args: game.game_args.or(global.game_args),
            stream_bypass_gamescope: game
                .stream_bypass_gamescope
                .unwrap_or(global.stream.bypass_gamescope),
            stream_overlay: game.stream_overlay.unwrap_or(global.stream.overlay),
            stream_set_resolution: game
                .stream_set_resolution
                .unwrap_or(global.stream.set_resolution),
            stream_resolution_rules: game.stream_resolution_rules,
        }
    }

    /// Build the `KEY=VALUE` assignments for the inner command's `env` wrapper
    ///
    /// Sorted by key so the emitted command line is deterministic.
    pub fn inner_env_assignments(&self) -> Vec<String> {
        let mut assignments: Vec<String> = self
            .inner_env
            .iter()
            .map(|(key, value)| format!("{}={}", key, value))
            .collect();
        assignments.sort();
        assignments
    }

    /// Get the effective pre_command considering Gamescope session
    pub fn effective_pre_command(&self) -> Option<&str> {
        if self.is_gamescope_session {
            if self.skip_pre_command_in_gamescope {
                self.gamescope_pre_command.as_deref()
            } else {
                self.pre_command.as_deref()
            }
        } else {
            self.pre_command.as_deref()
        }
    }
}

/// Resolve a pre_command against the one it overrides, which "inherit" stands for
fn inherit(own: Option<&str>, base: Option<&str>) -> Option<String> {
    match own {
        Some(cmd) => Some(
            cmd.replace("inherit", base.unwrap_or(""))
                .trim()
                .to_string(),
        ),
        None => base.map(str::to_string),
    }
}

/// Check if running in a Gamescope session or if the wrapper script is handling gamescope
fn is_gamescope_session() -> bool {
    // Check if we're inside a gamescope session
    let in_gamescope = std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_lowercase() == "gamescope")
        .unwrap_or(false);

    // Check if the wrapper script is handling gamescope for us
    let wrapper_handling = std::env::var("STEAM_CMD_RUNNER_GAMESCOPE_HANDLED").is_ok();

    in_gamescope || wrapper_handling
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn vr_pre_command(global: &str, game: &str) -> Option<String> {
        let global = toml::from_str(global).unwrap();
        let game = toml::from_str(game).unwrap();
        MergedConfig::merge(global, Some(game), false, None).vr_pre_command
    }

    #[test]
    fn test_vr_pre_command_resolution() {
        let global = "pre_command = 'g'\n[vr]\npre_command = 'pin inherit'";
        let cases = [
            (global, "", Some("pin g")),
            (global, "pre_command = 'own'", Some("own")),
            (global, "pre_command = 'own inherit'", Some("own pin g")),
            ("[vr]\npre_command = 'pin inherit'", "", Some("pin")),
            ("[vr]\npre_command = 'pin'", "", Some("pin")),
            ("pre_command = 'g'", "", None),
        ];
        for (global, game, expected) in cases {
            assert_eq!(
                vr_pre_command(global, game).as_deref(),
                expected,
                "{global} / {game}"
            );
        }
    }

    #[test]
    fn test_vr_pre_command_leaves_out_what_a_gamescope_session_skips() {
        let game = "pre_command = 'own inherit'";
        let cases = [
            ("", "", Some("pin")),
            ("", game, Some("pin")),
            ("[gamescope]\npre_command = 'gs'", game, Some("pin gs")),
            (
                "[gamescope]\nskip_pre_command = false",
                game,
                Some("own pin g"),
            ),
        ];
        for (gamescope, game, expected) in cases {
            let global =
                format!("pre_command = 'g'\n[vr]\npre_command = 'pin inherit'\n{gamescope}");
            let merged = MergedConfig::merge(
                toml::from_str(&global).unwrap(),
                Some(toml::from_str(game).unwrap()),
                true,
                None,
            );
            assert_eq!(
                merged.vr_pre_command.as_deref(),
                expected,
                "{global} / {game}"
            );
        }
    }

    #[test]
    fn test_vr_settings_leave_the_flat_pre_command_alone() {
        let global =
            toml::from_str("pre_command = 'g'\n[vr]\npre_command = 'pin inherit'").unwrap();
        let merged = MergedConfig::merge(global, None, false, None);
        assert_eq!(merged.pre_command.as_deref(), Some("g"));
        assert_eq!(merged.game_type, GameTypeSetting::Auto);
    }

    #[test]
    fn test_game_type_parses_from_toml() {
        for (value, expected) in [
            ("auto", GameTypeSetting::Auto),
            ("vr", GameTypeSetting::Vr),
            ("flat", GameTypeSetting::Flat),
        ] {
            let game: GameConfig = toml::from_str(&format!("game_type = '{value}'")).unwrap();
            assert_eq!(game.game_type, expected);
        }
    }

    #[test]
    fn test_inner_env_merges_game_over_global() {
        let global = GlobalConfig {
            inner_env: env_map(&[("MANGOHUD", "1"), ("ENABLE_VKBASALT", "1")]),
            ..Default::default()
        };
        let game = GameConfig {
            inner_env: env_map(&[("MANGOHUD", "0")]),
            ..Default::default()
        };

        let merged = MergedConfig::merge(global, Some(game), false, None);

        assert_eq!(
            merged.inner_env.get("MANGOHUD").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            merged.inner_env.get("ENABLE_VKBASALT").map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn test_inner_env_is_kept_out_of_env() {
        let global = GlobalConfig {
            env: env_map(&[("DXVK_ASYNC", "1")]),
            inner_env: env_map(&[("MANGOHUD", "1")]),
            ..Default::default()
        };

        let merged = MergedConfig::merge(global, None, false, None);

        assert!(!merged.env.contains_key("MANGOHUD"));
        assert!(!merged.inner_env.contains_key("DXVK_ASYNC"));
    }

    #[test]
    fn test_inner_env_assignments_are_sorted() {
        let global = GlobalConfig {
            inner_env: env_map(&[("MANGOHUD", "1"), ("ENABLE_VKBASALT", "1"), ("A", "b")]),
            ..Default::default()
        };

        let merged = MergedConfig::merge(global, None, false, None);

        assert_eq!(
            merged.inner_env_assignments(),
            vec!["A=b", "ENABLE_VKBASALT=1", "MANGOHUD=1"]
        );
    }

    #[test]
    fn test_stream_settings_default_to_bypass_and_auto() {
        let merged = MergedConfig::merge(GlobalConfig::default(), None, false, None);

        assert!(merged.stream_bypass_gamescope);
        assert_eq!(merged.stream_overlay, OverlayPolicy::Auto);
    }

    #[test]
    fn test_game_overrides_stream_settings() {
        let game = GameConfig {
            stream_bypass_gamescope: Some(false),
            stream_overlay: Some(OverlayPolicy::Both),
            ..Default::default()
        };

        let merged = MergedConfig::merge(GlobalConfig::default(), Some(game), false, None);

        assert!(!merged.stream_bypass_gamescope);
        assert_eq!(merged.stream_overlay, OverlayPolicy::Both);
    }

    #[test]
    fn test_stream_settings_parse_from_toml() {
        let global: GlobalConfig =
            toml::from_str("[stream]\nbypass_gamescope = false\noverlay = \"x86_64\"\n").unwrap();
        let game: GameConfig = toml::from_str("stream_overlay = \"i386\"\n").unwrap();

        let merged = MergedConfig::merge(global, Some(game), false, None);

        assert!(!merged.stream_bypass_gamescope);
        assert_eq!(merged.stream_overlay, OverlayPolicy::I386);
    }

    #[test]
    fn test_set_resolution_falls_back_to_global() {
        let global: GlobalConfig = toml::from_str("[stream]\nset_resolution = false\n").unwrap();
        let merged = MergedConfig::merge(global.clone(), None, false, None);
        assert!(!merged.stream_set_resolution);

        let game: GameConfig = toml::from_str("stream_set_resolution = true\n").unwrap();
        let merged = MergedConfig::merge(global, Some(game), false, None);
        assert!(merged.stream_set_resolution);

        let merged = MergedConfig::merge(GlobalConfig::default(), None, false, None);
        assert!(merged.stream_set_resolution);
    }

    #[test]
    fn test_resolution_rules_parse_from_toml() {
        let game: GameConfig = toml::from_str(
            "[[stream_resolution_rules]]\n\
             file = \"{prefix}/settings.config\"\n\
             pattern = '(x = )\\d+'\n\
             replacement = \"${1}{width}\"\n",
        )
        .unwrap();
        let merged = MergedConfig::merge(GlobalConfig::default(), Some(game), false, None);

        assert_eq!(merged.stream_resolution_rules.len(), 1);
        assert_eq!(
            merged.stream_resolution_rules[0].file,
            "{prefix}/settings.config"
        );
        assert_eq!(merged.stream_resolution_rules[0].pattern, r"(x = )\d+");
        assert_eq!(merged.stream_resolution_rules[0].replacement, "${1}{width}");
    }

    #[test]
    fn test_inner_env_assignments_empty_by_default() {
        let merged = MergedConfig::merge(GlobalConfig::default(), None, false, None);

        assert!(merged.inner_env_assignments().is_empty());
    }
}
