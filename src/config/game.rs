use super::global::{ExecutionMode, GameTypeSetting, HooksConfig, OverlayPolicy};
use crate::shim::resolution::ResolutionRule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Per-game configuration, overrides global settings
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct GameConfig {
    /// Display name for logging/debugging
    #[serde(default)]
    pub name: Option<String>,

    /// Override execution mode for this game
    #[serde(default)]
    pub mode: Option<ExecutionMode>,

    /// Whether this game's launches are VR launches (default: auto)
    #[serde(default)]
    pub game_type: GameTypeSetting,

    /// Specific Proton version (overrides global default)
    #[serde(default)]
    pub proton: Option<String>,

    /// Override/extend pre_command
    /// Use "inherit" to include global pre_command, or specify full command
    #[serde(default)]
    pub pre_command: Option<String>,

    /// Per-game environment variables (merged with global, game takes precedence)
    #[serde(default)]
    pub env: HashMap<String, String>,

    /// Per-game inner-command environment variables (see `GlobalConfig::inner_env`)
    #[serde(default)]
    pub inner_env: HashMap<String, String>,

    /// Game-specific launch arguments
    #[serde(default)]
    pub launch_args: Vec<String>,

    /// Game-specific hooks (override global hooks)
    #[serde(default)]
    pub hooks: HooksConfig,

    /// Game-specific gamescope arguments (overrides global)
    #[serde(default)]
    pub gamescope_args: Option<String>,

    /// Whether to enable gamescope for this game (overrides global)
    #[serde(default)]
    pub gamescope_enabled: Option<bool>,

    /// Arguments to append to the game command
    #[serde(default)]
    pub game_args: Option<String>,

    /// Override `stream.bypass_gamescope` for this game
    #[serde(default)]
    pub stream_bypass_gamescope: Option<bool>,

    /// Override `stream.overlay` for this game
    #[serde(default)]
    pub stream_overlay: Option<OverlayPolicy>,

    /// Override `stream.set_resolution` for this game
    #[serde(default)]
    pub stream_set_resolution: Option<bool>,

    /// Settings-file rewrites that set this game's resolution while streamed,
    /// for engines with no resolution argument
    #[serde(default)]
    pub stream_resolution_rules: Vec<ResolutionRule>,
}
