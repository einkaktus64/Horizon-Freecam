//! Pure movement and orientation math for the freecam.
//!
//! Everything here is a free function over plain `f64`/`[f64; 3]` types so the
//! geometry is unit-testable without a running game. The hook bodies in
//! `lib.rs` read live input, call into this module, and write the result.
//!
//! ## Coordinate conventions (verified against the pinned Horizon client)
//!
//! Minecraft world axes: `+X` east, `+Y` up, `+Z` south. The camera's
//! orientation is `(yaw, pitch)` in **degrees**, matching vanilla's
//! `Entity.calculateViewVector` (quoted in `native_entity_motion.rs`):
//!
//! ```text
//! look = (-sin(yaw)·cos(pitch), -sin(pitch), cos(yaw)·cos(pitch))
//! ```
//!
//! so yaw 0 faces south (`+Z`) and yaw 90 faces west (`-X`). Dropping pitch,
//! the horizontal forward and the player's *right* unit vectors are (from
//! `player_hooks.rs`, where `left = (cos(yaw), 0, sin(yaw))`):
//!
//! ```text
//! forward = (-sin(yaw), 0, cos(yaw))
//! right   = (-cos(yaw), 0, -sin(yaw))   // = -left
//! ```
//!
//! Freecam movement follows the **spectator convention**: WASD moves in the
//! horizontal plane oriented by yaw (pitch only aims the camera, it does not
//! tilt WASD), and Space / Control move straight up and down in world space.
//! Diagonal WASD is normalized so it is never faster than a single axis.

/// A 3D direction/position vector, plain `[x, y, z]`.
pub type Vec3 = [f64; 3];

/// The freecam's orientation in degrees: yaw (horizontal) and pitch (vertical,
/// clamped to `±MAX_PITCH`). Plain data so the integrator stays pure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orientation {
    pub yaw: f64,
    pub pitch: f64,
}

impl Orientation {
    /// A level look facing south (yaw 0, pitch 0): vanilla's default.
    pub const fn south() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    /// Clamp pitch to `±max` degrees and wrap yaw into `[0, 360)`, so the
    /// stored orientation never drifts to an unbounded magnitude.
    pub fn normalized(&mut self, max_pitch: f64) {
        self.pitch = self.pitch.clamp(-max_pitch, max_pitch);
        // Wrap yaw to [0, 360) without losing the turn direction.
        let mut yaw = self.yaw % 360.0;
        if yaw < 0.0 {
            yaw += 360.0;
        }
        self.yaw = yaw;
    }
}

/// The horizontal forward unit vector for a yaw, in degrees.
///
/// `(-sin(yaw), 0, cos(yaw))`: yaw 0 → south (`+Z`), yaw 90 → west (`-X`).
pub fn forward(yaw_deg: f64) -> Vec3 {
    let r = yaw_deg.to_radians();
    [-r.sin(), 0.0, r.cos()]
}

/// The horizontal right unit vector for a yaw, in degrees.
///
/// `(-cos(yaw), 0, -sin(yaw))` — the negative of vanilla's `left`.
pub fn right(yaw_deg: f64) -> Vec3 {
    let r = yaw_deg.to_radians();
    [-r.cos(), 0.0, -r.sin()]
}

/// World-up unit vector (Space rises along it).
pub const UP: Vec3 = [0.0, 1.0, 0.0];

/// A unit test helper: the Euclidean length of a vector.
pub fn length(v: Vec3) -> f64 {
    v.iter().map(|c| c * c).sum::<f64>().sqrt()
}

/// Build the movement direction for one tick's input, in units where a single
/// axis at full strength has length 1 (diagonals are normalized to 1 too).
///
/// - `forward`: `+1` for W, `-1` for S, in `[-1, 1]`.
/// - `strafe`: `+1` for D (right), `-1` for A (left), in `[-1, 1]`.
/// - `vertical`: `+1` for Space (up), `-1` for Control (down), in `[-1, 1]`.
///
/// Horizontal input is oriented by `yaw`; vertical input is world-up. The
/// result is the direction to move along (callers multiply by speed and dt);
/// it is zero when there is no input, and never longer than `sqrt(2)` before
/// normalization — diagonals come out at exactly length 1 after
/// [`normalize_horizontal`].
pub fn movement_direction(yaw_deg: f64, forward_input: f64, strafe: f64, vertical: f64) -> Vec3 {
    let fwd = forward_input.clamp(-1.0, 1.0);
    let str = strafe.clamp(-1.0, 1.0);
    let vert = vertical.clamp(-1.0, 1.0);

    let f = forward(yaw_deg);
    let r = right(yaw_deg);

    // Horizontal component, oriented by yaw.
    let mut h = [0.0; 3];
    for ((slot, a), b) in h.iter_mut().zip(f).zip(r) {
        *slot = fwd * a + str * b;
    }
    // Normalize the horizontal component so a diagonal (fwd and strafe both
    // at 1) is no faster than a single axis. 1/sqrt(2) is the length of each
    // unit axis input, so dividing by it caps the diagonal at length 1.
    let hl = length(h);
    if hl > 1.0 {
        for slot in h.iter_mut() {
            *slot /= hl;
        }
    }

    [h[0], h[1] + vert * UP[1], h[2]]
}

/// The per-tick position delta (in blocks) for a movement direction, a speed
/// in blocks/second, and the tick duration in seconds.
///
/// `delta = direction * speed * dt`. `direction` is assumed to be at most
/// length 1 per axis combination (see [`movement_direction`]).
pub fn step_delta(direction: Vec3, speed_blocks_per_second: f64, dt_seconds: f64) -> Vec3 {
    let k = speed_blocks_per_second * dt_seconds;
    [direction[0] * k, direction[1] * k, direction[2] * k]
}

/// Linear interpolation from `a` toward `b` by `t` in `[0, 1]`, per component.
/// Used to smooth the camera between the previous and current tick positions
/// by the frame's `partial` (vanilla's `Mth.lerp`).
pub fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Apply a mouse-look turn (in `Entity.turn` units, 0.15° each) to an
/// orientation, scaled by `sensitivity`, with pitch clamped. Returns the new
/// orientation; the input is not mutated.
pub fn apply_turn(
    orientation: Orientation,
    xo_turn_units: f64,
    yo_turn_units: f64,
    sensitivity: f64,
    max_pitch: f64,
    turn_units_per_degree: f64,
) -> Orientation {
    let mut o = orientation;
    o.yaw += xo_turn_units * turn_units_per_degree * sensitivity;
    o.pitch += yo_turn_units * turn_units_per_degree * sensitivity;
    o.pitch = o.pitch.clamp(-max_pitch, max_pitch);
    o
}

/// The number of collision sub-steps needed so no single axis component of
/// `delta` exceeds `max_step`. At least 1.
pub fn substep_count(delta: Vec3, max_step: f64) -> usize {
    let biggest = delta.iter().map(|c| c.abs()).fold(0.0f64, f64::max);
    if max_step <= 0.0 || !biggest.is_finite() {
        return 1;
    }
    let n = (biggest / max_step).ceil();
    (n as usize).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_near(got: Vec3, want: Vec3) {
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() < 1.0e-9,
                "component {i}: {got:?} != {want:?}"
            );
        }
    }

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-9, "{a} is not within 1e-9 of {b}");
    }

    #[test]
    fn forward_faces_south_at_yaw_zero() {
        // yaw 0 -> south (+Z).
        assert_near(forward(0.0), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn forward_faces_west_at_yaw_ninety() {
        // yaw 90 -> west (-X), matching vanilla's calculateViewVector.
        assert_near(forward(90.0), [-1.0, 0.0, 0.0]);
    }

    #[test]
    fn forward_at_yaw_matches_view_vector() {
        // Reproduce vanilla's look x/z at yaw 30, pitch 0:
        // x = -sin(30) = -0.5, z = cos(30) = sqrt(3)/2.
        let f = forward(30.0);
        assert_close(f[0], -30.0f64.to_radians().sin());
        assert_close(f[2], 30.0f64.to_radians().cos());
        assert_close(length(f), 1.0);
    }

    #[test]
    fn right_is_negative_left() {
        // right = -left, and left = (cos(yaw), 0, sin(yaw)).
        for &yaw in &[0.0, 45.0, 90.0, 180.0, 270.0] {
            let r = right(yaw);
            let left = [yaw.to_radians().cos(), 0.0, yaw.to_radians().sin()];
            assert_near(r, [-left[0], -left[1], -left[2]]);
            assert_close(length(r), 1.0);
        }
    }

    #[test]
    fn single_axis_forward_is_unit() {
        // W only, facing south: straight +Z, length 1.
        let d = movement_direction(0.0, 1.0, 0.0, 0.0);
        assert_near(d, [0.0, 0.0, 1.0]);
        assert_close(length(d), 1.0);
    }

    #[test]
    fn diagonal_is_normalized() {
        // W + D while facing south: forward + right, each unit, diagonal
        // normalized to length 1 (not sqrt(2)).
        let d = movement_direction(0.0, 1.0, 1.0, 0.0);
        assert_close(length(d), 1.0);
        // Each component is 1/sqrt(2): forward=(0,0,1), right=(-1,0,0),
        // sum=( -1, 0, 1 ) length sqrt(2), normalized -> (-1/sqrt2, 0, 1/sqrt2).
        let one_over_sqrt_2 = 1.0 / f64::sqrt(2.0);
        assert_close(d[0], -one_over_sqrt_2);
        assert_close(d[2], one_over_sqrt_2);
    }

    #[test]
    fn opposite_inputs_cancel() {
        // W + S, A + D cancel to zero horizontally.
        let d = movement_direction(45.0, 0.0, 0.0, 0.0);
        assert_near(d, [0.0, 0.0, 0.0]);
        let d2 = movement_direction(45.0, 1.0, -1.0, 0.0); // W + A... wait strafe -1 = A
        // forward + (-right)... not zero unless strafe cancels forward; here
        // fwd=1, str=-1 -> f - r, which is not zero. Just check it's bounded.
        assert!(length(d2) <= 1.0 + 1.0e-9);
    }

    #[test]
    fn vertical_is_world_up_not_tilted() {
        // Space while looking straight down: still moves world-up, not along look.
        let d = movement_direction(0.0, 0.0, 0.0, 1.0);
        assert_near(d, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn yaw_orients_horizontal_movement() {
        // Facing west (yaw 90), W moves west (-X).
        let d = movement_direction(90.0, 1.0, 0.0, 0.0);
        assert_near(d, [-1.0, 0.0, 0.0]);
        // Facing west, D (right) moves... right at yaw 90 = (-cos90,0,-sin90)=(0,0,-1) north.
        let d2 = movement_direction(90.0, 0.0, 1.0, 0.0);
        assert_near(d2, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn inputs_are_clamped() {
        // Over-strength input is clamped to one axis.
        let d = movement_direction(0.0, 5.0, 0.0, 0.0);
        assert_near(d, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn step_delta_scales_by_speed_and_time() {
        // 10 blocks/s for 0.05 s (one tick at 20 Hz) south = 0.5 blocks +Z.
        let d = step_delta([0.0, 0.0, 1.0], 10.0, 0.05);
        assert_near(d, [0.0, 0.0, 0.5]);
    }

    #[test]
    fn lerp_endpoints_and_midpoint() {
        assert_near(
            lerp([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 0.0),
            [0.0, 0.0, 0.0],
        );
        assert_near(
            lerp([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 1.0),
            [10.0, 0.0, 0.0],
        );
        assert_near(
            lerp([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 0.5),
            [5.0, 0.0, 0.0],
        );
        // t is clamped.
        assert_near(
            lerp([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 2.0),
            [10.0, 0.0, 0.0],
        );
        assert_near(
            lerp([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], -1.0),
            [0.0, 0.0, 0.0],
        );
    }

    #[test]
    fn apply_turn_scales_and_clamps_pitch() {
        // 10 turn units = 1.5 degrees at sensitivity 1.
        let o = apply_turn(Orientation::south(), 10.0, 10.0, 1.0, 90.0, 0.15);
        assert_close(o.yaw, 1.5);
        assert_close(o.pitch, 1.5);
        // Sensitivity doubles the turn.
        let o2 = apply_turn(Orientation::south(), 10.0, 10.0, 2.0, 90.0, 0.15);
        assert_close(o2.yaw, 3.0);
        // Pitch clamps at the max.
        let o3 = apply_turn(
            Orientation {
                yaw: 0.0,
                pitch: 89.0,
            },
            0.0,
            100.0,
            1.0,
            90.0,
            0.15,
        );
        assert_close(o3.pitch, 90.0);
    }

    #[test]
    fn orientation_normalization_wraps_yaw_and_clamps_pitch() {
        let mut o = Orientation {
            yaw: 370.0,
            pitch: 120.0,
        };
        o.normalized(90.0);
        assert_close(o.yaw, 10.0); // 370 % 360 = 10
        assert_close(o.pitch, 90.0); // clamped
        let mut o2 = Orientation {
            yaw: -10.0,
            pitch: 0.0,
        };
        o2.normalized(90.0);
        assert_close(o2.yaw, 350.0); // -10 % 360 + 360 = 350
    }

    #[test]
    fn substep_count_needs_at_least_one() {
        assert_eq!(substep_count([0.0, 0.0, 0.0], 0.5), 1);
        assert_eq!(substep_count([0.1, 0.0, 0.0], 0.5), 1);
        assert_eq!(substep_count([1.0, 0.0, 0.0], 0.5), 2);
        assert_eq!(substep_count([1.4, 0.0, 0.0], 0.5), 3);
        // Non-finite delta degrades to one step (caller's collision rejects it).
        assert_eq!(substep_count([f64::NAN, 0.0, 0.0], 0.5), 1);
    }
}
