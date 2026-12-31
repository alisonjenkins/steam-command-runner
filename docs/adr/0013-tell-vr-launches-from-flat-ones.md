# 0013. Tell VR launches from flat ones

- Status: Accepted, pending live test
- Date: 2026-12-31

## Context

The runner had one idea of a game: something drawn on a flat screen. A VR game
draws to the headset, so three things went wrong or were impossible:

- [0012](0012-vr-streamed-games-skip-gamescope.md) treats `StreamForOpenVR=1`
  as a streamed launch, and
  [0011](0011-streamed-games-render-at-client-resolution.md) then sets the
  resolution. COMPOUND (615120), which is VR only, was started with
  `-screen-width 1280 -screen-height 720`.
- A VR game not in a stream went through gamescope unless its own config said
  otherwise.
- A wrapper only VR games need, such as waiting for SteamVR or pinning to
  certain CPUs, had to go into each game's Steam launch options.

`StreamForOpenVR=1` cannot tell the two apart. Steam sets it on flat games
started inside a VR session too, which is the case 0012 was written for.

## Decision

Each launch is VR or flat, decided before anything else about it. A game's
`game_type` settles it when set to `vr` or `flat`. The default, `auto`, takes
the first of these that applies:

| Sign | Launch |
|---|---|
| Steam's metadata marks the game as VR only (`onlyvrsupport`) | VR |
| The command contains `-vrmode none` | flat |
| The command matches one of the game's flat launch entries | flat |
| The command matches one of its VR launch entries, and `SteamStreaming` is not `1` | VR |
| Steam lists the game in `config/steamapps.vrmanifest`, `SteamStreaming` is not `1`, and `vrserver` and `vrcompositor` are both running | VR |
| Anything else | flat |

`SteamStreaming=1` is a Remote Play client, which shows a flat screen.

The metadata is Steam's own cache in `appcache/appinfo/`; `src/steam/app_info.rs`
describes its format. It holds every way Steam can start the game, each with an
executable, arguments and a type such as `vr` or `openxr`. A launch entry is
only used when it settles the question: for a game such as VRChat, whose VR
entry is the bare executable, the command proves nothing and SteamVR decides.
`src/shim/launch_entry.rs` has the matching rules, and its test has the entries
of nine real games.

A flat launch goes as before. A VR launch skips gamescope
and all stream handling, and uses `vr.pre_command` when one is configured. The
type and the reason go in the shim log on every launch.

## Alternatives rejected

- **Trust the manifest alone.** It lists every game with a VR mode, including
  ones mostly played flat, such as Phasmophobia and Tabletop Simulator.
- **`StreamForOpenVR=1` means VR.** Wrong for flat games, as above.
- **Ask OpenVR whether a headset is present.** A client can start SteamVR just
  by asking. The process list has no side effects.
- **Start SteamVR for any listed game.** It would start for a game someone
  wanted to play flat. Only an explicit `game_type = "vr"` is certain enough.
- **Ask the Steam store whether a game is VR only.** That puts a network call
  in the launch path. The local cache has the same answer.
- **List the VR-only games in configuration.** The list has to be kept up by
  hand, and Steam already has it.

## Consequences

- A VR-only game is VR whether or not SteamVR is up, with no configuration.
- The metadata format is undocumented, and Steam can change it. The reader
  checks the layout and gives up on anything unexpected; the last two rows then
  decide, and the log line says why the metadata was not used. Until that is
  fixed, a VR-only game started before SteamVR counts as flat.
- A game whose VR entry is the bare executable, such as VRChat, is flat when
  started before SteamVR and VR when started after. Set `game_type` where that
  is wrong.
- Only launches that go through the shim are affected.
- Every launch now writes one more line to the shim log.

## Evidence

- `~/.steam-command-runner-shim.log`, 2026-11-29T21:43:13Z, app 615120:
  `-screen-width 1280 -screen-height 720`.
- Tests: `tests/vr-launch.rs` reproduces that launch and failed before this
  change; `auto_is_vr_only_when_every_signal_agrees`,
  `test_vr_pre_command_resolution`.
- Metadata read on 2026-12-31 for the 135 games installed on one machine: all
  were found, at 0.2 ms each. The VR-only mark was on 18, the same 18 that had
  been listed by hand. Nine more have both a VR and a flat mode.
- Not yet seen with a real headset session.

## Revisit when

The log says `flat game` for a game that is in the headset, or `VR game` for
one on the desktop, or it says `Steam's metadata is unknown`.
