//! The freecam HUD tag: a two-row indicator in the bottom-right corner while
//! the camera flies, showing what is active and how fast it moves.
//!
//! The speed line is rebuilt only when its displayed value (tenths of a block)
//! or the boost flag changes — a settings edit or a boost-key flip — so the
//! per-frame HUD path allocates nothing. `Corners::place` stacks the tag below
//! whatever else the corner holds, so it never overlaps other overlays.

use mod_api::{Corner, Corners, DrawContext};

use crate::state::ModState;

/// White text with a shadow: the same readability vanilla HUD text has.
const COLOR: u32 = 0xFFFF_FFFF;
/// One row of GUI text, in GUI pixels (vanilla's font is nine pixels tall).
const ROW: f32 = 9.0;
/// The tag's fixed title row.
const TITLE: &str = "Freecam";

/// Draw the freecam tag into the bottom-right corner. The caller has already
/// checked that freecam is active and the corner is free.
pub fn draw(st: &mut ModState, draw: &mut dyn DrawContext, corners: &mut Corners) {
    let line = st.hud_speed_line();
    let width = draw.text_width(TITLE).max(draw.text_width(line));
    let (x, y) = corners.place(Corner::BottomRight, width, ROW * 2.0);
    draw.text(TITLE, [x, y], COLOR, true);
    draw.text(line, [x, y + ROW], COLOR, true);
}
