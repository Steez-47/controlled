//! Linux `/dev/hidraw*` discovery and kernel deadzone stripping.
//!
//! * [`enumerate_hidraw_devices`] / [`enumerate_hidraw_controllers`] walk
//!   `/sys/class/hidraw/hidraw*/device/uevent` (`HID_ID`, `HID_NAME`,
//!   `HID_UNIQ`, `HID_PHYS`, `DRIVER`) — world-readable, so no root is needed
//!   just to enumerate — and report whether the `/dev/hidrawN` node is
//!   readable/writable by the current user, plus the sibling `evdev` nodes.
//! * [`strip_kernel_deadzone`] issues `EVIOCGABS`/`EVIOCSABS` on an evdev fd to
//!   zero the kernel's `flat` (deadzone) and `fuzz` (jitter filter) on the
//!   stick axes, so `hid-playstation`, `xpad`, `hid-nintendo`, … never inject a
//!   hidden deadzone in front of Controlled's math engine.
//!
//! On non-Linux targets every function compiles to a clean stub that returns an
//! empty list or [`std::io::ErrorKind::Unsupported`].

use crate::devices::ControllerModel;
use crate::report::Transport;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// `ABS_X` evdev axis code.
pub const ABS_X: u16 = 0x00;
/// `ABS_Y` evdev axis code.
pub const ABS_Y: u16 = 0x01;
/// `ABS_Z` evdev axis code (left trigger on most gamepad drivers).
pub const ABS_Z: u16 = 0x02;
/// `ABS_RX` evdev axis code.
pub const ABS_RX: u16 = 0x03;
/// `ABS_RY` evdev axis code.
pub const ABS_RY: u16 = 0x04;
/// `ABS_RZ` evdev axis code (right trigger on most gamepad drivers).
pub const ABS_RZ: u16 = 0x05;
/// Stick axes stripped by [`strip_kernel_deadzone`].
pub const STICK_AXES: [u16; 4] = [ABS_X, ABS_Y, ABS_RX, ABS_RY];
/// Trigger axes (pass to `strip_kernel_deadzone_axes` to also strip these).
pub const TRIGGER_AXES: [u16; 2] = [ABS_Z, ABS_RZ];

/// Human-readable name for an evdev ABS axis code.
pub fn abs_axis_name(axis: u16) -> &'static str {
    match axis {
        ABS_X => "ABS_X",
        ABS_Y => "ABS_Y",
        ABS_Z => "ABS_Z",
        ABS_RX => "ABS_RX",
        ABS_RY => "ABS_RY",
        ABS_RZ => "ABS_RZ",
        _ => "ABS_?",
    }
}

/// HID bus type from the `HID_ID` uevent field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HidBus {
    /// `BUS_USB` (0x03).
    Usb,
    /// `BUS_BLUETOOTH` (0x05).
    Bluetooth,
    /// `BUS_VIRTUAL` (0x06), e.g. uhid.
    Virtual,
    /// `BUS_I2C` (0x18).
    I2c,
    /// Anything else.
    Other(u16),
}

impl HidBus {
    /// Maps a numeric Linux bus type.
    pub fn from_code(code: u16) -> Self {
        match code {
            0x03 => Self::Usb,
            0x05 => Self::Bluetooth,
            0x06 => Self::Virtual,
            0x18 => Self::I2c,
            c => Self::Other(c),
        }
    }

    /// Transport used for report parsing / output report selection.
    pub fn transport(self) -> Transport {
        match self {
            Self::Bluetooth => Transport::Bluetooth,
            _ => Transport::Usb,
        }
    }
}

/// An `evdev` input node created by the kernel driver for the same HID device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputNode {
    /// Kernel input device name (`/sys/.../inputN/name`).
    pub name: String,
    /// `/dev/input/eventN`.
    pub devnode: PathBuf,
}

impl InputNode {
    /// True for auxiliary nodes (motion sensors, touchpad) that are not the
    /// main gamepad node.
    pub fn is_auxiliary(&self) -> bool {
        let n = self.name.to_ascii_lowercase();
        n.contains("motion sensors") || n.contains("touchpad") || n.contains("imu")
    }
}

/// A `/dev/hidraw*` device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidrawDevice {
    /// Kernel name, e.g. `hidraw3`.
    pub id: String,
    /// `/dev/hidrawN`.
    pub devnode: PathBuf,
    /// `/sys/class/hidraw/hidrawN`.
    pub sysfs_path: PathBuf,
    /// Bus type.
    pub bus: HidBus,
    /// USB vendor id.
    pub vendor_id: u16,
    /// USB product id.
    pub product_id: u16,
    /// `HID_NAME`.
    pub name: String,
    /// `HID_UNIQ` (MAC address for Bluetooth / serial), may be empty.
    pub uniq: String,
    /// `HID_PHYS`, may be empty.
    pub phys: String,
    /// Bound kernel driver (`DRIVER`), if any.
    pub driver: Option<String>,
    /// Classified model.
    pub model: ControllerModel,
    /// Current user can open the node for reading.
    pub readable: bool,
    /// Current user can open the node for writing (needed for LEDs/rumble).
    pub writable: bool,
    /// Sibling evdev nodes (deadzone stripping targets).
    pub input_nodes: Vec<InputNode>,
}

impl HidrawDevice {
    /// Transport implied by the bus.
    pub fn transport(&self) -> Transport {
        self.bus.transport()
    }

    /// Heuristic: known controller model, or a generic HID whose name looks
    /// like a gamepad.
    pub fn is_controller(&self) -> bool {
        if self.model != ControllerModel::GenericHid {
            return true;
        }
        let n = self.name.to_ascii_lowercase();
        ["controller", "gamepad", "joystick", "joypad"].iter().any(|k| n.contains(k))
    }

    /// Stable identifier suitable for the daemon's device list.
    pub fn stable_id(&self) -> String {
        let tail = if self.uniq.is_empty() { &self.id } else { &self.uniq };
        format!("hid-{:04x}:{:04x}-{}", self.vendor_id, self.product_id, tail)
    }
}

/// Parsed fields of a HID device `uevent` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HidUevent {
    /// Bus code.
    pub bus: u16,
    /// Vendor id.
    pub vendor_id: u16,
    /// Product id.
    pub product_id: u16,
    /// `HID_NAME`.
    pub name: String,
    /// `HID_UNIQ`.
    pub uniq: String,
    /// `HID_PHYS`.
    pub phys: String,
    /// `DRIVER`.
    pub driver: Option<String>,
}

/// Parses a HID `uevent` (`KEY=value` lines). Requires a valid
/// `HID_ID=bbbb:vvvvvvvv:pppppppp`.
pub fn parse_hid_uevent(text: &str) -> Option<HidUevent> {
    let mut ev = HidUevent::default();
    let mut have_id = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "HID_ID" => {
                let mut parts = v.trim().split(':');
                let bus = u32::from_str_radix(parts.next()?, 16).ok()?;
                let vid = u32::from_str_radix(parts.next()?, 16).ok()?;
                let pid = u32::from_str_radix(parts.next()?, 16).ok()?;
                ev.bus = bus as u16;
                ev.vendor_id = vid as u16;
                ev.product_id = pid as u16;
                have_id = true;
            }
            "HID_NAME" => ev.name = v.trim().to_string(),
            "HID_UNIQ" => ev.uniq = v.trim().to_string(),
            "HID_PHYS" => ev.phys = v.trim().to_string(),
            "DRIVER" => ev.driver = Some(v.trim().to_string()).filter(|s| !s.is_empty()),
            _ => {}
        }
    }
    have_id.then_some(ev)
}

/// Kernel `struct input_absinfo`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AbsInfo {
    /// Current value.
    pub value: i32,
    /// Minimum.
    pub minimum: i32,
    /// Maximum.
    pub maximum: i32,
    /// Jitter filter.
    pub fuzz: i32,
    /// Deadzone.
    pub flat: i32,
    /// Units per mm / radian.
    pub resolution: i32,
}

/// Before/after state of one stripped axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StrippedAxis {
    /// Axis code.
    pub axis: u16,
    /// Axis name (`ABS_X`, …).
    pub name: &'static str,
    /// Kernel parameters before stripping.
    pub before: AbsInfo,
    /// Kernel parameters after stripping.
    pub after: AbsInfo,
    /// Whether an `EVIOCSABS` write was needed.
    pub changed: bool,
}

/// Result of a deadzone strip pass.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct StripReport {
    /// Axes present on the device.
    pub axes: Vec<StrippedAxis>,
    /// Requested axes the device does not have.
    pub missing: Vec<u16>,
}

impl StripReport {
    /// True when every present axis now has `flat == 0 && fuzz == 0`.
    pub fn is_clean(&self) -> bool {
        self.axes.iter().all(|a| a.after.flat == 0 && a.after.fuzz == 0)
    }
}

pub use imp::*;

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::ffi::CString;
    use std::fs;
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    /// Default sysfs class directory.
    pub const SYS_CLASS_HIDRAW: &str = "/sys/class/hidraw";

    // ---- ioctl encoding (asm-generic vs. mips/powerpc/sparc) -----------------
    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "mips32r6",
        target_arch = "mips64r6",
        target_arch = "powerpc",
        target_arch = "powerpc64",
        target_arch = "sparc",
        target_arch = "sparc64"
    ))]
    mod ioc {
        pub const WRITE: u32 = 4;
        pub const READ: u32 = 2;
        pub const SIZEBITS: u32 = 13;
    }
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "mips32r6",
        target_arch = "mips64r6",
        target_arch = "powerpc",
        target_arch = "powerpc64",
        target_arch = "sparc",
        target_arch = "sparc64"
    )))]
    mod ioc {
        pub const WRITE: u32 = 1;
        pub const READ: u32 = 2;
        pub const SIZEBITS: u32 = 14;
    }

    const fn ioc(dir: u32, ty: u8, nr: u32, size: usize) -> u32 {
        (dir << (16 + ioc::SIZEBITS)) | ((size as u32) << 16) | ((ty as u32) << 8) | nr
    }

    /// `EVIOCGABS(axis)` request number.
    pub const fn eviocgabs(axis: u16) -> u32 {
        ioc(ioc::READ, b'E', 0x40 + axis as u32, std::mem::size_of::<AbsInfo>())
    }

    /// `EVIOCSABS(axis)` request number.
    pub const fn eviocsabs(axis: u16) -> u32 {
        ioc(ioc::WRITE, b'E', 0xC0 + axis as u32, std::mem::size_of::<AbsInfo>())
    }

    fn get_abs(fd: RawFd, axis: u16) -> io::Result<AbsInfo> {
        let mut info = AbsInfo::default();
        // SAFETY: EVIOCGABS writes exactly one `struct input_absinfo` (24 bytes,
        // matching our #[repr(C)] AbsInfo) into the provided pointer. An invalid
        // fd only yields an errno.
        let rc = unsafe { libc::ioctl(fd, eviocgabs(axis) as _, &mut info as *mut AbsInfo) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(info)
        }
    }

    fn set_abs(fd: RawFd, axis: u16, info: &AbsInfo) -> io::Result<()> {
        // SAFETY: EVIOCSABS reads exactly one `struct input_absinfo` from the pointer.
        let rc = unsafe { libc::ioctl(fd, eviocsabs(axis) as _, info as *const AbsInfo) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Reads the kernel `input_absinfo` for one axis of an evdev fd.
    pub fn read_abs_info(fd: impl AsFd, axis: u16) -> io::Result<AbsInfo> {
        get_abs(fd.as_fd().as_raw_fd(), axis)
    }

    /// Zeroes kernel `flat` and `fuzz` on `ABS_X/Y/RX/RY` of an evdev fd
    /// (`/dev/input/eventN`).
    ///
    /// Fails with `ENOTTY` if `fd` is not an evdev node. Axes the device lacks
    /// are listed in [`StripReport::missing`].
    pub fn strip_kernel_deadzone(fd: impl AsFd) -> io::Result<StripReport> {
        strip_kernel_deadzone_axes(fd, &STICK_AXES)
    }

    /// [`strip_kernel_deadzone`] for an arbitrary list of ABS axes.
    pub fn strip_kernel_deadzone_axes(fd: impl AsFd, axes: &[u16]) -> io::Result<StripReport> {
        let raw = fd.as_fd().as_raw_fd();
        let mut report = StripReport::default();
        for &axis in axes {
            let before = match get_abs(raw, axis) {
                Ok(i) => i,
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
                    report.missing.push(axis);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let changed = before.flat != 0 || before.fuzz != 0;
            let after = if changed {
                set_abs(raw, axis, &AbsInfo { flat: 0, fuzz: 0, ..before })?;
                get_abs(raw, axis)?
            } else {
                before
            };
            report.axes.push(StrippedAxis { axis, name: abs_axis_name(axis), before, after, changed });
        }
        Ok(report)
    }

    /// Opens an evdev node and strips its stick deadzones.
    pub fn strip_kernel_deadzone_path(path: impl AsRef<Path>) -> io::Result<StripReport> {
        let path = path.as_ref();
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .or_else(|_| fs::File::open(path))?;
        strip_kernel_deadzone(&file)
    }

    /// Strips every primary (non motion-sensor / touchpad) evdev node of a
    /// hidraw device. Returns one result per node.
    pub fn strip_device_kernel_deadzones(dev: &HidrawDevice) -> Vec<(PathBuf, io::Result<StripReport>)> {
        dev.input_nodes
            .iter()
            .filter(|n| !n.is_auxiliary())
            .map(|n| (n.devnode.clone(), strip_kernel_deadzone_path(&n.devnode)))
            .collect()
    }

    fn access_ok(path: &Path, mode: libc::c_int) -> bool {
        let Ok(c) = CString::new(path.as_os_str().as_bytes()) else { return false };
        // SAFETY: `c` is a valid NUL-terminated path for the duration of the call.
        unsafe { libc::access(c.as_ptr(), mode) == 0 }
    }

    fn read_trimmed(p: &Path) -> Option<String> {
        fs::read_to_string(p).ok().map(|s| s.trim().to_string())
    }

    fn input_nodes(hid_device_dir: &Path, dev_dir: &Path) -> Vec<InputNode> {
        let mut nodes = Vec::new();
        let Ok(inputs) = fs::read_dir(hid_device_dir.join("input")) else { return nodes };
        for input in inputs.flatten() {
            let input_path = input.path();
            let name = read_trimmed(&input_path.join("name")).unwrap_or_default();
            let Ok(children) = fs::read_dir(&input_path) else { continue };
            for child in children.flatten() {
                let fname = child.file_name();
                let fname = fname.to_string_lossy();
                if fname.starts_with("event") {
                    nodes.push(InputNode {
                        name: name.clone(),
                        devnode: dev_dir.join("input").join(fname.as_ref()),
                    });
                }
            }
        }
        nodes.sort_by(|a, b| a.devnode.cmp(&b.devnode));
        nodes
    }

    fn hidraw_index(name: &str) -> u32 {
        name.trim_start_matches("hidraw").parse().unwrap_or(u32::MAX)
    }

    /// Enumerates hidraw devices under a custom sysfs class dir and `/dev`
    /// root (used by tests; production code uses [`enumerate_hidraw_devices`]).
    pub fn enumerate_hidraw_devices_in(sys_class_hidraw: &Path, dev_dir: &Path) -> io::Result<Vec<HidrawDevice>> {
        let entries = match fs::read_dir(sys_class_hidraw) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if !id.starts_with("hidraw") {
                continue;
            }
            let sysfs_path = sys_class_hidraw.join(&id);
            let device_dir = sysfs_path.join("device");
            let Some(ev) = fs::read_to_string(device_dir.join("uevent"))
                .ok()
                .and_then(|t| parse_hid_uevent(&t))
            else {
                continue;
            };
            let devnode = dev_dir.join(&id);
            out.push(HidrawDevice {
                readable: access_ok(&devnode, libc::R_OK),
                writable: access_ok(&devnode, libc::W_OK),
                input_nodes: input_nodes(&device_dir, dev_dir),
                model: ControllerModel::from_vid_pid(ev.vendor_id, ev.product_id),
                bus: HidBus::from_code(ev.bus),
                vendor_id: ev.vendor_id,
                product_id: ev.product_id,
                name: ev.name,
                uniq: ev.uniq,
                phys: ev.phys,
                driver: ev.driver,
                id,
                devnode,
                sysfs_path,
            });
        }
        out.sort_by_key(|d| hidraw_index(&d.id));
        Ok(out)
    }

    /// Enumerates every `/dev/hidraw*` device (no privileges required).
    pub fn enumerate_hidraw_devices() -> io::Result<Vec<HidrawDevice>> {
        enumerate_hidraw_devices_in(Path::new(SYS_CLASS_HIDRAW), Path::new("/dev"))
    }

    /// Enumerates hidraw devices that look like game controllers.
    pub fn enumerate_hidraw_controllers() -> io::Result<Vec<HidrawDevice>> {
        Ok(enumerate_hidraw_devices()?.into_iter().filter(HidrawDevice::is_controller).collect())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn absinfo_layout() {
            assert_eq!(std::mem::size_of::<AbsInfo>(), 24);
        }

        #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64"))]
        #[test]
        fn ioctl_numbers_match_kernel_headers() {
            // Values from <linux/input.h> on asm-generic architectures.
            assert_eq!(eviocgabs(ABS_X), 0x8018_4540);
            assert_eq!(eviocgabs(ABS_RY), 0x8018_4544);
            assert_eq!(eviocsabs(ABS_X), 0x4018_45C0);
            assert_eq!(eviocsabs(ABS_RY), 0x4018_45C4);
        }

        fn scratch(name: &str) -> PathBuf {
            let p = std::env::temp_dir().join(format!("controlled-hid-{}-{}", name, std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            p
        }

        #[test]
        fn enumerates_fake_sysfs_tree() {
            let root = scratch("enum");
            let sys = root.join("sys/class/hidraw");
            let dev = root.join("dev");
            fs::create_dir_all(dev.join("input")).unwrap();

            let mk = |id: &str, uevent: &str, inputs: &[(&str, &str)]| {
                let d = sys.join(id).join("device");
                fs::create_dir_all(&d).unwrap();
                fs::write(d.join("uevent"), uevent).unwrap();
                for (input, name) in inputs {
                    let ip = d.join("input").join(input);
                    fs::create_dir_all(&ip).unwrap();
                    fs::write(ip.join("name"), format!("{name}\n")).unwrap();
                    let ev = input.replace("input", "event");
                    fs::create_dir_all(ip.join(&ev)).unwrap();
                }
                fs::write(dev.join(id), b"").unwrap();
            };
            mk(
                "hidraw10",
                "DRIVER=playstation\nHID_ID=0005:0000054C:00000CE6\nHID_NAME=DualSense Wireless Controller\nHID_PHYS=aa:bb\nHID_UNIQ=11:22:33:44:55:66\nMODALIAS=hid:b0005g0000v0000054Cp00000CE6\n",
                &[("input20", "DualSense Wireless Controller"), ("input21", "DualSense Wireless Controller Motion Sensors")],
            );
            mk("hidraw2", "HID_ID=0003:0000046D:0000C52B\nHID_NAME=Logitech USB Receiver\nHID_UNIQ=\n", &[]);
            mk("hidraw3", "HID_ID=0003:00001234:00000001\nHID_NAME=Acme USB Gamepad\n", &[]);
            // Broken entry is skipped.
            let bad = sys.join("hidraw4/device");
            fs::create_dir_all(&bad).unwrap();
            fs::write(bad.join("uevent"), "HID_NAME=no id\n").unwrap();

            let all = enumerate_hidraw_devices_in(&sys, &dev).unwrap();
            assert_eq!(all.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["hidraw2", "hidraw3", "hidraw10"]);

            let ds = &all[2];
            assert_eq!(ds.model, ControllerModel::DualSense);
            assert_eq!(ds.bus, HidBus::Bluetooth);
            assert_eq!(ds.transport(), Transport::Bluetooth);
            assert_eq!((ds.vendor_id, ds.product_id), (0x054C, 0x0CE6));
            assert_eq!(ds.uniq, "11:22:33:44:55:66");
            assert_eq!(ds.driver.as_deref(), Some("playstation"));
            assert_eq!(ds.devnode, dev.join("hidraw10"));
            assert!(ds.readable && ds.writable);
            assert_eq!(ds.input_nodes.len(), 2);
            assert_eq!(ds.input_nodes[0].devnode, dev.join("input/event20"));
            assert!(!ds.input_nodes[0].is_auxiliary());
            assert!(ds.input_nodes[1].is_auxiliary());
            assert_eq!(ds.stable_id(), "hid-054c:0ce6-11:22:33:44:55:66");

            assert!(!all[0].is_controller());
            assert!(all[1].is_controller(), "generic gamepad by name");
            assert_eq!(all[1].model, ControllerModel::GenericHid);
            assert_eq!(all[1].stable_id(), "hid-1234:0001-hidraw3");

            // Missing class dir → empty, not an error.
            assert!(enumerate_hidraw_devices_in(&root.join("nope"), &dev).unwrap().is_empty());
            fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn real_enumeration_does_not_fail() {
            let devs = enumerate_hidraw_devices().expect("enumerate");
            let ctrls = enumerate_hidraw_controllers().unwrap();
            assert!(ctrls.len() <= devs.len());
        }

        #[test]
        fn strip_rejects_non_evdev_fd() {
            let root = scratch("strip");
            let p = root.join("not-evdev");
            fs::write(&p, b"x").unwrap();
            let f = fs::File::open(&p).unwrap();
            let err = strip_kernel_deadzone(&f).unwrap_err();
            assert_eq!(err.raw_os_error(), Some(libc::ENOTTY));
            assert!(read_abs_info(&f, ABS_X).is_err());
            assert!(strip_kernel_deadzone_path(root.join("missing")).is_err());
            fs::remove_dir_all(&root).unwrap();
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;
    use std::io;

    fn unsupported() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "hidraw / evdev are Linux-only")
    }

    /// Stub: always empty on non-Linux targets.
    pub fn enumerate_hidraw_devices() -> io::Result<Vec<HidrawDevice>> {
        Ok(Vec::new())
    }

    /// Stub: always empty on non-Linux targets.
    pub fn enumerate_hidraw_controllers() -> io::Result<Vec<HidrawDevice>> {
        Ok(Vec::new())
    }

    /// Stub: unsupported on non-Linux targets.
    pub fn strip_kernel_deadzone<F>(_fd: F) -> io::Result<StripReport> {
        Err(unsupported())
    }

    /// Stub: unsupported on non-Linux targets.
    pub fn strip_kernel_deadzone_axes<F>(_fd: F, _axes: &[u16]) -> io::Result<StripReport> {
        Err(unsupported())
    }

    /// Stub: unsupported on non-Linux targets.
    pub fn strip_kernel_deadzone_path<P>(_path: P) -> io::Result<StripReport> {
        Err(unsupported())
    }

    /// Stub: no evdev nodes on non-Linux targets.
    pub fn strip_device_kernel_deadzones(_dev: &HidrawDevice) -> Vec<(PathBuf, io::Result<StripReport>)> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uevent_parsing() {
        let ev = parse_hid_uevent(
            "DRIVER=nintendo\nHID_ID=0003:0000057E:00002009\nHID_NAME=Nintendo Co., Ltd. Pro Controller\nHID_PHYS=usb-0000:00:14.0-1/input0\nHID_UNIQ=\n",
        )
        .unwrap();
        assert_eq!((ev.bus, ev.vendor_id, ev.product_id), (3, 0x057E, 0x2009));
        assert_eq!(ev.name, "Nintendo Co., Ltd. Pro Controller");
        assert_eq!(ev.uniq, "");
        assert_eq!(ev.driver.as_deref(), Some("nintendo"));
        assert_eq!(ControllerModel::from_vid_pid(ev.vendor_id, ev.product_id), ControllerModel::SwitchPro);

        assert!(parse_hid_uevent("HID_NAME=x\n").is_none());
        assert!(parse_hid_uevent("HID_ID=zz:1:2\n").is_none());
        assert!(parse_hid_uevent("HID_ID=0003:0000054C\n").is_none());
    }

    #[test]
    fn bus_codes() {
        assert_eq!(HidBus::from_code(3), HidBus::Usb);
        assert_eq!(HidBus::from_code(5).transport(), Transport::Bluetooth);
        assert_eq!(HidBus::from_code(0x18), HidBus::I2c);
        assert_eq!(HidBus::from_code(0x42), HidBus::Other(0x42));
        assert_eq!(abs_axis_name(ABS_RY), "ABS_RY");
    }

    #[test]
    fn strip_report_cleanliness() {
        let dirty = AbsInfo { flat: 15, fuzz: 4, maximum: 255, ..Default::default() };
        let clean = AbsInfo { flat: 0, fuzz: 0, ..dirty };
        let mut r = StripReport::default();
        r.axes.push(StrippedAxis { axis: ABS_X, name: "ABS_X", before: dirty, after: clean, changed: true });
        assert!(r.is_clean());
        r.axes.push(StrippedAxis { axis: ABS_Y, name: "ABS_Y", before: dirty, after: dirty, changed: false });
        assert!(!r.is_clean());
    }
}
