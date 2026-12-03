//! Windows backend: ViGEmBus virtual Xbox 360 output, XInput physical capture
//! and HidHide detection.
//!
//! Architecture
//! ------------
//! * **Output** — [`WindowsVirtualGamepad`] plugs a wired Xbox 360 target into
//!   the ViGEmBus driver (via the safe `vigem-client` crate) and submits an
//!   `XGamepad` report per frame. XInput's Y axis is already up-positive, so
//!   no inversion is needed (unlike Linux evdev).
//! * **Capture** — [`XInputPhysicalDevice`] polls `XInputGetState` for user
//!   slots 0..=3, skipping the slot owned by our own ViGEm target to avoid a
//!   feedback loop.
//! * **Hiding** — "exclusive grab" on Windows is provided by HidHide, which
//!   cloaks the physical HID device from games while whitelisting this
//!   daemon. We detect the HidHide control device (`\\.\HidHide`) and report
//!   it in the driver status; cloaking itself is configured through the
//!   HidHide client (see `scripts/install-windows-drivers.ps1`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tracing::info;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::UI::Input::XboxController::*;

use crate::types::*;

/// XInput user index occupied by our virtual pad (`u32::MAX` = none).
static VIRTUAL_USER_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Whether the HidHide control device can be opened.
pub fn hidhide_available() -> bool {
    let path = wide(r"\\.\HidHide");
    // SAFETY: `path` is a valid NUL-terminated wide string; the handle is closed below.
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            false
        } else {
            CloseHandle(h);
            true
        }
    }
}

/// Whether the ViGEmBus driver is installed and reachable.
pub fn vigembus_available() -> bool {
    Client::connect().is_ok()
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

pub struct WindowsVirtualGamepad {
    target: Xbox360Wired<Client>,
}

impl WindowsVirtualGamepad {
    pub fn create() -> Result<Self, DriverError> {
        let client = Client::connect().map_err(|e| DriverError::Other(format!("ViGEmBus not available: {e}")))?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target.plugin().map_err(|e| DriverError::Other(format!("ViGEm plugin failed: {e}")))?;
        target.wait_ready().map_err(|e| DriverError::Other(format!("ViGEm wait_ready failed: {e}")))?;
        if let Ok(idx) = target.get_user_index() {
            VIRTUAL_USER_INDEX.store(idx, Ordering::Relaxed);
        }
        info!("ViGEmBus Xbox 360 target plugged in");
        Ok(Self { target })
    }
}

fn xbuttons(b: &GamepadButtons) -> u16 {
    let mut raw = 0u16;
    let mut set = |on: bool, bit: u16| {
        if on {
            raw |= bit;
        }
    };
    set(b.dpad_up, XButtons::UP);
    set(b.dpad_down, XButtons::DOWN);
    set(b.dpad_left, XButtons::LEFT);
    set(b.dpad_right, XButtons::RIGHT);
    set(b.start, XButtons::START);
    set(b.select, XButtons::BACK);
    set(b.l3, XButtons::LTHUMB);
    set(b.r3, XButtons::RTHUMB);
    set(b.lb, XButtons::LB);
    set(b.rb, XButtons::RB);
    set(b.mode, XButtons::GUIDE);
    set(b.south, XButtons::A);
    set(b.east, XButtons::B);
    set(b.west, XButtons::X);
    set(b.north, XButtons::Y);
    raw
}

impl VirtualGamepadBackend for WindowsVirtualGamepad {
    fn name(&self) -> &str {
        VIRTUAL_DEVICE_NAME
    }

    fn emit(&mut self, s: &ProcessedGamepadState) -> Result<(), DriverError> {
        let report = XGamepad {
            buttons: XButtons { raw: xbuttons(&s.buttons) },
            left_trigger: trigger_to_range(s.left_trigger, 255) as u8,
            right_trigger: trigger_to_range(s.right_trigger, 255) as u8,
            thumb_lx: axis_to_i16(s.left.output.x),
            thumb_ly: axis_to_i16(s.left.output.y),
            thumb_rx: axis_to_i16(s.right.output.x),
            thumb_ry: axis_to_i16(s.right.output.y),
        };
        self.target.update(&report).map_err(|e| DriverError::Other(format!("ViGEm update failed: {e}")))
    }
}

impl Drop for WindowsVirtualGamepad {
    fn drop(&mut self) {
        let _ = self.target.unplug();
        VIRTUAL_USER_INDEX.store(u32::MAX, Ordering::Relaxed);
        info!("ViGEmBus target unplugged");
    }
}

pub fn create_virtual_gamepad() -> Result<Box<dyn VirtualGamepadBackend>, DriverError> {
    Ok(Box::new(WindowsVirtualGamepad::create()?))
}

// ---------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------

fn get_state(index: u32) -> Option<XINPUT_STATE> {
    // SAFETY: XINPUT_STATE is plain-old-data; XInputGetState writes into it.
    unsafe {
        let mut st: XINPUT_STATE = std::mem::zeroed();
        (XInputGetState(index, &mut st) == ERROR_SUCCESS).then_some(st)
    }
}

pub fn discover_devices() -> Vec<DeviceInfo> {
    let skip = VIRTUAL_USER_INDEX.load(Ordering::Relaxed);
    (0..4u32)
        .filter(|&i| i != skip && get_state(i).is_some())
        .map(|i| DeviceInfo {
            id: format!("xinput:{i}"),
            name: format!("XInput Controller #{}", i + 1),
            path: format!("xinput://{i}"),
            vendor_id: 0,
            product_id: 0,
            is_simulator: false,
            grabbed: false,
            connected: true,
        })
        .collect()
}

pub struct XInputPhysicalDevice {
    index: u32,
    last_packet: u32,
    grabbed: bool,
}

impl PhysicalInputBackend for XInputPhysicalDevice {
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            id: format!("xinput:{}", self.index),
            name: format!("XInput Controller #{}", self.index + 1),
            path: format!("xinput://{}", self.index),
            vendor_id: 0,
            product_id: 0,
            is_simulator: false,
            grabbed: self.grabbed,
            connected: true,
        }
    }

    fn poll(&mut self, s: &mut RawGamepadState) -> Result<PollResult, DriverError> {
        let st = get_state(self.index).ok_or_else(|| DriverError::Disconnected(format!("xinput:{}", self.index)))?;
        if st.dwPacketNumber == self.last_packet {
            return Ok(PollResult::default());
        }
        self.last_packet = st.dwPacketNumber;
        let g = st.Gamepad;
        let norm = |v: i16| if v < 0 { v as f64 / 32768.0 } else { v as f64 / 32767.0 };
        s.left_x = norm(g.sThumbLX);
        s.left_y = norm(g.sThumbLY);
        s.right_x = norm(g.sThumbRX);
        s.right_y = norm(g.sThumbRY);
        s.left_trigger = g.bLeftTrigger as f64 / 255.0;
        s.right_trigger = g.bRightTrigger as f64 / 255.0;
        let w = g.wButtons;
        let on = |bit: u16| w & bit != 0;
        s.buttons = GamepadButtons {
            south: on(XINPUT_GAMEPAD_A),
            east: on(XINPUT_GAMEPAD_B),
            west: on(XINPUT_GAMEPAD_X),
            north: on(XINPUT_GAMEPAD_Y),
            lb: on(XINPUT_GAMEPAD_LEFT_SHOULDER),
            rb: on(XINPUT_GAMEPAD_RIGHT_SHOULDER),
            select: on(XINPUT_GAMEPAD_BACK),
            start: on(XINPUT_GAMEPAD_START),
            mode: false,
            l3: on(XINPUT_GAMEPAD_LEFT_THUMB),
            r3: on(XINPUT_GAMEPAD_RIGHT_THUMB),
            dpad_up: on(XINPUT_GAMEPAD_DPAD_UP),
            dpad_down: on(XINPUT_GAMEPAD_DPAD_DOWN),
            dpad_left: on(XINPUT_GAMEPAD_DPAD_LEFT),
            dpad_right: on(XINPUT_GAMEPAD_DPAD_RIGHT),
        };
        Ok(PollResult { changed: true, last_event: None, reports: 1 })
    }

    fn wait(&mut self, timeout: Duration) -> bool {
        // XInput has no wait primitive; poll at ~1 kHz.
        std::thread::sleep(timeout.min(Duration::from_millis(1)));
        true
    }

    fn set_grab(&mut self, grab: bool) -> Result<(), DriverError> {
        if grab && !hidhide_available() {
            return Err(DriverError::Unsupported(
                "exclusive capture on Windows requires HidHide; run scripts/install-windows-drivers.ps1".into(),
            ));
        }
        // With HidHide installed the user cloaks the device via the HidHide
        // client and whitelists controlled-daemon.exe; we track the flag.
        self.grabbed = grab;
        Ok(())
    }

    fn is_grabbed(&self) -> bool {
        self.grabbed
    }
}

pub fn open_device(id: &str) -> Result<Box<dyn PhysicalInputBackend>, DriverError> {
    let index: u32 = id
        .strip_prefix("xinput:")
        .and_then(|i| i.parse().ok())
        .filter(|i| *i < 4)
        .ok_or_else(|| DriverError::DeviceNotFound(id.into()))?;
    if get_state(index).is_none() {
        return Err(DriverError::DeviceNotFound(id.into()));
    }
    Ok(Box::new(XInputPhysicalDevice { index, last_packet: u32::MAX, grabbed: false }))
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

pub fn check_driver_status() -> DriverStatus {
    let vigem = vigembus_available();
    let hidhide = hidhide_available();
    let mut s = DriverStatus {
        // The uinput/evdev fields map to their Windows equivalents:
        // virtual output (ViGEmBus) and input capture (XInput, always readable).
        uinput_available: vigem,
        uinput_writable: vigem,
        evdev_readable: true,
        vigembus_available: Some(vigem),
        hidhide_available: Some(hidhide),
        ..DriverStatus::default()
    };
    if !vigem {
        s.warnings.push(format!(
            "ViGEmBus driver not found: the virtual Xbox 360 controller cannot be created. Run `{SETUP_COMMAND}`."
        ));
    }
    if !hidhide {
        s.warnings.push(
            "HidHide not installed: games will see both the physical and the virtual controller (no exclusive mode)."
                .into(),
        );
    }
    s
}
