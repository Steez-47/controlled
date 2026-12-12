//! Real-time engine: a dedicated high-priority thread that polls the active
//! input source (physical device or simulator), runs it through
//! `controlled-math`, emits to the virtual gamepad, and publishes telemetry.
//!
//! The active profile is shared lock-free via [`ArcSwap`]: the API thread
//! swaps in a freshly-built [`ProfileProcessor`]; the engine loads it once per
//! tick without blocking.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use controlled_math::{simulate_rocket_league, Profile, ProfileProcessor, RocketLeagueConfig, Vec2};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};
use tracing::{error, info, warn};

use crate::antidrift::{AntiDriftConfig, DriftFilter};
use crate::platform;
use crate::shortcuts::{steam_reads_directly, ShortcutGuard};
use crate::simulator::SimulatorInput;
use crate::telemetry::{StickTelemetry, TelemetryFrame, TriggerTelemetry};
use crate::types::*;

/// Engine start-up configuration.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Create the virtual gamepad on start.
    pub virtual_output: bool,
    /// Automatically connect to the first detected physical controller at startup / hotplug.
    pub auto_select_physical: bool,
    /// Grab the physical device exclusively (`EVIOCGRAB`) when auto-selecting so games
    /// only see the processed virtual controller (falls back to shared if grab is denied).
    pub auto_grab: bool,
    /// Target loop period (default 1 ms ≈ 1000 Hz).
    pub tick: Duration,
    /// How often telemetry snapshots are published to the watch channel.
    pub telemetry_interval: Duration,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            virtual_output: true,
            auto_select_physical: false,
            auto_grab: true,
            tick: Duration::from_millis(1),
            telemetry_interval: Duration::from_millis(4),
        }
    }
}

type Reply = oneshot::Sender<Result<(), DriverError>>;

enum Command {
    SelectDevice { id: String, grab: bool, reply: Reply },
    SetVirtual { enabled: bool, reply: Reply },
    Shutdown { reply: oneshot::Sender<()> },
}

/// Runtime state owned by the engine thread, mirrored for the API.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuntimeState {
    pub active_device_id: String,
    pub active_device_connected: bool,
    pub exclusive_grab: bool,
    pub virtual_device_active: bool,
    pub runtime_warnings: Vec<String>,
    /// Scheduling class the engine thread obtained.
    #[serde(default)]
    pub scheduling: String,
}

struct Shared {
    processor: ArcSwap<ProfileProcessor>,
    simulator: ArcSwap<SimulatorInput>,
    anti_drift: ArcSwap<AntiDriftConfig>,
    runtime: Mutex<RuntimeState>,
    running: AtomicBool,
    /// Hide guide-button shortcuts from the virtual pad (see [`crate::shortcuts`]).
    shortcut_guard: AtomicBool,
}

/// Handle to the running engine (cheap to clone).
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
    cmd_tx: Sender<Command>,
    telemetry_rx: watch::Receiver<TelemetryFrame>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Engine {
    /// Spawn the engine thread with the given initial profile.
    pub fn start(profile: Profile, cfg: EngineConfig) -> Self {
        let shared = Arc::new(Shared {
            processor: ArcSwap::from_pointee(ProfileProcessor::new(profile)),
            simulator: ArcSwap::from_pointee(SimulatorInput::default()),
            anti_drift: ArcSwap::from_pointee(AntiDriftConfig::default()),
            runtime: Mutex::new(RuntimeState {
                active_device_id: SIMULATOR_DEVICE_ID.into(),
                active_device_connected: true,
                ..RuntimeState::default()
            }),
            running: AtomicBool::new(true),
            shortcut_guard: AtomicBool::new(false),
        });
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (tel_tx, telemetry_rx) = watch::channel(TelemetryFrame::idle(SIMULATOR_DEVICE_ID));
        let worker_shared = shared.clone();
        let handle = std::thread::Builder::new()
            .name("controlled-engine".into())
            .spawn(move || Worker::new(worker_shared, cfg, cmd_rx, tel_tx).run())
            .expect("spawn engine thread");
        Self { shared, cmd_tx, telemetry_rx, thread: Arc::new(Mutex::new(Some(handle))) }
    }

    /// Live-apply a profile (lock-free swap; picked up on the next tick).
    pub fn set_profile(&self, profile: Profile) {
        self.shared.processor.store(Arc::new(ProfileProcessor::new(profile)));
    }

    pub fn profile(&self) -> Profile {
        self.shared.processor.load().profile.clone()
    }

    /// Live-apply stick drift mitigation.
    pub fn set_anti_drift(&self, config: AntiDriftConfig) {
        self.shared.anti_drift.store(Arc::new(config.sanitized()));
    }

    pub fn anti_drift(&self) -> AntiDriftConfig {
        **self.shared.anti_drift.load()
    }

    /// Keep guide-button shortcuts off the virtual pad for controllers Steam
    /// also reads directly, so Steam runs each shortcut once.
    pub fn set_shortcut_guard(&self, enabled: bool) {
        self.shared.shortcut_guard.store(enabled, Ordering::Relaxed);
    }

    /// Inject simulator input (used when the simulator is the active device).
    pub fn set_simulator_input(&self, input: SimulatorInput) {
        self.shared.simulator.store(Arc::new(input.sanitized()));
    }

    pub fn simulator_input(&self) -> SimulatorInput {
        **self.shared.simulator.load()
    }

    /// Subscribe to telemetry snapshots.
    pub fn telemetry(&self) -> watch::Receiver<TelemetryFrame> {
        self.telemetry_rx.clone()
    }

    pub fn latest_telemetry(&self) -> TelemetryFrame {
        self.telemetry_rx.borrow().clone()
    }

    pub fn runtime(&self) -> RuntimeState {
        self.shared.runtime.lock().unwrap().clone()
    }

    /// Full driver status: static environment checks merged with runtime state.
    pub fn status(&self) -> DriverStatus {
        merge_status(platform::check_driver_status(), &self.runtime())
    }

    /// Selectable devices: simulator + discovered physical controllers.
    pub fn devices(&self) -> Vec<DeviceInfo> {
        let rt = self.runtime();
        let mut out = vec![DeviceInfo::simulator()];
        let mut found_active = rt.active_device_id == SIMULATOR_DEVICE_ID;
        for mut d in platform::discover_devices() {
            if d.id == rt.active_device_id {
                d.grabbed = rt.exclusive_grab;
                found_active = true;
            }
            out.push(d);
        }
        if !found_active {
            // Active device was unplugged (or is grabbed and hidden): keep it listed.
            out.push(DeviceInfo {
                id: rt.active_device_id.clone(),
                name: rt.active_device_id.clone(),
                path: String::new(),
                vendor_id: 0,
                product_id: 0,
                is_simulator: false,
                grabbed: rt.exclusive_grab,
                connected: rt.active_device_connected,
            });
        }
        out
    }

    async fn request(&self, make: impl FnOnce(Reply) -> Command) -> Result<DriverStatus, DriverError> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx.send(make(tx)).map_err(|_| DriverError::EngineStopped)?;
        rx.await.map_err(|_| DriverError::EngineStopped)??;
        // The worker publishes its runtime state before replying.
        Ok(self.status())
    }

    /// Switch the active input device (optionally with exclusive grab).
    pub async fn select_device(&self, id: &str, exclusive_grab: bool) -> Result<DriverStatus, DriverError> {
        let id = id.to_string();
        self.request(|reply| Command::SelectDevice { id, grab: exclusive_grab, reply }).await
    }

    /// Enable or disable virtual gamepad output.
    pub async fn set_virtual_output(&self, enabled: bool) -> Result<DriverStatus, DriverError> {
        self.request(|reply| Command::SetVirtual { enabled, reply }).await
    }

    /// Stop the engine: releases the grab and destroys the virtual device.
    pub async fn shutdown(&self) {
        if !self.shared.running.load(Ordering::SeqCst) {
            return;
        }
        let (tx, rx) = oneshot::channel();
        if self.cmd_tx.send(Command::Shutdown { reply: tx }).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(2), rx).await;
        }
        self.join();
    }

    /// Blocking shutdown (for non-async contexts / Drop).
    pub fn shutdown_blocking(&self) {
        if !self.shared.running.load(Ordering::SeqCst) {
            return;
        }
        let (tx, _rx) = oneshot::channel();
        let _ = self.cmd_tx.send(Command::Shutdown { reply: tx });
        self.join();
    }

    fn join(&self) {
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::SeqCst)
    }
}

fn merge_status(mut s: DriverStatus, rt: &RuntimeState) -> DriverStatus {
    s.active_device_id = rt.active_device_id.clone();
    s.exclusive_grab = rt.exclusive_grab;
    s.virtual_device_active = rt.virtual_device_active;
    if !rt.scheduling.is_empty() {
        s.engine_scheduling = Some(rt.scheduling.clone());
    }
    for w in &rt.runtime_warnings {
        if !s.warnings.contains(w) {
            s.warnings.push(w.clone());
        }
    }
    s
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Run one raw sample through the full profile.
pub fn process_state(p: &ProfileProcessor, raw: &RawGamepadState) -> ProcessedGamepadState {
    process_changed(p, raw, None)
}

/// Reuse stick transforms only while the profile is unchanged. Button state
/// is always rebuilt so outer-ring bindings release on the correct report.
fn process_changed(
    p: &ProfileProcessor,
    raw: &RawGamepadState,
    previous: Option<&ProcessedGamepadState>,
) -> ProcessedGamepadState {
    let l = Vec2::new(raw.left_x, raw.left_y);
    let r = Vec2::new(raw.right_x, raw.right_y);
    let left = match previous {
        Some(prev) if prev.left.raw == l => prev.left,
        _ => p.left_stick.process(l),
    };
    let right = match previous {
        Some(prev) if prev.right.raw == r => prev.right,
        _ => p.right_stick.process(r),
    };
    let mut buttons = raw.buttons;
    if left.outer_ring_active {
        buttons.press_binding(p.profile.left_stick.outer_ring.binding);
    }
    if right.outer_ring_active {
        buttons.press_binding(p.profile.right_stick.outer_ring.binding);
    }
    ProcessedGamepadState {
        left,
        right,
        left_trigger_raw: raw.left_trigger,
        right_trigger_raw: raw.right_trigger,
        left_trigger: p.left_trigger.process(raw.left_trigger),
        right_trigger: p.right_trigger.process(raw.right_trigger),
        buttons,
    }
}

/// Drift filters for both sticks.
#[derive(Default)]
struct DriftFilters {
    left: DriftFilter,
    right: DriftFilter,
}

impl DriftFilters {
    /// The raw state with both sticks cleaned up for the profile pipeline.
    fn apply(&mut self, cfg: &AntiDriftConfig, p: &Profile, raw: &RawGamepadState, now: Instant) -> RawGamepadState {
        let center = |c: &controlled_math::CalibrationConfig| Vec2::new(c.center_x, c.center_y);
        let left = self.left.update(&cfg.left, Vec2::new(raw.left_x, raw.left_y), center(&p.left_stick.calibration), now);
        let right =
            self.right.update(&cfg.right, Vec2::new(raw.right_x, raw.right_y), center(&p.right_stick.calibration), now);
        RawGamepadState { left_x: left.x, left_y: left.y, right_x: right.x, right_y: right.y, ..*raw }
    }
}

/// Build a telemetry frame from a processed state.
pub fn build_frame(
    device_id: &str,
    poll_rate_hz: f64,
    input_rate_hz: f64,
    latency_us: u64,
    rl: &RocketLeagueConfig,
    s: &ProcessedGamepadState,
) -> TelemetryFrame {
    let stick = |o: &controlled_math::StickOutput| StickTelemetry {
        raw: o.raw,
        filtered: o.raw,
        calibrated: o.calibrated,
        output: o.output,
        outer_ring_active: o.outer_ring_active,
        rl: simulate_rocket_league(rl, o.output),
    };
    TelemetryFrame {
        kind: "telemetry".into(),
        timestamp_ms: now_ms(),
        device_id: device_id.to_string(),
        poll_rate_hz,
        input_rate_hz,
        latency_us,
        left_stick: stick(&s.left),
        right_stick: stick(&s.right),
        left_trigger: TriggerTelemetry { raw: s.left_trigger_raw, output: s.left_trigger },
        right_trigger: TriggerTelemetry { raw: s.right_trigger_raw, output: s.right_trigger },
    }
}

struct Worker {
    shared: Arc<Shared>,
    cfg: EngineConfig,
    cmd_rx: Receiver<Command>,
    tel_tx: watch::Sender<TelemetryFrame>,
    physical: Option<Box<dyn PhysicalInputBackend>>,
    virtual_pad: Option<Box<dyn VirtualGamepadBackend>>,
    raw: RawGamepadState,
    rt: RuntimeState,
    want_grab: bool,
    auto_select_enabled: bool,
    last_reconnect: Instant,
    last_hotplug_scan: Instant,
}

impl Worker {
    fn new(
        shared: Arc<Shared>,
        cfg: EngineConfig,
        cmd_rx: Receiver<Command>,
        tel_tx: watch::Sender<TelemetryFrame>,
    ) -> Self {
        let rt = shared.runtime.lock().unwrap().clone();
        let auto_select_enabled = cfg.auto_select_physical;
        Self {
            shared,
            cfg,
            cmd_rx,
            tel_tx,
            physical: None,
            virtual_pad: None,
            raw: RawGamepadState::default(),
            rt,
            want_grab: false,
            auto_select_enabled,
            last_reconnect: Instant::now(),
            last_hotplug_scan: Instant::now() - Duration::from_secs(5),
        }
    }

    fn publish_runtime(&self) {
        *self.shared.runtime.lock().unwrap() = self.rt.clone();
    }

    fn set_warning(&mut self, prefix: &str, msg: Option<String>) {
        self.rt.runtime_warnings.retain(|w| !w.starts_with(prefix));
        if let Some(m) = msg {
            self.rt.runtime_warnings.push(format!("{prefix}{m}"));
        }
    }

    fn enable_virtual(&mut self, enabled: bool) -> Result<(), DriverError> {
        if !enabled {
            if self.virtual_pad.take().is_some() {
                info!("virtual gamepad output disabled");
            }
            self.rt.virtual_device_active = false;
            self.set_warning("Virtual gamepad: ", None);
            return Ok(());
        }
        if self.virtual_pad.is_some() {
            return Ok(());
        }
        match platform::create_virtual_gamepad() {
            Ok(v) => {
                self.virtual_pad = Some(v);
                self.rt.virtual_device_active = true;
                self.set_warning("Virtual gamepad: ", None);
                Ok(())
            }
            Err(e) => {
                warn!("virtual gamepad unavailable: {e}");
                self.rt.virtual_device_active = false;
                self.set_warning("Virtual gamepad: ", Some(format!("{e} (run `{SETUP_COMMAND}`)")));
                Err(e)
            }
        }
    }

    fn select(&mut self, id: &str, grab: bool) -> Result<(), DriverError> {
        if id == SIMULATOR_DEVICE_ID {
            // Explicit switch to simulator disables hotplug auto-takeover until a physical pad is chosen again.
            self.auto_select_enabled = false;
            self.physical = None;
            self.rt.active_device_id = SIMULATOR_DEVICE_ID.into();
            self.rt.active_device_connected = true;
            self.rt.exclusive_grab = false;
            self.want_grab = false;
            self.raw = RawGamepadState::default();
            self.set_warning("Input device: ", None);
            return Ok(());
        }
        self.auto_select_enabled = self.cfg.auto_select_physical;
        // Same device: just toggle the grab.
        if let Some(dev) = self.physical.as_mut() {
            if dev.info().id == id {
                dev.set_grab(grab)?;
                self.rt.exclusive_grab = dev.is_grabbed();
                self.want_grab = grab;
                return Ok(());
            }
        }
        let mut dev = platform::open_device(id)?;
        if grab {
            dev.set_grab(true)?;
        }
        let info = dev.info();
        // Release the previous device only after the new one opened successfully.
        self.physical = Some(dev);
        self.raw = RawGamepadState::default();
        self.rt.active_device_id = info.id;
        self.rt.active_device_connected = true;
        self.rt.exclusive_grab = grab;
        self.want_grab = grab;
        self.set_warning("Input device: ", None);
        Ok(())
    }

    fn try_auto_select(&mut self) {
        if !self.auto_select_enabled
            || self.physical.is_some()
            || self.rt.active_device_id != SIMULATOR_DEVICE_ID
            || self.last_hotplug_scan.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        self.last_hotplug_scan = Instant::now();
        let Some(first) = platform::discover_devices().into_iter().next() else {
            return;
        };
        let mut dev = match platform::open_device(&first.id) {
            Ok(d) => d,
            Err(e) => {
                warn!("auto-select {} failed: {e}", first.name);
                return;
            }
        };
        let mut grabbed = false;
        if self.cfg.auto_grab {
            match dev.set_grab(true) {
                Ok(()) => grabbed = true,
                Err(e) => warn!("auto-grab on {} failed (using shared mode): {e}", first.name),
            }
        }
        let info = dev.info();
        info!("auto-connected physical controller {} ({}, grab={grabbed})", info.name, info.id);
        self.physical = Some(dev);
        self.raw = RawGamepadState::default();
        self.rt.active_device_id = info.id;
        self.rt.active_device_connected = true;
        self.rt.exclusive_grab = grabbed;
        self.want_grab = grabbed;
        self.set_warning("Input device: ", None);
        self.publish_runtime();
    }

    fn try_reconnect(&mut self) {
        if self.physical.is_some()
            || self.rt.active_device_id == SIMULATOR_DEVICE_ID
            || self.last_reconnect.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        self.last_reconnect = Instant::now();
        let id = self.rt.active_device_id.clone();
        if let Ok(mut dev) = platform::open_device(&id) {
            if self.want_grab && dev.set_grab(true).is_err() {
                self.want_grab = false;
            }
            info!("reconnected {}", dev.info().name);
            self.rt.exclusive_grab = dev.is_grabbed();
            self.rt.active_device_connected = true;
            self.rt.active_device_id = dev.info().id;
            self.physical = Some(dev);
            self.set_warning("Input device: ", None);
            self.publish_runtime();
        }
    }

    /// Handle pending commands. Returns `false` on shutdown.
    fn handle_commands(&mut self) -> bool {
        loop {
            match self.cmd_rx.try_recv() {
                Ok(Command::SelectDevice { id, grab, reply }) => {
                    let r = self.select(&id, grab);
                    self.publish_runtime();
                    let _ = reply.send(r);
                }
                Ok(Command::SetVirtual { enabled, reply }) => {
                    let r = self.enable_virtual(enabled);
                    self.publish_runtime();
                    let _ = reply.send(r);
                }
                Ok(Command::Shutdown { reply }) => {
                    self.teardown();
                    let _ = reply.send(());
                    return false;
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.teardown();
                    return false;
                }
            }
        }
    }

    fn teardown(&mut self) {
        // Order matters: release the grab first so the user regains the physical pad.
        if let Some(mut d) = self.physical.take() {
            let _ = d.set_grab(false);
        }
        self.virtual_pad = None;
        self.rt.virtual_device_active = false;
        self.rt.exclusive_grab = false;
        self.publish_runtime();
        info!("engine stopped");
    }

    fn run(mut self) {
        self.rt.scheduling = platform::tune_engine_thread();
        info!("engine thread scheduling: {}", self.rt.scheduling);
        if self.cfg.virtual_output {
            let _ = self.enable_virtual(true);
        }
        self.try_auto_select();
        self.publish_runtime();

        let mut last_tel = Instant::now() - self.cfg.telemetry_interval;
        let mut rate_window = Instant::now();
        let mut ticks: u32 = 0;
        let mut reports: u32 = 0;
        let mut poll_rate_hz = 0.0f64;
        let mut input_rate_hz = 0.0f64;
        let mut latency_us = 0.0f64;
        // The processor the last output was computed with. Holding the Arc (not
        // just its address) rules out a freed-and-reallocated processor looking
        // unchanged. The pipeline only re-runs when input changed or a new
        // profile was swapped in.
        let mut processor: Arc<ProfileProcessor> = self.shared.processor.load_full();
        let mut fresh_processor = true;
        let mut processed = ProcessedGamepadState::default();
        let mut last_sim: Option<SimulatorInput> = None;
        let mut guard = ShortcutGuard::default();
        let mut guard_on = false;
        let mut drift = DriftFilters::default();
        let mut drift_device = String::new();
        let mut filtered = RawGamepadState::default();

        info!("engine running (tick {:?})", self.cfg.tick);
        loop {
            if !self.handle_commands() {
                break;
            }
            self.try_auto_select();
            self.try_reconnect();

            // Wait for input: block on the physical fd (low latency), else sleep.
            let tick = self.cfg.tick;
            match self.physical.as_mut() {
                Some(dev) => {
                    dev.wait(tick);
                }
                None => std::thread::sleep(tick),
            }
            let t0 = Instant::now();

            // ---- input ----
            let mut event_ts: Option<SystemTime> = None;
            let mut changed = false;
            if self.rt.active_device_id == SIMULATOR_DEVICE_ID {
                let sim = **self.shared.simulator.load();
                if last_sim != Some(sim) {
                    changed = true;
                    last_sim = Some(sim);
                    reports += 1;
                }
                self.raw = sim.to_raw();
            } else if let Some(dev) = self.physical.as_mut() {
                match dev.poll(&mut self.raw) {
                    Ok(r) => {
                        changed = r.changed;
                        event_ts = r.last_event;
                        reports += r.reports;
                    }
                    Err(e) => {
                        warn!("input device lost: {e}");
                        self.physical = None;
                        self.raw = RawGamepadState::default();
                        self.rt.active_device_connected = false;
                        self.set_warning("Input device: ", Some(format!("{e}; waiting for reconnect")));
                        self.publish_runtime();
                        changed = true;
                    }
                }
            }

            // ---- process + emit (only when something can have changed) ----
            {
                let current = self.shared.processor.load();
                if !Arc::ptr_eq(&current, &processor) {
                    processor = arc_swap::Guard::into_inner(current);
                    fresh_processor = true;
                }
            }
            let want_guard = self.shared.shortcut_guard.load(Ordering::Relaxed)
                && steam_reads_directly(&self.rt.active_device_id);
            if want_guard != guard_on {
                guard_on = want_guard;
                guard = ShortcutGuard::default();
                fresh_processor = true;
            }
            // Drift filters are time based, so they run every tick: their
            // output can move while the controller reports nothing new.
            let connected = self.rt.active_device_connected;
            if drift_device != self.rt.active_device_id || !connected {
                drift_device.clone_from(&self.rt.active_device_id);
                drift = DriftFilters::default();
            }
            let mut config = **self.shared.anti_drift.load();
            if drift_device == SIMULATOR_DEVICE_ID {
                config = config.without_measured_center();
            }
            // A lost controller reads dead centre and must stay there.
            let next = if connected { drift.apply(&config, &processor.profile, &self.raw, t0) } else { self.raw };
            let moved = next != filtered;
            filtered = next;

            if changed || moved || fresh_processor {
                processed = process_changed(&processor, &filtered, (!fresh_processor).then_some(&processed));
                fresh_processor = false;
                // The backend diffs against what it last sent, so identical
                // output after a profile swap produces no events.
                if let Some(pad) = self.virtual_pad.as_mut() {
                    // Telemetry keeps the unfiltered state; only games get the filtered one.
                    let mut output = processed;
                    if guard_on {
                        guard.apply(&mut output);
                    }
                    if let Err(e) = pad.emit(&output) {
                        error!("virtual gamepad emit failed: {e}");
                        self.virtual_pad = None;
                        self.rt.virtual_device_active = false;
                        self.set_warning("Virtual gamepad: ", Some(format!("emit failed: {e}")));
                        self.publish_runtime();
                    }
                }
            }

            // ---- timing ----
            if changed {
                let proc_us = t0.elapsed().as_secs_f64() * 1e6;
                let sample_us = event_ts
                    .and_then(|ts| SystemTime::now().duration_since(ts).ok())
                    .map(|d| d.as_secs_f64() * 1e6)
                    .filter(|us| *us < 1e6)
                    .unwrap_or(proc_us);
                latency_us = if latency_us == 0.0 { sample_us } else { latency_us * 0.9 + sample_us * 0.1 };
            }
            ticks += 1;
            let win = rate_window.elapsed();
            if win >= Duration::from_millis(500) {
                let secs = win.as_secs_f64();
                poll_rate_hz = (ticks as f64 / secs * 10.0).round() / 10.0;
                input_rate_hz = (reports as f64 / secs * 10.0).round() / 10.0;
                ticks = 0;
                reports = 0;
                rate_window = Instant::now();
            }

            // ---- telemetry ----
            if last_tel.elapsed() >= self.cfg.telemetry_interval {
                last_tel = Instant::now();
                let mut frame = build_frame(
                    &self.rt.active_device_id,
                    poll_rate_hz,
                    input_rate_hz,
                    latency_us.round() as u64,
                    &processor.profile.rocket_league,
                    &processed,
                );
                // `raw` stays what the hardware reports, even while the filter hides it.
                frame.left_stick.raw = Vec2::new(self.raw.left_x, self.raw.left_y);
                frame.right_stick.raw = Vec2::new(self.raw.right_x, self.raw.right_y);
                self.tel_tx.send_replace(frame);
            }
        }
        self.shared.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if self.physical.is_some() || self.virtual_pad.is_some() {
            self.teardown();
        }
        self.shared.running.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use controlled_math::presets::rl_pro_square;
    use controlled_math::{DodgeType, OuterRingBinding};

    fn test_cfg() -> EngineConfig {
        EngineConfig { virtual_output: false, ..EngineConfig::default() }
    }

    #[test]
    fn process_state_applies_outer_ring_binding() {
        let mut p = rl_pro_square();
        p.left_stick.outer_ring.enabled = true;
        p.left_stick.outer_ring.radius = 0.9;
        p.left_stick.outer_ring.binding = OuterRingBinding::BtnL3;
        let proc = ProfileProcessor::new(p);
        let s = process_state(&proc, &RawGamepadState { left_x: 0.95, ..Default::default() });
        assert!(s.buttons.l3);
        let s = process_state(&proc, &RawGamepadState { left_x: 0.5, ..Default::default() });
        assert!(!s.buttons.l3);
    }

    #[test]
    fn held_sticks_do_not_delay_buttons_or_triggers() {
        let proc = ProfileProcessor::new(rl_pro_square());
        let mut raw = RawGamepadState { left_x: 0.3, ..Default::default() };
        let mut last = process_state(&proc, &raw);
        for i in 0..6 {
            raw.buttons.south = i % 2 == 0;
            raw.right_trigger = i as f64 / 5.0;
            if i == 2 {
                raw.right_y = -0.6;
            }
            last = process_changed(&proc, &raw, Some(&last));
            assert_eq!(last, process_state(&proc, &raw));
        }
    }

    #[test]
    fn frame_serializes_to_contract_shape() {
        let proc = ProfileProcessor::new(rl_pro_square());
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let s = process_state(&proc, &RawGamepadState { left_x: d, left_y: d, right_trigger: 0.5, ..Default::default() });
        let f = build_frame("simulator", 1000.0, 0.0, 42, &proc.profile.rocket_league, &s);
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v["type"], "telemetry");
        assert_eq!(v["device_id"], "simulator");
        assert_eq!(v["latency_us"], 42);
        assert!(v["timestamp_ms"].as_u64().unwrap() > 1_600_000_000_000);
        for k in ["raw", "calibrated", "output", "outer_ring_active", "rl"] {
            assert!(v["left_stick"].get(k).is_some(), "left_stick.{k}");
        }
        for k in ["steer", "aerial_yaw", "aerial_pitch", "will_dodge", "dodge_type", "diagonal_saturation"] {
            assert!(v["left_stick"]["rl"].get(k).is_some(), "rl.{k}");
        }
        assert_eq!(v["left_stick"]["rl"]["dodge_type"], "diagonal_front_right");
        assert_eq!(v["right_trigger"]["raw"], 0.5);
        assert!(v["right_trigger"]["output"].as_f64().unwrap() > 0.0);
        assert_eq!(f.left_stick.rl.dodge_type, DodgeType::DiagonalFrontRight);
    }

    #[tokio::test]
    async fn engine_applies_anti_drift_before_the_profile() {
        use crate::antidrift::{AntiDriftConfig, AntiDriftStick, DriftLevel};
        let engine = Engine::start(rl_pro_square(), test_cfg());
        engine.set_anti_drift(AntiDriftConfig {
            left: AntiDriftStick::preset(DriftLevel::Strong),
            ..Default::default()
        });
        engine.set_simulator_input(SimulatorInput { left_x: 0.1, right_x: 0.1, ..Default::default() });
        let mut rx = engine.telemetry();
        let wait = |rx: &mut watch::Receiver<TelemetryFrame>, ok: fn(&TelemetryFrame) -> bool| {
            let mut rx = rx.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(3), rx.wait_for(ok)).await.expect("telemetry").unwrap().clone()
            }
        };
        let f = wait(&mut rx, |f| f.left_stick.raw.x == 0.1).await;
        assert_eq!(f.left_stick.output.x, 0.0, "filtered stick is silent");
        assert_eq!(f.left_stick.filtered.x, 0.0);
        assert!(f.right_stick.output.x > 0.0, "unfiltered stick still drifts");
        // A measured centre belongs to real hardware, not to the idle simulator.
        let tuned = AntiDriftStick { center_x: 0.1, ..Default::default() };
        engine.set_anti_drift(AntiDriftConfig { left: tuned, right: tuned });
        engine.set_simulator_input(SimulatorInput::default());
        let f = wait(&mut rx, |f| f.right_stick.raw.x == 0.0).await;
        assert_eq!((f.left_stick.output.x, f.right_stick.output.x), (0.0, 0.0));
        engine.set_simulator_input(SimulatorInput { left_x: 0.1, right_x: 0.1, ..Default::default() });
        // Turning it off applies without any new input.
        engine.set_anti_drift(AntiDriftConfig::default());
        wait(&mut rx, |f| f.left_stick.output.x > 0.0).await;
        engine.shutdown().await;
    }

    #[tokio::test]
    async fn engine_runs_simulator_and_publishes_telemetry() {
        let engine = Engine::start(rl_pro_square(), test_cfg());
        let mut rx = engine.telemetry();
        engine.set_simulator_input(SimulatorInput { left_x: 0.0, left_y: 1.0, right_trigger: 1.0, ..Default::default() });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            tokio::time::timeout(Duration::from_secs(1), rx.changed()).await.unwrap().unwrap();
            let f = rx.borrow().clone();
            if f.left_stick.output.y > 0.99 && f.poll_rate_hz > 0.0 {
                assert_eq!(f.device_id, "simulator");
                assert_eq!(f.left_stick.rl.dodge_type, DodgeType::FrontFlip);
                assert!(f.right_trigger.output > 0.99);
                assert!(f.poll_rate_hz > 100.0, "poll rate {}", f.poll_rate_hz);
                break;
            }
            assert!(Instant::now() < deadline, "telemetry never reflected simulator input");
        }

        // Live profile swap: invert Y.
        let mut p = rl_pro_square();
        p.left_stick.invert_y = true;
        engine.set_profile(p);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            rx.changed().await.unwrap();
            if rx.borrow().left_stick.output.y < -0.99 {
                break;
            }
            assert!(Instant::now() < deadline, "profile swap not applied");
        }

        let st = engine.set_virtual_output(false).await.unwrap();
        assert!(!st.virtual_device_active);
        let st = engine.select_device("simulator", false).await.unwrap();
        assert_eq!(st.active_device_id, "simulator");
        assert!(engine.select_device("does-not-exist", true).await.is_err());
        assert_eq!(engine.runtime().active_device_id, "simulator");
        assert!(engine.devices().iter().any(|d| d.is_simulator));
        engine.shutdown().await;
        assert!(!engine.is_running());
    }
}
