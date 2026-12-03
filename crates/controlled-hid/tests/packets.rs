//! End-to-end tests over complete hex-dump packets via the public API.

use controlled_hid::*;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// DualSense USB 0x01: LX=FF LY=00 (full up-right), RX=00 RY=FF (full down-left),
/// L2=FF R2=00, hat released + Cross, R1 + Options, PS, battery 0x16 (charging 65%).
const DS_USB: &str = "
01 ff 00 00 ff ff 00 3c 28 22 01 00 00 00 00 00
a4 00 b8 fe 00 00 00 00 00 20 00 00 10 27 00 00
00 80 00 00 00 80 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 16 00 00 00 00 00 00 00 00 00 00";

#[test]
fn dualsense_usb_hexdump() {
    let d = hex(DS_USB);
    assert_eq!(d.len(), 64);
    let r = parse_report(ControllerModel::DualSense, &d).unwrap();
    assert_eq!((r.left_x, r.left_y), (1.0, 1.0));
    assert_eq!((r.right_x, r.right_y), (-1.0, -1.0));
    assert_eq!((r.l2, r.r2), (1.0, 0.0));
    assert!(r.buttons.south && r.buttons.r1 && r.buttons.start && r.buttons.home);
    assert_eq!(r.buttons.dpad, DPad::default());
    assert_eq!((r.battery_pct, r.charging), (Some(65), true));
    let imu = r.imu.unwrap();
    assert_eq!(imu.gyro_raw, [164, -328, 0]);
    assert_eq!(imu.accel_raw, [0, 8192, 0]);
    assert_eq!(imu.sensor_timestamp, Some(10000));
    assert_eq!(r.touch, [None, None]);
}

#[test]
fn dualsense_bt_wraps_same_payload_with_crc() {
    let usb = hex(DS_USB);
    let mut bt = vec![0x31, 0x00];
    bt.extend_from_slice(&usb[1..]);
    bt.resize(74, 0);
    let crc = bt_crc32(BT_CRC_SEED_INPUT, &bt);
    bt.extend_from_slice(&crc.to_le_bytes());
    let r = parse_report(ControllerModel::DualSenseEdge, &bt).unwrap();
    assert_eq!(r.transport, Transport::Bluetooth);
    assert_eq!(r, RawHidReport { transport: Transport::Bluetooth, ..parse_dualsense_usb(&usb).unwrap() });
}

/// DS4 v2 USB 0x01 at rest: sticks 0x80, hat released, wireless battery level 6.
const DS4_USB_IDLE: &str = "
01 80 80 80 80 08 00 00 00 00 a0 5e 1b 03 00 fe
ff 01 00 00 00 00 20 00 00 00 00 00 00 00 06 00
00 00 00 80 00 00 00 80 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";

#[test]
fn ds4_usb_hexdump() {
    let d = hex(DS4_USB_IDLE);
    assert_eq!(d.len(), 64);
    let r = parse_report(ControllerModel::DualShock4V2, &d).unwrap();
    assert_eq!((r.left_x, r.left_y, r.right_x, r.right_y), (0.0, 0.0, 0.0, 0.0));
    assert!(!r.buttons.any_pressed());
    assert_eq!((r.battery_pct, r.charging), (Some(65), false));
    let imu = r.imu.unwrap();
    assert_eq!(imu.gyro_raw, [3, -2, 1]);
    assert_eq!(imu.accel_raw, [0, 8192, 0]); // 1 g on Y at rest
    assert_eq!(imu.sensor_timestamp, Some(0x5EA0));
}

/// Switch Pro 0x30: left stick at default centre (2000,2000) packed as D0 07 7D,
/// right stick full up (2000, 3500) packed as D0 C7 DA, A + Home, charging level 3.
const SWITCH_30: &str = "
30 1a 71 08 10 00 d0 07 7d d0 c7 da 0b 00 00 00
00 00 10 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00";

#[test]
fn switch_pro_hexdump() {
    let d = hex(SWITCH_30);
    assert_eq!(d.len(), 49);
    let r = parse_report(ControllerModel::SwitchPro, &d).unwrap();
    assert_eq!((r.left_x, r.left_y), (0.0, 0.0));
    assert_eq!((r.right_x, r.right_y), (0.0, 1.0), "up must be +y");
    assert!(r.buttons.east && r.buttons.home && !r.buttons.south);
    assert_eq!((r.battery_pct, r.charging), (Some(75), true));
    // Accel Z word 0x1000 = 4096 raw in frame 0.
    let imu = r.imu.unwrap();
    assert_eq!(imu.accel_raw, [0, 0, 4096]);
}

#[test]
fn feedback_for_profile_roundtrip() {
    let led = led_for_profile_id("rl-native-cross").with_player_leds(player_leds_for_index(1));
    let out = build_dualsense_output_report(led, RumbleFeedback { low_freq: 0, high_freq: 0 });
    assert_eq!(&out[44..48], &[0x04, 255, 110, 0]);
    let out = build_ds4_output_report(led, RumbleFeedback { low_freq: 255, high_freq: 0 });
    assert_eq!(&out[4..9], &[0, 255, 255, 110, 0]);
}
