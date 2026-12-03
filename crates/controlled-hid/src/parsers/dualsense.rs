//! Sony DualSense / DualSense Edge raw reports.
//!
//! ## Input report layout
//!
//! Both transports carry the same 63-byte common block; only the header differs:
//!
//! | Transport | Report id | Length | Common block offset | Trailer |
//! |-----------|-----------|--------|---------------------|---------|
//! | USB       | `0x01`    | 64     | 1                   | —       |
//! | Bluetooth | `0x31`    | 78     | 2 (byte 1 = seq/tag)| CRC32 LE at 74..78 (seed `0xA1`) |
//!
//! Common block (offsets relative to its start):
//!
//! | Off | Field |
//! |-----|-------|
//! | 0,1 | left stick X, Y (`0..255`, Y `0` = up) |
//! | 2,3 | right stick X, Y |
//! | 4,5 | L2, R2 analog |
//! | 6   | sequence number |
//! | 7   | `[3:0]` hat, `4` Square, `5` Cross, `6` Circle, `7` Triangle |
//! | 8   | `0` L1, `1` R1, `2` L2, `3` R2, `4` Create, `5` Options, `6` L3, `7` R3 |
//! | 9   | `0` PS, `1` Touchpad, `2` Mute; Edge: `4` Fn-L, `5` Fn-R, `6` Paddle-L, `7` Paddle-R |
//! | 15..21 | gyro X, Y, Z (i16 LE) |
//! | 21..27 | accel X, Y, Z (i16 LE) |
//! | 27..31 | sensor timestamp (u32 LE, 0.333 µs) |
//! | 32..40 | 2 touch contacts × 4 bytes |
//! | 52  | `[3:0]` battery (×10 + 5 %), `[7:4]` charge state |
//!
//! ## Output report layout
//!
//! USB `0x02` (48 bytes) = id + 47-byte common block; Bluetooth `0x31` (78
//! bytes) = id, seq/tag, tag `0x10`, common block, 24 reserved, CRC32 (seed `0xA2`).

use super::{
    axis_u8, axis_u8_inverted, check, le_i16x3, le_u32, sony_touch_point, trigger_u8,
};
use crate::crc::{verify_bt_crc, write_bt_crc, BT_CRC_SEED_INPUT, BT_CRC_SEED_OUTPUT};
use crate::report::{
    DPad, HidButtons, HidError, ImuSample, LedFeedback, RawHidReport, RumbleFeedback, Transport,
};

/// USB input report id.
pub const USB_INPUT_REPORT_ID: u8 = 0x01;
/// USB input report length.
pub const USB_INPUT_REPORT_LEN: usize = 64;
/// Bluetooth (enhanced) input report id.
pub const BT_INPUT_REPORT_ID: u8 = 0x31;
/// Bluetooth input report length.
pub const BT_INPUT_REPORT_LEN: usize = 78;
/// USB output report id.
pub const USB_OUTPUT_REPORT_ID: u8 = 0x02;
/// USB output report length.
pub const USB_OUTPUT_REPORT_LEN: usize = 48;
/// Bluetooth output report id.
pub const BT_OUTPUT_REPORT_ID: u8 = 0x31;
/// Bluetooth output report length.
pub const BT_OUTPUT_REPORT_LEN: usize = 78;

/// Nominal gyro sensitivity (±2000 °/s full scale on 16 bits).
pub const GYRO_LSB_PER_DPS: f64 = 32768.0 / 2000.0;
/// Nominal accelerometer sensitivity (±4 g full scale on 16 bits).
pub const ACCEL_LSB_PER_G: f64 = 8192.0;

// Common input block offsets.
const IN_LX: usize = 0;
const IN_LY: usize = 1;
const IN_RX: usize = 2;
const IN_RY: usize = 3;
const IN_L2: usize = 4;
const IN_R2: usize = 5;
const IN_BTN0: usize = 7;
const IN_BTN1: usize = 8;
const IN_BTN2: usize = 9;
const IN_GYRO: usize = 15;
const IN_ACCEL: usize = 21;
const IN_TIMESTAMP: usize = 27;
const IN_TOUCH: usize = 32;
const IN_STATUS: usize = 52;

// Common output block offsets.
/// Output: valid flag 0.
pub const OUT_VALID_FLAG0: usize = 0;
/// Output: valid flag 1.
pub const OUT_VALID_FLAG1: usize = 1;
/// Output: right (high-frequency) motor.
pub const OUT_MOTOR_RIGHT: usize = 2;
/// Output: left (low-frequency) motor.
pub const OUT_MOTOR_LEFT: usize = 3;
/// Output: mute button LED.
pub const OUT_MUTE_LED: usize = 8;
/// Output: valid flag 2.
pub const OUT_VALID_FLAG2: usize = 38;
/// Output: lightbar setup.
pub const OUT_LIGHTBAR_SETUP: usize = 41;
/// Output: player LED brightness.
pub const OUT_LED_BRIGHTNESS: usize = 42;
/// Output: player indicator LEDs.
pub const OUT_PLAYER_LEDS: usize = 43;
/// Output: lightbar red (green, blue follow).
pub const OUT_LIGHTBAR_RED: usize = 44;

/// Valid flag 0: compatible vibration (rumble emulation).
pub const FLAG0_COMPATIBLE_VIBRATION: u8 = 0x01;
/// Valid flag 0: haptics select.
pub const FLAG0_HAPTICS_SELECT: u8 = 0x02;
/// Valid flag 1: mic mute LED control.
pub const FLAG1_MIC_MUTE_LED: u8 = 0x01;
/// Valid flag 1: lightbar control.
pub const FLAG1_LIGHTBAR: u8 = 0x04;
/// Valid flag 1: release LEDs (to firmware).
pub const FLAG1_RELEASE_LEDS: u8 = 0x08;
/// Valid flag 1: player indicator control.
pub const FLAG1_PLAYER_INDICATOR: u8 = 0x10;
/// Valid flag 2: lightbar setup control.
pub const FLAG2_LIGHTBAR_SETUP: u8 = 0x02;
/// Valid flag 2: compatible vibration v2 (firmware ≥ 2.24).
pub const FLAG2_COMPATIBLE_VIBRATION2: u8 = 0x04;
/// Lightbar setup: fade the boot light out so the lightbar can be driven.
pub const LIGHTBAR_SETUP_LIGHT_OUT: u8 = 0x02;

fn parse_common(c: &[u8], transport: Transport) -> RawHidReport {
    let b0 = c[IN_BTN0];
    let b1 = c[IN_BTN1];
    let b2 = c[IN_BTN2];
    let buttons = HidButtons {
        west: b0 & 0x10 != 0,
        south: b0 & 0x20 != 0,
        east: b0 & 0x40 != 0,
        north: b0 & 0x80 != 0,
        l1: b1 & 0x01 != 0,
        r1: b1 & 0x02 != 0,
        l2: b1 & 0x04 != 0,
        r2: b1 & 0x08 != 0,
        select: b1 & 0x10 != 0,
        start: b1 & 0x20 != 0,
        l3: b1 & 0x40 != 0,
        r3: b1 & 0x80 != 0,
        home: b2 & 0x01 != 0,
        touchpad: b2 & 0x02 != 0,
        mute: b2 & 0x04 != 0,
        fn_left: b2 & 0x10 != 0,
        fn_right: b2 & 0x20 != 0,
        paddle_left: b2 & 0x40 != 0,
        paddle_right: b2 & 0x80 != 0,
        capture: false,
        dpad: DPad::from_hat(b0 & 0x0F),
    };

    let status = c[IN_STATUS];
    let level = status & 0x0F;
    let charge_state = status >> 4;
    let (battery_pct, charging) = match charge_state {
        0x0 => (Some((level * 10 + 5).min(100)), false), // discharging
        0x1 => (Some((level * 10 + 5).min(100)), true),  // charging
        0x2 => (Some(100), true),                        // fully charged (on cable)
        _ => (None, false), // 0xA/0xB voltage/temperature error, 0xF charge error
    };

    RawHidReport {
        left_x: axis_u8(c[IN_LX]),
        left_y: axis_u8_inverted(c[IN_LY]),
        right_x: axis_u8(c[IN_RX]),
        right_y: axis_u8_inverted(c[IN_RY]),
        l2: trigger_u8(c[IN_L2]),
        r2: trigger_u8(c[IN_R2]),
        buttons,
        battery_pct,
        charging,
        imu: Some(ImuSample::from_raw(
            le_i16x3(c, IN_GYRO),
            le_i16x3(c, IN_ACCEL),
            GYRO_LSB_PER_DPS,
            ACCEL_LSB_PER_G,
            Some(le_u32(c, IN_TIMESTAMP)),
        )),
        touch: [sony_touch_point(c, IN_TOUCH), sony_touch_point(c, IN_TOUCH + 4)],
        transport,
    }
}

/// Parses a 64-byte USB input report (`0x01`).
pub fn parse_dualsense_usb(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, USB_INPUT_REPORT_ID, USB_INPUT_REPORT_LEN)?;
    Ok(parse_common(&data[1..], Transport::Usb))
}

/// Parses a 78-byte Bluetooth input report (`0x31`), verifying its CRC32.
pub fn parse_dualsense_bt(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, BT_INPUT_REPORT_ID, BT_INPUT_REPORT_LEN)?;
    verify_bt_crc(BT_CRC_SEED_INPUT, &data[..BT_INPUT_REPORT_LEN])
        .map_err(|(stored, computed)| HidError::CrcMismatch { stored, computed })?;
    Ok(parse_common(&data[2..], Transport::Bluetooth))
}

/// Parses a Bluetooth input report (`0x31`) without CRC verification.
pub fn parse_dualsense_bt_unchecked(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, BT_INPUT_REPORT_ID, BT_INPUT_REPORT_LEN - 4)?;
    Ok(parse_common(&data[2..], Transport::Bluetooth))
}

/// Extra knobs for the DualSense output report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DualSenseOutputOptions {
    /// Mute LED: `None` = leave alone, `Some(0)` off, `Some(1)` on, `Some(2)` pulse.
    pub mute_led: Option<u8>,
    /// Fade out the firmware boot light so the lightbar accepts colours
    /// (send once after connect).
    pub setup_lightbar: bool,
    /// Also set the "compatible vibration v2" flag (firmware ≥ 2.24).
    pub vibration_v2: bool,
    /// Player LED brightness: `0` high, `1` medium, `2` low.
    pub player_led_brightness: u8,
}

fn fill_common(c: &mut [u8], led: LedFeedback, rumble: RumbleFeedback, opts: &DualSenseOutputOptions) {
    c[OUT_VALID_FLAG0] = FLAG0_COMPATIBLE_VIBRATION | FLAG0_HAPTICS_SELECT;
    c[OUT_VALID_FLAG1] = FLAG1_LIGHTBAR | FLAG1_PLAYER_INDICATOR;
    c[OUT_MOTOR_RIGHT] = rumble.high_freq;
    c[OUT_MOTOR_LEFT] = rumble.low_freq;
    if let Some(m) = opts.mute_led {
        c[OUT_VALID_FLAG1] |= FLAG1_MIC_MUTE_LED;
        c[OUT_MUTE_LED] = m.min(2);
    }
    if opts.setup_lightbar {
        c[OUT_VALID_FLAG2] |= FLAG2_LIGHTBAR_SETUP;
        c[OUT_LIGHTBAR_SETUP] = LIGHTBAR_SETUP_LIGHT_OUT;
    }
    if opts.vibration_v2 {
        c[OUT_VALID_FLAG2] |= FLAG2_COMPATIBLE_VIBRATION2;
    }
    c[OUT_LED_BRIGHTNESS] = opts.player_led_brightness.min(2);
    c[OUT_PLAYER_LEDS] = led.player_leds & 0x1F;
    c[OUT_LIGHTBAR_RED] = led.r;
    c[OUT_LIGHTBAR_RED + 1] = led.g;
    c[OUT_LIGHTBAR_RED + 2] = led.b;
}

/// Builds the 48-byte USB output report `0x02` (lightbar RGB, player LEDs, rumble).
pub fn build_dualsense_output_report(led: LedFeedback, rumble: RumbleFeedback) -> Vec<u8> {
    build_dualsense_output_report_with(led, rumble, &DualSenseOutputOptions::default())
}

/// [`build_dualsense_output_report`] with extra options.
pub fn build_dualsense_output_report_with(
    led: LedFeedback,
    rumble: RumbleFeedback,
    opts: &DualSenseOutputOptions,
) -> Vec<u8> {
    let mut r = vec![0u8; USB_OUTPUT_REPORT_LEN];
    r[0] = USB_OUTPUT_REPORT_ID;
    fill_common(&mut r[1..], led, rumble, opts);
    r
}

/// Builds the 78-byte Bluetooth output report `0x31` with CRC32 trailer.
/// `seq` is a 4-bit rolling counter (only the low nibble is used).
pub fn build_dualsense_output_report_bt(
    led: LedFeedback,
    rumble: RumbleFeedback,
    seq: u8,
    opts: &DualSenseOutputOptions,
) -> Vec<u8> {
    let mut r = vec![0u8; BT_OUTPUT_REPORT_LEN];
    r[0] = BT_OUTPUT_REPORT_ID;
    r[1] = (seq & 0x0F) << 4;
    r[2] = 0x10; // DS_OUTPUT_TAG
    fill_common(&mut r[3..3 + 47], led, rumble, opts);
    write_bt_crc(BT_CRC_SEED_OUTPUT, &mut r);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crc::bt_crc32;

    /// Builds a USB packet with sticks at rest, battery 75% discharging.
    fn usb_idle() -> Vec<u8> {
        let mut d = vec![0u8; 64];
        d[0] = 0x01;
        d[1] = 0x80; // LX
        d[2] = 0x80; // LY
        d[3] = 0x80; // RX
        d[4] = 0x80; // RY
        d[8] = 0x08; // hat released
        d[33] = 0x80; // touch 0 inactive
        d[37] = 0x80; // touch 1 inactive
        d[53] = 0x07; // discharging, level 7 → 75%
        d
    }

    #[test]
    fn usb_neutral() {
        let r = parse_dualsense_usb(&usb_idle()).unwrap();
        assert_eq!((r.left_x, r.left_y, r.right_x, r.right_y), (0.0, 0.0, 0.0, 0.0));
        assert_eq!((r.l2, r.r2), (0.0, 0.0));
        assert!(!r.buttons.any_pressed());
        assert_eq!(r.battery_pct, Some(75));
        assert!(!r.charging);
        assert_eq!(r.touch, [None, None]);
        assert_eq!(r.transport, Transport::Usb);
    }

    #[test]
    fn usb_corners_and_polarity() {
        let mut d = usb_idle();
        // Left stick: full up-left. Right stick: full down-right.
        d[1] = 0x00;
        d[2] = 0x00;
        d[3] = 0xFF;
        d[4] = 0xFF;
        d[5] = 0xFF; // L2 full
        d[6] = 0x80; // R2 ~half
        let r = parse_dualsense_usb(&d).unwrap();
        assert_eq!((r.left_x, r.left_y), (-1.0, 1.0), "up must be +y");
        assert_eq!((r.right_x, r.right_y), (1.0, -1.0));
        assert_eq!(r.l2, 1.0);
        assert!((r.r2 - 128.0 / 255.0).abs() < 1e-12);
    }

    #[test]
    fn usb_buttons() {
        let mut d = usb_idle();
        d[8] = 0x20 | 0x80 | 0x02; // Cross + Triangle, hat = E
        d[9] = 0x01 | 0x08 | 0x10 | 0x80; // L1, R2, Create, R3
        d[10] = 0x01 | 0x02 | 0x04; // PS, touchpad, mute
        let b = parse_dualsense_usb(&d).unwrap().buttons;
        assert!(b.south && b.north && !b.east && !b.west);
        assert!(b.dpad.right && !b.dpad.up && !b.dpad.down && !b.dpad.left);
        assert!(b.l1 && b.r2 && b.select && b.r3);
        assert!(!b.r1 && !b.l2 && !b.start && !b.l3);
        assert!(b.home && b.touchpad && b.mute);
        assert!(!b.paddle_left && !b.fn_left);

        let mut d = usb_idle();
        d[8] = 0x10 | 0x40 | 0x07; // Square + Circle, hat NW
        d[9] = 0x02 | 0x04 | 0x20 | 0x40; // R1, L2, Options, L3
        d[10] = 0xF0; // Edge Fn + paddles
        let b = parse_dualsense_usb(&d).unwrap().buttons;
        assert!(b.west && b.east && !b.south && !b.north);
        assert!(b.dpad.up && b.dpad.left);
        assert!(b.r1 && b.l2 && b.start && b.l3);
        assert!(b.fn_left && b.fn_right && b.paddle_left && b.paddle_right);
    }

    #[test]
    fn usb_imu_touch_battery() {
        let mut d = usb_idle();
        // gyro (16..22) = [164, -328, 0]; accel (22..28) = [0, 8192, -8192]
        d[16..18].copy_from_slice(&164i16.to_le_bytes());
        d[18..20].copy_from_slice(&(-328i16).to_le_bytes());
        d[24..26].copy_from_slice(&8192i16.to_le_bytes());
        d[26..28].copy_from_slice(&(-8192i16).to_le_bytes());
        d[28..32].copy_from_slice(&0xDEADBEEFu32.to_le_bytes());
        // touch 0: id 5, x = 1919 (0x77F), y = 1079 (0x437)
        d[33] = 0x05;
        d[34] = 0x7F;
        d[35] = 0x77; // y lo nibble 7, x hi nibble 7
        d[36] = 0x43;
        d[53] = 0x23; // full (state 2)
        let r = parse_dualsense_usb(&d).unwrap();
        let imu = r.imu.unwrap();
        assert_eq!(imu.gyro_raw, [164, -328, 0]);
        assert_eq!(imu.accel_raw, [0, 8192, -8192]);
        assert!((imu.gyro_dps[0] - 10.009765625).abs() < 1e-9);
        assert_eq!(imu.accel_g, [0.0, 1.0, -1.0]);
        assert_eq!(imu.sensor_timestamp, Some(0xDEADBEEF));
        assert_eq!(r.touch[0], Some(crate::TouchPoint { id: 5, x: 1919, y: 1079 }));
        assert_eq!(r.touch[1], None);
        assert_eq!(r.battery_pct, Some(100));
        assert!(r.charging);

        d[53] = 0x10; // charging, level 0 → 5%
        let r = parse_dualsense_usb(&d).unwrap();
        assert_eq!((r.battery_pct, r.charging), (Some(5), true));
        d[53] = 0x0A; // discharging, level 10 → clamp 100
        assert_eq!(parse_dualsense_usb(&d).unwrap().battery_pct, Some(100));
        d[53] = 0xF0; // charge error
        assert_eq!(parse_dualsense_usb(&d).unwrap().battery_pct, None);
    }

    fn bt_from_usb(usb: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 78];
        d[0] = 0x31;
        d[1] = 0x20; // seq/tag
        d[2..65].copy_from_slice(&usb[1..64]);
        let crc = bt_crc32(0xA1, &d[..74]);
        d[74..].copy_from_slice(&crc.to_le_bytes());
        d
    }

    #[test]
    fn bt_matches_usb_and_checks_crc() {
        let mut usb = usb_idle();
        usb[1] = 0xFF; // LX right
        usb[2] = 0x00; // LY up
        usb[5] = 0x40; // L2
        usb[8] = 0x28; // Cross + hat released
        usb[53] = 0x14; // charging, 45%
        let bt = bt_from_usb(&usb);
        let a = parse_dualsense_usb(&usb).unwrap();
        let b = parse_dualsense_bt(&bt).unwrap();
        assert_eq!(b.transport, Transport::Bluetooth);
        assert_eq!(RawHidReport { transport: Transport::Usb, ..b }, a);
        assert_eq!((b.left_x, b.left_y), (1.0, 1.0));
        assert!(b.buttons.south);
        assert_eq!((b.battery_pct, b.charging), (Some(45), true));

        let mut bad = bt.clone();
        bad[5] ^= 0xFF;
        assert!(matches!(parse_dualsense_bt(&bad), Err(HidError::CrcMismatch { .. })));
        assert!(parse_dualsense_bt_unchecked(&bad).is_ok());
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(
            parse_dualsense_usb(&[0x01; 10]),
            Err(HidError::TooShort { expected: 64, actual: 10 })
        );
        let mut d = usb_idle();
        d[0] = 0x31;
        assert_eq!(
            parse_dualsense_usb(&d),
            Err(HidError::UnexpectedReportId { expected: 0x01, actual: 0x31 })
        );
        assert!(matches!(parse_dualsense_bt(&[0x31; 64]), Err(HidError::TooShort { .. })));
    }

    #[test]
    fn usb_output_report_bytes() {
        let led = LedFeedback { r: 0x11, g: 0x22, b: 0x33, player_leds: 0xFF };
        let rumble = RumbleFeedback { low_freq: 0xAA, high_freq: 0x55 };
        let r = build_dualsense_output_report(led, rumble);
        assert_eq!(r.len(), 48);
        let mut expected = [0u8; 48];
        expected[0] = 0x02;
        expected[1] = 0x03; // compatible vibration | haptics select
        expected[2] = 0x14; // lightbar | player indicator
        expected[3] = 0x55; // right motor (high freq)
        expected[4] = 0xAA; // left motor (low freq)
        expected[44] = 0x1F; // player LEDs masked to 5 bits
        expected[45] = 0x11;
        expected[46] = 0x22;
        expected[47] = 0x33;
        assert_eq!(r, expected);
    }

    #[test]
    fn usb_output_options() {
        let opts = DualSenseOutputOptions {
            mute_led: Some(1),
            setup_lightbar: true,
            vibration_v2: true,
            player_led_brightness: 9,
        };
        let r = build_dualsense_output_report_with(LedFeedback::default(), RumbleFeedback::default(), &opts);
        assert_eq!(r[2], 0x15);
        assert_eq!(r[9], 1);
        assert_eq!(r[39], 0x06);
        assert_eq!(r[42], 0x02);
        assert_eq!(r[43], 2);
    }

    #[test]
    fn bt_output_report_layout_and_crc() {
        let led = LedFeedback { r: 1, g: 2, b: 3, player_leds: 0x04 };
        let rumble = RumbleFeedback { low_freq: 200, high_freq: 100 };
        let r = build_dualsense_output_report_bt(led, rumble, 0x13, &Default::default());
        assert_eq!(r.len(), 78);
        assert_eq!(&r[..7], &[0x31, 0x30, 0x10, 0x03, 0x14, 100, 200]);
        assert_eq!(&r[46..50], &[0x04, 1, 2, 3]);
        // Common block matches USB report.
        let usb = build_dualsense_output_report(led, rumble);
        assert_eq!(&r[3..50], &usb[1..48]);
        assert!(r[50..74].iter().all(|&b| b == 0));
        let crc = u32::from_le_bytes([r[74], r[75], r[76], r[77]]);
        assert_eq!(crc, bt_crc32(0xA2, &r[..74]));
        assert_eq!(crc, crate::crc32(&[&[0xA2u8][..], &r[..74]].concat()));
    }
}
