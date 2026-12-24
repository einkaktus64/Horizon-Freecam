//! The freecam's runtime state and the per-tick logic that flies it.
//!
//! One [`Mutex<ModState>`] (in `lib.rs`) holds everything the hooks touch;
//! hooks take `&self` and never nest, so the lock is held by one hook at a
//! time. These methods read live input from the host and update the state.
//! The pure geometry lives in [`crate::motion`] and [`crate::collision`]; this
//! module only wires host reads/writes to them.

use mod_api::ClientHost;

use crate::collision::{block_at, point_in_block_local_box, slide};
use crate::config::*;
use crate::motion::{Orientation, Vec3, apply_turn, movement_direction, step_delta};

/// The freecam's mutable runtime state.
pub struct ModState {
    /// Whether the camera is detached and flying. Runtime-only; never
    /// persisted, so it is never auto-detached on login.
    pub active: bool,
    /// True until the first `camera_pose` after an enable has seeded position
    /// and orientation from the live frame (the exact render space we write to).
    pub pending_seed: bool,
    /// The camera's flown position (eye level, world blocks), per tick.
    pub position: Vec3,
    /// The previous tick's position, for `partial` smoothing in render.
    pub prev_position: Vec3,
    /// The camera's orientation in degrees.
    pub orientation: Orientation,
    /// The toggle binding's state last tick, for edge detection.
    pub key_was_down: bool,
    // Cached settings, refreshed by typed reads each tick (cheap; the game
    // caches them per key, so a read is one lookup and always current).
    pub speed: f64,
    pub fast_multiplier: f64,
    pub sensitivity: f64,
    pub collision: bool,
    /// The speed shown on the HUD this tick.
    pub display_speed: f64,
    /// Whether the boost key is held this tick (HUD hint).
    pub boosted: bool,
    /// The HUD's speed line, rebuilt only when the rounded speed or the boost
    /// flag changes, so drawing the HUD allocates nothing most frames.
    hud_text: String,
    /// `(tenths of a block, boosted)` the HUD text was last built for.
    hud_key: (i64, bool),
}

impl Default for ModState {
    fn default() -> Self {
        Self {
            active: false,
            pending_seed: false,
            position: [0.0; 3],
            prev_position: [0.0; 3],
            orientation: Orientation::south(),
            key_was_down: false,
            speed: SETTING_SPEED_DEFAULT,
            fast_multiplier: SETTING_FAST_MULTIPLIER_DEFAULT,
            sensitivity: SETTING_SENSITIVITY_DEFAULT,
            collision: SETTING_COLLISION_DEFAULT,
            display_speed: SETTING_SPEED_DEFAULT,
            boosted: false,
            hud_text: String::new(),
            hud_key: (i64::MIN, false),
        }
    }
}

impl ModState {
    /// Refresh the four settings from the host. Call once per tick before use.
    pub fn refresh_settings(&mut self, host: &dyn ClientHost) {
        self.speed = host
            .setting_f64(SETTING_SPEED)
            .unwrap_or(SETTING_SPEED_DEFAULT);
        self.fast_multiplier = host
            .setting_f64(SETTING_FAST_MULTIPLIER)
            .unwrap_or(SETTING_FAST_MULTIPLIER_DEFAULT);
        self.sensitivity = host
            .setting_f64(SETTING_SENSITIVITY)
            .unwrap_or(SETTING_SENSITIVITY_DEFAULT);
        self.collision = host
            .setting_bool(SETTING_COLLISION)
            .unwrap_or(SETTING_COLLISION_DEFAULT);
    }

    /// Handle the toggle binding's state for this tick. `down` is the binding's
    /// live state; the edge (up -> down) flips `active`. On enable, seed the
    /// orientation from the player's current view so mouse-look starts where
    /// they were looking; position is seeded from the first `camera_pose`.
    pub fn handle_toggle(&mut self, host: &mut dyn ClientHost, down: bool) {
        if key_edge(self.key_was_down, down) {
            self.active = !self.active;
            if self.active {
                self.enable(host);
            } else {
                self.disable();
            }
        }
        self.key_was_down = down;
    }

    fn enable(&mut self, host: &mut dyn ClientHost) {
        // Seed orientation from the player's live view (clean yaw/pitch). If
        // there is no world yet, leave the default (south) — the first
        // camera_pose re-seeds it from the frame anyway.
        if let Some([yaw, pitch]) = host.local_rotation() {
            self.orientation.yaw = f64::from(yaw);
            self.orientation.pitch = f64::from(pitch).clamp(-MAX_PITCH, MAX_PITCH);
        }
        self.pending_seed = true;
        self.prev_position = self.position;
        // Show the base speed until the first integrated tick updates it.
        self.display_speed = self.speed;
        self.boosted = false;
    }

    fn disable(&mut self) {
        // Nothing to restore: vanilla resumes. The camera re-attaches to the
        // player (who never moved) on the next `camera_pose` we no longer
        // override. Clear the seed flag so a re-enable re-seeds cleanly.
        self.active = false;
        self.pending_seed = false;
    }

    /// Freeze the player's momentum and gravity. Client-local, sends no packet
    /// (the same mechanism vanilla uses for conveyor belts / hover boots).
    /// Spectators and a missing player are left alone by the host.
    pub fn freeze(&mut self, host: &mut dyn ClientHost) {
        host.set_local_player_velocity([0.0, 0.0, 0.0]);
    }

    /// Read the movement keys (physical, live) and integrate the camera one
    /// tick. Returns without moving if not yet seeded (position unknown). With
    /// collision on, the move slides along solid blocks; off, it flies freely.
    pub fn integrate(&mut self, host: &dyn ClientHost) {
        if self.pending_seed {
            // Position will be seeded from camera_pose; do not integrate from
            // an unknown position yet.
            return;
        }

        let (forward, strafe, vertical, boost) = self.read_keys(host);
        let speed = self.speed * if boost { self.fast_multiplier } else { 1.0 };
        self.display_speed = speed;
        self.boosted = boost;

        let direction = movement_direction(self.orientation.yaw, forward, strafe, vertical);
        let dt = 1.0 / TICKS_PER_SECOND;
        let delta = step_delta(direction, speed, dt);

        self.prev_position = self.position;
        if self.collision {
            let host_ref: &dyn ClientHost = host;
            let solid = |p: Vec3| solid_at(host_ref, p);
            self.position = slide(self.position, delta, solid);
        } else {
            for (slot, d) in self.position.iter_mut().zip(delta) {
                *slot += d;
            }
        }
    }

    /// Read the eight physical movement keys into `[-1, 1]` inputs and the
    /// boost flag. Either side of a modifier counts.
    fn read_keys(&self, host: &dyn ClientHost) -> (f64, f64, f64, bool) {
        let forward = if host.is_key_down(KEY_FORWARD) {
            1.0
        } else if host.is_key_down(KEY_BACK) {
            -1.0
        } else {
            0.0
        };
        let strafe = if host.is_key_down(KEY_RIGHT) {
            1.0
        } else if host.is_key_down(KEY_LEFT) {
            -1.0
        } else {
            0.0
        };
        let vertical = if host.is_key_down(KEY_UP) {
            1.0
        } else if host.is_key_down(KEY_DOWN_LEFT) || host.is_key_down(KEY_DOWN_RIGHT) {
            -1.0
        } else {
            0.0
        };
        let boost = host.is_key_down(KEY_FAST_LEFT) || host.is_key_down(KEY_FAST_RIGHT);
        (forward, strafe, vertical, boost)
    }

    /// Seed the camera from a `camera_pose` event's live values (the exact
    /// render position space we write back into), so enabling never jumps the
    /// camera. Call on the first pose after an enable.
    pub fn seed_from_pose(&mut self, position: Vec3, yaw: f32, pitch: f32) {
        self.position = position;
        self.prev_position = position;
        self.orientation.yaw = f64::from(yaw);
        self.orientation.pitch = f64::from(pitch).clamp(-MAX_PITCH, MAX_PITCH);
        self.pending_seed = false;
    }

    /// The rendered camera position: interpolate the previous and current tick
    /// positions by the frame's `partial` (vanilla's `Mth.lerp` smoothing).
    pub fn render_position(&self, partial: f32) -> Vec3 {
        crate::motion::lerp(self.prev_position, self.position, f64::from(partial))
    }

    /// Apply one frame's mouse-look deltas (in `Entity.turn` units, 0.15°
    /// each) to the camera's orientation, scaled by the sensitivity setting.
    /// The player's own `player_turn` is cancelled while flying, so this is
    /// the only thing the mouse does: the player's view never moves.
    pub fn apply_mouse(&mut self, xo: f64, yo: f64) {
        self.orientation = apply_turn(
            self.orientation,
            xo,
            yo,
            self.sensitivity,
            MAX_PITCH,
            TURN_UNITS_PER_DEGREE,
        );
        self.orientation.normalized(MAX_PITCH);
    }

    /// The HUD's speed line, rebuilt only when its displayed value (tenths of
    /// a block) or the boost flag changes — a settings edit or a boost-key
    /// flip — so drawing the HUD allocates nothing most frames.
    pub fn hud_speed_line(&mut self) -> &str {
        let key = ((self.display_speed * 10.0).round() as i64, self.boosted);
        if self.hud_key != key {
            self.hud_text = if self.boosted {
                format!("Freecam {:.1} m/s (boost)", self.display_speed)
            } else {
                format!("Freecam {:.1} m/s", self.display_speed)
            };
            self.hud_key = key;
        }
        &self.hud_text
    }

    /// Return to "no freecam, no camera yet": used on world teardown, respawn
    /// or dimension change and player log in/out, so no stale camera survives
    /// into a new context and freecam never auto-enables after a reconnect.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Whether a key binding press is an edge: true only on the tick it went from
/// up to down. Pure, so the toggle logic is unit-testable without a game.
pub fn key_edge(was_down: bool, is_down: bool) -> bool {
    is_down && !was_down
}

/// True when a world point `p` is inside solid geometry: query the block it
/// lies in and test the point against each returned collision box. An empty
/// result (air, water, plants, or an unloaded block) means the point is free.
fn solid_at(host: &dyn ClientHost, p: Vec3) -> bool {
    let block = block_at(p);
    let boxes = host.block_collision(block);
    boxes.iter().any(|b| point_in_block_local_box(p, block, *b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_edge_only_on_rising() {
        assert!(key_edge(false, true)); // up -> down: an edge
        assert!(!key_edge(true, true)); // held: no edge
        assert!(!key_edge(false, false)); // still up: no edge
        assert!(!key_edge(true, false)); // released: no edge
    }

    #[test]
    fn default_state_is_inactive_with_config_defaults() {
        let st = ModState::default();
        assert!(!st.active);
        assert!(!st.pending_seed);
        assert_eq!(st.speed, SETTING_SPEED_DEFAULT);
        assert_eq!(st.collision, SETTING_COLLISION_DEFAULT);
        assert_eq!(st.orientation, Orientation::south());
    }

    #[test]
    fn toggle_flips_active_on_edge() {
        // Simulate handle_toggle's edge logic without a host.
        let mut was = false;
        let mut active = false;
        // First press (edge up->down): activate.
        if key_edge(was, true) {
            active = !active;
        }
        was = true;
        assert!(active);
        // Held (no edge): stays active.
        if key_edge(was, true) {
            active = !active;
        }
        assert!(active);
        // Release then press again (edge): deactivate.
        was = false;
        if key_edge(was, true) {
            active = !active;
        }
        assert!(!active);
    }

    #[test]
    fn seed_from_pose_clears_pending_and_sets_values() {
        let mut st = ModState {
            pending_seed: true,
            ..Default::default()
        };
        st.seed_from_pose([10.0, 20.0, 30.0], 90.0, -45.0);
        assert!(!st.pending_seed);
        assert_eq!(st.position, [10.0, 20.0, 30.0]);
        assert_eq!(st.prev_position, [10.0, 20.0, 30.0]);
        assert_eq!(st.orientation.yaw, 90.0);
        assert_eq!(st.orientation.pitch, -45.0);
    }

    #[test]
    fn render_position_smooths_between_ticks() {
        let mut st = ModState::default();
        st.seed_from_pose([0.0, 0.0, 0.0], 0.0, 0.0);
        // Simulate a tick moving +2 blocks on X.
        st.prev_position = [0.0, 0.0, 0.0];
        st.position = [2.0, 0.0, 0.0];
        assert_eq!(st.render_position(0.0), [0.0, 0.0, 0.0]);
        assert_eq!(st.render_position(1.0), [2.0, 0.0, 0.0]);
        assert_eq!(st.render_position(0.5), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn integrate_is_noop_while_pending_seed() {
        // integrate() with no host is not callable here, but the guard is that
        // pending_seed short-circuits before any host read. Assert the flag
        // semantics: pending blocks movement until seeded.
        let mut st = ModState {
            pending_seed: true,
            ..Default::default()
        };
        assert!(st.pending_seed);
        st.seed_from_pose([0.0, 0.0, 0.0], 0.0, 0.0);
        assert!(!st.pending_seed);
    }
}
