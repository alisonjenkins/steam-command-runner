use super::userdata::get_steam_root;
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Steam's own list of the installed games it can start in VR.
const MANIFEST: &str = "config/steamapps.vrmanifest";
const APP_KEY_PREFIX: &str = "steam.app.";

#[derive(Debug, Error)]
pub enum VrManifestError {
    #[error("no Steam installation found")]
    NoSteam,
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not parse {path}: {source}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    applications: Vec<Application>,
}

#[derive(Deserialize)]
struct Application {
    #[serde(default)]
    app_key: String,
    #[serde(default)]
    launch_type: String,
}

/// App ids of the installed games Steam lists as VR titles.
///
/// The list holds every game with a VR launch, including the ones that also
/// run flat, so being on it does not make a launch a VR launch.
pub fn vr_app_ids() -> Result<HashSet<u32>, VrManifestError> {
    let root = get_steam_root().ok_or(VrManifestError::NoSteam)?;
    read(&root.join(MANIFEST))
}

fn read(path: &Path) -> Result<HashSet<u32>, VrManifestError> {
    let content = fs::read_to_string(path).map_err(|source| VrManifestError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    parse(&content).map_err(|source| VrManifestError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn parse(content: &str) -> Result<HashSet<u32>, serde_json::Error> {
    let manifest: Manifest = serde_json::from_str(content)?;
    Ok(manifest
        .applications
        .iter()
        // "binary" entries are non-Steam shortcuts, listed whether or not they do VR.
        .filter(|app| app.launch_type == "url")
        .filter_map(|app| app.app_key.strip_prefix(APP_KEY_PREFIX)?.parse().ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "source": "steam",
        "applications": [
            {"app_key": "steam.app.615120", "launch_type": "url",
             "url": "steam://launch/615120/VR"},
            {"app_key": "steam.app.1435790", "launch_type": "url", "is_openxr": true,
             "url": "steam://launch/1435790/openxr"},
            {"app_key": "steam.app.1435790", "launch_type": "url",
             "url": "steam://launch/1435790/VR"},
            {"app_key": "steam.app.3335986283", "launch_type": "binary",
             "binary_path_linux": "prismlauncher"},
            {"app_key": "steam.overlay.1", "launch_type": "url"}
        ]
    }"#;

    #[test]
    fn lists_steam_games_once_and_leaves_out_shortcuts() {
        assert_eq!(parse(SAMPLE).unwrap(), HashSet::from([615120, 1435790]));
    }

    #[test]
    fn an_empty_manifest_lists_nothing() {
        assert!(parse("{}").unwrap().is_empty());
    }

    #[test]
    fn a_missing_manifest_is_named_in_the_error() {
        let error = read(Path::new("/nonexistent/steamapps.vrmanifest")).unwrap_err();
        assert!(matches!(error, VrManifestError::Read { .. }));
        assert!(error.to_string().contains("/nonexistent/"));
    }

    #[test]
    fn a_malformed_manifest_is_named_in_the_error() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "{not json").unwrap();
        let error = read(file.path()).unwrap_err();
        assert!(matches!(error, VrManifestError::Parse { .. }));
        assert!(error
            .to_string()
            .contains(&file.path().display().to_string()));
    }
}
