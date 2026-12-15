# Controlled — Shared Architecture & API Contract

This document defines the shared mathematical specification, profile schema, REST API, and WebSocket telemetry protocol between:
- **Backend & Driver (`crates/`)** — Rust workspace (`controlled-math`, `controlled-driver`, `controlled-daemon`)
- **Frontend Studio (`web/`)** — Vite + React + TypeScript + Tailwind CSS UI & visualizers

Both implementations MUST strictly conform to these exact JSON field names, enums, endpoints, and math formulas.

---

## 1. Repository Layout

```
controlled/
├── Cargo.toml                  # Rust workspace root
├── docs/
│   └── CONTRACT.md             # This shared spec
├── crates/
│   ├── controlled-math/        # Pure no-I/O deadzone, curve, squircle, RL sim, Steam VDF math crate
│   ├── controlled-driver/      # Linux evdev/EVIOCGRAB/uinput + Windows ViGEmBus/HidHide + Simulator
│   └── controlled-daemon/      # Axum HTTP + WebSocket server + profile store + static web hosting
├── scripts/
│   ├── install-linux-udev.sh   # Installs udev rules & loads uinput module on Linux
│   └── install-windows-drivers.ps1 # Checks/installs ViGEmBus & HidHide guidance on Windows
└── web/                        # Vite + React + TypeScript + Tailwind frontend
```

---

## 2. Stick Processing Pipeline (Exact Math Specification)

Raw input: `(rx, ry)` normalized to `[-1.0, 1.0]` (`+x` = right, `+y` = up in math coordinates; Linux evdev `ABS_Y` down-is-positive is inverted at the driver boundary before entering the math engine and inverted back on uinput emit).

### Stage 1: Hardware Calibration & Rotation
1. Center offset: `x = rx - center_x`, `y = ry - center_y`
2. Per-side outer calibration scale:
   - `x = x / (if x >= 0 { cal_pos_x } else { cal_neg_x })` (default 1.0 each)
   - `y = y / (if y >= 0 { cal_pos_y } else { cal_neg_y })`
3. Rotation offset (`rotation_deg`, counter-clockwise in degrees):
   - `rad = rotation_deg.to_radians()`
   - `(x, y) = (x * cos(rad) - y * sin(rad), x * sin(rad) + y * cos(rad))`
4. Axis transforms:
   - If `swap_axes`: swap `(x, y)`
   - If `invert_x`: `x = -x`
   - If `invert_y`: `y = -y`

Capture `calibrated_radius = hypot(x, y)` for Outer Ring evaluation.

### Stage 2: Inner & Outer Deadzone
Let `d_in = clamp(inner_deadzone, 0.0, 0.95)`, `d_in_y = inner_deadzone_y.unwrap_or(d_in)`, `d_out = clamp(outer_deadzone, d_in + 0.01, 1.5)`.

- **`none`**:
  - Scale by `1.0 / d_out`, preserve direction.
- **`circle`** (Radial):
  - `r = hypot(x, y)`. If `r <= d_in` -> `(0.0, 0.0)`.
  - `r_scaled = clamp((r - d_in) / (d_out - d_in), 0.0, 1.0)`
  - `(x, y) = (x / r * r_scaled, y / r * r_scaled)`
- **`cross`** (Axial / Independent):
  - `x' = sign(x) * clamp((|x| - d_in) / (d_out - d_in), 0.0, 1.0)` if `|x| > d_in` else `0.0`
  - `y' = sign(y) * clamp((|y| - d_in_y) / (d_out - d_in_y), 0.0, 1.0)` if `|y| > d_in_y` else `0.0`
- **`square`** (Chebyshev):
  - `m = max(|x|, |y|)`. If `m <= d_in` -> `(0.0, 0.0)`.
  - `m_scaled = clamp((m - d_in) / (d_out - d_in), 0.0, 1.0)`
  - `(x, y) = (x / m * m_scaled, y / m * m_scaled)`
- **`hybrid`** (Radial inner + Axial cardinal snap):
  - First apply `circle` deadzone with `d_in`, `d_out` to get `(ux, uy)`.
  - Then apply an optional axial snap deadzone `a = clamp(axial_deadzone, 0.0, 0.5)`:
    - If `|ux| <= a` -> `ux = 0.0` else `ux = sign(ux) * (|ux| - a) / (1.0 - a)`
    - If `|uy| <= a` -> `uy = 0.0` else `uy = sign(uy) * (|uy| - a) / (1.0 - a)`

### Stage 3: Response Curve
Curve function `f(t)` maps `[0, 1] -> [0, 1]`:
- `linear`: `t`
- `aggressive`: `t.powf(0.65)`
- `relaxed`: `t.powf(1.5)`
- `wide`: `t.powf(2.0)`
- `extra_wide`: `t.powf(2.75)`
- `power`: `t.powf(clamp(curve_exponent, 0.2, 4.0))`
- `custom_spline`: Monotone Fritsch-Carlson cubic Hermite spline through sorted `spline_points` (with implicit endpoints `(0, 0)` and `(1, 1)`), clamped to `[0, 1]`.

Application:
- When `inner_shape == "cross"`, apply `f(|x|)` and `f(|y|)` per axis (preserving sign).
- Otherwise, let `r = hypot(x, y)`. If `r > 0`, scale by `f(min(r, 1.0)) / r`.

### Stage 4: Outer Boundary Shape (Circle-to-Square / Squircle)
Let `s = clamp(squareness, 0.0, 1.0)`.
- **`circle`**: if `hypot(x, y) > 1.0`, normalize to length `1.0`.
- **`cross`**: clamp `x`, `y` independently to `[-1.0, 1.0]`.
- **`square`**: transform based on `square_algorithm`:
  - **`radial_stretch`** (Steam Input / Durazno style):
    - Let `r = hypot(x, y)`. If `r > 1e-6`:
      - `m = max(|x|, |y|) / r` (in `[1/sqrt(2), 1]`)
      - `stretch = 1.0 + s * (1.0 / m - 1.0)`
      - `(x, y) = (clamp(x * stretch, -1, 1), clamp(y * stretch, -1, 1))`
  - **`fernandez_guasti`** (Smooth $C^\infty$ FG-Squircle):
    - First clamp `(u, v)` to unit disk (`r <= 1.0`). Let `r2 = u*u + v*v`.
    - If `r2 > 1e-9` and `s > 1e-6`:
      - `disc = max(0.0, 1.0 - (4.0 * s * s * u * u * v * v) / r2)`
      - `k = sqrt(2.0 / (1.0 + sqrt(disc)))`
      - `(x, y) = (clamp(u * k, -1, 1), clamp(v * k, -1, 1))`
  - **`elliptical_grid`**:
    - Clamp `(u, v)` to unit disk.
    - `sx = 0.5 * sqrt(max(0.0, 2.0 + u*u - v*v + 2.0*SQRT_2*u)) - 0.5 * sqrt(max(0.0, 2.0 + u*u - v*v - 2.0*SQRT_2*u))`
    - `sy = 0.5 * sqrt(max(0.0, 2.0 - u*u + v*v + 2.0*SQRT_2*v)) - 0.5 * sqrt(max(0.0, 2.0 - u*u + v*v - 2.0*SQRT_2*v))`
    - `(x, y) = (lerp(u, sx, s), lerp(v, sy, s))`, clamped to `[-1, 1]`.

### Stage 5: Anti-Deadzone (with Buffer)
Let `adz = clamp(anti_deadzone, 0.0, 0.5)`, `buf = clamp(anti_deadzone_buffer, 0.0, 0.2)`.
If `adz > 0.0`:
- **`circle`**:
  - `r = hypot(x, y)`
  - If `r <= buf` -> `(0.0, 0.0)`
  - Else `t = (r - buf) / (1.0 - buf)`, `r_new = adz + t * (1.0 - adz)`
  - `(x, y) = (x / r * r_new, y / r * r_new)`
- **`cross`** (Cancels Rocket League's native cross deadzone!):
  - Per axis `v`: if `|v| <= buf` -> `0.0`, else `sign(v) * (adz + ((|v| - buf) / (1.0 - buf)) * (1.0 - adz))`.

### Stage 6: Axis Scaling & Final Clamp
- `x = clamp(x * horizontal_scale, -1.0, 1.0)`
- `y = clamp(y * vertical_scale, -1.0, 1.0)`

### Stage 7: Outer Ring Binding
- `outer_ring_active = if outer_ring_invert { calibrated_radius < outer_ring_radius } else { calibrated_radius >= outer_ring_radius }` (when `outer_ring_enabled`).

### Trigger Processing (L2 / R2)
Raw trigger `t ∈ [0.0, 1.0]`:
- If `t <= inner_deadzone` -> `0.0`
- Else `u = clamp((t - inner_deadzone) / max(0.01, outer_deadzone - inner_deadzone), 0.0, 1.0)`
- Apply response curve `f(u)`
- If `hair_trigger_enabled` and `u >= hair_trigger_threshold` -> `1.0`

### Rocket League In-Game Simulator
Given processed virtual stick output `(ox, oy)` and RL settings (`controller_deadzone`, `dodge_deadzone`, `steering_sensitivity`, `aerial_sensitivity`):
1. RL Native Cross Deadzone:
   - `rx = if |ox| <= controller_deadzone { 0 } else { sign(ox) * (|ox| - controller_deadzone) / (1.0 - controller_deadzone) }`
   - `ry = if |oy| <= controller_deadzone { 0 } else { sign(oy) * (|oy| - controller_deadzone) / (1.0 - controller_deadzone) }`
2. Effective Steering & Aerial:
   - `steer = clamp(rx * steering_sensitivity, -1.0, 1.0)`
   - `aerial_yaw = clamp(rx * aerial_sensitivity, -1.0, 1.0)`
   - `aerial_pitch = clamp(ry * aerial_sensitivity, -1.0, 1.0)`
3. Dodge Classification (Rocket League uses raw axis checks / torque vector for dodge threshold):
   - `dodge_magnitude = max(|ox|, |oy|)` (or radial check — Rocket League specifically triggers a dodge when `|oy| >= dodge_deadzone` OR `|ox| >= dodge_deadzone`, i.e., Chebyshev/square-aligned threshold on the stick input!)
   - `will_dodge = dodge_magnitude >= dodge_deadzone`
   - `dodge_type`: `"double_jump"` if `!will_dodge`; else classify angle into `"front_flip"`, `"back_flip"`, `"left_flip"`, `"right_flip"`, `"diagonal_front_left"`, `"diagonal_front_right"`, `"diagonal_back_left"`, `"diagonal_back_right"`.
   - `diagonal_saturation`: `min(|aerial_yaw|, |aerial_pitch|)` when both axes active (1.0 = full max-speed diagonal spin!).

---

## 3. Shared JSON Schema

All field names use `snake_case`.

```json
{
  "id": "rl-pro-square",
  "name": "RL Pro Square (Steam Clone)",
  "description": "Steam Input Square outer mapping with low cross inner deadzone for Rocket League.",
  "left_stick": {
    "inner_shape": "circle",
    "inner_deadzone": 0.05,
    "inner_deadzone_y": null,
    "axial_deadzone": 0.0,
    "outer_deadzone": 0.96,
    "outer_shape": "square",
    "squareness": 1.0,
    "square_algorithm": "fernandez_guasti",
    "anti_deadzone": 0.0,
    "anti_deadzone_shape": "cross",
    "anti_deadzone_buffer": 0.0,
    "response_curve": "linear",
    "curve_exponent": 1.0,
    "spline_points": [
      { "x": 0.0, "y": 0.0 },
      { "x": 0.25, "y": 0.25 },
      { "x": 0.5, "y": 0.5 },
      { "x": 0.75, "y": 0.75 },
      { "x": 1.0, "y": 1.0 }
    ],
    "horizontal_scale": 1.0,
    "vertical_scale": 1.0,
    "rotation_deg": 0.0,
    "invert_x": false,
    "invert_y": false,
    "swap_axes": false,
    "calibration": {
      "center_x": 0.0,
      "center_y": 0.0,
      "scale_pos_x": 1.0,
      "scale_neg_x": 1.0,
      "scale_pos_y": 1.0,
      "scale_neg_y": 1.0
    },
    "outer_ring": {
      "enabled": false,
      "radius": 0.9,
      "invert": false,
      "binding": "none"
    }
  },
  "right_stick": { "...same StickConfig shape..." },
  "left_trigger": {
    "inner_deadzone": 0.03,
    "outer_deadzone": 0.95,
    "response_curve": "linear",
    "curve_exponent": 1.0,
    "hair_trigger_enabled": false,
    "hair_trigger_threshold": 0.35
  },
  "right_trigger": { "...same TriggerConfig shape..." },
  "rocket_league": {
    "controller_deadzone": 0.05,
    "dodge_deadzone": 0.65,
    "steering_sensitivity": 1.3,
    "aerial_sensitivity": 1.3
  }
}
```

### Enum Values
- `inner_shape`: `"none" | "circle" | "cross" | "square" | "hybrid"`
- `outer_shape`: `"circle" | "square" | "cross"`
- `square_algorithm`: `"radial_stretch" | "fernandez_guasti" | "elliptical_grid"`
- `anti_deadzone_shape`: `"circle" | "cross"`
- `response_curve`: `"linear" | "aggressive" | "relaxed" | "wide" | "extra_wide" | "power" | "custom_spline"`
- `outer_ring.binding`: `"none" | "btn_l3" | "btn_r3" | "btn_south" | "btn_east" | "btn_west" | "btn_north" | "btn_lb" | "btn_rb"`

---

## 4. Daemon REST & WebSocket API

Base URL: `http://127.0.0.1:47321` (env: `CONTROLLED_PORT`, default `47321`).

### REST Endpoints
- `GET /api/health` -> `{ "status": "ok", "version": "0.2.0", "os": "linux" }`
- `GET /api/driver/status` ->
  ```json
  {
    "platform": "linux",
    "uinput_available": true,
    "uinput_writable": true,
    "evdev_readable": true,
    "virtual_device_active": true,
    "virtual_device_name": "Controlled Virtual Gamepad",
    "active_device_id": "simulator",
    "exclusive_grab": false,
    "warnings": [],
    "setup_command": "sudo ./scripts/install-linux-udev.sh",
    "engine_scheduling": "SCHED_RR 10 (rtkit)"
  }
  ```
  `engine_scheduling` (optional) is the scheduling class the real-time engine thread obtained.
- `GET /api/devices` -> `{ "devices": [{ "id": "...", "name": "...", "path": "...", "vendor_id": 0, "product_id": 0, "is_simulator": false, "grabbed": false, "connected": true }] }`
- `POST /api/devices/select` -> body `{ "device_id": "...", "exclusive_grab": true }` -> returns updated driver status
- `POST /api/driver/virtual` -> body `{ "enabled": true }` -> starts/stops virtual gamepad output
- `POST /api/simulator/input` -> body `{ "left_x": 0.0, "left_y": 0.0, "right_x": 0.0, "right_y": 0.0, "left_trigger": 0.0, "right_trigger": 0.0 }` -> injects synthetic stick/trigger input when simulator mode is active
- `GET /api/profiles` -> `{ "profiles": [Profile...], "active_profile_id": "..." }`
- `GET /api/profiles/:id` -> `Profile`
- `POST /api/profiles` -> body `Profile` -> creates/saves profile, returns `Profile`
- `PUT /api/profiles/:id` -> body `Profile` -> updates profile (and live-applies if active!), returns `Profile`
- `DELETE /api/profiles/:id` -> deletes profile
- `POST /api/profiles/:id/activate` -> activates profile immediately in the real-time loop
- `POST /api/profiles/import/vdf` -> body `{ "vdf_text": "...", "name": "Imported Steam Config" }` -> parses Steam `.vdf` and returns `Profile`
- `GET /api/profiles/:id/export/vdf` -> returns `{ "vdf_text": "..." }`
- `GET /api/game-setup` -> Rocket League / Steam / Proton duplicate-controller report:
  `{ supported, app_id, game, launch_options, hidden_devices[], steam: { root, running, flatpak, accounts[] } | null, game_running: { pids[], env_ok, except, ignore, physical_handles[] } | null, steam_virtual_pads[], checks: [{ id, level: "ok"|"info"|"warn"|"error", title, detail }], ok, can_apply }`.
  `launch_options` is the full Steam launch-option string (`SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045e/0x028e … %command%`).
- `POST /api/game-setup/apply` -> body `{ "restart_steam": false, "disable_steam_input": true }` -> writes the launch options (and `UseSteamControllerConfig "0"`) into every Steam account's `localconfig.vdf` that owns the game, with a timestamped backup. `409` if Steam or the game is running (unless `restart_steam`, which runs `steam -shutdown`, writes, and starts Steam again). Returns `{ status, result: { updated[], backups[], launch_options, steam_restarted }, report }`.
  `report.proton_hook` is true when every Proton install carries the controller hook below, which makes launch options unnecessary.
- `GET /api/settings` -> `{ launch_at_login, autostart_supported, start_in_background, disable_steam_input, routes: [{ process, profile }] | null, steam: { steam_found, steam_running, flatpak, proton: [{ name, installed }], games: [{ app_id, name, steam_input_off }], pending, running_games: [{ app_id, name, physical_nodes[] }], errors[] } }`.
- `PUT /api/settings` -> any subset of `{ launch_at_login, start_in_background, disable_steam_input, routes }`; unknown keys are `422`. Applies immediately and returns the same shape as `GET`. `disable_steam_input` (default `true`) manages a block in each Proton `user_settings.py`, writes per-game `UseSteamControllerConfig "0"` while Steam is closed (the daemon retries every 5 s), and keeps guide-button chords off the virtual pad for Sony / Nintendo controllers.
  On Linux, `routes` is an ordered list of executable patterns and existing profile IDs. The first running match overrides the saved selection temporarily. An empty array disables routing. Blank patterns, duplicate patterns and missing profiles return `400`. Other platforms report `null`.
- `POST /api/steam-input/restart` -> body `{ "confirm": true }` -> exits Steam, writes pending per-game settings, starts Steam again. `409` while a Steam game runs.

### WebSocket Telemetry (`ws://127.0.0.1:47321/ws/telemetry`)
Server pushes JSON frames at ~60Hz (or on change) + accepts incoming simulator/config messages:

Server -> Client frame:
```json
{
  "type": "telemetry",
  "timestamp_ms": 1700000000000,
  "device_id": "simulator",
  "poll_rate_hz": 1000.0,
  "input_rate_hz": 250.0,
  "latency_us": 42,
  "left_stick": {
    "raw": { "x": 0.5, "y": 0.5 },
    "calibrated": { "x": 0.5, "y": 0.5 },
    "output": { "x": 0.71, "y": 0.71 },
    "outer_ring_active": false,
    "rl": {
      "steer": 0.89,
      "aerial_yaw": 0.89,
      "aerial_pitch": 0.89,
      "will_dodge": true,
      "dodge_type": "diagonal_front_right",
      "diagonal_saturation": 0.89
    }
  },
  "right_stick": { "...same..." },
  "left_trigger": { "raw": 0.0, "output": 0.0 },
  "right_trigger": { "raw": 0.0, "output": 0.0 }
}
```

A server message `{ "type": "profile_routed" }` signals an automatic change. Refresh `GET /api/profiles` to get the current selection.

Client -> Server messages over the same WebSocket (low-latency live tuning):
- `{ "type": "set_simulator_input", "left_x": 0.4, "left_y": 0.8, "right_x": 0.0, "right_y": 0.0, "left_trigger": 0.0, "right_trigger": 0.0 }`
- `{ "type": "update_active_profile", "profile": { ...Profile... } }` accepts optional `only_if_active: true` to save delayed edits without reactivating a previous profile.
