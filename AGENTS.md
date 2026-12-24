# AGENTS.md — Freecam development guide

**Read this file before touching anything in this repository.** It is the
single source of truth for the mod's design, the SDK facts it was built
against (with verification paths), and the rules agents must follow here.
Update it whenever the design, the SDK usage, or the verification status
changes.

## 1. What this mod is

A native Rust Horizon mod (`horizon-mod.toml` id `freecam`, side `client`)
that detaches the **render camera** from the player and flies it
independently — WASD + mouse, Shift boost — while the player is fully frozen
(position *and* rotation). One rebindable key (default F6) toggles it.
While flying, the player's body — model, armour, the held item and the name
tag — stays visible, standing at the spot freecam was triggered: the
`camera_detached` hook reports the camera detached (the game's signal to keep
drawing the body, a render decision only), and the camera-anchored
first-person hand/arm passes are cancelled so the held item is not
duplicated as a floating overlay.

The defining property: **genuinely client-side**. The mod overrides only the
frame's camera pose and zeroes client-local player state. It sends no
movement packets, never manipulates server-visible state, and does nothing
anti-cheat-adjacent. Any change that would make the server see the player
move (or think the player is looking elsewhere) is out of scope and must be
rejected.

## 2. Module map

| File | Role |
| --- | --- |
| `src/lib.rs` | The `Hooks` impl: registration, translations, tick heartbeat, input hooks, camera override, body/hand render hooks, HUD, lifecycle resets. Thin — all logic lives elsewhere. |
| `src/state.rs` | `ModState` + the per-tick logic that flies the camera (toggle edge, seeding, integration, freeze). |
| `src/motion.rs` | Pure movement/orientation geometry (vectors, normalization, lerp, turn application, sub-step counts). No SDK types. Unit-tested. |
| `src/collision.rs` | Per-axis sliding collision with sub-stepping + the embedded-escape hatch. Pure function of a `solid` predicate. Unit-tested. |
| `src/config.rs` | Every constant: setting keys/defaults/ranges, key names, timings, `MAX_PITCH`, `COLLISION_MAX_STEP`. |
| `src/hud.rs` | The bottom-right "Freecam … m/s" tag (two rows, `Corners::place`-stacked). |
| `horizon-mod.toml` | Manifest: id `freecam`, api `0.2`, side client, pinned `game`/`horizon`/`mixins` revs. |
| `.github/workflows/build.yml` | CI: SDK check, fmt, clippy `-D warnings`, tests, release build, auto-release + tag publish (modeled on Visible barriers). |

The pure modules (`motion`, `collision`) must stay SDK-free so their logic is
unit-testable without a game — keep it that way.

## 3. The camera mechanism (the core design)

**`camera_pose` is the whole freecam.** Per the pinned client
(`crates/horizon-client/src/game/native_hooks/camera_pose.rs` and the
dispatch in `game.rs` around `native_camera_pose_now`), this hook fires once
per rendered frame with the camera *after* vanilla placed it (`Camera.update`)
and lets a mod override `position`, `yaw`, `pitch`. Only the picture, the
sound listener and camera-facing billboards follow it; the player, aiming,
the first-person hand and chunk loading stay player-side. Non-finite values
keep vanilla's camera. It is not called on the title screen.

Consequences that shaped the design:

- Overriding the pose detaches the *picture*, but **not** the body: the
  client applies a mod's `camera_detached` answer to `view.detached`, and the
  world-pass body draw is gated on it (see "Body visibility" below). The
  host-side `set_camera_type` / camera-detach methods remain unneeded — do
  not add them.
- `camera_pose.position` is the **eye/render camera space** — the same space
  `camera_pose` writes into. This is why seeding uses the event itself (see
  below), not `host.camera()` + an eye-height guess.
- The player's `player_turn` is what delivers mouse deltas; it must stay
  grabbed (vanilla's own behavior). **Never call `set_mouse_grabbed(false)`.**

### Body visibility while flying (why `camera_detached` / `render_hand` / `render_arm` exist)

`camera_pose` alone moves the picture but does **not** set `view.detached`
(client `game/native_hooks/shared.rs:4559-4578`, `native_camera_pose_now`
only mutates position/yaw/pitch). The body-draw gate is:
`game/interface/perspective.rs:452` (the mod's `camera_detached` answer is
applied to `view.detached`) → `perspective.rs:860-861`
(`own_body_in_view = view.detached || sleeping`) → `perspective.rs:865-870`
(`player_model_shown`) → `perspective.rs:912` (bails when the body isn't
shown). So with only `camera_pose`, the player's model is never drawn in the
world pass — the symptom that motivated this rework (invisible body, held
item floating as a camera-anchored overlay). While active the mod therefore:

- answers **`camera_detached`** with `Some(true)` — the game keeps drawing the
  player's body (model, armour, held-item layer) at the player's frozen
  position while the camera flies away from it. Render decision only: camera
  position/perspective untouched, no packet. First `Some` wins and later mods
  are skipped (`dispatch_camera_detached`, generated API ~19127-19128), so it
  must be answered every frame while active and `None` when inactive.
- **cancels `render_hand`** (`Flow::Cancel`) — the camera-anchored first-person
  hand fires once per hand per frame (client `game/interface/frame_geometry.rs:324`);
  cancelling removes the floating overlay. The held item still draws on the
  drawn body's hand (the body's `held_item_geometry` layer), so it is not lost.
- **cancels `render_arm`** — the camera-anchored arm pose passes (the empty
  main hand's arm and the arm under a held map) for the same reason. The
  body's arms belong to the player model and are untouched by this.

The **name tag needs no hook**: with `view.detached` true, `hides_as_camera`
(client `game/network/remote_camera.rs:769-775`:
`!view_detached && remote_camera_id == Some(id)`) stops hiding the camera
entity, the local player enters the name-tag batch pass
(`game/interface/names.rs` ~296-390), and vanilla's `name_shown` (client-core
`scoreboard.rs:680-694`) computes `true` for it — `is_camera` is hardcoded
`false` in that pass, the `(!is_own || !is_vehicle)` clause passes, and the
player clauses pass — so `RenderNameTagEvent.visible` starts `true` and
vanilla draws the tag. A `render_name_tag` listener is only needed to *change*
that (hide/retext); this mod never does.

`render_first_person_body` is **not used**: it only fires while the body is
*not* in view (client `game/modding/native_mob_draw.rs:189-207`), i.e. exactly
when freecam is off — irrelevant here.

### Seeding (jump-free enable)

On the toggle edge, `ModState::enable` pre-seeds the *orientation* from
`host.local_rotation()` (so mouse-look is correct immediately) and sets
`pending_seed = true`. The **first `camera_pose` after enabling** seeds the
position (and re-seeds orientation) from the live event values via
`seed_from_pose` and returns *without overriding* — that frame draws vanilla's
camera, which is exactly the seed. From the next frame on, the hook overrides:

- position: `lerp(prev_position, position, partial)` — vanilla's `Mth.lerp`
  smoothing between the last two 20 Hz ticks;
- yaw/pitch: the exact stored orientation (no lerp — orientation is applied
  per-frame by mouse-look and must not tear).

### Movement convention (spectator-like, verified)

Minecraft axes: `+X` east, `+Y` up, `+Z` south; yaw 0 faces south. Vanilla's
look vector (`native_entity_motion.rs` ~392) is
`(-sin(yaw)·cos(pitch), -sin(pitch), cos(yaw)·cos(pitch))`, and the player's
*left* vector is `(cos(yaw), 0, sin(yaw))` (`interface/player_hooks.rs`
~304–308). So:

- `forward = (-sin yaw, 0, cos yaw)`, `right = (-cos yaw, 0, -sin yaw)`;
- WASD is horizontal, oriented by **yaw only** (pitch aims the camera only);
- Space/Ctrl are **world-vertical**;
- diagonals are normalized to length 1 (never faster than one axis);
- integration is at 20 Hz (`client_tick_pre`, prev/curr buffers), render
  lerps between ticks by `partial` → frame-rate independent.

### Orientation units

`player_turn` deltas are in `Entity.turn` units: **0.15° each**, positive
pitch = looking **down** (matches vanilla mouse-look sign). Applied as
`delta * 0.15 * sensitivity`, pitch clamped to ±90, yaw wrapped to `[0, 360)`
(`Orientation::normalized`). `camera_pose` yaw/pitch are degrees, same
convention.

## 4. Player isolation (the freeze)

While active, every tick:

1. `movement_input` hook zeroes **all 9 fields** (`forward`, `strafe`,
   `jump`, `sneak`, `forward_key`, `backward_key`, `left_key`, `right_key`,
   `sprint`) — keys can't walk the player.
2. `player_turn` returns `Flow::Cancel` after applying the deltas to the
   freecam — the player's view is frozen.
3. `host.set_local_player_velocity([0.0; 3])` — verified client-local, sends
   **no packet** (the conveyor/hover-boot mechanism), spectator/no-player is a
   silent no-op. This kills momentum and gravity, so the player is frozen
   even mid-fall/mid-jump.

### Why the freeze genuinely holds gravity (source-verified; §9)

Gravity drift is **not** a real risk, and the ordering that makes this work is
subtle enough to record: a reviewer once flagged "gravity drift ~1.6 blocks/s"
as HIGH by assuming vanilla's gravity-before-move ordering. This port does not
use that ordering, so the flag is a false positive — do not "fix" it.

- Velocity zeroing runs in `client_tick_pre`, which fires **before** the game
  tick that moves the player (`game/runtime/client_tick_steps.rs`:
  `native_client_tick_pre()` precedes `self.tick()`, strictly 1:1 per tick).
  Toggle detection and the freeze are atomic within the same `client_tick_pre`
  (`lib.rs`), so a mid-fall player is never moved before the first zeroing.
- Horizon applies gravity **after** the move: `travel_in_air` runs `move_self`
  (inside `relative_friction_movement`) and only then
  `velocity.y -= effective_gravity()` (`horizon-world/src/living_air.rs`);
  `travel_in_fluid` likewise moves before its gravity sink
  (`horizon-world/src/living_fluid.rs`). Every move therefore starts from the
  zeroed velocity, and gravity's per-tick `-0.08` only ever lands in a velocity
  that is zeroed again before the next move. The player never drifts.

Do **not** add a hardcoded gravity offset (e.g. `[0.0, 0.08, 0.0]`): gravity is
attribute/effect-aware (`minecraft:gravity`, slow-falling floor 0.01,
levitation), so a constant would be wrong and would breach the §11
non-finite/robustness rules.

The `player_tick_pre` hook **does exist** (`HookId::PlayerTickPre`,
`PlayerTickPreEvent { player }`, fired before the player-tick body and
dispatched in `game/network/remote/tick.rs` only when listened), and the
`set_local_player_velocity` docs say it is "typically called from
`player_tick_pre`". This mod zeroes velocity in `client_tick_pre` **on purpose**:
that hook fires before the entire game tick (guaranteed before any move) and is
already the toggle/integrate heartbeat, so moving the write would add wiring
for no benefit.

`set_local_rotation` **is deliberately unused**: its view rides the normal
move-packet sync ("as from a mouse") and only applies while the camera is the
player — using it would be server-visible look manipulation. The cost is the
documented **disable snap**: the camera re-attaches at the player's position
with the pre-enable look. Do not "fix" the snap by syncing the player's
rotation.

## 5. Toggle key and movement keys

- **Toggle**: `host.is_down(MOD_ID, KEY_ID)` polled in `client_tick_pre` with
  edge detection (`is_down && !was_down` — one press flips, a hold never
  double-fires). Registered with `KeyConflictContext::InGame`, so it is inert
  while any screen is open (never fires while typing in chat). This respects
  the player's rebind. `input_key`/`key_mapping_pre` hooks are **not needed**
  and were rejected.
- **Movement**: fixed *physical* vanilla key names read live via
  `host.is_key_down` (`key.keyboard.w/a/s/d/space/left.control/right.control/
  left.shift/right.shift`). Either side of a modifier counts. An unknown name
  reads as not-down, so a typo degrades to "no movement", never a panic.
- Active state is **runtime-only**: never persisted, never auto-enabled on
  login (every lifecycle hook resets to inactive).

## 6. Lifecycle and cleanup

`ModState::reset()` (back to `Default`) runs on **all** of:
`client_level_load`, `client_level_unload`, `client_player_clone` (fires on
respawn/dimension change/rejoin; carries `died`/`dimension_changed` flags),
`client_player_logging_in`, `client_player_logging_out`. Rationale: the
camera context is going away or being replaced, so no stale freecam may
survive into it, and a reconnect must never inherit an enabled camera. The
clone hook is the only client death/respawn/dimension signal — there is no
separate death hook.

Enable-while-moving is safe by construction: the tick freezes the player
first, `pending_seed` blocks integration until the first pose seeds the
position, and the seed frame draws vanilla's camera (no jump, no tearing).

## 7. Optional collision

Off by default (unrestricted flight — the usual freecam experience). When on,
per tick the camera is a **point** moved by `collision::slide`:

- per-axis resolution X→Y→Z, so a blocked axis refuses but the others still
  apply — the camera **slides** along walls;
- sub-steps ≤ `COLLISION_MAX_STEP` (0.5) per axis prevent tunneling through
  one-block-thick walls;
- solidity = point-in-box test over `host.block_collision([i32;3])` boxes
  (block-local `[min_x,min_y,min_z,max_x,max_y,max_z]`, world box = box +
  block origin; inclusive faces). Empty result (air/water/plants/unloaded) =
  free;
- **embedded escape hatch**: if the camera is already inside solid geometry
  (collision toggled on mid-flight inside a block, or a block placed around
  it), the whole delta is applied unchecked that tick — the inclusive solid
  test would otherwise wedge it forever. Collision resumes next tick once
  free. A unit test pins this.

The `Vec<[f64;6]>` allocation per query is accepted **only** on this optional
path (off by default). Queries happen in `client_tick_pre` (20 Hz), never in
render.

## 8. HUD

`render_gui_post` fires every frame the HUD shows while a player exists (also
with in-game screens open; not on the title screen; not under F1). The tag is
drawn bottom-right via `Corners::place` (stacks below other overlays, so no
overlap) + `draw.text` in GUI pixels, white with shadow, and is **skipped when
`host.native_corner_shown(Corner::BottomRight)`** (e.g. F3 occupying the
corner). The speed line is rebuilt only when its rounded value (tenths of a
block) or the boost flag changes — the per-frame path allocates nothing.

## 9. Verified SDK facts (and where they were verified)

All facts below were read from the pinned SDK/generated API and the Horizon
client source, not guessed. SDK root: `.horizon/sdk/` (fetched by
`cargo horizon-mod check`, gitignored). Client source: the cargo git checkout
of the pinned horizon rev
(`~/.cargo/git/checkouts/horizon-*/<rev>/` on this machine).

| Fact | Verified at |
| --- | --- |
| `camera_pose(&dyn ClientHost, &mut CameraPoseEvent{partial, position: &mut [f64;3], yaw, pitch})`; eye-space position; non-finite keeps vanilla; player-side stays player-side | generated `mod_api_generated.rs`; `native_hooks/camera_pose.rs`; `game.rs` (`native_camera_pose_now`) |
| `player_turn(&dyn ClientHost, &mut PlayerTurnEvent{xo, yo, cancelled}) -> Flow`; 0.15°/unit; `Flow::Cancel` freezes the view | generated file; `runtime.rs` (`Flow`) |
| `movement_input` event has exactly 9 fields (all zeroed while active) | generated `MovementInputEvent` |
| `set_local_player_velocity(&mut self, [f64;3])` — WorldOnly, client-local, no packet, spectator no-op | `src/host/players.rs` |
| `block_collision(&self, [i32;3]) -> Vec<[f64;6]>` — WorldOnly, block-local boxes, empty = free, unloaded = none | `src/host/client_view.rs`; client `native_hooks/shared.rs` (~2355) |
| `local_rotation() -> Option<[f32;2]>` = `[yaw, pitch]`, yaw unwrapped, pitch ±90, sends nothing, None outside a client world | `src/host/players.rs` |
| `camera() -> Option<Camera>` — eye position + `eye_height` reported separately; None on title screen | `src/host/client_view.rs`; `game.rs` (Camera build) |
| `is_down(mod_id, id)` respects rebinds; `KeyConflictContext::InGame` inert in screens | `src/host/client_input.rs`; reference mod |
| `is_key_down(name)` live physical keys; unknown = not-down | `src/host/client_input.rs` |
| `setting_bool/setting_f64` (WorldOnly), `SettingSpec::range/toggle/.tooltip`, `register_setting -> Result` | `src/host/config.rs`; `src/content/mod_settings.rs` |
| `set_translations(code, &[(String,String)])` — runtime entries overlay packs, survive language switches | `src/host/config.rs`; reference mod's `client_setup` |
| HUD: `draw.text(text, [x,y] GUI-px, argb, shadow)`, `text_width`, `size`; `Corners::place(corner,w,h) -> (x,y)` stacks; `native_corner_shown(Corner)` | `src/host/draw.rs`; `src/client/extras_hud.rs`; `src/host/client_view.rs` |
| `client_player_clone` carries `died`/`dimension_changed`; no other client death/dimension hooks exist | generated file; exhaustive hook scan |
| `#[access(...)]` is a **runtime phase check**, not compile-time: the World phase allows every level; Setup/Reloading restrict to their levels | `horizon-mod-api-macros/src/lib.rs` (`host_area`); `src/world/phase.rs` (`access_allowed`) |
| Vanilla look/left vectors (movement convention above) | client `modding/native_entity_motion.rs` (~392); `interface/player_hooks.rs` (~304) |
| Mouse grab: `player_turn` needs it; releasing it would freeze view *and* camera | client input docs; explorer report |
| Gravity is applied **after** the move in Horizon's motion sim (not vanilla's gravity-before-move): `travel_in_air` runs `move_self` inside `relative_friction_movement`, then `velocity.y -= effective_gravity()`; `travel_in_fluid` moves before its gravity sink — so zeroing velocity before the tick freezes gravity too | `horizon-world/src/living_air.rs` (`travel_in_air`, `relative_friction_movement`); `horizon-world/src/living_fluid.rs`; `crates/horizon-client/src/motion.rs` (`player_travel`/`living_travel`) |
| `client_tick_pre` fires **before** `Game::tick()` (the player's move), strictly 1:1 per client tick — velocity zeroing there always lands before any movement | `game/runtime/client_tick_steps.rs` (`native_client_tick_pre()` → `self.tick()`) |
| `player_tick_pre` hook **does exist** (`HookId::PlayerTickPre`, `PlayerTickPreEvent{player}`, before the player-tick body, dispatched only when listened); velocity writes are "typically called from `player_tick_pre`" — this mod uses `client_tick_pre` instead (fires before the whole tick; already the toggle/integrate heartbeat) | generated `mod_api_generated.rs`; `game/network/remote/tick.rs`; `game/modding/native_motion.rs` (`set_local_player_velocity` docs) |
| `camera_detached(&dyn ClientHost, &mut CameraDetachedEvent) -> Option<bool>` — `Some(true)` sets `view.detached`, the gate for the world-pass body draw (model/armour/held-item layers); first `Some` wins, later mods skipped; does not move the camera | generated file (6897-6903, 19125-19128); client `game/interface/perspective.rs` (452, 860-861, 865-870, 912, 1309-1310) |
| `render_hand(...) -> Flow`; `RenderHandEvent { render, draw, cancelled }` — fires once per hand per frame; `Flow::Cancel` removes the camera-anchored hand + held-item overlay; the body's held item is a separate layer | generated file (4183-4189, 15398-15410); client `game/interface/frame_geometry.rs:324`; `native_hooks/render_hand.rs` |
| `render_arm(...) -> Flow`; `RenderArmEvent { player, player_entity_id, left, draw, cancelled }` — cancels the camera-anchored arm pose passes ("lit with the light at the eyes"); the body's arms are part of the player model | generated file (10505-10515, 23772-23783) |
| The local player's name tag **draws automatically while detached** — `hides_as_camera` opens when `view.detached`, vanilla `name_shown` is true for the own player in the batch pass (`is_camera` hardcoded false there); no `render_name_tag` listener needed | client `game/network/remote_camera.rs:769-775`; `game/interface/names.rs` (~296-390); client-core `scoreboard.rs:680-694` |
| `render_first_person_body` only fires while the body is **not** in view (`own_body_in_view() == false`) — irrelevant once `camera_detached` is answered; not used | client `game/modding/native_mob_draw.rs:189-207`; generated file (10516-10523, 23784-23793) |
| No client-side ghost-entity spawn API exists (`summon` is `ServerHost`-only, server-authoritative); spectator mode is server-authoritative game state — neither is a valid path for this mod | client `host/entities.rs:95`; `remote_camera.rs` |

**If you change any of this usage, re-verify and update this table.**

## 10. Threading and state

One `Mutex<ModState>` behind `&self` hooks; `lock()` recovers from poisoning
(`unwrap_or_else(PoisonError::into_inner)`) because the state holds no
invariants beyond itself. Hooks never nest and never call each other, so the
lock is never contended or held across a blocking host call. Do not introduce
locks inside state, channels, or background tasks — the design is single-lock,
synchronous, and verified.

## 11. Performance rules

- **No `unsafe`.** Ever.
- **No allocations in tick/render hot paths.** The only sanctioned
  allocations: the HUD speed-line rebuild (only when the displayed value
  changes) and the optional collision `Vec` (off by default). Everything else
  in `client_tick_pre`, `camera_pose`, `camera_detached`, `render_hand`,
  `render_arm`, `movement_input`, `player_turn`, `render_gui_post` is
  allocation-free (the three render hooks are single `st.active` reads under
  the existing lock).
- No blocking calls in render hooks; host reads are cheap lookups (the game
  caches settings per key).
- Handle API `Result`/`Option` without panicking (`let _ = ...` on
  registration/translation results; `unwrap_or(default)` on setting reads).
- Non-finite inputs are rejected at the math boundary (`slide` returns `pos`
  unchanged; `camera_pose` would keep vanilla anyway) — a bad setting can
  never teleport the camera.

## 12. Build, test, verify

```sh
cargo horizon-mod check                        # fetch pinned SDK (.horizon/), validate manifest + API usage
cargo fmt && cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test                                     # 30 unit tests: motion + collision + state logic
cargo horizon-mod build                        # target/horizon-mod/freecam.hmod + native .so
```

All five pass as of the current tree. **Verification status:** the camera
flight itself was confirmed in-game by the player (an earlier build of this
mod); the body-visibility rework (`camera_detached` / `render_hand` /
`render_arm`) is **source-verified and compile/unit-tested, not yet
runtime-confirmed** — the player will test it in-game. Any claim about runtime
behavior must say so. The pure-math unit tests (diagonal normalization, yaw
conventions, lerp endpoints, pitch clamp, sub-step counts, slide
refusal/sliding/escape) are the regression net for geometry changes; add tests
with any change to `motion.rs`/`collision.rs`/`state.rs` (the rework added
none — it touched no pure module; the new hooks are thin `st.active` reads).

## 13. Agent delegation rules

- **SDK/game-source questions** (does hook X exist, what does field Y mean,
  where is Z implemented): delegate to the `horizon-explorer` subagent with
  the question and the constraint "report verified facts with file paths and
  line numbers; do not guess". Its reports feed the §9 table.
- **Reviews of actual changes**: delegate to the `rust-reviewer` subagent on
  the real diff, asking for concrete findings with file:line, severity and
  fixes; fix confirmed issues before claiming done.
- Do not re-derive facts already in §9; if §9 and the SDK disagree, the SDK
  wins and §9 gets corrected.

## 14. Repository rules

- **Isolation**: everything lives in this directory. Never modify the Visible
  barriers mod (reference only), the Horizon checkout, or global OpenCode
  config/auth/MCP/plugins/workflows.
- **No commits or pushes without explicit user permission.**
- Keep `horizon-mod.toml`'s pinned revs untouched unless the user asks; the
  CI installs `cargo-horizon-mod` for exactly the pinned `native.horizon` rev.
- Manifest `capabilities = ["registries"]` is required by the manifest gate
  (the native template declares it); do not remove it.
- Style: match the reference mod's conventions (doc comments explain *why*,
  constants in `config.rs`, `let _ =` on ignored Results, tests beside the
  code in `#[cfg(test)] mod tests`).
