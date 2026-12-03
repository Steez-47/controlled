//! Built-in simulator device: synthetic stick/trigger input injected over the
//! REST API or WebSocket, so the full pipeline (and real virtual output) can
//! be exercised without a physical controller.

use serde::{Deserialize, Serialize};

use crate::types::RawGamepadState;

/// Synthetic input (`POST /api/simulator/input`, WS `set_simulator_input`).
/// Sticks use math coordinates (`+y` = up).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SimulatorInput {
    pub left_x: f64,
    pub left_y: f64,
    pub right_x: f64,
    pub right_y: f64,
    pub left_trigger: f64,
    pub right_trigger: f64,
}

fn clean(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        0.0
    }
}

impl SimulatorInput {
    /// Clamp to valid ranges and replace non-finite values with 0.
    pub fn sanitized(self) -> Self {
        Self {
            left_x: clean(self.left_x, -1.0, 1.0),
            left_y: clean(self.left_y, -1.0, 1.0),
            right_x: clean(self.right_x, -1.0, 1.0),
            right_y: clean(self.right_y, -1.0, 1.0),
            left_trigger: clean(self.left_trigger, 0.0, 1.0),
            right_trigger: clean(self.right_trigger, 0.0, 1.0),
        }
    }

    pub fn to_raw(self) -> RawGamepadState {
        RawGamepadState {
            left_x: self.left_x,
            left_y: self.left_y,
            right_x: self.right_x,
            right_y: self.right_y,
            left_trigger: self.left_trigger,
            right_trigger: self.right_trigger,
            ..RawGamepadState::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_and_drops_nan() {
        let s = SimulatorInput { left_x: 3.0, left_y: f64::NAN, left_trigger: -1.0, right_trigger: 2.0, ..Default::default() }
            .sanitized();
        assert_eq!((s.left_x, s.left_y, s.left_trigger, s.right_trigger), (1.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn deserializes_partial_and_ws_tagged() {
        let s: SimulatorInput = serde_json::from_str(r#"{"type":"set_simulator_input","left_x":0.4,"left_y":0.8}"#).unwrap();
        assert_eq!((s.left_x, s.left_y, s.right_x), (0.4, 0.8, 0.0));
    }
}
