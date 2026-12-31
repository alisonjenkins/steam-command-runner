//! Tells which of the game's Steam launch entries a command line came from.

use super::game_type::GameType;
use crate::steam::{LaunchEntry, LaunchKind};

/// What the command says about the launch, if it says anything.
///
/// `None` when the game has no VR entry, when nothing matches, and when the
/// command fits a VR entry and a flat one equally well.
pub fn launched_as(entries: &[LaunchEntry], command: &[String]) -> Option<GameType> {
    if !entries.iter().any(|entry| entry.kind == LaunchKind::Vr) {
        return None;
    }
    if entries
        .iter()
        .any(|entry| only_means_vr(entry, entries) && matched_arguments(entry, command).is_some())
    {
        return Some(GameType::Vr);
    }

    let longest = |flat: bool| {
        entries
            .iter()
            .filter(|entry| (entry.kind == LaunchKind::Unlabelled) == flat)
            .filter_map(|entry| matched_arguments(entry, command))
            .max()
    };
    (longest(true) > longest(false)).then_some(GameType::Flat)
}

/// Some games start in VR from the bare executable, which is also what a flat
/// launch looks like once its arguments are lost, so that proves nothing.
fn only_means_vr(entry: &LaunchEntry, entries: &[LaunchEntry]) -> bool {
    entry.kind == LaunchKind::Vr
        && (!arguments(entry).is_empty()
            || !entries.iter().any(|other| {
                other.kind == LaunchKind::Unlabelled
                    && file_name(&other.executable)
                        .eq_ignore_ascii_case(file_name(&entry.executable))
            }))
}

/// How many arguments the entry has, if the command runs it.
///
/// The arguments may sit anywhere after the executable, because launch options
/// add their own around them.
fn matched_arguments(entry: &LaunchEntry, command: &[String]) -> Option<usize> {
    let executable = file_name(&entry.executable);
    if executable.is_empty() {
        return None;
    }
    let position = command
        .iter()
        .position(|word| file_name(word).eq_ignore_ascii_case(executable))?;
    let wanted = arguments(entry);
    let given = &command[position + 1..];
    let found = wanted.is_empty() || given.windows(wanted.len()).any(|words| words == wanted);
    found.then_some(wanted.len())
}

fn arguments(entry: &LaunchEntry) -> Vec<String> {
    shlex::split(&entry.arguments).unwrap_or_else(|| {
        entry
            .arguments
            .split_whitespace()
            .map(str::to_string)
            .collect()
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use GameType::{Flat, Vr as InVr};
    use LaunchKind::{OtherVr, Unlabelled, Vr};

    type Entries = &'static [(&'static str, &'static str, LaunchKind)];

    const PAYDAY: Entries = &[
        ("payday2_win32_release.exe", "", Unlabelled),
        ("payday2_win32_release_vr.exe", "", Vr),
        ("payday2_win32_release.exe", "-NewCPU", Unlabelled),
        ("PAYDAY2.exe", "", Unlabelled),
        ("PAYDAY2.exe", "-vr", Vr),
    ];
    const SUBNAUTICA: Entries = &[
        ("Subnautica.exe", "-silent-crashes -vrmode none", Unlabelled),
        ("Subnautica32.exe", "", Unlabelled),
        ("Subnautica.exe", "", Vr),
    ];
    const VRCHAT: Entries = &[
        ("launch.exe", "", Vr),
        ("launch.exe", "--no-vr", Unlabelled),
        ("VRChat.apk", "", Vr),
    ];
    const APOLLO: Entries = &[
        (
            "Apollo11VR-SteamVR.exe",
            "-platform_steam -sdk_steamvr -hardware_vive",
            Vr,
        ),
        (
            "Apollo11VR-SteamVR.exe",
            "-platform_steam -sdk_oculus -hardware_rift",
            OtherVr,
        ),
        (
            "Apollo11VR-SteamVR.exe",
            "-platform_steam -sdk_nonvr -hardware_monitor",
            Unlabelled,
        ),
    ];
    const PHASMOPHOBIA: Entries = &[
        ("Phasmophobia.exe", "--enable-vr", Unlabelled),
        ("Phasmophobia.exe", "--enable-vr", Vr),
        ("Phasmophobia.exe", "", Unlabelled),
    ];
    const TETRIS: Entries = &[
        ("TetrisEffect.exe", "2D", Unlabelled),
        ("TetrisEffect.exe", "-vr hmd=SteamVR", Vr),
        ("TetrisEffect.exe", "-vr hmd=OculusHMD", OtherVr),
        (
            "TetrisEffect.exe",
            "-vr hmd=SteamVR device=WindowsMR",
            Unlabelled,
        ),
        ("TetrisEffect.exe", "-dx12", Unlabelled),
    ];
    const ESCAPE_SIMULATOR: Entries = &[
        ("Escape Simulator.exe", "", Unlabelled),
        ("Escape Simulator.exe", "es_vr", Vr),
        ("EscapeSimulator", "", Unlabelled),
    ];
    const TABLETOP: Entries = &[
        ("Tabletop Simulator.exe", "", Unlabelled),
        ("Tabletop Simulator.exe", "-vr -novid", Vr),
    ];
    const GUNMAN: Entries = &[
        ("GunmanContracts.exe", "", Vr),
        ("GunmanContracts.exe", "-NonVR", Unlabelled),
    ];
    const FLAT_ONLY: Entries = &[("game.exe", "", Unlabelled)];
    const NESTED: Entries = &[("bin\\win64\\game.exe", "", Vr)];
    const OCULUS_OR_FLAT: Entries = &[
        ("game.exe", "", Unlabelled),
        ("game.exe", "-oculus", OtherVr),
        ("game.exe", "-steamvr", Vr),
    ];
    const NAMELESS: Entries = &[("", "", Vr)];

    #[test]
    fn the_command_tells_the_launch_entry() {
        let cases: &[(Entries, &str, Option<GameType>)] = &[
            (PAYDAY, "'/g/PAYDAY2.exe'", Some(Flat)),
            (PAYDAY, "/g/PAYDAY2.exe -vr", Some(InVr)),
            (PAYDAY, "/g/PAYDAY2.exe -skip_intro -vr", Some(InVr)),
            (PAYDAY, "/g/payday2_win32_release_vr.exe", Some(InVr)),
            (PAYDAY, "/g/payday2_win32_release.exe -NewCPU", Some(Flat)),
            (SUBNAUTICA, "/g/Subnautica.exe", None),
            (
                SUBNAUTICA,
                "/g/Subnautica.exe -silent-crashes -vrmode none",
                Some(Flat),
            ),
            (VRCHAT, "/g/launch.exe", None),
            (VRCHAT, "/g/launch.exe --no-vr", Some(Flat)),
            (VRCHAT, "/g/launch.exe --fps=90 --no-vr", Some(Flat)),
            (
                APOLLO,
                "/g/Apollo11VR-SteamVR.exe -platform_steam -sdk_steamvr -hardware_vive",
                Some(InVr),
            ),
            (
                APOLLO,
                "/g/Apollo11VR-SteamVR.exe -platform_steam -sdk_oculus -hardware_rift",
                None,
            ),
            (
                APOLLO,
                "/g/Apollo11VR-SteamVR.exe -platform_steam -sdk_nonvr -hardware_monitor",
                Some(Flat),
            ),
            (PHASMOPHOBIA, "/g/Phasmophobia.exe", Some(Flat)),
            (PHASMOPHOBIA, "/g/Phasmophobia.exe --enable-vr", Some(InVr)),
            (TETRIS, "/g/TetrisEffect.exe 2D", Some(Flat)),
            (TETRIS, "/g/TetrisEffect.exe -vr hmd=SteamVR", Some(InVr)),
            (
                TETRIS,
                "/g/TetrisEffect.exe -vr hmd=SteamVR device=WindowsMR",
                Some(InVr),
            ),
            (TETRIS, "/g/TetrisEffect.exe", None),
            (ESCAPE_SIMULATOR, "'/g/Escape Simulator.exe'", Some(Flat)),
            (
                ESCAPE_SIMULATOR,
                "'/g/Escape Simulator.exe' es_vr",
                Some(InVr),
            ),
            (ESCAPE_SIMULATOR, "/g/EscapeSimulator", Some(Flat)),
            (TABLETOP, "'/g/Tabletop Simulator.exe'", Some(Flat)),
            (
                TABLETOP,
                "'/g/Tabletop Simulator.exe' -vr -novid",
                Some(InVr),
            ),
            (GUNMAN, "/g/GunmanContracts.exe", None),
            (GUNMAN, "/g/GunmanContracts.exe -NonVR", Some(Flat)),
            (FLAT_ONLY, "/g/game.exe", None),
            (NESTED, "/g/bin/win64/GAME.exe", Some(InVr)),
            (OCULUS_OR_FLAT, "/g/game.exe -oculus", None),
            (OCULUS_OR_FLAT, "/g/other.exe", None),
            (NAMELESS, "/g/", None),
        ];
        for (entries, line, expected) in cases {
            let entries: Vec<LaunchEntry> = entries
                .iter()
                .map(|(executable, arguments, kind)| LaunchEntry {
                    executable: executable.to_string(),
                    arguments: arguments.to_string(),
                    kind: *kind,
                })
                .collect();
            let command = shlex::split(&format!("proton waitforexitandrun {line}")).unwrap();
            assert_eq!(launched_as(&entries, &command), *expected, "{line}");
        }
    }
}
