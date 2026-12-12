//! Linux backend: evdev capture (+ `EVIOCGRAB`), uinput virtual Xbox 360 pad,
//! and permission diagnostics.
//!
//! Coordinate convention: evdev `ABS_Y`/`ABS_RY` are down-positive. They are
//! inverted on capture (so the math engine sees `+y` = up) and inverted back
//! on uinput emit (`-32768` = up, `+32767` = down).

use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, Device, EventSummary, EventType, InputEvent, InputId, KeyCode,
    SynchronizationCode, UinputAbsSetup,
};
use tracing::{debug, info, warn};

use crate::types::*;

const UINPUT_PATH: &str = "/dev/uinput";
const INPUT_DIR: &str = "/dev/input";

/// Xbox 360 wired controller ids, so SDL / Proton / Steam pick the standard mapping.
const XBOX360_VENDOR: u16 = 0x045e;
const XBOX360_PRODUCT: u16 = 0x028e;
const XBOX360_VERSION: u16 = 0x0110;

const TRIGGER_MAX: i32 = 255;

fn event_nodes() -> Vec<PathBuf> {
    let mut nodes: Vec<PathBuf> = fs::read_dir(INPUT_DIR)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")))
                .collect()
        })
        .unwrap_or_default();
    nodes.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.trim_start_matches("event").parse::<u32>().ok())
            .unwrap_or(u32::MAX)
    });
    nodes
}

/// Steam Input's own virtual pad ("Microsoft X-Box 360 pad N"). Capturing it
/// would feed Steam's processed output back into ours, so discovery skips it.
pub const STEAM_VIRTUAL_VENDOR: u16 = 0x28de;
pub const STEAM_VIRTUAL_PRODUCT: u16 = 0x11ff;

/// How a kernel driver reports the four face buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceLayout {
    /// Positional (`Documentation/input/gamepad.rst`): `BTN_NORTH` is the top
    /// button, `BTN_WEST` the left one. hid-playstation (DualSense / DS4),
    /// hid-sony, hid-nintendo, hid-steam, ...
    Positional,
    /// Legacy xpad convention: the left "X" button is reported as `BTN_X`
    /// (= `BTN_NORTH`, 0x133) and the top "Y" button as `BTN_Y` (= `BTN_WEST`, 0x134).
    Xbox,
}

/// Face-button convention for a device, from its kernel driver and vendor.
pub fn face_layout_for(driver: Option<&str>, vendor: u16) -> FaceLayout {
    match driver {
        Some("xpad" | "xpadneo" | "hid-xpadneo") => FaceLayout::Xbox,
        _ if vendor == XBOX360_VENDOR => FaceLayout::Xbox,
        _ => FaceLayout::Positional,
    }
}

/// `/sys/class/input/<node>`.
fn sys_input(node: &Path) -> Option<PathBuf> {
    node.file_name().map(|n| Path::new("/sys/class/input").join(n))
}

/// Kernel driver bound to the device behind an event node (`playstation`, `xpad`, ...).
fn driver_name(node: &Path) -> Option<String> {
    let link = fs::read_link(sys_input(node)?.join("device/device/driver")).ok()?;
    link.file_name()?.to_str().map(str::to_string)
}

/// Whether an event node belongs to a virtual (uinput) device.
fn is_virtual_node(node: &Path) -> bool {
    sys_input(node)
        .and_then(|p| fs::canonicalize(p.join("device")).ok())
        .is_some_and(|p| p.starts_with("/sys/devices/virtual"))
}

/// Whether udev tagged an event node as a joystick (`ID_INPUT_JOYSTICK=1`),
/// read from the udev database so no permission on the node itself is needed.
fn is_joystick_node(node: &Path) -> bool {
    let Some(sys) = sys_input(node) else { return false };
    let Ok(devnum) = fs::read_to_string(sys.join("dev")) else { return false };
    fs::read_to_string(format!("/run/udev/data/c{}", devnum.trim()))
        .is_ok_and(|db| db.lines().any(|l| l == "E:ID_INPUT_JOYSTICK=1"))
}

/// Whether an opened evdev device looks like a gamepad.
fn is_gamepad(dev: &Device) -> bool {
    let has_sticks = dev
        .supported_absolute_axes()
        .is_some_and(|a| a.contains(AbsoluteAxisCode::ABS_X) && a.contains(AbsoluteAxisCode::ABS_Y));
    let has_buttons = dev.supported_keys().is_some_and(|k| {
        // BTN_GAMEPAD is an alias of BTN_SOUTH (0x130).
        k.contains(KeyCode::BTN_SOUTH) || k.contains(KeyCode::BTN_EAST) || k.contains(KeyCode::BTN_TL)
    });
    has_sticks && has_buttons
}

fn device_id(vendor: u16, product: u16, path: &Path) -> String {
    let node = path.file_name().and_then(|n| n.to_str()).unwrap_or("event?");
    format!("{vendor:04x}:{product:04x}:{node}")
}

fn info_for(dev: &Device, path: &Path) -> DeviceInfo {
    let id = dev.input_id();
    DeviceInfo {
        id: device_id(id.vendor(), id.product(), path),
        name: dev.name().unwrap_or("Unknown controller").to_string(),
        path: path.display().to_string(),
        vendor_id: id.vendor(),
        product_id: id.product(),
        is_simulator: false,
        grabbed: false,
        connected: true,
    }
}

/// Scan `/dev/input/event*` for gamepads, real hardware first. Our own virtual
/// device and Steam Input's virtual pads are never returned.
pub fn discover_devices() -> Vec<DeviceInfo> {
    let mut physical = Vec::new();
    let mut virtual_pads = Vec::new();
    for path in event_nodes() {
        if is_own_virtual_node(&path) {
            continue;
        }
        let dev = match Device::open(&path) {
            Ok(d) => d,
            Err(e) => {
                debug!("skip {}: {e}", path.display());
                continue;
            }
        };
        let id = dev.input_id();
        if dev.name() == Some(VIRTUAL_DEVICE_NAME)
            || (id.vendor() == STEAM_VIRTUAL_VENDOR && id.product() == STEAM_VIRTUAL_PRODUCT)
        {
            continue;
        }
        if is_gamepad(&dev) {
            let info = info_for(&dev, &path);
            if is_virtual_node(&path) {
                virtual_pads.push(info);
            } else {
                physical.push(info);
            }
        }
    }
    // Other remappers' virtual pads stay selectable, but never win auto-select over hardware.
    physical.extend(virtual_pads);
    physical
}

/// Open a discovered device by id. If the event node changed (replug), fall
/// back to the first gamepad with the same VID:PID.
pub fn open_device(id: &str) -> Result<Box<dyn PhysicalInputBackend>, DriverError> {
    let devices = discover_devices();
    let found = devices.iter().find(|d| d.id == id).or_else(|| {
        let prefix: String = id.splitn(3, ':').take(2).collect::<Vec<_>>().join(":");
        devices.iter().find(|d| d.id.starts_with(&format!("{prefix}:")))
    });
    let Some(info) = found else {
        // Distinguish "no permission" from "not plugged in".
        if !evdev_readable() {
            return Err(DriverError::PermissionDenied(format!(
                "cannot read {INPUT_DIR}/event* to open {id}; run `{SETUP_COMMAND}`"
            )));
        }
        return Err(DriverError::DeviceNotFound(id.to_string()));
    };
    let dev = LinuxPhysicalDevice::open(Path::new(&info.path))?;
    Ok(Box::new(dev))
}

#[derive(Debug, Clone, Copy)]
struct AxisRange {
    min: i32,
    max: i32,
}

impl AxisRange {
    fn stick(&self, v: i32) -> f64 {
        normalize_axis(v, self.min, self.max)
    }
    fn trigger(&self, v: i32) -> f64 {
        normalize_trigger(v, self.min, self.max)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisRole {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
    HatX,
    HatY,
}

/// A captured physical evdev gamepad.
pub struct LinuxPhysicalDevice {
    dev: Device,
    info: DeviceInfo,
    /// `(code, role, range)` table built from the device's absinfo.
    axes: Vec<(u16, AxisRole, AxisRange)>,
    layout: FaceLayout,
    /// Reused event buffer (no allocation on the hot path).
    events: Vec<InputEvent>,
    initial_seeded: bool,
    grabbed: bool,
}

impl LinuxPhysicalDevice {
    pub fn open(path: &Path) -> Result<Self, DriverError> {
        let dev = Device::open(path).map_err(|e| DriverError::from_io(&path.display().to_string(), e))?;
        dev.set_nonblocking(true)?;
        let info = info_for(&dev, path);
        let driver = driver_name(path);
        let layout = face_layout_for(driver.as_deref(), info.vendor_id);
        let abs = dev.supported_absolute_axes().map(|a| a.iter().collect::<Vec<_>>()).unwrap_or_default();
        let has = |c: AbsoluteAxisCode| abs.contains(&c);
        let state = dev.get_abs_state().ok();
        let range = |c: AbsoluteAxisCode| {
            state
                .as_ref()
                .and_then(|s| s.get(c.0 as usize))
                .map(|i| AxisRange { min: i.minimum, max: i.maximum })
                .unwrap_or(AxisRange { min: -32768, max: 32767 })
        };

        use AbsoluteAxisCode as A;
        let mut map: Vec<(AbsoluteAxisCode, AxisRole)> = vec![(A::ABS_X, AxisRole::LeftX), (A::ABS_Y, AxisRole::LeftY)];
        if has(A::ABS_RX) && has(A::ABS_RY) {
            // Xbox / DualSense / most modern pads: right stick RX/RY, triggers Z/RZ or BRAKE/GAS.
            map.push((A::ABS_RX, AxisRole::RightX));
            map.push((A::ABS_RY, AxisRole::RightY));
            if has(A::ABS_Z) {
                map.push((A::ABS_Z, AxisRole::LeftTrigger));
            }
            if has(A::ABS_RZ) {
                map.push((A::ABS_RZ, AxisRole::RightTrigger));
            }
        } else if has(A::ABS_Z) && has(A::ABS_RZ) {
            // Some generic HID pads: right stick on Z/RZ.
            map.push((A::ABS_Z, AxisRole::RightX));
            map.push((A::ABS_RZ, AxisRole::RightY));
        }
        if has(A::ABS_BRAKE) {
            map.push((A::ABS_BRAKE, AxisRole::LeftTrigger));
        }
        if has(A::ABS_GAS) {
            map.push((A::ABS_GAS, AxisRole::RightTrigger));
        }
        map.push((A::ABS_HAT0X, AxisRole::HatX));
        map.push((A::ABS_HAT0Y, AxisRole::HatY));

        let axes = map
            .into_iter()
            .filter(|(c, _)| has(*c))
            .map(|(c, r)| (c.0, r, range(c)))
            .collect();
        info!(
            "opened physical device {} ({}, driver {}, {:?} face buttons)",
            info.name,
            info.path,
            driver.as_deref().unwrap_or("?"),
            layout
        );
        Ok(Self { dev, info, axes, layout, events: Vec::with_capacity(64), initial_seeded: false, grabbed: false })
    }

    fn apply_abs(&self, code: u16, value: i32, s: &mut RawGamepadState) {
        let Some(&(_, role, r)) = self.axes.iter().find(|(c, _, _)| *c == code) else {
            return;
        };
        match role {
            AxisRole::LeftX => s.left_x = r.stick(value),
            // evdev Y is down-positive → invert into math space.
            AxisRole::LeftY => s.left_y = -r.stick(value),
            AxisRole::RightX => s.right_x = r.stick(value),
            AxisRole::RightY => s.right_y = -r.stick(value),
            AxisRole::LeftTrigger => s.left_trigger = r.trigger(value),
            AxisRole::RightTrigger => s.right_trigger = r.trigger(value),
            AxisRole::HatX => {
                s.buttons.dpad_left = value < 0;
                s.buttons.dpad_right = value > 0;
            }
            AxisRole::HatY => {
                s.buttons.dpad_up = value < 0;
                s.buttons.dpad_down = value > 0;
            }
        }
    }
}

/// Map an evdev key into positional [`GamepadButtons`] (`north` = top button).
fn apply_key(code: KeyCode, pressed: bool, layout: FaceLayout, b: &mut GamepadButtons) {
    match code {
        KeyCode::BTN_SOUTH => b.south = pressed,
        KeyCode::BTN_EAST => b.east = pressed,
        // 0x133: top button on positional drivers, the left "X" button on xpad.
        KeyCode::BTN_NORTH => match layout {
            FaceLayout::Positional => b.north = pressed,
            FaceLayout::Xbox => b.west = pressed,
        },
        // 0x134: left button on positional drivers, the top "Y" button on xpad.
        KeyCode::BTN_WEST => match layout {
            FaceLayout::Positional => b.west = pressed,
            FaceLayout::Xbox => b.north = pressed,
        },
        KeyCode::BTN_TL => b.lb = pressed,
        KeyCode::BTN_TR => b.rb = pressed,
        KeyCode::BTN_SELECT => b.select = pressed,
        KeyCode::BTN_START => b.start = pressed,
        KeyCode::BTN_MODE => b.mode = pressed,
        KeyCode::BTN_THUMBL => b.l3 = pressed,
        KeyCode::BTN_THUMBR => b.r3 = pressed,
        KeyCode::BTN_DPAD_UP => b.dpad_up = pressed,
        KeyCode::BTN_DPAD_DOWN => b.dpad_down = pressed,
        KeyCode::BTN_DPAD_LEFT => b.dpad_left = pressed,
        KeyCode::BTN_DPAD_RIGHT => b.dpad_right = pressed,
        _ => {}
    }
}

impl PhysicalInputBackend for LinuxPhysicalDevice {
    fn info(&self) -> DeviceInfo {
        DeviceInfo { grabbed: self.grabbed, ..self.info.clone() }
    }

    fn poll(&mut self, state: &mut RawGamepadState) -> Result<PollResult, DriverError> {
        let mut result = PollResult::default();
        if !self.initial_seeded {
            self.initial_seeded = true;
            if let Ok(abs_state) = self.dev.get_abs_state() {
                for &(code, _, _) in &self.axes {
                    if let Some(info) = abs_state.get(code as usize) {
                        self.apply_abs(code, info.value, state);
                        result.changed = true;
                    }
                }
            }
        }
        self.events.clear();
        match self.dev.fetch_events() {
            Ok(it) => self.events.extend(it),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(result),
            Err(e) if e.raw_os_error() == Some(libc::ENODEV) => {
                return Err(DriverError::Disconnected(self.info.name.clone()))
            }
            Err(e) => return Err(DriverError::Io(e)),
        }
        for i in 0..self.events.len() {
            let ev = self.events[i];
            match ev.destructure() {
                EventSummary::AbsoluteAxis(_, code, value) => {
                    self.apply_abs(code.0, value, state);
                    result.changed = true;
                }
                EventSummary::Key(_, code, value) => {
                    apply_key(code, value != 0, self.layout, &mut state.buttons);
                    result.changed = true;
                }
                EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => result.reports += 1,
                _ => {}
            }
            result.last_event = Some(ev.timestamp());
        }
        Ok(result)
    }

    fn wait(&mut self, timeout: Duration) -> bool {
        let mut pfd = libc::pollfd { fd: self.dev.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = timeout.as_millis().clamp(0, i32::MAX as u128) as libc::c_int;
        // SAFETY: `pfd` is a valid pollfd for the duration of the call.
        let r = unsafe { libc::poll(&mut pfd, 1, ms) };
        r > 0
    }

    fn set_grab(&mut self, grab: bool) -> Result<(), DriverError> {
        if grab == self.grabbed {
            return Ok(());
        }
        let r = if grab { self.dev.grab() } else { self.dev.ungrab() };
        r.map_err(|e| DriverError::from_io(if grab { "EVIOCGRAB" } else { "EVIOCGRAB release" }, e))?;
        self.grabbed = grab;
        info!("{} {}", if grab { "grabbed" } else { "released" }, self.info.name);
        Ok(())
    }

    fn is_grabbed(&self) -> bool {
        self.grabbed
    }
}

impl Drop for LinuxPhysicalDevice {
    fn drop(&mut self) {
        if self.grabbed {
            if let Err(e) = self.dev.ungrab() {
                warn!("failed to release grab on {}: {e}", self.info.name);
            } else {
                info!("released grab on {}", self.info.name);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// uinput virtual Xbox 360 controller
// ---------------------------------------------------------------------------

/// Virtual "Controlled Virtual Gamepad" uinput device (Xbox 360 layout).
pub struct LinuxVirtualGamepad {
    dev: VirtualDevice,
    last: Option<[i32; 8]>,
    last_buttons: Option<GamepadButtons>,
    /// Reused output buffer (no allocation per frame).
    events: Vec<InputEvent>,
}

const OUT_KEYS: [KeyCode; 11] = [
    KeyCode::BTN_SOUTH,
    KeyCode::BTN_EAST,
    KeyCode::BTN_NORTH,
    KeyCode::BTN_WEST,
    KeyCode::BTN_TL,
    KeyCode::BTN_TR,
    KeyCode::BTN_SELECT,
    KeyCode::BTN_START,
    KeyCode::BTN_MODE,
    KeyCode::BTN_THUMBL,
    KeyCode::BTN_THUMBR,
];

const OUT_AXES: [AbsoluteAxisCode; 8] = [
    AbsoluteAxisCode::ABS_X,
    AbsoluteAxisCode::ABS_Y,
    AbsoluteAxisCode::ABS_RX,
    AbsoluteAxisCode::ABS_RY,
    AbsoluteAxisCode::ABS_Z,
    AbsoluteAxisCode::ABS_RZ,
    AbsoluteAxisCode::ABS_HAT0X,
    AbsoluteAxisCode::ABS_HAT0Y,
];

/// Positional buttons → the Xbox 360 (xpad) codes our `045e:028e` pad must use.
/// SDL / Proton map this VID:PID with `x:b2,y:b3`, i.e. X = 0x133 (`BTN_X`, which
/// evdev names `BTN_NORTH`) and Y = 0x134 (`BTN_Y` = `BTN_WEST`). Emitting the
/// positional codes instead swaps X/Y (Square/Triangle) in every game.
fn button_state(b: &GamepadButtons, k: KeyCode) -> bool {
    match k {
        KeyCode::BTN_SOUTH => b.south,
        KeyCode::BTN_EAST => b.east,
        KeyCode::BTN_NORTH => b.west,
        KeyCode::BTN_WEST => b.north,
        KeyCode::BTN_TL => b.lb,
        KeyCode::BTN_TR => b.rb,
        KeyCode::BTN_SELECT => b.select,
        KeyCode::BTN_START => b.start,
        KeyCode::BTN_MODE => b.mode,
        KeyCode::BTN_THUMBL => b.l3,
        KeyCode::BTN_THUMBR => b.r3,
        _ => false,
    }
}

/// Map processed state to the 8 uinput axis values, in [`OUT_AXES`] order.
/// Y axes are inverted back to evdev's down-positive convention here.
pub fn uinput_axis_values(s: &ProcessedGamepadState) -> [i32; 8] {
    let (hx, hy) = s.buttons.dpad_hat();
    [
        axis_to_i16(s.left.output.x) as i32,
        axis_to_i16(-s.left.output.y) as i32,
        axis_to_i16(s.right.output.x) as i32,
        axis_to_i16(-s.right.output.y) as i32,
        trigger_to_range(s.left_trigger, TRIGGER_MAX),
        trigger_to_range(s.right_trigger, TRIGGER_MAX),
        hx,
        -hy,
    ]
}

impl LinuxVirtualGamepad {
    pub fn create() -> Result<Self, DriverError> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for k in OUT_KEYS {
            keys.insert(k);
        }
        let stick = AbsInfo::new(0, -32768, 32767, 0, 0, 0);
        let trigger = AbsInfo::new(0, 0, TRIGGER_MAX, 0, 0, 0);
        let hat = AbsInfo::new(0, -1, 1, 0, 0, 0);
        let mut builder = VirtualDevice::builder()
            .map_err(|e| DriverError::from_io(UINPUT_PATH, e))?
            .name(VIRTUAL_DEVICE_NAME)
            .input_id(InputId::new(BusType::BUS_USB, XBOX360_VENDOR, XBOX360_PRODUCT, XBOX360_VERSION))
            .with_keys(&keys)?;
        for code in OUT_AXES {
            let info = match code {
                AbsoluteAxisCode::ABS_Z | AbsoluteAxisCode::ABS_RZ => trigger,
                AbsoluteAxisCode::ABS_HAT0X | AbsoluteAxisCode::ABS_HAT0Y => hat,
                _ => stick,
            };
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(code, info))?;
        }
        let dev = builder.build().map_err(|e| DriverError::from_io(UINPUT_PATH, e))?;
        info!("created uinput device \"{VIRTUAL_DEVICE_NAME}\"");
        Ok(Self {
            dev,
            last: None,
            last_buttons: None,
            events: Vec::with_capacity(OUT_AXES.len() + OUT_KEYS.len() + 1),
        })
    }

    /// The `/dev/input/eventN` nodes of the virtual device (for diagnostics/tests).
    pub fn dev_nodes(&mut self) -> Vec<PathBuf> {
        self.dev.enumerate_dev_nodes_blocking().map(|it| it.filter_map(|p| p.ok()).collect()).unwrap_or_default()
    }

    /// The sysfs path of the virtual device.
    pub fn syspath(&mut self) -> Option<PathBuf> {
        self.dev.get_syspath().ok()
    }
}

fn write_frame(fd: std::os::fd::RawFd, events: &[InputEvent]) -> std::io::Result<()> {
    let bytes = std::mem::size_of_val(events);
    loop {
        // SAFETY: evdev InputEvent is transparent over Linux input_event.
        // The initialized slice remains live for the entire synchronous write.
        let n = unsafe { libc::write(fd, events.as_ptr().cast(), bytes) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if n as usize != bytes {
            return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "incomplete uinput frame"));
        }
        return Ok(());
    }
}

impl VirtualGamepadBackend for LinuxVirtualGamepad {
    fn name(&self) -> &str {
        VIRTUAL_DEVICE_NAME
    }

    fn emit(&mut self, s: &ProcessedGamepadState) -> Result<(), DriverError> {
        let values = uinput_axis_values(s);
        self.events.clear();
        for (i, code) in OUT_AXES.iter().enumerate() {
            if self.last.is_none_or(|l| l[i] != values[i]) {
                self.events.push(InputEvent::new(EventType::ABSOLUTE.0, code.0, values[i]));
            }
        }
        for k in OUT_KEYS {
            let now = button_state(&s.buttons, k);
            if self.last_buttons.is_none_or(|b| button_state(&b, k) != now) {
                self.events.push(InputEvent::new(EventType::KEY.0, k.0, now as i32));
            }
        }
        if self.events.is_empty() {
            return Ok(());
        }
        // Include SYN_REPORT in the same write so the game can consume the
        // frame without waiting for a second syscall.
        self.events.push(InputEvent::new(EventType::SYNCHRONIZATION.0, SynchronizationCode::SYN_REPORT.0, 0));
        write_frame(self.dev.as_raw_fd(), &self.events)?;
        self.last = Some(values);
        self.last_buttons = Some(s.buttons);
        Ok(())
    }
}

impl Drop for LinuxVirtualGamepad {
    fn drop(&mut self) {
        // Centre everything before the device disappears so games don't see a stuck input.
        let neutral = ProcessedGamepadState::default();
        let _ = self.emit(&neutral);
        info!("destroyed uinput device \"{VIRTUAL_DEVICE_NAME}\"");
    }
}

pub fn create_virtual_gamepad() -> Result<Box<dyn VirtualGamepadBackend>, DriverError> {
    Ok(Box::new(LinuxVirtualGamepad::create()?))
}

// ---------------------------------------------------------------------------
// Engine thread scheduling
// ---------------------------------------------------------------------------

/// Real-time priority requested for the engine thread. Deliberately below
/// PipeWire's audio threads (rtkit's default ceiling is 20).
const RT_PRIORITY: i32 = 10;
/// Soft `RLIMIT_RTTIME`: a real-time thread that runs this long without
/// blocking gets `SIGXCPU`, which demotes it (see [`on_sigxcpu`]). rtkit
/// requires the hard limit to be at most its `RTTimeUSecMax` (200 ms).
const RTTIME_SOFT_US: u64 = 100_000;
const RTTIME_HARD_US: u64 = 200_000;

static ENGINE_TID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Watchdog: never let a spinning real-time engine thread starve the system.
extern "C" fn on_sigxcpu(_: libc::c_int) {
    let tid = ENGINE_TID.load(std::sync::atomic::Ordering::Relaxed);
    if tid > 0 {
        let param = libc::sched_param { sched_priority: 0 };
        // SAFETY: async-signal-safe raw syscall on a plain integer tid.
        unsafe { libc::sched_setscheduler(tid, libc::SCHED_OTHER, &param) };
    }
}

fn current_policy() -> i32 {
    // SAFETY: querying the calling thread's own policy.
    unsafe { libc::sched_getscheduler(0) & !libc::SCHED_RESET_ON_FORK }
}

/// Ask rtkit (the same service PipeWire uses) via `busctl`, so no D-Bus crate
/// is needed. Returns `true` if the call succeeded.
fn rtkit_call(method: &str, signature: &str, args: &[String]) -> bool {
    std::process::Command::new("busctl")
        .args(["--system", "--timeout=2", "call", "org.freedesktop.RealtimeKit1", "/org/freedesktop/RealtimeKit1"])
        .args(["org.freedesktop.RealtimeKit1", method, signature])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Lower the calling (engine) thread's wake-up latency. Must be called from
/// the engine thread. Best effort; returns a human-readable description.
///
/// * timer slack 1 ns, so the 1 ms poll timeout is not rounded up by 50 µs;
/// * `SCHED_FIFO` directly if `RLIMIT_RTPRIO` allows, else `SCHED_RR` via
///   rtkit, else nice −10 via rtkit. Disable with `CONTROLLED_REALTIME=0`.
pub fn tune_engine_thread() -> String {
    // SAFETY: prctl on the calling thread with plain integer arguments.
    unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, 1 as libc::c_ulong, 0, 0, 0) };
    if matches!(std::env::var("CONTROLLED_REALTIME").ok().as_deref(), Some("0" | "false" | "off")) {
        return "SCHED_OTHER (realtime disabled by CONTROLLED_REALTIME=0)".into();
    }
    // SAFETY: gettid/getpid have no preconditions.
    let (tid, pid) = unsafe { (libc::gettid(), libc::getpid()) };
    ENGINE_TID.store(tid, std::sync::atomic::Ordering::Relaxed);

    // SAFETY: installing a handler that only performs an async-signal-safe syscall.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_sigxcpu as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGXCPU, &sa, std::ptr::null_mut());
    }
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: valid out-pointer.
    if unsafe { libc::getrlimit(libc::RLIMIT_RTTIME, &mut lim) } == 0 {
        let max = lim.rlim_max.min(RTTIME_HARD_US as libc::rlim_t);
        let new = libc::rlimit { rlim_cur: (RTTIME_SOFT_US as libc::rlim_t).min(max), rlim_max: max };
        // SAFETY: lowering our own limit is always permitted.
        unsafe { libc::setrlimit(libc::RLIMIT_RTTIME, &new) };
    }

    let param = libc::sched_param { sched_priority: RT_PRIORITY };
    // SAFETY: changing the calling thread's own policy.
    if unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &param) } == 0 {
        return format!("SCHED_FIFO {RT_PRIORITY}");
    }
    let (pid_s, tid_s) = (pid.to_string(), tid.to_string());
    if rtkit_call("MakeThreadRealtimeWithPID", "ttu", &[pid_s.clone(), tid_s.clone(), RT_PRIORITY.to_string()])
        && matches!(current_policy(), libc::SCHED_RR | libc::SCHED_FIFO)
    {
        return format!("SCHED_RR {RT_PRIORITY} (rtkit)");
    }
    if rtkit_call("MakeThreadHighPriorityWithPID", "tti", &[pid_s, tid_s, "-10".into()]) {
        return "SCHED_OTHER nice -10 (rtkit)".into();
    }
    "SCHED_OTHER (no realtime permission; install rtkit or raise RLIMIT_RTPRIO)".into()
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

fn uinput_writable() -> bool {
    fs::OpenOptions::new().write(true).open(UINPUT_PATH).is_ok()
}

/// Whether an event node belongs to our own virtual device (via sysfs, no open needed).
fn is_own_virtual_node(node: &Path) -> bool {
    node.file_name()
        .and_then(|n| fs::read_to_string(Path::new("/sys/class/input").join(n).join("device/name")).ok())
        .is_some_and(|name| name.trim() == VIRTUAL_DEVICE_NAME)
}

/// Whether connected physical controllers can be read. Only udev joystick
/// nodes are considered (keyboards etc. are root-only by design), and virtual
/// pads (ours, Steam's) are excluded since seat ACLs would mask missing
/// permissions. With no controller plugged in there is nothing to deny, so
/// this reports `true`.
pub fn evdev_readable() -> bool {
    readable_physical_nodes(&event_nodes())
}

fn physical_joystick_nodes(nodes: &[PathBuf]) -> Vec<&PathBuf> {
    nodes.iter().filter(|p| is_joystick_node(p) && !is_virtual_node(p)).collect()
}

fn readable_physical_nodes(nodes: &[PathBuf]) -> bool {
    let pads = physical_joystick_nodes(nodes);
    pads.is_empty() || pads.iter().any(|p| fs::File::open(p).is_ok())
}

/// Static environment / permission health check.
pub fn check_driver_status() -> DriverStatus {
    let mut s = DriverStatus { uinput_available: Path::new(UINPUT_PATH).exists(), ..DriverStatus::default() };
    s.uinput_writable = s.uinput_available && uinput_writable();
    let nodes = event_nodes();
    s.evdev_readable = readable_physical_nodes(&nodes);

    if !s.uinput_available {
        s.warnings.push(format!(
            "{UINPUT_PATH} does not exist: the uinput kernel module is not loaded. Run `sudo modprobe uinput` or `{SETUP_COMMAND}`."
        ));
    } else if !s.uinput_writable {
        s.warnings.push(format!(
            "No write access to {UINPUT_PATH}: the virtual gamepad cannot be created. Run `{SETUP_COMMAND}` and re-plug / re-login."
        ));
    }
    if nodes.is_empty() {
        s.warnings.push(format!("No {INPUT_DIR}/event* nodes found."));
    } else if !s.evdev_readable {
        s.warnings.push(format!(
            "A controller is plugged in but its {INPUT_DIR}/event* node is not readable, so it cannot be captured (the simulator still works). Run `{SETUP_COMMAND}` or add your user to the 'input' group."
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use controlled_math::{StickOutput, Vec2};

    #[test]
    fn uinput_y_axis_is_inverted_back_to_down_positive() {
        let s = ProcessedGamepadState {
            left: StickOutput { output: Vec2::new(0.0, 1.0), ..Default::default() },
            right: StickOutput { output: Vec2::new(-1.0, -1.0), ..Default::default() },
            left_trigger: 1.0,
            buttons: GamepadButtons { dpad_up: true, dpad_right: true, ..Default::default() },
            ..Default::default()
        };
        let v = uinput_axis_values(&s);
        assert_eq!(v[0], 0);
        assert_eq!(v[1], -32768, "stick up must be -32768 on ABS_Y");
        assert_eq!(v[2], -32768);
        assert_eq!(v[3], 32767, "stick down must be +32767 on ABS_RY");
        assert_eq!(v[4], 255);
        assert_eq!(v[5], 0);
        assert_eq!(v[6], 1);
        assert_eq!(v[7], -1, "dpad up is HAT0Y = -1");
    }

    #[test]
    fn device_id_format() {
        assert_eq!(device_id(0x054c, 0x0ce6, Path::new("/dev/input/event23")), "054c:0ce6:event23");
    }

    #[test]
    fn key_mapping() {
        let mut b = GamepadButtons::default();
        apply_key(KeyCode::BTN_THUMBL, true, FaceLayout::Positional, &mut b);
        apply_key(KeyCode::BTN_DPAD_LEFT, true, FaceLayout::Positional, &mut b);
        apply_key(KeyCode::KEY_A, true, FaceLayout::Positional, &mut b);
        assert!(b.l3 && b.dpad_left);
        apply_key(KeyCode::BTN_THUMBL, false, FaceLayout::Positional, &mut b);
        assert!(!b.l3);
    }

    #[test]
    fn face_layouts() {
        assert_eq!(face_layout_for(Some("playstation"), 0x054c), FaceLayout::Positional);
        assert_eq!(face_layout_for(Some("nintendo"), 0x057e), FaceLayout::Positional);
        assert_eq!(face_layout_for(Some("xpad"), 0x2dc8), FaceLayout::Xbox);
        assert_eq!(face_layout_for(None, 0x045e), FaceLayout::Xbox);
        assert_eq!(face_layout_for(Some("hid-generic"), 0x045e), FaceLayout::Xbox);
    }

    /// DualSense (hid-playstation, positional): Square = BTN_WEST, Triangle = BTN_NORTH.
    /// Xbox (xpad): X = BTN_X (0x133 = BTN_NORTH), Y = BTN_Y (0x134 = BTN_WEST).
    #[test]
    fn face_buttons_round_trip_to_xbox_codes() {
        let pressed = |layout, code| {
            let mut b = GamepadButtons::default();
            apply_key(code, true, layout, &mut b);
            OUT_KEYS.iter().copied().filter(|&k| button_state(&b, k)).collect::<Vec<_>>()
        };
        // Square / Triangle on a DualSense → Xbox X (0x133) / Y (0x134).
        assert_eq!(pressed(FaceLayout::Positional, KeyCode::BTN_WEST), vec![KeyCode(0x133)]);
        assert_eq!(pressed(FaceLayout::Positional, KeyCode::BTN_NORTH), vec![KeyCode(0x134)]);
        // A physical Xbox pad passes straight through.
        assert_eq!(pressed(FaceLayout::Xbox, KeyCode(0x133)), vec![KeyCode(0x133)]);
        assert_eq!(pressed(FaceLayout::Xbox, KeyCode(0x134)), vec![KeyCode(0x134)]);
        assert_eq!(pressed(FaceLayout::Positional, KeyCode::BTN_SOUTH), vec![KeyCode::BTN_SOUTH]);
    }

    #[test]
    fn engine_thread_tuning_is_best_effort() {
        // Runs on a throwaway thread so the test runner's threads keep their policy.
        let desc = std::thread::spawn(tune_engine_thread).join().unwrap();
        eprintln!("engine thread scheduling: {desc}");
        assert!(desc.starts_with("SCHED_"), "{desc}");
    }

    #[test]
    fn diagnostics_run() {
        let s = check_driver_status();
        assert_eq!(s.platform, "linux");
        assert_eq!(s.setup_command, SETUP_COMMAND);
        // Consistency: writable implies available.
        assert!(!s.uinput_writable || s.uinput_available);
    }

    #[test]
    fn discovery_never_returns_virtual_device() {
        for d in discover_devices() {
            assert_ne!(d.name, VIRTUAL_DEVICE_NAME);
            assert!(!d.is_simulator);
        }
    }

    /// Creates a real uinput device. Opt-in: `CONTROLLED_TEST_UINPUT=1`.
    #[test]
    fn real_uinput_device_roundtrip() {
        if std::env::var("CONTROLLED_TEST_UINPUT").ok().as_deref() != Some("1") || !uinput_writable() {
            eprintln!("skipping (set CONTROLLED_TEST_UINPUT=1 with writable /dev/uinput)");
            return;
        }
        let mut pad = LinuxVirtualGamepad::create().expect("create uinput device");
        let sys = pad.syspath().expect("syspath");
        let name = fs::read_to_string(sys.join("name")).unwrap();
        assert_eq!(name.trim(), VIRTUAL_DEVICE_NAME);
        let node = pad.dev_nodes().pop().expect("virtual event node");
        // udev applies user access asynchronously after node creation.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut reader = loop {
            match Device::open(&node) {
                Ok(dev) => break dev,
                Err(_) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => panic!("opening {node:?}: {e}"),
            }
        };
        reader.set_nonblocking(true).unwrap();
        let s = ProcessedGamepadState {
            left: StickOutput { output: Vec2::new(0.5, 0.5), ..Default::default() },
            ..Default::default()
        };
        pad.emit(&s).unwrap();
        let frame: Vec<_> = reader.fetch_events().unwrap().collect();
        assert!(frame.iter().any(|e| matches!(
            e.destructure(),
            EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_X, 16384)
        )));
        assert!(matches!(
            frame.last().unwrap().destructure(),
            EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _)
        ));
    }
}
