//! Keeps Steam's guide-button shortcuts (PS + left stick = volume / track,
//! PS + L3 = play / pause, ...) off the virtual pad.
//!
//! Steam reads a PlayStation or Nintendo pad directly through `/dev/hidraw`,
//! so it already sees those shortcuts. Forwarding them to the virtual pad as
//! well makes Steam run every shortcut twice (volume jumps two steps,
//! play/pause cancels itself) and leaks the stick and buttons into the game.

use controlled_math::Vec2;

use crate::types::{GamepadButtons, ProcessedGamepadState};

/// A stick deflected past this during a shortcut stays hidden until it
/// returns inside it.
const STICK_RELEASE: f64 = 0.25;

/// USB vendors whose pads Steam reads over hidraw even while we hold the evdev
/// grab: Sony and Nintendo. Other pads (xpad, ...) reach Steam only through the
/// virtual pad, so their guide button must still be forwarded.
pub fn steam_reads_directly(device_id: &str) -> bool {
    device_id.starts_with("054c:") || device_id.starts_with("057e:")
}

macro_rules! combine {
    ($a:expr, $b:expr, $op:expr) => {{
        let (a, b, op): (GamepadButtons, GamepadButtons, fn(bool, bool) -> bool) = ($a, $b, $op);
        GamepadButtons {
            south: op(a.south, b.south),
            east: op(a.east, b.east),
            north: op(a.north, b.north),
            west: op(a.west, b.west),
            lb: op(a.lb, b.lb),
            rb: op(a.rb, b.rb),
            select: op(a.select, b.select),
            start: op(a.start, b.start),
            mode: op(a.mode, b.mode),
            l3: op(a.l3, b.l3),
            r3: op(a.r3, b.r3),
            dpad_up: op(a.dpad_up, b.dpad_up),
            dpad_down: op(a.dpad_down, b.dpad_down),
            dpad_left: op(a.dpad_left, b.dpad_left),
            dpad_right: op(a.dpad_right, b.dpad_right),
        }
    }};
}

/// Stateful output filter. Triggers always pass, so holding the guide button to
/// skip a track does not lift off the throttle.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShortcutGuard {
    /// Buttons pressed during a shortcut, hidden until each is released.
    held: GamepadButtons,
    left_hidden: bool,
    right_hidden: bool,
}

impl ShortcutGuard {
    pub fn apply(&mut self, s: &mut ProcessedGamepadState) {
        let deflected = |v: Vec2| v.x.hypot(v.y) > STICK_RELEASE;
        if s.buttons.mode {
            self.held = combine!(self.held, s.buttons, |a, b| a || b);
            self.left_hidden |= deflected(s.left.output);
            self.right_hidden |= deflected(s.right.output);
            s.buttons = GamepadButtons::default();
            s.left.output = Vec2::new(0.0, 0.0);
            s.right.output = Vec2::new(0.0, 0.0);
            return;
        }
        self.held = combine!(self.held, s.buttons, |a, b| a && b);
        self.held.mode = false;
        s.buttons = combine!(s.buttons, self.held, |a, b| a && !b);
        for (hidden, stick) in [(&mut self.left_hidden, &mut s.left), (&mut self.right_hidden, &mut s.right)] {
            *hidden &= deflected(stick.output);
            if *hidden {
                stick.output = Vec2::new(0.0, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use controlled_math::StickOutput;

    fn state(buttons: GamepadButtons, lx: f64, ly: f64) -> ProcessedGamepadState {
        ProcessedGamepadState {
            left: StickOutput { output: Vec2::new(lx, ly), ..Default::default() },
            right_trigger: 1.0,
            buttons,
            ..Default::default()
        }
    }

    #[test]
    fn shortcut_never_reaches_the_virtual_pad() {
        let mut g = ShortcutGuard::default();
        let mut s = state(GamepadButtons { mode: true, l3: true, ..Default::default() }, 0.0, 1.0);
        g.apply(&mut s);
        assert_eq!(s.buttons, GamepadButtons::default());
        assert_eq!((s.left.output.x, s.left.output.y), (0.0, 0.0));
        assert_eq!(s.right_trigger, 1.0, "throttle keeps working");
    }

    #[test]
    fn leftovers_stay_hidden_until_released() {
        let mut g = ShortcutGuard::default();
        g.apply(&mut state(GamepadButtons { mode: true, l3: true, ..Default::default() }, 0.0, 1.0));
        // Guide released first: L3 and the stick are still down, plus a fresh press.
        let mut s = state(GamepadButtons { l3: true, south: true, ..Default::default() }, 0.0, 0.9);
        g.apply(&mut s);
        assert_eq!(s.buttons, GamepadButtons { south: true, ..Default::default() });
        assert_eq!(s.left.output.y, 0.0);
        // Both released, then used again: back to normal.
        g.apply(&mut state(GamepadButtons::default(), 0.0, 0.0));
        let mut s = state(GamepadButtons { l3: true, ..Default::default() }, 0.0, 0.9);
        g.apply(&mut s);
        assert!(s.buttons.l3);
        assert_eq!(s.left.output.y, 0.9);
    }

    #[test]
    fn passes_everything_without_the_guide_button() {
        let mut g = ShortcutGuard::default();
        let original = state(GamepadButtons { south: true, start: true, ..Default::default() }, 0.5, -0.5);
        let mut s = original;
        g.apply(&mut s);
        assert_eq!(s, original);
    }

    #[test]
    fn only_hidraw_pads_are_guarded() {
        assert!(steam_reads_directly("054c:0ce6:event6"));
        assert!(steam_reads_directly("057e:2009:event3"));
        assert!(!steam_reads_directly("045e:0b12:event4"));
        assert!(!steam_reads_directly("simulator"));
    }
}
