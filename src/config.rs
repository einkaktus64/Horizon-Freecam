//! Constants and identities for the freecam mod.
//!
//! Every value here is fixed at compile time (or is a setting default) so the
//! mod's behavior is predictable and unit-testable without a running game.
//! The movement keys are *physical* vanilla key names read live via
//! [`mod_api::ClientHost::is_key_down`]; the toggle is a *rebindable* mod
//! keybinding observed via [`mod_api::ClientHost::is_down`].

/// The mod's unique identifier (matches the `id` in `horizon-mod.toml`).
pub const MOD_ID: &str = "freecam";

// --- Settings (Options > Mod Settings > Freecam) --------------------------

/// Base camera speed, in blocks per second.
pub const SETTING_SPEED: &str = "speed";
/// Default base speed. A player walks at ~4 m/s and sprints at ~5.4 m/s;
/// 12 m/s flies comfortably and the range's top (60) is near the render
/// distance ceiling, so the bracket covers useful freecam speeds.
pub const SETTING_SPEED_DEFAULT: f64 = 12.0;
pub const SETTING_SPEED_MIN: f64 = 1.0;
pub const SETTING_SPEED_MAX: f64 = 60.0;
pub const SETTING_SPEED_STEP: f64 = 0.5;
pub const SETTING_SPEED_LABEL: &str = "freecam.settings.speed";
pub const SETTING_SPEED_LABEL_EN: &str = "Camera speed (blocks/second)";
pub const SETTING_SPEED_TOOLTIP: &str = "freecam.settings.speed.tooltip";
pub const SETTING_SPEED_TOOLTIP_EN: &str =
    "How fast the camera flies with WASD, in blocks per second.";

/// Multiplier applied while the speed-boost key (Shift) is held.
pub const SETTING_FAST_MULTIPLIER: &str = "fast_multiplier";
pub const SETTING_FAST_MULTIPLIER_DEFAULT: f64 = 3.0;
pub const SETTING_FAST_MULTIPLIER_MIN: f64 = 1.0;
pub const SETTING_FAST_MULTIPLIER_MAX: f64 = 20.0;
pub const SETTING_FAST_MULTIPLIER_STEP: f64 = 0.5;
pub const SETTING_FAST_MULTIPLIER_LABEL: &str = "freecam.settings.fast_multiplier";
pub const SETTING_FAST_MULTIPLIER_LABEL_EN: &str = "Speed boost multiplier";
pub const SETTING_FAST_MULTIPLIER_TOOLTIP: &str = "freecam.settings.fast_multiplier.tooltip";
pub const SETTING_FAST_MULTIPLIER_TOOLTIP_EN: &str =
    "How much faster the camera flies while the boost key is held.";

/// Mouse-look sensitivity multiplier. 1.0 matches vanilla's per-turn feel.
pub const SETTING_SENSITIVITY: &str = "sensitivity";
pub const SETTING_SENSITIVITY_DEFAULT: f64 = 1.0;
pub const SETTING_SENSITIVITY_MIN: f64 = 0.1;
pub const SETTING_SENSITIVITY_MAX: f64 = 5.0;
pub const SETTING_SENSITIVITY_STEP: f64 = 0.1;
pub const SETTING_SENSITIVITY_LABEL: &str = "freecam.settings.sensitivity";
pub const SETTING_SENSITIVITY_LABEL_EN: &str = "Mouse sensitivity";
pub const SETTING_SENSITIVITY_TOOLTIP: &str = "freecam.settings.sensitivity.tooltip";
pub const SETTING_SENSITIVITY_TOOLTIP_EN: &str =
    "How fast the camera turns with the mouse. 1 matches vanilla.";

/// Whether the camera collides with solid blocks. Off by default (unrestricted
/// flight); on gives per-axis sliding collision via real world queries.
pub const SETTING_COLLISION: &str = "collision";
pub const SETTING_COLLISION_DEFAULT: bool = false;
pub const SETTING_COLLISION_LABEL: &str = "freecam.settings.collision";
pub const SETTING_COLLISION_LABEL_EN: &str = "Collision with blocks";
pub const SETTING_COLLISION_TOOLTIP: &str = "freecam.settings.collision.tooltip";
pub const SETTING_COLLISION_TOOLTIP_EN: &str =
    "Stop the camera at solid blocks, sliding along walls. Off flies freely.";

// --- Toggle keybinding (Options > Controls > Freecam) ---------------------

/// The key binding identifier registered in Options > Controls.
pub const KEY_ID: &str = "toggle";
/// The default key binding (F6).
pub const KEY_DEFAULT: &str = "key.keyboard.f6";
/// The label shown in the Controls menu (a translation key).
pub const KEY_LABEL: &str = "freecam.key.toggle";
/// The English text for the key label.
pub const KEY_LABEL_EN: &str = "Toggle freecam";
/// The translation code runtime strings are installed under.
pub const TRANSLATION_CODE: &str = "en_us";

// --- Movement: physical vanilla key names (read live, not rebound) --------
//
// Freecam movement keys are fixed physical keys, not the player's movement
// bindings: the mod's controls are its own contract. `is_key_down` reads the
// live physical-key state by these vanilla names; an unknown name reads as
// not-down, so a typo degrades to "no movement", never a panic. Either side of
// a modifier counts (left or right control / shift), the freecam convention.

/// Forward (W).
pub const KEY_FORWARD: &str = "key.keyboard.w";
/// Backward (S).
pub const KEY_BACK: &str = "key.keyboard.s";
/// Strafe left (A).
pub const KEY_LEFT: &str = "key.keyboard.a";
/// Strafe right (D).
pub const KEY_RIGHT: &str = "key.keyboard.d";
/// Up (Space).
pub const KEY_UP: &str = "key.keyboard.space";
/// Down (either Control).
pub const KEY_DOWN_LEFT: &str = "key.keyboard.left.control";
pub const KEY_DOWN_RIGHT: &str = "key.keyboard.right.control";
/// Speed boost (either Shift).
pub const KEY_FAST_LEFT: &str = "key.keyboard.left.shift";
pub const KEY_FAST_RIGHT: &str = "key.keyboard.right.shift";

// --- Timing and geometry constants ---------------------------------------

/// The client tick rate, in ticks per second. Movement integrates once per
/// client tick, so a speed in blocks/second is `speed / TICKS_PER_SECOND`
/// blocks per tick.
pub const TICKS_PER_SECOND: f64 = 20.0;

/// `Entity.turn` units per degree. The `player_turn` hook's deltas are in
/// `Entity.turn` units, 0.15 degrees each, so `degrees = units * 0.15`.
pub const TURN_UNITS_PER_DEGREE: f64 = 0.15;

/// Largest magnitude pitch (degrees) the camera holds. Vanilla clamps the
/// player's pitch to ±90; freecam matches it so the view never flips over.
pub const MAX_PITCH: f64 = 90.0;

/// The largest single-axis component (in blocks) a collision sub-step may move.
/// Half a block is small enough that a point camera cannot tunnel through a
/// one-block-thick wall between sub-steps.
pub const COLLISION_MAX_STEP: f64 = 0.5;
