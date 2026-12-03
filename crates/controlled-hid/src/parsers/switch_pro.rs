//! Nintendo Switch Pro Controller standard full input report (`0x30`).
//!
//! | Off | Field |
//! |-----|-------|
//! | 0   | report id `0x30` |
//! | 1   | timer |
//! | 2   | `[7:5]` battery level (`0..=4`), `4` charging, `[3:0]` connection info |
//! | 3   | right: `0` Y, `1` X, `2` B, `3` A, `4` SR, `5` SL, `6` R, `7` ZR |
//! | 4   | shared: `0` −, `1` +, `2` R-stick, `3` L-stick, `4` Home, `5` Capture, `7` grip |
//! | 5   | left: `0` Down, `1` Up, `2` Right, `3` Left, `4` SR, `5` SL, `6` L, `7` ZL |
//! | 6..9  | left stick, 12-bit packed |
//! | 9..12 | right stick, 12-bit packed |
//! | 12  | vibrator input report |
//! | 13..49 | 3 IMU frames × 12 bytes: accel X,Y,Z then gyro X,Y,Z (i16 LE) |
//!
//! 12-bit stick packing for bytes `b0 b1 b2`:
//! `x = b0 | ((b1 & 0x0F) << 8)`, `y = (b1 >> 4) | (b2 << 4)`. Raw Y grows
//! upward, so it already matches the `+y = up` convention.
//!
//! Stick values are normalized with the factory calibration stored in SPI
//! flash (`0x603D` left, `0x6046` right, 9 bytes each). The SPI "stick
//! deadzone" parameters are deliberately ignored — Controlled's math engine
//! owns all deadzone processing.

use super::{check, le_i16x3};
use crate::report::{DPad, HidButtons, HidError, ImuSample, RawHidReport, Transport};
use serde::{Deserialize, Serialize};

/// Standard full input report id.
pub const INPUT_REPORT_ID: u8 = 0x30;
/// Minimum length containing buttons + both sticks + vibrator byte.
pub const MIN_REPORT_LEN: usize = 13;
/// Minimum length containing all three IMU frames.
pub const IMU_REPORT_LEN: usize = 49;
/// SPI flash address of the left stick factory calibration.
pub const SPI_LEFT_STICK_FACTORY_CAL: u32 = 0x603D;
/// SPI flash address of the right stick factory calibration.
pub const SPI_RIGHT_STICK_FACTORY_CAL: u32 = 0x6046;

/// Nominal accelerometer sensitivity (±8 g: 0.244 mg/LSB).
pub const ACCEL_LSB_PER_G: f64 = 1.0 / 0.000_244;
/// Nominal gyro sensitivity (±2000 °/s: 70 m°/s/LSB).
pub const GYRO_LSB_PER_DPS: f64 = 1.0 / 0.070;

/// Per-axis 12-bit stick calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickCalibration {
    /// Raw X at rest.
    pub center_x: u16,
    /// Raw Y at rest.
    pub center_y: u16,
    /// Travel from centre to full right.
    pub x_above: u16,
    /// Travel from centre to full left.
    pub x_below: u16,
    /// Travel from centre to full up.
    pub y_above: u16,
    /// Travel from centre to full down.
    pub y_below: u16,
}

impl Default for StickCalibration {
    /// Nominal values used when SPI calibration is unavailable.
    fn default() -> Self {
        Self { center_x: 2000, center_y: 2000, x_above: 1500, x_below: 1500, y_above: 1500, y_below: 1500 }
    }
}

fn unpack9(b: &[u8; 9]) -> [u16; 6] {
    let b: [u16; 9] = b.map(u16::from);
    [
        ((b[1] << 8) & 0xF00) | b[0],
        (b[2] << 4) | (b[1] >> 4),
        ((b[4] << 8) & 0xF00) | b[3],
        (b[5] << 4) | (b[4] >> 4),
        ((b[7] << 8) & 0xF00) | b[6],
        (b[8] << 4) | (b[7] >> 4),
    ]
}

impl StickCalibration {
    /// Decodes the 9-byte left stick block (`0x603D`): order is
    /// `[x_above, y_above, center_x, center_y, x_below, y_below]`.
    /// Returns `None` for erased flash (`0xFF…`) or zero ranges.
    pub fn from_spi_left(b: &[u8; 9]) -> Option<Self> {
        if b.iter().all(|&x| x == 0xFF) {
            return None;
        }
        let v = unpack9(b);
        Self { x_above: v[0], y_above: v[1], center_x: v[2], center_y: v[3], x_below: v[4], y_below: v[5] }
            .validated()
    }

    /// Decodes the 9-byte right stick block (`0x6046`): order is
    /// `[center_x, center_y, x_below, y_below, x_above, y_above]`.
    pub fn from_spi_right(b: &[u8; 9]) -> Option<Self> {
        if b.iter().all(|&x| x == 0xFF) {
            return None;
        }
        let v = unpack9(b);
        Self { center_x: v[0], center_y: v[1], x_below: v[2], y_below: v[3], x_above: v[4], y_above: v[5] }
            .validated()
    }

    fn validated(self) -> Option<Self> {
        let ok = [self.x_above, self.x_below, self.y_above, self.y_below]
            .iter()
            .all(|&r| r > 0)
            && self.center_x > 0
            && self.center_y > 0;
        ok.then_some(self)
    }

    fn norm(raw: u16, center: u16, above: u16, below: u16) -> f64 {
        let d = raw as f64 - center as f64;
        let v = if d >= 0.0 { d / above.max(1) as f64 } else { d / below.max(1) as f64 };
        v.clamp(-1.0, 1.0)
    }

    /// Normalizes raw 12-bit `(x, y)` to `[-1, 1]` (`+y` = up).
    pub fn normalize(&self, x: u16, y: u16) -> (f64, f64) {
        (
            Self::norm(x, self.center_x, self.x_above, self.x_below),
            Self::norm(y, self.center_y, self.y_above, self.y_below),
        )
    }
}

/// Calibration for both sticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SwitchProCalibration {
    /// Left stick.
    pub left: StickCalibration,
    /// Right stick.
    pub right: StickCalibration,
}

impl SwitchProCalibration {
    /// Builds calibration from the two raw 9-byte SPI blocks, falling back to
    /// nominal defaults for missing/erased blocks.
    pub fn from_spi(left: &[u8; 9], right: &[u8; 9]) -> Self {
        Self {
            left: StickCalibration::from_spi_left(left).unwrap_or_default(),
            right: StickCalibration::from_spi_right(right).unwrap_or_default(),
        }
    }
}

/// Unpacks a 12-bit stick pair from 3 bytes.
#[inline]
pub fn unpack_stick(b0: u8, b1: u8, b2: u8) -> (u16, u16) {
    let x = b0 as u16 | ((b1 as u16 & 0x0F) << 8);
    let y = (b1 as u16 >> 4) | ((b2 as u16) << 4);
    (x, y)
}

/// Parses a `0x30` report using nominal stick calibration.
pub fn parse_switch_pro_input(data: &[u8]) -> Result<RawHidReport, HidError> {
    parse_switch_pro_input_with_calibration(data, &SwitchProCalibration::default())
}

/// Parses a `0x30` report using the given factory calibration.
pub fn parse_switch_pro_input_with_calibration(
    data: &[u8],
    cal: &SwitchProCalibration,
) -> Result<RawHidReport, HidError> {
    check(data, INPUT_REPORT_ID, MIN_REPORT_LEN)?;
    let right = data[3];
    let shared = data[4];
    let left = data[5];

    let buttons = HidButtons {
        west: right & 0x01 != 0,  // Y
        north: right & 0x02 != 0, // X
        south: right & 0x04 != 0, // B
        east: right & 0x08 != 0,  // A
        r1: right & 0x40 != 0,
        r2: right & 0x80 != 0,
        select: shared & 0x01 != 0,
        start: shared & 0x02 != 0,
        r3: shared & 0x04 != 0,
        l3: shared & 0x08 != 0,
        home: shared & 0x10 != 0,
        capture: shared & 0x20 != 0,
        dpad: DPad {
            down: left & 0x01 != 0,
            up: left & 0x02 != 0,
            right: left & 0x04 != 0,
            left: left & 0x08 != 0,
        },
        l1: left & 0x40 != 0,
        l2: left & 0x80 != 0,
        ..HidButtons::default()
    };

    let (lx, ly) = unpack_stick(data[6], data[7], data[8]);
    let (rx, ry) = unpack_stick(data[9], data[10], data[11]);
    let (left_x, left_y) = cal.left.normalize(lx, ly);
    let (right_x, right_y) = cal.right.normalize(rx, ry);

    let batt = data[2];
    let level = (batt >> 5) & 0x07;

    Ok(RawHidReport {
        left_x,
        left_y,
        right_x,
        right_y,
        l2: if buttons.l2 { 1.0 } else { 0.0 },
        r2: if buttons.r2 { 1.0 } else { 0.0 },
        buttons,
        battery_pct: Some(level.min(4) * 25),
        charging: batt & 0x10 != 0,
        imu: parse_switch_pro_imu_frames(data).map(|f| f[0]),
        touch: [None, None],
        transport: Transport::Usb,
    })
}

/// Decodes the three IMU frames of a `0x30` report (oldest first). Returns
/// `None` if the report is too short or the IMU is disabled (all zeroes).
pub fn parse_switch_pro_imu_frames(data: &[u8]) -> Option<[ImuSample; 3]> {
    if data.len() < IMU_REPORT_LEN || data[0] != INPUT_REPORT_ID {
        return None;
    }
    if data[13..IMU_REPORT_LEN].iter().all(|&b| b == 0) {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let off = 13 + 12 * i;
        ImuSample::from_raw(
            le_i16x3(data, off + 6),
            le_i16x3(data, off),
            GYRO_LSB_PER_DPS,
            ACCEL_LSB_PER_G,
            None,
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_stick(x: u16, y: u16) -> [u8; 3] {
        [(x & 0xFF) as u8, (((y & 0x0F) << 4) | (x >> 8)) as u8, (y >> 4) as u8]
    }

    fn report(lx: u16, ly: u16, rx: u16, ry: u16) -> Vec<u8> {
        let mut d = vec![0u8; 64];
        d[0] = 0x30;
        d[1] = 0x42; // timer
        d[2] = 0x8E; // level 4 (full), not charging, Pro controller
        d[6..9].copy_from_slice(&pack_stick(lx, ly));
        d[9..12].copy_from_slice(&pack_stick(rx, ry));
        d
    }

    #[test]
    fn twelve_bit_packing() {
        assert_eq!(unpack_stick(0x23, 0x61, 0x45), (0x123, 0x456));
        assert_eq!(unpack_stick(0xFF, 0xFF, 0xFF), (0xFFF, 0xFFF));
        for (x, y) in [(0, 0), (0xFFF, 0), (0, 0xFFF), (2048, 1999), (0xABC, 0x321)] {
            let p = pack_stick(x, y);
            assert_eq!(unpack_stick(p[0], p[1], p[2]), (x, y));
        }
    }

    #[test]
    fn neutral_and_corners_with_default_cal() {
        let r = parse_switch_pro_input(&report(2000, 2000, 2000, 2000)).unwrap();
        assert_eq!((r.left_x, r.left_y, r.right_x, r.right_y), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(r.battery_pct, Some(100));
        assert!(!r.charging);
        assert!(r.imu.is_none());

        // Left: full right + full up (raw Y up = larger). Right: beyond range → clamped.
        let r = parse_switch_pro_input(&report(3500, 3500, 0, 4095)).unwrap();
        assert_eq!((r.left_x, r.left_y), (1.0, 1.0), "up must be +y");
        assert_eq!((r.right_x, r.right_y), (-1.0, 1.0));
        let r = parse_switch_pro_input(&report(1250, 500, 2750, 2000)).unwrap();
        assert_eq!((r.left_x, r.left_y), (-0.5, -1.0));
        assert_eq!((r.right_x, r.right_y), (0.5, 0.0));
    }

    #[test]
    fn factory_calibration_decoding_and_normalization() {
        // Left block order: x_above, y_above, center_x, center_y, x_below, y_below.
        let left_vals = [1400u16, 1450, 2100, 1950, 1300, 1350];
        let right_vals = [2050u16, 2010, 1420, 1380, 1500, 1460]; // cx, cy, x_below, y_below, x_above, y_above
        let pack6 = |v: [u16; 6]| -> [u8; 9] {
            let mut b = [0u8; 9];
            for i in 0..3 {
                let p = pack_stick(v[2 * i], v[2 * i + 1]);
                b[3 * i..3 * i + 3].copy_from_slice(&p);
            }
            b
        };
        let cal = SwitchProCalibration::from_spi(&pack6(left_vals), &pack6(right_vals));
        assert_eq!(
            cal.left,
            StickCalibration { center_x: 2100, center_y: 1950, x_above: 1400, x_below: 1300, y_above: 1450, y_below: 1350 }
        );
        assert_eq!(
            cal.right,
            StickCalibration { center_x: 2050, center_y: 2010, x_above: 1500, x_below: 1420, y_above: 1460, y_below: 1380 }
        );

        let d = report(2100, 1950, 2050, 2010);
        let r = parse_switch_pro_input_with_calibration(&d, &cal).unwrap();
        assert_eq!((r.left_x, r.left_y, r.right_x, r.right_y), (0.0, 0.0, 0.0, 0.0));

        let d = report(2100 + 1400, 1950 - 1350, 2050 - 710, 2010 + 1460);
        let r = parse_switch_pro_input_with_calibration(&d, &cal).unwrap();
        assert_eq!((r.left_x, r.left_y), (1.0, -1.0));
        assert_eq!((r.right_x, r.right_y), (-0.5, 1.0));

        // Erased flash falls back to defaults.
        let fallback = SwitchProCalibration::from_spi(&[0xFF; 9], &[0xFF; 9]);
        assert_eq!(fallback, SwitchProCalibration::default());
        assert_eq!(StickCalibration::from_spi_left(&[0; 9]), None);
    }

    #[test]
    fn buttons() {
        let mut d = report(2000, 2000, 2000, 2000);
        d[3] = 0x04 | 0x02 | 0x80; // B, X, ZR
        d[4] = 0x02 | 0x08 | 0x20; // Plus, L-stick, Capture
        d[5] = 0x02 | 0x08 | 0x40; // Up, Left, L
        let r = parse_switch_pro_input(&d).unwrap();
        let b = r.buttons;
        assert!(b.south && b.north && !b.east && !b.west);
        assert!(b.r2 && !b.r1 && !b.l2 && b.l1);
        assert!(b.start && !b.select && b.l3 && !b.r3 && b.capture && !b.home);
        assert!(b.dpad.up && b.dpad.left && !b.dpad.down && !b.dpad.right);
        assert_eq!((r.l2, r.r2), (0.0, 1.0));

        d[3] = 0x01 | 0x08 | 0x40; // Y, A, R
        d[4] = 0x01 | 0x04 | 0x10; // Minus, R-stick, Home
        d[5] = 0x01 | 0x04 | 0x80; // Down, Right, ZL
        let b = parse_switch_pro_input(&d).unwrap().buttons;
        assert!(b.west && b.east && b.r1 && b.select && b.r3 && b.home && b.l2);
        assert!(b.dpad.down && b.dpad.right);
    }

    #[test]
    fn battery_levels() {
        let mut d = report(2000, 2000, 2000, 2000);
        for (byte, pct, chg) in [(0x8E, 100, false), (0x70, 75, true), (0x40, 50, false), (0x20, 25, false), (0x10, 0, true)] {
            d[2] = byte;
            let r = parse_switch_pro_input(&d).unwrap();
            assert_eq!((r.battery_pct, r.charging), (Some(pct), chg), "byte {byte:#04X}");
        }
    }

    #[test]
    fn imu_frames() {
        let mut d = report(2000, 2000, 2000, 2000);
        for i in 0..3 {
            let off = 13 + 12 * i;
            let ax = 4098i16; // ≈ 1 g
            d[off..off + 2].copy_from_slice(&ax.to_le_bytes());
            d[off + 6..off + 8].copy_from_slice(&(1000i16 * (i as i16 + 1)).to_le_bytes());
            d[off + 10..off + 12].copy_from_slice(&(-143i16).to_le_bytes());
        }
        let frames = parse_switch_pro_imu_frames(&d).unwrap();
        assert_eq!(frames[0].accel_raw, [4098, 0, 0]);
        assert_eq!(frames[2].gyro_raw, [3000, 0, -143]);
        assert!((frames[0].accel_g[0] - 0.999912).abs() < 1e-5);
        assert!((frames[1].gyro_dps[0] - 140.0).abs() < 1e-9);
        assert!((frames[0].gyro_dps[2] + 10.01).abs() < 1e-9);
        let r = parse_switch_pro_input(&d).unwrap();
        assert_eq!(r.imu, Some(frames[0]));
        // Short (49-byte min) reports without IMU still parse.
        assert!(parse_switch_pro_input(&d[..13]).unwrap().imu.is_none());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(parse_switch_pro_input(&[0x30; 5]), Err(HidError::TooShort { .. })));
        let mut d = report(0, 0, 0, 0);
        d[0] = 0x21;
        assert_eq!(
            parse_switch_pro_input(&d),
            Err(HidError::UnexpectedReportId { expected: 0x30, actual: 0x21 })
        );
    }
}
