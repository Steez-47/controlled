<img src="assets/icon.svg" width="96" height="96" alt="Controlled logo">

# Controlled — Desktop controller studio

Tune gamepad deadzones, response curves and calibration in a lightweight Tauri 2 desktop app. Controlled runs its Rust virtual controller engine locally, with a shared React interface for desktop and browser use. Steam is optional.

## Download for Linux x86_64

[Download Controlled.AppImage](https://github.com/Steez-47/controlled/releases/latest/download/Controlled-x86_64.AppImage) · [Release notes and SHA-256 checksum](https://github.com/Steez-47/controlled/releases/latest)

Save the AppImage somewhere writable by your user. For a physical controller, follow the [one-time permissions setup](#1-linux-permissions-one-time-setup-for-physical-controllers) below. Then run these commands in the download folder.

```bash
chmod +x Controlled-x86_64.AppImage
./Controlled-x86_64.AppImage
```

Controlled disables Steam Input for games by default to avoid duplicate input. See [Steam settings](#4-steam-input-and-double-input) for what changes and how to undo it.

## Features

- **Full Steam Input Deadzone Parity & Extensions (`crates/controlled-math`)**
  - Inner deadzones: `None`, `Circle` (radial), `Cross` (independent X/Y axial), `Square` (Chebyshev), and `Hybrid` (radial inner + tunable cardinal axial snap).
  - Outer boundary mapping (Circle → Square / Squircle): `Radial Stretch` (Steam/Durazno), smooth $C^\infty$ **Fernández-Guasti Squircle**, and `Elliptical Grid` with continuous `0–100%` squareness.
  - Anti-Deadzone (`Circle` & `Cross` — cancels Rocket League's native cross deadzone) + Anti-Deadzone Buffer.
  - Response curves: `Linear`, `Aggressive`, `Relaxed`, `Wide`, `Extra Wide`, custom `Power`, and draggable **Fritsch-Carlson monotone cubic spline**.
  - Per-side hardware calibration, drift zeroing, thumb-angle rotation (`rotation_deg`), X/Y scaling, invert/swap, Outer Ring virtual button binding, and hair-trigger L2/R2 curves.
  - Built-in **Steam Input `.vdf`** import & export.
- **Native Virtual Controller & HID Drivers (`crates/controlled-driver`, `crates/controlled-hid`)**
  - **Linux:** Physical controller capture via `evdev` with toggleable exclusive grab (`EVIOCGRAB`), `/dev/uinput` Xbox 360 virtual gamepad (`045e:028e`) running at ~1000 Hz, `/sys/class/hidraw` scanner, raw USB/BT parsers & lightbar/rumble output reports (DualSense, DualSense Edge, DS4, Switch Pro), and `EVIOCSABS` kernel `flat`/`fuzz` deadzone stripper.
  - **Windows:** Conditional-compiled ViGEmBus + HidHide + XInput backend architecture + PowerShell driver setup helper.
- **Software stick drift mitigation (Stick Drift Fix tab)**
  - Per-stick levels `Off / Light / Medium / Strong / Maximum`, or an 8-second drift test that tunes the settings to your sticks.
  - For partial steering in Trackmania, start with **Light** on the left stick. It holds each axis independently within 0.7% after smoothing, with no rest lock or spike delay. **Medium** adds a 10% rest lock. Reduce **Hold steady** if fine corrections feel sticky.
  - Spike filter, auto re-centring (full range kept), jitter smoothing that leaves large movements alone, hold-steady, and a rest lock with hysteresis. Applies to every profile; stored in `anti-drift.json`.
- **Steam Action Layers & Mode Shifts (`crates/controlled-layers`)**
  - Hold/Toggle/Chord/Trigger/Outer-Ring layers (e.g., Ground Dribble Cross → Hold Air Roll → Aerial FG-Squircle with smooth `blend_ms` interpolation), Dual-Stage Hip-Fire triggers, and button remapping/turbo.
- **Rocket League Mechanics Coach & CLI Auto-Switcher (`crates/controlled-rl-coach`, `crates/controlled-cli`)**
  - Speedflip, Half-Flip, Stall, 72-sector 360° circularity/drift, and USB polling-rate diagnostics.
  - `controlled watch` automatically detects `RocketLeague.exe` (native or Proton/Wine via `/proc`), activates your RL profile, and reverts when the game closes.
- **Steam Input off, for every game (`crates/controlled-daemon/src/steam_input.rs`)**
  - One setting (UI → *Settings*, on by default) disables Steam Input for every game and hides the physical controller from Proton, which fixes double input in games such as Trackmania.
  - PS-button media shortcuts keep working.
- **Quiet start and start at login** (UI → *Settings*).
- **Rocket League / Steam / Proton setup (`crates/controlled-daemon/src/game_setup.rs`)**
  - Detects when the game would see a **second controller** (the raw pad via `/dev/hidraw`, or Steam Input's own virtual pad), which is what makes Start/Options open a split-screen player.
  - One click (UI → *Rocket League Setup*, or `controlled rl-setup --apply`) writes launch options that allow only the virtual pad (`SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045e/0x028e …`) and disables per-game Steam Input, with a backup of `localconfig.vdf`.
  - While the game runs, inspects its processes' environment and open device nodes to confirm it only sees `Controlled Virtual Gamepad`.
- **Interactive Deadzone Studio UI (`web/`)**
  - Live dual-stick high-DPI Canvas visualizers with warped coordinate grids & Rocket League Dodge/Flip overlays.
  - **RL Mechanics Trainer & Circularity Lab** (Speedflip Trainer, Half-Flip/Stall Drill, 72-sector Polar Circularity Lab with 1-click calibration apply, Polling Oscilloscope).
  - **Pro Presets, A/B Profile Comparator & 2D Jacobian Gain Heatmap** (17 curated profiles, synchronized side-by-side comparison + 17×17 difference vector field).
  - 12 built-in daemon presets, including *In-Game Deadzone Canceller*, *Aerial Precision*, *Diagonal Lock (Speedflip / Wavedash)*, *Fast Response* and *Vertical Drift Rescue*. New built-ins are added to existing installs automatically; deleted ones stay deleted.

## Quick Start

### 1. Linux Permissions (One-Time Setup for Physical Controllers)
```bash
sudo ./scripts/install-linux-udev.sh
```
*(Windows: run `scripts/install-windows-drivers.ps1` to verify/install ViGEmBus and HidHide.)*

### 2. Run the desktop app on Linux

Use current stable Rust, Node.js 24 or newer, npm, GTK 3, WebKitGTK 4.1 development headers and the Tauri Linux build dependencies. Packaging also needs patchelf. On Fedora the WebKitGTK development package is `webkit2gtk4.1-devel`. The installer uses Python 3.

```bash
npm ci --prefix web
npm run desktop --prefix web
```

To build the portable app and install a user-writable copy with its own launcher and SVG icon, run the following from the repository root.

```bash
npm run desktop:build --prefix web
./scripts/install-desktop.sh target/release/bundle/appimage/Controlled_0.2.0_amd64.AppImage
```

Open **Controlled** in your applications menu. The desktop app uses the existing profiles, drift settings and Steam preferences. It starts the engine on `127.0.0.1:47321` (override with `CONTROLLED_PORT`) or attaches to a running daemon. By default, closing the app stops only an engine it started. Enable **Settings → Startup and window → Minimize to the taskbar when I close the window** to keep it running after clicking × or pressing Alt+F4. Use **Quit** in the title bar to exit. A second launch brings the window forward.

**Settings → Application routing** pairs Linux executables with saved profiles. For example, add `RocketLeague.exe` and `Trackmania.exe` with different profiles. Names are case-insensitive and work through Proton and Wine. The daemon checks running processes once a second while rules exist, including when the window is minimized or hidden. If several games run, the highest entry wins. Use the up arrow to change priority. After two scans without a match, the previous manual profile returns. Selecting a profile manually overrides the current match until the next transition. If you run a standalone daemon, update it too and avoid running a separate `controlled watch` service for the same games.

**Settings → Updates → Check & install** downloads a newer signed stable release from GitHub. No account or GitHub CLI is needed. Quit and reopen Controlled to use an installed update. **Automatically install updates** checks immediately, then daily while running, catching up on launch and retrying failures after an hour. **Use nightly builds** switches to previews. Returning to stable waits for a newer release. Both options start off on a fresh install. Browser and unpackaged builds have no installer. See [release setup](docs/NIGHTLIES.md) for publishing.

#### Browser or standalone daemon
```bash
# Build the Deadzone Studio UI (served directly by controlled-daemon)
cd web && npm install && npm run build && cd ..

# Run the daemon (spawns the virtual gamepad; --open also opens the studio)
cargo run --release -p controlled-daemon -- --open
```
Open **http://127.0.0.1:47321** in your browser.

### 3. CLI & Automatic Rocket League Profile Switching
```bash
cargo run -p controlled-cli -- status
cargo run -p controlled-cli -- profiles list
cargo run -p controlled-cli -- watch --rule RocketLeague.exe=rl-pro-square --fallback rl-native-cross
cargo run -p controlled-cli -- benchmark --seconds 5
```

### 4. Steam Input and double input
Exclusive grab hides only the controller's evdev node. Proton also opens PlayStation pads through `/dev/hidraw`, so a game reads the raw pad *and* the virtual one, and every press arrives twice. **Settings → Turn off Steam Input in games** (on by default; note that the daemon writes to your Steam folders) fixes that in two reversible steps:

- A managed block in each Proton install's `user_settings.py` hides the physical controller from every Proton game, from its next launch, only while the virtual pad exists. Your own settings in that file are kept.
- Per-game Steam Input is set to *Disabled* in each account's `localconfig.vdf` (backed up first) as soon as Steam is closed, or immediately via **Restart Steam to apply now**.

Turning the setting off removes the block and restores the previous per-game values. Native Linux games are not covered by the Proton hook; use the launch options from the Rocket League Setup tab for those.

Media controls stay: PS + left stick up/down (volume), left/right (track), click (play/pause) are Steam's own shortcuts. While PS is held, the virtual pad reports no sticks or buttons, so Steam runs each shortcut once and the game ignores it.

### 5. Start quietly and at login
**Settings → Start Controlled when I log in** writes `~/.config/autostart/controlled.desktop`. **Start quietly at login** keeps the desktop window hidden until you click the app icon. Existing standalone daemon login entries are preserved. To switch one to the AppImage, stop the standalone daemon, launch the AppImage and toggle the login setting off and back on. `--background` forces a quiet start from the command line.

### 6. Rocket League under Steam (Proton): avoid the duplicate controller
Exclusive grab hides only the controller's evdev node. Proton also opens PlayStation pads through `/dev/hidraw`, and with Steam Input on Steam adds its own virtual pad, so the game sees two controllers (Start on the raw one joins a split-screen player). Fix it once:
```bash
cargo run -p controlled-cli -- rl-setup                          # check
cargo run -p controlled-cli -- rl-setup --apply --restart-steam  # exit Steam, write launch options, restart Steam
```
or use the **Rocket League Setup** tab. The launch options work whether Steam Input is on or off.

### 7. Systemd User Service & Desktop Launcher
- Service unit: [systemd/controlled-daemon.service](systemd/controlled-daemon.service) & [systemd/controlled-watch.service](systemd/controlled-watch.service)
- Desktop entry: [assets/controlled.desktop](assets/controlled.desktop)

## Latency notes
- The engine thread asks rtkit for `SCHED_RR 10` (below PipeWire's audio threads) and sets 1 ns timer slack; a `RLIMIT_RTTIME` watchdog demotes it if it ever spins. Check with `controlled status` (`engine_scheduling`); opt out with `CONTROLLED_REALTIME=0`.
- The pipeline only runs when input changes or a profile is swapped in, and the input/output paths reuse buffers (no per-frame allocation).
- The Driver drawer shows *Controller reports* (changed input frames per second from the physical pad) next to the engine loop rate and end-to-end latency.

## Verification Commands
```bash
npm ci --prefix web && npm run build --prefix web
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
npm test --prefix web
```
