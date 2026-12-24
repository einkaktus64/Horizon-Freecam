//! Freecam: detaches the render camera from the player and flies it
//! independently with WASD and the mouse, while the player stays put.
//!
//! ## How it works (verified against the pinned Horizon client)
//!
//! The camera is separated from the player through the [`camera_pose`] hook,
//! which lets a mod override the frame's camera position, yaw and pitch. Only
//! the picture, the sound listener and the camera-facing billboards follow it;
//! the player, where they aim, the first-person hand and which chunks load all
//! stay player-side — nothing about the player's world state is changed or
//! spoofed, which is what makes this a genuinely client-side freecam.
//!
//! While active:
//! - [`camera_pose`] draws the world from the freecam's own position and
//!   orientation. The position is seeded from the first pose after enabling —
//!   the exact render space written back into — so enabling never jumps.
//! - [`movement_input`] is zeroed, so movement keys never walk the player.
//! - [`player_turn`] deltas drive the freecam's orientation and the event is
//!   cancelled, freezing the player's view.
//! - [`ClientHost::set_local_player_velocity`] is zeroed each tick
//!   (client-local, sends no packet), so momentum and gravity never drift the
//!   player: it is genuinely frozen, position and rotation alike.
//!
//! Toggling off stops all of the above at once: the camera re-attaches to the
//! player (who never moved) and vanilla controls resume. Lifecycle hooks
//! ([`client_level_load`]/[`client_level_unload`], [`client_player_clone`],
//! [`client_player_logging_in`]/[`client_player_logging_out`]) reset the state
//! on world teardown, respawn or dimension change, so no stale camera survives
//! into a new context and freecam never auto-enables after a reconnect.
//!
//! ## Known limitations (by design, detailed in the README)
//! - **Disable snap:** the player's view is frozen while flying, so on
//!   disable the camera re-attaches at the player's position and pre-enable
//!   look — the view snaps back. Re-orienting the player would need a
//!   server-visible look change, which this mod deliberately never does.
//! - Movement follows the spectator convention: WASD is horizontal (oriented
//!   by yaw only; pitch aims the camera), Space/Control are world-vertical.
//! - The mouse must stay grabbed (vanilla's own behaviour); the mod never
//!   releases it, because [`player_turn`] needs the grab to deliver deltas.
//!
//! ## Layout
//! - [`config`] — every constant: setting keys/defaults, key names, timings.
//! - [`motion`] — pure movement/orientation geometry (unit-tested).
//! - [`collision`] — per-axis sliding with sub-stepping (unit-tested).
//! - [`state`] — the runtime state and the per-tick logic that flies it.
//! - [`hud`] — the on-screen indicator.
//! - This file — the [`Hooks`] implementation wiring host events to the above.
//!
//! All state lives in one [`Mutex`]: hooks take `&self`, tick and render never
//! nest, so the lock is never contended or held across hooks.

mod collision;
mod config;
mod hud;
mod motion;
mod state;

use std::sync::{Mutex, MutexGuard, PoisonError};

use mod_api::{
    CameraPoseEvent, ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent,
    ClientPlayerCloneEvent, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent,
    ClientSetupEvent, ClientTickPreEvent, Corner, Flow, Hooks, KeyConflictContext, KeyRegistration,
    MovementInputEvent, PlayerTurnEvent, Registrar, RegistrationContext, RenderGuiPostEvent,
    SettingSpec,
};

use crate::config::*;
use crate::state::ModState;

/// The mod's state: one [`Mutex`] (see the module docs).
#[derive(Default)]
struct Freecam {
    state: Mutex<ModState>,
}

/// Lock the mod's state, recovering from a poisoned lock: the state holds no
/// invariants beyond itself, so a panic elsewhere must not wedge the mod.
fn lock(state: &Mutex<ModState>) -> MutexGuard<'_, ModState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[mod_api::horizon_mod]
impl Hooks for Freecam {
    /// Declare the settings (Options > Mod Settings > Freecam) and the toggle
    /// key binding (Options > Controls). Labels and tooltips are translation
    /// keys; the English text is installed in [`client_setup`].
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let _ = r.register_setting(
            SettingSpec::range(
                SETTING_SPEED,
                SETTING_SPEED_LABEL,
                SETTING_SPEED_MIN,
                SETTING_SPEED_MAX,
                SETTING_SPEED_STEP,
                SETTING_SPEED_DEFAULT,
            )
            .tooltip(SETTING_SPEED_TOOLTIP),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                SETTING_FAST_MULTIPLIER,
                SETTING_FAST_MULTIPLIER_LABEL,
                SETTING_FAST_MULTIPLIER_MIN,
                SETTING_FAST_MULTIPLIER_MAX,
                SETTING_FAST_MULTIPLIER_STEP,
                SETTING_FAST_MULTIPLIER_DEFAULT,
            )
            .tooltip(SETTING_FAST_MULTIPLIER_TOOLTIP),
        );
        let _ = r.register_setting(
            SettingSpec::range(
                SETTING_SENSITIVITY,
                SETTING_SENSITIVITY_LABEL,
                SETTING_SENSITIVITY_MIN,
                SETTING_SENSITIVITY_MAX,
                SETTING_SENSITIVITY_STEP,
                SETTING_SENSITIVITY_DEFAULT,
            )
            .tooltip(SETTING_SENSITIVITY_TOOLTIP),
        );
        let _ = r.register_setting(
            SettingSpec::toggle(
                SETTING_COLLISION,
                SETTING_COLLISION_LABEL,
                SETTING_COLLISION_DEFAULT,
            )
            .tooltip(SETTING_COLLISION_TOOLTIP),
        );

        // The toggle key, in Options > Controls. `InGame` keeps the binding
        // inert while any screen is open, so it never fires while typing in
        // chat or a text field.
        r.register_key_mapping(
            KeyRegistration::new(KEY_ID, KEY_DEFAULT)
                .label(KEY_LABEL)
                .context(KeyConflictContext::InGame),
        );
    }

    /// Install the mod's English strings for its labels, tooltips and key.
    ///
    /// Runtime translation entries overlay resource-pack values and survive
    /// language switches, falling back to these for other languages.
    fn client_setup(&self, host: &mut dyn ClientHost, _event: &mut ClientSetupEvent) {
        let entries = [
            (KEY_LABEL.to_string(), KEY_LABEL_EN.to_string()),
            (
                SETTING_SPEED_LABEL.to_string(),
                SETTING_SPEED_LABEL_EN.to_string(),
            ),
            (
                SETTING_SPEED_TOOLTIP.to_string(),
                SETTING_SPEED_TOOLTIP_EN.to_string(),
            ),
            (
                SETTING_FAST_MULTIPLIER_LABEL.to_string(),
                SETTING_FAST_MULTIPLIER_LABEL_EN.to_string(),
            ),
            (
                SETTING_FAST_MULTIPLIER_TOOLTIP.to_string(),
                SETTING_FAST_MULTIPLIER_TOOLTIP_EN.to_string(),
            ),
            (
                SETTING_SENSITIVITY_LABEL.to_string(),
                SETTING_SENSITIVITY_LABEL_EN.to_string(),
            ),
            (
                SETTING_SENSITIVITY_TOOLTIP.to_string(),
                SETTING_SENSITIVITY_TOOLTIP_EN.to_string(),
            ),
            (
                SETTING_COLLISION_LABEL.to_string(),
                SETTING_COLLISION_LABEL_EN.to_string(),
            ),
            (
                SETTING_COLLISION_TOOLTIP.to_string(),
                SETTING_COLLISION_TOOLTIP_EN.to_string(),
            ),
        ];
        let _ = host.set_translations(TRANSLATION_CODE, &entries);
    }

    /// The freecam's heartbeat, once per client tick: refresh the settings,
    /// watch the toggle binding for an edge, and while active freeze the
    /// player and fly the camera one tick.
    ///
    /// The toggle is polled rather than hooked: `is_down` on the registered
    /// binding respects the player's rebind, and the `InGame` conflict context
    /// keeps it inert in screens. Edge detection (up -> down) means one press
    /// flips freecam on or off, never twice.
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        let mut st = lock(&self.state);
        st.refresh_settings(host);
        let down = host.is_down(MOD_ID, KEY_ID);
        st.handle_toggle(host, down);
        if st.active {
            // Freeze first: zero the player's momentum/gravity (client-local,
            // no packet), then fly the camera. Both no-op cheaply outside a
            // world; the toggle only edges in while the game is running.
            st.freeze(host);
            st.integrate(host);
        }
    }

    /// Zero the player's movement input while flying, so their keys never walk
    /// them. Velocity is zeroed in [`client_tick_pre`]; this stops the input
    /// itself — the two together are the full freeze.
    fn movement_input(&self, _host: &dyn ClientHost, event: &mut MovementInputEvent) {
        if !lock(&self.state).active {
            return;
        }
        event.forward = 0.0;
        event.strafe = 0.0;
        event.jump = false;
        event.sneak = false;
        event.forward_key = false;
        event.backward_key = false;
        event.left_key = false;
        event.right_key = false;
        event.sprint = false;
    }

    /// Mouse-look drives the freecam while flying: the deltas are applied to
    /// the camera's orientation and the event is cancelled, so the player's
    /// view stays frozen. Outside freecam this is vanilla's turn, untouched.
    ///
    /// The mouse stays grabbed throughout (vanilla's own behaviour): the grab
    /// is what delivers these deltas, so releasing it would freeze the view
    /// *and* the camera.
    fn player_turn(&self, _host: &dyn ClientHost, event: &mut PlayerTurnEvent) -> Flow {
        let mut st = lock(&self.state);
        if !st.active {
            return Flow::Continue;
        }
        st.apply_mouse(event.xo, event.yo);
        Flow::Cancel
    }

    /// Draw the world from the freecam's camera while flying. The first pose
    /// after enabling seeds the position and orientation from the live frame —
    /// the exact render space written back below — so enabling never jumps;
    /// afterwards the position interpolates between the last two ticks by the
    /// frame's `partial` (vanilla's smoothing) and the orientation is exact.
    /// Vanilla keeps its own camera for non-finite values; the state never
    /// produces them (movement rejects non-finite deltas).
    fn camera_pose(&self, _host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        let mut st = lock(&self.state);
        if !st.active {
            return;
        }
        if st.pending_seed {
            st.seed_from_pose(*event.position, event.yaw, event.pitch);
            // This frame keeps vanilla's camera: the seed *is* what vanilla
            // would draw, so there is nothing to override yet.
            return;
        }
        let p = st.render_position(event.partial);
        event.position.copy_from_slice(&p);
        event.yaw = st.orientation.yaw as f32;
        event.pitch = st.orientation.pitch as f32;
    }

    /// The on-screen indicator: a small tag in the bottom-right corner while
    /// flying, skipped when vanilla already shows something there (e.g. F3).
    /// The hook only fires while the HUD shows, so F1 hides the tag too.
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let mut st = lock(&self.state);
        if !st.active || host.native_corner_shown(Corner::BottomRight) {
            return;
        }
        hud::draw(&mut st, event.draw, event.corners);
    }

    /// A new client level is loading: drop any freecam state so nothing stale
    /// crosses into the new world. Freecam never auto-enables here.
    fn client_level_load(&self, _host: &mut dyn ClientHost, _event: &mut ClientLevelLoadEvent<'_>) {
        lock(&self.state).reset();
    }

    /// The client level is unloading (disconnect, quit): same reset — the
    /// camera context is going away and must not outlive it.
    fn client_level_unload(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientLevelUnloadEvent<'_>,
    ) {
        lock(&self.state).reset();
    }

    /// The player entity was cloned — respawn, dimension change or rejoin.
    /// Any freecam in flight belongs to the old context: reset, so the fresh
    /// player and camera start clean and freecam stays off until toggled.
    fn client_player_clone(&self, _host: &mut dyn ClientHost, _event: &mut ClientPlayerCloneEvent) {
        lock(&self.state).reset();
    }

    /// A player logged in: defensive reset (the log-out reset normally covers
    /// this, but a reconnect that skips the log-out must not inherit state).
    fn client_player_logging_in(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        lock(&self.state).reset();
    }

    /// The player logged out: drop freecam so it never survives the
    /// connection it was flying in.
    fn client_player_logging_out(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingOutEvent,
    ) {
        lock(&self.state).reset();
    }
}
