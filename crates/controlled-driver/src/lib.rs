//! # controlled-driver
//!
//! Cross-platform virtual controller output and physical capture for
//! **Controlled**, plus the real-time [`engine::Engine`] loop.
//!
//! * Linux: evdev discovery & `EVIOCGRAB`, uinput "Controlled Virtual Gamepad"
//!   (Xbox 360 layout), permission diagnostics.
//! * Windows: ViGEmBus virtual Xbox 360 pad, XInput capture, HidHide detection.
//! * Everywhere: the built-in `"simulator"` device.

pub mod antidrift;
pub mod engine;
pub mod shortcuts;
pub mod simulator;
pub mod telemetry;
pub mod types;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

pub use antidrift::{analyze_drift, AntiDriftConfig, AntiDriftStick, DriftFilter, DriftLevel, DriftMeasurement};
pub use engine::{Engine, EngineConfig, RuntimeState};
pub use simulator::SimulatorInput;
pub use telemetry::{StickTelemetry, TelemetryFrame, TriggerTelemetry};
pub use types::*;

/// Platform dispatch: the active OS backend behind one set of functions.
pub mod platform {
    #[cfg(target_os = "linux")]
    pub use crate::linux::{check_driver_status, create_virtual_gamepad, discover_devices, open_device, tune_engine_thread};
    #[cfg(target_os = "windows")]
    pub use crate::windows::{check_driver_status, create_virtual_gamepad, discover_devices, open_device};

    /// Lower the engine thread's wake-up latency (Linux: timer slack + rtkit realtime).
    #[cfg(not(target_os = "linux"))]
    pub fn tune_engine_thread() -> String {
        "default".into()
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    mod unsupported {
        use crate::types::*;

        pub fn check_driver_status() -> DriverStatus {
            DriverStatus {
                warnings: vec![format!(
                    "{} is not supported for virtual controller output; only the simulator is available.",
                    platform_name()
                )],
                ..DriverStatus::default()
            }
        }
        pub fn create_virtual_gamepad() -> Result<Box<dyn VirtualGamepadBackend>, DriverError> {
            Err(DriverError::Unsupported(platform_name().into()))
        }
        pub fn discover_devices() -> Vec<DeviceInfo> {
            Vec::new()
        }
        pub fn open_device(id: &str) -> Result<Box<dyn PhysicalInputBackend>, DriverError> {
            Err(DriverError::DeviceNotFound(id.into()))
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    pub use unsupported::*;
}
