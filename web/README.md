# Controlled — Deadzone Studio

Vite + React 19 + TypeScript + Tailwind v4 frontend for the Controlled daemon and Tauri desktop app. The desktop window uses bundled assets and a loopback connection to the controller engine.

```bash
npm ci
npm run desktop  # build the UI and open a Tauri window
npm run desktop:build  # Linux AppImage
npm run dev      # http://localhost:5173 — proxies /api and /ws to 127.0.0.1:47321
npm test         # Vitest: math unit tests + Rust parity golden vectors
npm run build    # tsc -b && vite build → web/dist (served by controlled-daemon)
```

The daemon port can be overridden with `CONTROLLED_PORT=…` (dev proxy) or
`?daemon=http://host:port` in the URL. Deep links: `?view=left|right|both&tab=deadzones|curves|calibration|triggers`.

## Input modes
1. **Daemon live hardware.** Telemetry arrives at 60 Hz over `/ws/telemetry`. Profile edits go out as `update_active_profile`, and Save persists them with `PUT /api/profiles/:id`.
2. **Canvas drag / snap / sweep.** These send `set_simulator_input`, so the daemon's virtual pad moves too.
3. **Browser Gamepad API.** Used when the daemon is offline. All math then runs in the TS mirror (`src/math/`).

## Math parity
`src/math/` mirrors `crates/controlled-math` exactly. `src/math/rust-parity.test.ts`
checks the TS mirror against golden vectors produced by the real Rust crate. To regenerate them
after a math change:

```bash
./web/scripts/parity/regen.sh
```
