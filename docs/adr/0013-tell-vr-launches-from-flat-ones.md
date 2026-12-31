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
`game_type` settles it when set to `vr` or `flat`. The default, `auto`, says VR
only when all of these hold:

- the command does not contain `-vrmode none`;
- Steam lists the game in `config/steamapps.vrmanifest`;
- `SteamStreaming` is not `1` (a Remote Play client shows a flat screen);
- `vrserver` and `vrcompositor` are both running.

Anything else is flat, which launches as before. A VR launch skips gamescope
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
  in the launch path.

## Consequences

- A VR-only game started before SteamVR is flat under `auto`. Set
  `game_type = "vr"` for those.
- A listed game played flat while SteamVR runs is taken for VR. Set
  `game_type = "flat"`, or pass `-vrmode none` where the game has it.
- Only launches that go through the shim are affected.
- Every launch now writes one more line to the shim log.

## Evidence

- `~/.steam-command-runner-shim.log`, 2026-11-29T21:43:13Z, app 615120:
  `-screen-width 1280 -screen-height 720`.
- Tests: `tests/vr-launch.rs` reproduces that launch and failed before this
  change; `auto_is_vr_only_when_every_signal_agrees`,
  `test_vr_pre_command_resolution`.
- Not yet seen with a real headset session.

## Revisit when

The log says `flat game` for a game that is in the headset, or `VR game` for
one on the desktop.
