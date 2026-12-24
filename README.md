# Freecam

A native Horizon mod that detaches the render camera from the player and flies
it independently — WASD to move, mouse to look, Shift to boost — while the
player stays exactly where they were. Toggle it with one key.

The camera is a *render* camera: only the picture, the sound listener and the
camera-facing billboards follow it. Your body — model, armour, the held item
and the name tag — stays visible, standing at the spot you triggered freecam
while the camera flies away from it; the camera-anchored first-person hand
overlay is suppressed, so the held item never floats over wherever the freecam
happens to look. Where you aim and which chunks load stay player-side.
Nothing about the player's world state is changed or spoofed — this is
genuinely client-side, and it does nothing a server can see.

## Install

Install through the Horizon launcher, or copy `freecam.hmod` into your
`horizon-native-mods/` directory and enable it. The launcher builds the mod
against its own pinned Horizon build, so no manual toolchain setup is needed.

To build from source instead, see [Building](#building) below.

## Controls

| Key | Action |
| --- | --- |
| **F6** (default, rebindable) | Toggle freecam on/off |
| **W / S** | Forward / backward (horizontal) |
| **A / D** | Strafe left / right (horizontal) |
| **Space** | Up (world-vertical) |
| **Left or Right Ctrl** | Down (world-vertical) |
| **Mouse** | Look (drives the freecam's orientation) |
| **Left or Right Shift** | Speed boost |

While freecam is active a small **Freecam** tag showing the current speed
appears in the bottom-right corner of the screen (hidden by F1 like the rest
of the HUD, and skipped when F3's debug overlay occupies that corner).

Movement follows the spectator convention: WASD moves in the horizontal plane
oriented by where you're looking (pitch only aims the camera, it does not tilt
WASD), and Space/Ctrl move straight up and down. Diagonal WASD is normalized,
so it is never faster than a single axis. Movement is frame-rate independent
(integrated at the 20 Hz client tick, smoothed per frame for rendering).

## Settings

Under **Options → Mod Settings → Freecam**:

| Setting | Default | Range | What it does |
| --- | --- | --- | --- |
| Camera speed | 12 | 1–60 (blocks/second) | Base flight speed with WASD |
| Speed boost multiplier | 3 | 1–20 | Speed while Shift is held |
| Mouse sensitivity | 1 | 0.1–5 | How fast the camera turns; 1 matches vanilla |
| Collision with blocks | off | — | Stop at solid blocks, sliding along walls |

The toggle key is under **Options → Controls → Freecam** and is fully
rebindable. It stays inert while any screen is open, so it never fires while
typing in chat.

Collision is a point-camera test against real world collision boxes with
sub-stepping, so it slides along walls instead of stopping dead. With it off
(the default) the camera flies unrestricted — the usual freecam experience.

## Behavior notes (by design)

- **The player never moves.** Position *and* rotation are frozen for the whole
  time freecam is on: movement input is zeroed and momentum/gravity are
  zeroed each tick (client-side only, no packets). You can enable freecam
  mid-fall or mid-jump and the player will hang exactly where they were.
- **Your body stays visible.** While you fly, your player — model, armour,
  held item and name tag — keeps standing at the spot you enabled freecam,
  while the camera flies away from it. The first-person hand overlay is
  suppressed while flying (the held item draws in the body's hand instead),
  so nothing floats over the freecam's view.
- **Enable is jump-free.** The camera starts exactly where your view was —
  the freecam seeds itself from the first rendered frame after the toggle.
- **Disable snaps back.** Your view is frozen while flying, so turning
  freecam off re-attaches the camera at your (unchanged) position with your
  pre-enable look — the view snaps back to where you were looking before you
  enabled. Re-orienting the player would require a server-visible look change,
  which this mod deliberately never does.
- **Lifecycle-safe.** World unload, respawn, dimension change and disconnect
  all reset the mod: no stale camera survives into a new context, and freecam
  never auto-enables after a reconnect. Toggling is a pure runtime action —
  it is never persisted.
- **Client-side only.** No movement packet spoofing, no server position
  manipulation, nothing anti-cheat-adjacent. On a server, everyone else sees
  you standing still, exactly as if you had paused.

## Building

Requires Rust and the Horizon tooling; the pinned SDK is fetched automatically
into `.horizon/` (gitignored) by any `cargo horizon-mod` command:

```sh
cargo horizon-mod check   # fetch the pinned SDK, validate manifest + API usage
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test                # 30 unit tests for the movement/collision math
cargo horizon-mod build   # produces target/horizon-mod/freecam.hmod
```

The mod is pure Rust with no `unsafe` and no runtime dependencies beyond the
pinned SDK's API crate. See `AGENTS.md` for the full development guide.
