//! Per-axis sliding collision for the freecam camera.
//!
//! The camera is treated as a **point**. Movement is resolved one axis at a
//! time (X, then Y, then Z), so when an axis would put the camera inside solid
//! geometry, that axis is refused and the others still apply — the camera
//! *slides* along walls instead of stopping dead. Each tick's delta is broken
//! into sub-steps no longer than [`COLLISION_MAX_STEP`] per axis, so a fast
//! camera cannot tunnel through a one-block-thick wall between checks.
//!
//! This is a pure function of a `solid` predicate, so the sliding logic is
//! unit-testable without a game. `lib.rs` supplies the predicate by querying
//! [`mod_api::ClientHost::block_collision`] for the block at each candidate
//! point; with collision disabled the caller skips this entirely and applies
//! the raw delta (unrestricted flight).

use crate::config::COLLISION_MAX_STEP;
use crate::motion::{Vec3, substep_count};

/// Move `pos` by `delta`, sliding along solid geometry.
///
/// `solid` returns `true` when a world point is inside solid geometry. The
/// move is resolved in sub-steps (at most [`COLLISION_MAX_STEP`] per axis each)
/// so thin walls cannot be tunnelled through. Within a sub-step, axes are
/// resolved X, then Y, then Z: an axis whose endpoint would be solid is left
/// where it was, and the remaining axes still move — sliding along the wall.
///
/// Returns the new position. A non-finite `delta` is rejected (returns `pos`
/// unchanged) so a bad setting can never teleport the camera. A camera already
/// embedded in solid geometry (collision enabled mid-flight inside a block, or
/// a block placed around it) moves unchecked for the tick: the solid test is
/// inclusive on every face, so an embedded point's neighbours can all be solid
/// and per-axis sliding would wedge it forever. Collision resumes on the next
/// tick once it is free.
pub fn slide(pos: Vec3, delta: Vec3, solid: impl Fn(Vec3) -> bool) -> Vec3 {
    // Reject non-finite motion outright: never move on NaN/inf.
    if delta.iter().any(|c| !c.is_finite()) || !pos.iter().all(|c| c.is_finite()) {
        return pos;
    }

    // Embedded escape hatch: already inside solid, so the sliding checks
    // below could refuse every direction. Move the whole delta unchecked;
    // the next tick re-probes and slides normally once free.
    if solid(pos) {
        return [pos[0] + delta[0], pos[1] + delta[1], pos[2] + delta[2]];
    }

    let steps = substep_count(delta, COLLISION_MAX_STEP);
    let sub = [
        delta[0] / steps as f64,
        delta[1] / steps as f64,
        delta[2] / steps as f64,
    ];

    let mut cur = pos;
    for _ in 0..steps {
        // X axis: move only if the endpoint is free.
        let x_try = [cur[0] + sub[0], cur[1], cur[2]];
        if !solid(x_try) {
            cur[0] = x_try[0];
        }
        // Y axis: at the (possibly slid) X.
        let y_try = [cur[0], cur[1] + sub[1], cur[2]];
        if !solid(y_try) {
            cur[1] = y_try[1];
        }
        // Z axis: at the (possibly slid) X and Y.
        let z_try = [cur[0], cur[1], cur[2] + sub[2]];
        if !solid(z_try) {
            cur[2] = z_try[2];
        }
    }
    cur
}

/// The world block a point lies in, as `[i32; 3]` (floor per axis).
///
/// This is the argument shape [`mod_api::ClientHost::block_collision`] takes.
/// Non-finite components floor to `i32::MIN`/`MAX`-guarded values via
/// [`f64::floor`]'s saturating cast; callers should reject non-finite points
/// before asking, but this never panics.
pub fn block_at(pos: Vec3) -> [i32; 3] {
    [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ]
}

/// True when a world point `p` lies inside an axis-aligned box given as
/// `[min_x, min_y, min_z, max_x, max_y, max_z]` in **block-local**
/// coordinates, with the block's world origin `origin` added.
///
/// `block_collision` returns block-local boxes (each within `[0, 1]` per axis
/// for the block at `pos`); adding the block's world position places them in
/// world space. The test is inclusive on all faces (a point exactly on a face
/// counts as inside), matching how vanilla treats touching a collision box.
pub fn point_in_block_local_box(p: Vec3, origin: [i32; 3], box_: [f64; 6]) -> bool {
    let [x0, y0, z0, x1, y1, z1] = box_;
    let ox = origin[0] as f64;
    let oy = origin[1] as f64;
    let oz = origin[2] as f64;
    p[0] >= x0 + ox
        && p[0] <= x1 + ox
        && p[1] >= y0 + oy
        && p[1] <= y1 + oy
        && p[2] >= z0 + oz
        && p[2] <= z1 + oz
}

#[cfg(test)]
mod tests {
    use super::*;

    // A solid wall occupying the half-space x >= 5 (a point is solid if its
    // x coordinate is at least 5). Mirrors "a wall of blocks east of x=5".
    fn wall_x(p: Vec3) -> bool {
        p[0] >= 5.0
    }

    // A floor at y <= 0 and a ceiling at y >= 4 (solid slab between).
    fn slab_y(p: Vec3) -> bool {
        p[1] <= 0.0 || p[1] >= 4.0
    }

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-9, "{a} is not within 1e-9 of {b}");
    }

    fn assert_near(got: Vec3, want: Vec3) {
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() < 1.0e-9,
                "component {i}: {got:?} != {want:?}"
            );
        }
    }

    #[test]
    fn free_space_moves_fully() {
        // Nothing solid: the whole delta applies.
        let start = [0.0, 0.0, 0.0];
        let delta = [1.0, 0.5, -0.5];
        let end = slide(start, delta, |_| false);
        assert_near(end, [1.0, 0.5, -0.5]);
    }

    #[test]
    fn blocked_axis_stops_others_slide() {
        // Wall at x >= 5. Move east+up into it: X is refused at the wall,
        // Y still moves (slides up along the wall face).
        let start = [4.0, 0.0, 0.0];
        let delta = [3.0, 1.0, 0.0]; // would reach x=7 (inside wall), y=1
        let end = slide(start, delta, wall_x);
        // X stops just before the wall (sub-steps of <=0.5 from x=4:
        // 4.5, 5.0 blocked -> stays 4.5). Y moves fully to 1.0.
        assert!(end[0] <= 5.0, "x must not enter the wall: {}", end[0]);
        assert!(
            end[0] >= 4.5,
            "x should reach as close as sub-steps allow: {}",
            end[0]
        );
        assert_close(end[1], 1.0); // y slid fully
        assert_close(end[2], 0.0); // z untouched
    }

    #[test]
    fn diagonal_into_corner_stops_both() {
        // Wall at x>=5 AND floor/ceiling slab; moving diagonally into the
        // corner is refused on the blocked axes.
        let start = [4.0, 2.0, 0.0];
        let delta = [2.0, 3.0, 0.0]; // x->6 (wall), y->5 (ceiling)
        let end = slide(start, delta, |p| wall_x(p) || slab_y(p));
        assert!(end[0] < 5.0);
        assert!(end[1] < 4.0);
    }

    #[test]
    fn no_tunneling_through_thin_wall() {
        // A one-block-thick wall at x in [5,6). A big eastward delta must not
        // pass through it to x=8.
        fn thin_wall(p: Vec3) -> bool {
            (5.0..6.0).contains(&p[0])
        }
        let start = [4.5, 0.0, 0.0];
        let delta = [4.0, 0.0, 0.0]; // would reach x=8.5, past the wall
        let end = slide(start, delta, thin_wall);
        assert!(end[0] < 5.0, "must not tunnel through the wall: {}", end[0]);
    }

    #[test]
    fn non_finite_delta_is_rejected() {
        let start = [1.0, 2.0, 3.0];
        let end = slide(start, [f64::NAN, 0.0, 0.0], |_| false);
        assert_near(end, start);
        let end2 = slide(start, [f64::INFINITY, 0.0, 0.0], |_| false);
        assert_near(end2, start);
    }

    #[test]
    fn zero_delta_is_noop() {
        let start = [2.0, 3.0, 4.0];
        let end = slide(start, [0.0, 0.0, 0.0], |_| true);
        assert_near(end, start);
    }

    #[test]
    fn starting_inside_solid_can_still_escape() {
        // If the camera starts inside solid geometry, moving *out* is allowed
        // (the escape direction is free), so it is never stuck forever.
        fn solid_box(p: Vec3) -> bool {
            // solid only in x in [0,1]
            (0.0..1.0).contains(&p[0])
        }
        let start = [0.5, 0.0, 0.0]; // inside the solid region
        // Move west (out of the solid): x decreases, stays free.
        let end = slide(start, [-1.0, 0.0, 0.0], solid_box);
        assert!(end[0] < 0.0, "should escape west: {}", end[0]);
    }

    #[test]
    fn block_at_floors_correctly() {
        assert_eq!(block_at([0.0, 0.0, 0.0]), [0, 0, 0]);
        assert_eq!(block_at([0.9, 0.9, 0.9]), [0, 0, 0]);
        assert_eq!(block_at([1.0, 2.0, 3.0]), [1, 2, 3]);
        assert_eq!(block_at([-0.1, -0.1, -0.1]), [-1, -1, -1]);
        assert_eq!(block_at([5.5, 60.0, 70.5]), [5, 60, 70]);
    }

    #[test]
    fn point_in_block_local_box_respects_origin() {
        // A full block [0,1]^3 at origin (10, 20, 30) covers world [10,11]x[20,21]x[30,31].
        let origin = [10, 20, 30];
        let full = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        assert!(point_in_block_local_box([10.5, 20.5, 30.5], origin, full));
        assert!(!point_in_block_local_box([11.5, 20.5, 30.5], origin, full)); // east of block
        assert!(point_in_block_local_box([10.0, 20.0, 30.0], origin, full)); // on the min face
        assert!(point_in_block_local_box([11.0, 21.0, 31.0], origin, full)); // on the max face
    }
}
