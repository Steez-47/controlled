//! # controlled-hid
//!
//! Native low-level HID controller layer for **Controlled**.
//!
//! Steam Input achieves "true" zero-deadzone stick input by bypassing the kernel
//! `evdev` path (which applies `flat`/`fuzz` filtering inside `hid-playstation`,
//! `xpad`, `hid-nintendo`, …) and reading the raw controller reports straight from
//! `/dev/hidraw*`. This crate provides the same building blocks:
//!
//! * [`devices`] — VID/PID hardware database, [`ControllerModel`] classifier,
//!   capabilities, and profile → lightbar colour helpers.
//! * [`parsers`] — byte-exact raw input report parsers for DualSense (USB `0x01`,
//!   BT `0x31`), DualShock 4 (USB `0x01`, BT `0x11`) and Switch Pro (`0x30`),
//!   plus output report builders (lightbar, player LEDs, rumble) with the
//!   Bluetooth CRC32 trailer.
//! * [`linux_hid`] — `/sys/class/hidraw` discovery (no root needed) and the
//!   `EVIOCSABS` kernel deadzone stripper. Compiles to clean stubs elsewhere.
//!
//! All parsers produce a normalized [`RawHidReport`]: sticks in `[-1.0, 1.0]`
//! with `+x = right` and `+y = up` (the math-engine convention from
//! `docs/CONTRACT.md`), triggers in `[0.0, 1.0]`.

#![forbid(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

pub mod crc;
pub mod devices;
pub mod linux_hid;
pub mod parsers;
pub mod report;

pub use crc::{bt_crc32, crc32, BT_CRC_SEED_FEATURE, BT_CRC_SEED_INPUT, BT_CRC_SEED_OUTPUT};
pub use devices::{
    led_for_profile_id, led_for_shape, player_leds_for_index, Capabilities, ControllerModel,
    HidProtocol, KnownDevice, LightbarPreset, KNOWN_DEVICES,
};
pub use linux_hid::{
    enumerate_hidraw_controllers, enumerate_hidraw_devices, parse_hid_uevent,
    strip_device_kernel_deadzones, strip_kernel_deadzone, strip_kernel_deadzone_axes,
    strip_kernel_deadzone_path, AbsInfo, HidBus, HidUevent, HidrawDevice, InputNode, StripReport,
    StrippedAxis,
};
pub use parsers::ds4::{
    build_ds4_output_report, build_ds4_output_report_bt, parse_ds4_bt, parse_ds4_bt_unchecked,
    parse_ds4_usb,
};
pub use parsers::dualsense::{
    build_dualsense_output_report, build_dualsense_output_report_bt,
    build_dualsense_output_report_with, parse_dualsense_bt, parse_dualsense_bt_unchecked,
    parse_dualsense_usb, DualSenseOutputOptions,
};
pub use parsers::{build_feedback_report, parse_report};
pub use parsers::switch_pro::{
    parse_switch_pro_imu_frames, parse_switch_pro_input, parse_switch_pro_input_with_calibration,
    StickCalibration, SwitchProCalibration,
};
pub use report::{
    DPad, HidButtons, HidError, ImuSample, LedFeedback, RawHidReport, RumbleFeedback, TouchPoint,
    Transport,
};
