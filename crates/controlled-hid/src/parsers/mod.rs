//! Byte-exact raw HID report parsers and output report builders.

pub mod ds4;
pub mod dualsense;
pub mod switch_pro;

use crate::devices::{ControllerModel, HidProtocol};
use crate::report::{HidError, LedFeedback, RawHidReport, RumbleFeedback, TouchPoint, Transport};

/// Decodes any supported raw input report for `model`, dispatching on the
/// report id in `data[0]`.
pub fn parse_report(model: ControllerModel, data: &[u8]) -> Result<RawHidReport, HidError> {
    let id = *data.first().ok_or(HidError::UnknownReport { report_id: 0, len: 0 })?;
    match (model.protocol(), id) {
        (HidProtocol::DualSense, dualsense::USB_INPUT_REPORT_ID) => dualsense::parse_dualsense_usb(data),
        (HidProtocol::DualSense, dualsense::BT_INPUT_REPORT_ID) => dualsense::parse_dualsense_bt(data),
        (HidProtocol::DualShock4, ds4::USB_INPUT_REPORT_ID) => ds4::parse_ds4_usb(data),
        (HidProtocol::DualShock4, ds4::BT_INPUT_REPORT_ID) => ds4::parse_ds4_bt(data),
        (HidProtocol::SwitchPro, switch_pro::INPUT_REPORT_ID) => switch_pro::parse_switch_pro_input(data),
        (HidProtocol::DualSense | HidProtocol::DualShock4 | HidProtocol::SwitchPro, _) => {
            Err(HidError::UnknownReport { report_id: id, len: data.len() })
        }
        _ => Err(HidError::UnsupportedModel(model)),
    }
}

/// Builds the right LED/rumble output report for `model` over `transport`.
/// `seq` is the DualSense Bluetooth rolling counter (ignored elsewhere).
/// Returns `None` for models without a supported output report.
pub fn build_feedback_report(
    model: ControllerModel,
    transport: Transport,
    led: LedFeedback,
    rumble: RumbleFeedback,
    seq: u8,
) -> Option<Vec<u8>> {
    match (model.protocol(), transport) {
        (HidProtocol::DualSense, Transport::Usb) => Some(dualsense::build_dualsense_output_report(led, rumble)),
        (HidProtocol::DualSense, Transport::Bluetooth) => Some(dualsense::build_dualsense_output_report_bt(
            led,
            rumble,
            seq,
            &dualsense::DualSenseOutputOptions::default(),
        )),
        (HidProtocol::DualShock4, Transport::Usb) => Some(ds4::build_ds4_output_report(led, rumble)),
        (HidProtocol::DualShock4, Transport::Bluetooth) => Some(ds4::build_ds4_output_report_bt(led, rumble)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub(crate) fn check(data: &[u8], report_id: u8, min_len: usize) -> Result<(), HidError> {
    if data.len() < min_len {
        return Err(HidError::TooShort { expected: min_len, actual: data.len() });
    }
    if data[0] != report_id {
        return Err(HidError::UnexpectedReportId { expected: report_id, actual: data[0] });
    }
    Ok(())
}

/// Maps an 8-bit stick axis (`0..=255`, centre `128`) to `[-1, 1]` such that
/// `0 → -1.0`, `128 → 0.0` exactly, `255 → +1.0`.
#[inline]
pub(crate) fn axis_u8(v: u8) -> f64 {
    let d = v as f64 - 128.0;
    if d >= 0.0 {
        d / 127.0
    } else {
        d / 128.0
    }
}

/// Sony Y axes report `0` = up; flip into the `+y = up` convention.
#[inline]
pub(crate) fn axis_u8_inverted(v: u8) -> f64 {
    let y = -axis_u8(v);
    if y == 0.0 {
        0.0 // avoid -0.0
    } else {
        y
    }
}

#[inline]
pub(crate) fn trigger_u8(v: u8) -> f64 {
    v as f64 / 255.0
}

#[inline]
pub(crate) fn le_i16(d: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([d[off], d[off + 1]])
}

#[inline]
pub(crate) fn le_u16(d: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([d[off], d[off + 1]])
}

#[inline]
pub(crate) fn le_u32(d: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]])
}

#[inline]
pub(crate) fn le_i16x3(d: &[u8], off: usize) -> [i16; 3] {
    [le_i16(d, off), le_i16(d, off + 2), le_i16(d, off + 4)]
}

/// Sony 4-byte touch contact: `[active_n|id:7][x lo][y lo:4|x hi:4][y hi]`,
/// bit 7 of byte 0 set = no contact.
pub(crate) fn sony_touch_point(d: &[u8], off: usize) -> Option<TouchPoint> {
    let b0 = d[off];
    if b0 & 0x80 != 0 {
        return None;
    }
    let (b1, b2, b3) = (d[off + 1] as u16, d[off + 2] as u16, d[off + 3] as u16);
    Some(TouchPoint { id: b0 & 0x7F, x: b1 | ((b2 & 0x0F) << 8), y: (b2 >> 4) | (b3 << 4) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_mapping_is_exact_at_corners_and_center() {
        assert_eq!(axis_u8(0), -1.0);
        assert_eq!(axis_u8(128), 0.0);
        assert_eq!(axis_u8(255), 1.0);
        assert_eq!(axis_u8_inverted(0), 1.0);
        assert_eq!(axis_u8_inverted(255), -1.0);
        assert!(axis_u8_inverted(128).is_sign_positive());
        assert_eq!(trigger_u8(255), 1.0);
        assert_eq!(trigger_u8(0), 0.0);
    }

    #[test]
    fn dispatch_rejects_unsupported() {
        assert_eq!(
            parse_report(ControllerModel::XboxOne, &[0x01; 64]),
            Err(HidError::UnsupportedModel(ControllerModel::XboxOne))
        );
        assert_eq!(
            parse_report(ControllerModel::DualSense, &[0x05; 64]),
            Err(HidError::UnknownReport { report_id: 0x05, len: 64 })
        );
        assert!(parse_report(ControllerModel::DualSense, &[]).is_err());
    }

    #[test]
    fn feedback_dispatch() {
        let led = LedFeedback::rgb(1, 2, 3);
        let rumble = RumbleFeedback::default();
        let f = |m, t| build_feedback_report(m, t, led, rumble, 0).map(|r| (r[0], r.len()));
        assert_eq!(f(ControllerModel::DualSenseEdge, Transport::Usb), Some((0x02, 48)));
        assert_eq!(f(ControllerModel::DualSense, Transport::Bluetooth), Some((0x31, 78)));
        assert_eq!(f(ControllerModel::DualShock4V1, Transport::Usb), Some((0x05, 32)));
        assert_eq!(f(ControllerModel::DualShock4V2, Transport::Bluetooth), Some((0x11, 78)));
        assert_eq!(f(ControllerModel::SwitchPro, Transport::Usb), None);
        assert_eq!(f(ControllerModel::XboxSeries, Transport::Usb), None);
    }
}
