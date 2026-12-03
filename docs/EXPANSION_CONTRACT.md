# Controlled — Phase 2 Expansion Contract (Multi-Agent Parallel Architecture)

This document defines the clean, conflict-free module boundaries and shared interfaces for 6 specialized expansion tracks building on top of [docs/CONTRACT.md](CONTRACT.md).

## Ownership Matrix (Strict Isolation — No Shared File Edits)

| Track | Agent / Model | Exclusive Directory Ownership | Notes |
|---|---|---|---|
| **Track A** | GPT-6.2 Sol (`codex`) | `crates/controlled-rl-coach/` | Standalone `[workspace]` Cargo crate; may path-dep on `../controlled-math` |
| **Track B** | Claude Opus 5.5 #1 (`claudeAgent`) | `crates/controlled-hid/` | Standalone `[workspace]` Cargo crate; raw USB/BT HID parsers + LED/rumble + kernel fuzz stripper |
| **Track C** | Claude Opus 5.5 #2 (`claudeAgent`) | `crates/controlled-cli/`, `systemd/`, `assets/controlled.desktop` | Standalone `[workspace]` Cargo crate; CLI, game auto-switcher, systemd unit, desktop launcher |
| **Track D** | Claude-2 Opus 5.5 #1 (`claudeAgent_claude_2`) | `web/src/features/rl-trainer/` | Isolated React feature module exporting `<RlTrainerSuite />` + Vitest tests |
| **Track E** | Claude-2 Opus 5.5 #2 (`claudeAgent_claude_2`) | `web/src/features/pro-presets/` | Isolated React feature module exporting `<ProPresetsAndCompare />` + Vitest tests |
| **Track F** | Gemini 4 Neon (`antigravity`) | `crates/controlled-layers/`, `docs/parity-vectors.json` | Standalone `[workspace]` Cargo crate; Steam Mode Shifts / Action Layers / Dual-Stage Triggers + golden cross-language parity vectors |

> **IMPORTANT RULE FOR ALL AGENTS:**
> - Do **NOT** modify root `Cargo.toml`, `crates/controlled-math/`, `crates/controlled-driver/`, `crates/controlled-daemon/`, `web/package.json`, `web/src/App.tsx`, or any file outside your assigned directory!
> - Every new Rust crate MUST include `[workspace]` at the bottom of its own `Cargo.toml` so `cargo test --manifest-path crates/<name>/Cargo.toml` runs completely standalone during parallel development. The coordinator will integrate all crates into the root workspace and wire UI tabs into `App.tsx` once all tracks complete.

---

## Shared Contracts & Integration Interfaces

### 1. Track A (`crates/controlled-rl-coach`) — Public API & JSON Schema
Exported serializable structs (all `snake_case`):
- `StickSample { timestamp_ms: u64, raw_x: f64, raw_y: f64, out_x: f64, out_y: f64, jump_pressed: bool, boost_pressed: bool, air_roll_pressed: bool }`
- `SpeedflipReport`:
  - `attempt_detected: bool`
  - `flip_angle_deg: f64` (ideal ~25–35° off forward)
  - `cancel_time_ms: f64` (ideal < 55ms)
  - `cancel_verticality_deg: f64` (deviation from pure 180° down)
  - `first_jump_to_flip_ms: f64`
  - `score: u8` (0–100)
  - `grade: String` (`"S" | "A" | "B" | "C" | "D"`)
  - `recommendations: Vec<String>`
- `HalfFlipStallReport`:
  - `cardinal_deviation_deg: f64`
  - `accidental_bleed_ratio: f64`
  - `suggested_axial_deadzone: f64`
  - `score: u8`
- `CircularityReport`:
  - `avg_error_pct: f64`
  - `max_error_pct: f64`
  - `sector_max_radii: Vec<f64>` (72 sectors, 5° each)
  - `rest_center_x: f64`, `rest_center_y: f64`
  - `rest_jitter_radius: f64`
  - `recommended_calibration: CalibrationRecommendation` (`center_x`, `center_y`, `scale_pos_x`, `scale_neg_x`, `scale_pos_y`, `scale_neg_y`, `recommended_inner_deadzone`, `recommended_outer_deadzone`)
- `PollingStatsReport`:
  - `sample_count: usize`, `avg_hz: f64`, `min_interval_us: u64`, `p50_interval_us: u64`, `p95_interval_us: u64`, `p99_interval_us: u64`, `max_interval_us: u64`, `jitter_us: f64`, `detected_tier_hz: u32`

### 2. Track B (`crates/controlled-hid`) — Public API
- `ControllerModel`: `DualSense`, `DualSenseEdge`, `DualShock4V1`, `DualShock4V2`, `Xbox360`, `XboxOne`, `XboxSeries`, `SwitchPro`, `GenericHid`
- `RawHidReport`: normalized `left_x/y`, `right_x/y` in `[-1.0, 1.0]` (`+y` = up), `l2/r2` in `[0.0, 1.0]`, `buttons: HidButtons`, `battery_pct: Option<u8>`, `charging: bool`, `imu: Option<ImuSample>`
- `LedFeedback { r: u8, g: u8, b: u8, player_leds: u8 }` + `RumbleFeedback { low_freq: u8, high_freq: u8 }`
- Parsers:
  - `parse_dualsense_usb(&[u8])`, `parse_dualsense_bt(&[u8])`
  - `parse_ds4_usb(&[u8])`, `parse_ds4_bt(&[u8])`
  - `parse_switch_pro_input(&[u8])`
  - `build_dualsense_output_report(led, rumble) -> Vec<u8>`
  - `build_ds4_output_report(led, rumble) -> Vec<u8>`
- Linux `/dev/hidraw*` scanner (`enumerate_hidraw_controllers()`) + `evdev` zero-fuzz/zero-flat helper (`strip_kernel_deadzone(fd)`).

### 3. Track C (`crates/controlled-cli`, `systemd/`, `assets/controlled.desktop`)
- Binary `controlled` talking to `CONTROLLED_URL` (default `http://127.0.0.1:47321`):
  - `controlled status`
  - `controlled devices`
  - `controlled profiles list | activate <id> | import-vdf <path> [--name ...] | export-vdf <id> [--out <path>]`
  - `controlled watch --rule RocketLeague.exe=rl-pro-square --fallback rl-native-cross --interval-ms 1000` (auto-switches profile when matching process is detected in `/proc`, reverts on exit!)
  - `controlled benchmark --seconds 5` (connects to `/ws/telemetry` or polls and reports Hz / latency / circularity summary)
- `systemd/controlled-daemon.service`: user-level systemd unit for running `controlled-daemon` cleanly on login.
- `assets/controlled.desktop`: XDG desktop entry launching Controlled.

### 4. Track D (`web/src/features/rl-trainer/`) — React Export Interface
Must export from `web/src/features/rl-trainer/index.ts`:
```ts
export interface RlTrainerSuiteProps {
  profile: Profile;
  liveLeftRaw: Vec2;
  liveLeftOutput: Vec2;
  liveRightRaw: Vec2;
  liveTriggers: { left: number; right: number };
  pollRateHz: number;
  latencyUs: number;
  onApplyCalibration: (cal: CalibrationConfig, suggestedInnerDz?: number, suggestedOuterDz?: number) => void;
  onApplyStickPatch: (patch: Partial<StickConfig>) => void;
}
export function RlTrainerSuite(props: RlTrainerSuiteProps): JSX.Element;
```
Import types from `../../math/types` and math functions from `../../math/deadzone`.

### 5. Track E (`web/src/features/pro-presets/`) — React Export Interface
Must export from `web/src/features/pro-presets/index.ts`:
```ts
export interface ProPresetsAndCompareProps {
  activeProfile: Profile;
  liveLeftRaw: Vec2;
  onApplyProfile: (profile: Profile) => void;
  onCloneToLibrary: (profile: Profile) => void;
}
export function ProPresetsAndCompare(props: ProPresetsAndCompareProps): JSX.Element;
```
Import types from `../../math/types` and math functions from `../../math/deadzone`.

### 6. Track F (`crates/controlled-layers/` + `docs/parity-vectors.json`)
- `ActionLayerSet`:
  - `base_profile: Profile`
  - `layers: Vec<ActionLayer>` where each `ActionLayer` has `id`, `name`, `trigger: LayerTrigger` (`HoldButton`, `ToggleButton`, `TriggerThreshold`, `OuterRing`), `priority: u8`, `blend_ms: u32`, `left_stick_override: Option<StickConfig>`, `right_stick_override: Option<StickConfig>`, `button_remaps: Vec<ButtonRemap>`, `dual_stage_triggers: Option<DualStageTriggerConfig>`
- Smooth temporal blending between active layers (`LayerStateMachine::evaluate(raw, dt_ms)`).
- `docs/parity-vectors.json`: deterministic array of 100+ test cases `{ name, stick_config, rl_config, raw_x, raw_y, expected_out_x, expected_out_y, expected_outer_ring, expected_rl }` generated by Rust `controlled-math` so both Rust and TypeScript test suites can verify `< 1e-5` numerical parity!
