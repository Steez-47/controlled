//! Sony DualShock 4 (v1 / v2) raw reports.
//!
//! ## Input report layout
//!
//! | Transport | Report id | Length | Common block offset | Touch reports | Trailer |
//! |-----------|-----------|--------|---------------------|---------------|---------|
//! | USB       | `0x01`    | 64     | 1                   | count @33, data @34 | — |
//! | Bluetooth | `0x11`    | 78     | 3 (bytes 1,2 = flags) | count @35, data @36 | CRC32 LE at 74..78 (seed `0xA1`) |
//!
//! 32-byte common block (offsets relative to its start):
//!
//! | Off | Field |
//! |-----|-------|
//! | 0,1 | left stick X, Y (`0..255`, Y `0` = up) |
//! | 2,3 | right stick X, Y |
//! | 4   | `[3:0]` hat, `4` Square, `5` Cross, `6` Circle, `7` Triangle |
//! | 5   | `0` L1, `1` R1, `2` L2, `3` R2, `4` Share, `5` Options, `6` L3, `7` R3 |
//! | 6   | `0` PS, `1` Touchpad, `[7:2]` frame counter |
//! | 7,8 | L2, R2 analog |
//! | 9,10 | sensor timestamp (u16 LE, 5.33 µs) |
//! | 11  | sensor temperature |
//! | 12..18 | gyro X, Y, Z (i16 LE) |
//! | 18..24 | accel X, Y, Z (i16 LE) |
//! | 29  | `[3:0]` battery level, `4` cable connected |
//!
//! Each touch report: `[timestamp][contact 0: 4 bytes][contact 1: 4 bytes]`.
//!
//! ## Output report layout
//!
//! USB `0x05` (32 bytes): `[1]` valid flags (`0x01` motor, `0x02` LED,
//! `0x04` blink), `[4]` right/weak motor, `[5]` left/strong motor, `[6..9]` RGB,
//! `[9]`/`[10]` blink on/off. Bluetooth `0x11` (78 bytes) shifts that block by
//! two (`[1]` = `0xC0` HID|CRC, `[2]` = audio) and appends CRC32 (seed `0xA2`).

use super::{
    axis_u8, axis_u8_inverted, check, le_i16x3, le_u16, sony_touch_point, trigger_u8,
};
use crate::crc::{verify_bt_crc, write_bt_crc, BT_CRC_SEED_INPUT, BT_CRC_SEED_OUTPUT};
use crate::report::{
    DPad, HidButtons, HidError, ImuSample, LedFeedback, RawHidReport, RumbleFeedback, Transport,
};

/// USB input report id.
pub const USB_INPUT_REPORT_ID: u8 = 0x01;
/// USB input report length.
pub const USB_INPUT_REPORT_LEN: usize = 64;
/// Bluetooth (full) input report id.
pub const BT_INPUT_REPORT_ID: u8 = 0x11;
/// Bluetooth input report length.
pub const BT_INPUT_REPORT_LEN: usize = 78;
/// USB output report id.
pub const USB_OUTPUT_REPORT_ID: u8 = 0x05;
/// USB output report length.
pub const USB_OUTPUT_REPORT_LEN: usize = 32;
/// Bluetooth output report id.
pub const BT_OUTPUT_REPORT_ID: u8 = 0x11;
/// Bluetooth output report length.
pub const BT_OUTPUT_REPORT_LEN: usize = 78;

/// Nominal gyro sensitivity (±2000 °/s on 16 bits).
pub const GYRO_LSB_PER_DPS: f64 = 32768.0 / 2000.0;
/// Nominal accelerometer sensitivity (±4 g on 16 bits).
pub const ACCEL_LSB_PER_G: f64 = 8192.0;

/// Output valid flag: rumble motors.
pub const FLAG0_MOTOR: u8 = 0x01;
/// Output valid flag: lightbar colour.
pub const FLAG0_LED: u8 = 0x02;
/// Output valid flag: lightbar blink.
pub const FLAG0_LED_BLINK: u8 = 0x04;
/// Bluetooth output HW control: HID + CRC32 present.
pub const BT_HWCTL_HID_CRC: u8 = 0xC0;

const IN_LX: usize = 0;
const IN_LY: usize = 1;
const IN_RX: usize = 2;
const IN_RY: usize = 3;
const IN_BTN0: usize = 4;
const IN_BTN1: usize = 5;
const IN_BTN2: usize = 6;
const IN_L2: usize = 7;
const IN_R2: usize = 8;
const IN_TIMESTAMP: usize = 9;
const IN_GYRO: usize = 12;
const IN_ACCEL: usize = 18;
const IN_STATUS0: usize = 29;

/// `c` = 32-byte common block, `touch` = first touch report (9 bytes).
fn parse_common(c: &[u8], touch: &[u8], transport: Transport) -> RawHidReport {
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
        dpad: DPad::from_hat(b0 & 0x0F),
        ..HidButtons::default()
    };

    let status = c[IN_STATUS0];
    let level = status & 0x0F;
    let cable = status & 0x10 != 0;
    let (battery_pct, charging) = if cable {
        match level {
            0..=9 => (Some(level * 10 + 5), true),
            10 => (Some(100), true), // full
            _ => (None, false),      // charge error / out of temperature
        }
    } else {
        (Some(if level < 10 { level * 10 + 5 } else { 100 }), false)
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
            Some(le_u16(c, IN_TIMESTAMP) as u32),
        )),
        touch: [sony_touch_point(touch, 1), sony_touch_point(touch, 5)],
        transport,
    }
}

/// Parses a 64-byte USB input report (`0x01`).
pub fn parse_ds4_usb(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, USB_INPUT_REPORT_ID, USB_INPUT_REPORT_LEN)?;
    Ok(parse_common(&data[1..33], &data[34..43], Transport::Usb))
}

/// Parses a 78-byte Bluetooth input report (`0x11`), verifying its CRC32.
pub fn parse_ds4_bt(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, BT_INPUT_REPORT_ID, BT_INPUT_REPORT_LEN)?;
    verify_bt_crc(BT_CRC_SEED_INPUT, &data[..BT_INPUT_REPORT_LEN])
        .map_err(|(stored, computed)| HidError::CrcMismatch { stored, computed })?;
    Ok(parse_common(&data[3..35], &data[36..45], Transport::Bluetooth))
}

/// Parses a Bluetooth input report (`0x11`) without CRC verification.
pub fn parse_ds4_bt_unchecked(data: &[u8]) -> Result<RawHidReport, HidError> {
    check(data, BT_INPUT_REPORT_ID, BT_INPUT_REPORT_LEN - 4)?;
    Ok(parse_common(&data[3..35], &data[36..45], Transport::Bluetooth))
}

fn fill_common(c: &mut [u8], led: LedFeedback, rumble: RumbleFeedback) {
    c[0] = FLAG0_MOTOR | FLAG0_LED;
    c[1] = 0;
    c[3] = rumble.high_freq; // right / weak
    c[4] = rumble.low_freq; // left / strong
    c[5] = led.r;
    c[6] = led.g;
    c[7] = led.b;
    c[8] = 0; // blink on
    c[9] = 0; // blink off
}

/// Builds the 32-byte USB output report `0x05` (lightbar RGB + rumble).
/// `led.player_leds` is ignored (the DS4 has no player indicator).
pub fn build_ds4_output_report(led: LedFeedback, rumble: RumbleFeedback) -> Vec<u8> {
    let mut r = vec![0u8; USB_OUTPUT_REPORT_LEN];
    r[0] = USB_OUTPUT_REPORT_ID;
    fill_common(&mut r[1..11], led, rumble);
    r
}

/// Builds the 78-byte Bluetooth output report `0x11` with CRC32 trailer.
pub fn build_ds4_output_report_bt(led: LedFeedback, rumble: RumbleFeedback) -> Vec<u8> {
    let mut r = vec![0u8; BT_OUTPUT_REPORT_LEN];
    r[0] = BT_OUTPUT_REPORT_ID;
    r[1] = BT_HWCTL_HID_CRC;
    r[2] = 0x00; // audio control
    fill_common(&mut r[3..13], led, rumble);
    write_bt_crc(BT_CRC_SEED_OUTPUT, &mut r);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crc::bt_crc32;

    fn usb_idle() -> Vec<u8> {
        let mut d = vec![0u8; 64];
        d[0] = 0x01;
        d[1..5].copy_from_slice(&[0x80, 0x80, 0x80, 0x80]);
        d[5] = 0x08; // hat released
        d[30] = 0x08; // wireless-style level 8 → 85%
        d[35] = 0x80; // touch 0 inactive
        d[39] = 0x80; // touch 1 inactive
        d
    }

    #[test]
    fn usb_neutral() {
        let r = parse_ds4_usb(&usb_idle()).unwrap();
        assert_eq!((r.left_x, r.left_y, r.right_x, r.right_y), (0.0, 0.0, 0.0, 0.0));
        assert_eq!((r.l2, r.r2), (0.0, 0.0));
        assert!(!r.buttons.any_pressed());
        assert_eq!((r.battery_pct, r.charging), (Some(85), false));
        assert_eq!(r.touch, [None, None]);
    }

    #[test]
    fn usb_corners_triggers_polarity() {
        let mut d = usb_idle();
        d[1] = 0xFF; // LX right
        d[2] = 0xFF; // LY down
        d[3] = 0x00; // RX left
        d[4] = 0x00; // RY up
        d[8] = 0xFF; // L2
        d[9] = 0x33; // R2
        let r = parse_ds4_usb(&d).unwrap();
        assert_eq!((r.left_x, r.left_y), (1.0, -1.0));
        assert_eq!((r.right_x, r.right_y), (-1.0, 1.0), "up must be +y");
        assert_eq!(r.l2, 1.0);
        assert!((r.r2 - 0.2).abs() < 1e-12);
    }

    #[test]
    fn usb_buttons() {
        let mut d = usb_idle();
        d[5] = 0x40 | 0x10 | 0x04; // Circle + Square, hat S
        d[6] = 0x02 | 0x04 | 0x10 | 0x40; // R1, L2, Share, L3
        d[7] = 0x01 | 0x02 | 0xFC; // PS, touchpad, counter bits set
        let b = parse_ds4_usb(&d).unwrap().buttons;
        assert!(b.east && b.west && !b.south && !b.north);
        assert!(b.dpad.down && !b.dpad.up);
        assert!(b.r1 && b.l2 && b.select && b.l3);
        assert!(!b.l1 && !b.r2 && !b.start && !b.r3);
        assert!(b.home && b.touchpad);
        assert!(!b.mute && !b.capture);
    }

    #[test]
    fn usb_imu_touch_battery() {
        let mut d = usb_idle();
        d[10..12].copy_from_slice(&0x1234u16.to_le_bytes());
        d[13..15].copy_from_slice(&(-1638i16).to_le_bytes()); // gyro X ≈ -100 dps
        d[17..19].copy_from_slice(&16384i16.to_le_bytes()); // gyro Z
        d[21..23].copy_from_slice(&8192i16.to_le_bytes()); // accel Y = 1 g
        d[33] = 1; // one touch report
        d[35] = 0x22; // contact id 34, active
        d[36] = 0x00;
        d[37] = 0x14; // x hi 4, y lo 1 → x = 0x400 = 1024
        d[38] = 0x3A; // y = 0x3A1 = 929
        d[30] = 0x10 | 0x05; // cable, level 5 → 55% charging
        let r = parse_ds4_usb(&d).unwrap();
        let imu = r.imu.unwrap();
        assert_eq!(imu.gyro_raw, [-1638, 0, 16384]);
        assert_eq!(imu.accel_raw, [0, 8192, 0]);
        assert!((imu.gyro_dps[0] + 99.97558).abs() < 1e-4);
        assert_eq!(imu.accel_g[1], 1.0);
        assert_eq!(imu.sensor_timestamp, Some(0x1234));
        assert_eq!(r.touch[0], Some(crate::TouchPoint { id: 0x22, x: 1024, y: 929 }));
        assert_eq!((r.battery_pct, r.charging), (Some(55), true));

        d[30] = 0x10 | 0x0A; // cable, full
        let r = parse_ds4_usb(&d).unwrap();
        assert_eq!((r.battery_pct, r.charging), (Some(100), true));
        d[30] = 0x10 | 0x0B; // cable, error
        assert_eq!(parse_ds4_usb(&d).unwrap().battery_pct, None);
        d[30] = 0x00; // wireless, empty
        assert_eq!(parse_ds4_usb(&d).unwrap().battery_pct, Some(5));
    }

    fn bt_from_usb(usb: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 78];
        d[0] = 0x11;
        d[1] = 0xC0;
        d[2] = 0x00;
        d[3..35].copy_from_slice(&usb[1..33]); // common block
        d[35..45].copy_from_slice(&usb[33..43]); // touch count + first report
        let crc = bt_crc32(0xA1, &d[..74]);
        d[74..].copy_from_slice(&crc.to_le_bytes());
        d
    }

    #[test]
    fn bt_matches_usb_and_checks_crc() {
        let mut usb = usb_idle();
        usb[3] = 0xFF; // RX right
        usb[4] = 0x00; // RY up
        usb[5] = 0x80 | 0x08; // Triangle
        usb[9] = 0x80; // R2
        usb[35] = 0x01; // touch active id 1, (0,0)
        let bt = bt_from_usb(&usb);
        let a = parse_ds4_usb(&usb).unwrap();
        let b = parse_ds4_bt(&bt).unwrap();
        assert_eq!(b.transport, Transport::Bluetooth);
        assert_eq!(RawHidReport { transport: Transport::Usb, ..b }, a);
        assert_eq!((b.right_x, b.right_y), (1.0, 1.0));
        assert!(b.buttons.north);
        assert_eq!(b.touch[0], Some(crate::TouchPoint { id: 1, x: 0, y: 0 }));

        let mut bad = bt.clone();
        bad[77] ^= 0x01;
        assert!(matches!(parse_ds4_bt(&bad), Err(HidError::CrcMismatch { .. })));
        assert!(parse_ds4_bt_unchecked(&bad).is_ok());
        assert!(matches!(parse_ds4_bt(&usb), Err(HidError::TooShort { .. })));
    }

    #[test]
    fn usb_output_report_bytes() {
        let led = LedFeedback { r: 0xFF, g: 0x6E, b: 0x00, player_leds: 0x1F };
        let rumble = RumbleFeedback { low_freq: 0xC8, high_freq: 0x40 };
        let r = build_ds4_output_report(led, rumble);
        let mut expected = [0u8; 32];
        expected[0] = 0x05;
        expected[1] = 0x03; // motor | LED
        expected[4] = 0x40; // right / weak
        expected[5] = 0xC8; // left / strong
        expected[6] = 0xFF;
        expected[7] = 0x6E;
        expected[8] = 0x00;
        assert_eq!(r, expected);
    }

    #[test]
    fn bt_output_report_bytes_and_crc() {
        let led = LedFeedback::rgb(10, 20, 30);
        let rumble = RumbleFeedback { low_freq: 1, high_freq: 2 };
        let r = build_ds4_output_report_bt(led, rumble);
        assert_eq!(r.len(), 78);
        assert_eq!(&r[..11], &[0x11, 0xC0, 0x00, 0x03, 0x00, 0x00, 2, 1, 10, 20, 30]);
        let usb = build_ds4_output_report(led, rumble);
        assert_eq!(&r[3..13], &usb[1..11]);
        assert!(r[13..74].iter().all(|&b| b == 0));
        assert_eq!(
            u32::from_le_bytes([r[74], r[75], r[76], r[77]]),
            bt_crc32(0xA2, &r[..74])
        );
    }
}
