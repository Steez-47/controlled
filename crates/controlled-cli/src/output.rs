//! Human-readable rendering (ANSI colour only on a TTY, honouring `NO_COLOR`).

use std::fmt::Write as _;
use std::io::IsTerminal;

use crate::client::{Device, DriverStatus, Health, ProfilesResponse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    color: bool,
}

impl Style {
    pub fn plain() -> Self {
        Self { color: false }
    }

    /// Colour when stdout is a terminal, `NO_COLOR` is unset and not disabled by flag.
    pub fn detect(no_color_flag: bool) -> Self {
        let color = !no_color_flag
            && std::env::var_os("NO_COLOR").is_none()
            && std::io::stdout().is_terminal();
        Self { color }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn green(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.paint("36", s)
    }

    fn flag(&self, ok: bool) -> String {
        if ok {
            self.green("yes")
        } else {
            self.red("no")
        }
    }
}

/// `controlled status`.
pub fn format_status(
    health: &Health,
    status: &DriverStatus,
    active_profile: Option<&str>,
    url: &str,
    st: &Style,
) -> String {
    let mut s = String::new();
    let daemon = if health.status == "ok" {
        st.green("● running")
    } else {
        st.yellow(&format!("● {}", health.status))
    };
    let _ = writeln!(
        s,
        "{} {daemon}  v{} on {} ({url})",
        st.bold("Controlled daemon"),
        health.version,
        health.os
    );
    let _ = writeln!(s);

    let vdev = if status.virtual_device_active {
        format!("{} {}", st.green("● active"), status.virtual_device_name)
    } else {
        st.yellow("○ inactive")
    };
    let _ = writeln!(s, "  Virtual gamepad   {vdev}");
    let device = if status.active_device_id.is_empty() {
        st.dim("none")
    } else {
        st.cyan(&status.active_device_id)
    };
    let _ = writeln!(s, "  Input device      {device}");
    let grab = if status.exclusive_grab {
        st.green("exclusive (EVIOCGRAB)")
    } else {
        st.dim("shared")
    };
    let _ = writeln!(s, "  Grab              {grab}");
    if let Some(p) = active_profile {
        let _ = writeln!(s, "  Active profile    {}", st.bold(p));
    }

    let _ = writeln!(s, "  Platform          {}", status.platform);
    if status.platform == "linux"
        || (status.vigembus_available.is_none() && status.hidhide_available.is_none())
    {
        let _ = writeln!(
            s,
            "  uinput            available {}  writable {}   evdev readable {}",
            st.flag(status.uinput_available),
            st.flag(status.uinput_writable),
            st.flag(status.evdev_readable)
        );
    }
    if let Some(v) = status.vigembus_available {
        let _ = writeln!(s, "  ViGEmBus          {}", st.flag(v));
    }
    if let Some(h) = status.hidhide_available {
        let _ = writeln!(s, "  HidHide           {}", st.flag(h));
    }
    if let Some(sched) = &status.engine_scheduling {
        let realtime = sched.starts_with("SCHED_RR") || sched.starts_with("SCHED_FIFO");
        let _ = writeln!(s, "  Engine thread     {}", if realtime { st.green(sched) } else { st.dim(sched) });
    }

    if !status.warnings.is_empty() {
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "  {}",
            st.yellow(&format!("Warnings ({}):", status.warnings.len()))
        );
        for w in &status.warnings {
            let _ = writeln!(s, "    ⚠ {w}");
        }
    }
    let needs_setup = !status.warnings.is_empty()
        || (status.platform == "linux" && !(status.uinput_writable && status.evdev_readable));
    if needs_setup && !status.setup_command.is_empty() {
        let _ = writeln!(s);
        let _ = writeln!(s, "  Setup hint: {}", st.bold(&status.setup_command));
    }
    s
}

fn hex_id(v: u16) -> String {
    format!("{v:04x}")
}

/// `controlled devices`.
pub fn format_devices(devices: &[Device], status: Option<&DriverStatus>, st: &Style) -> String {
    let mut s = String::new();
    if devices.is_empty() {
        let _ = writeln!(s, "No controllers detected.");
        return s;
    }
    let active = status.map(|x| x.active_device_id.as_str()).unwrap_or("");
    let id_w = devices.iter().map(|d| d.id.len()).max().unwrap_or(2).max(2);
    let name_w = devices
        .iter()
        .map(|d| d.name.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let _ = writeln!(
        s,
        "  {}",
        st.bold(&format!(
            "{:<id_w$}  {:<name_w$}  {:<9}  {:<9}  PATH",
            "ID", "NAME", "VID:PID", "STATE"
        ))
    );
    for d in devices {
        let marker = if d.id == active {
            st.green("●")
        } else {
            " ".into()
        };
        let vidpid = if d.is_simulator {
            "simulator".to_string()
        } else {
            format!("{}:{}", hex_id(d.vendor_id), hex_id(d.product_id))
        };
        let state = match (d.connected, d.grabbed) {
            (false, _) => st.red(&format!("{:<9}", "offline")),
            (true, true) => st.green(&format!("{:<9}", "grabbed")),
            (true, false) => format!("{:<9}", "ready"),
        };
        let name_pad = name_w - d.name.chars().count() + d.name.len();
        let _ = writeln!(
            s,
            "{marker} {:<id_w$}  {:<name_pad$}  {vidpid:<9}  {state}  {}",
            d.id,
            d.name,
            st.dim(&d.path)
        );
    }
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "{}",
        st.dim("Select with: controlled devices --select <ID> [--grab]")
    );
    s
}

/// `controlled profiles list`.
/// Human-readable `/api/game-setup` report.
pub fn format_game_setup(r: &serde_json::Value, st: &Style) -> String {
    let mut out = String::new();
    let game = r["game"].as_str().unwrap_or("Rocket League");
    let ok = r["ok"].as_bool().unwrap_or(false);
    out.push_str(&format!(
        "{} {}\n",
        st.bold(&format!("{game} setup:")),
        if ok { st.green("OK, the game sees only the virtual pad") } else { st.yellow("needs attention") }
    ));
    for c in r["checks"].as_array().into_iter().flatten() {
        let title = c["title"].as_str().unwrap_or_default();
        let mark = match c["level"].as_str() {
            Some("ok") => st.green("✓"),
            Some("warn") => st.yellow("!"),
            Some("error") => st.red("✗"),
            _ => st.cyan("i"),
        };
        out.push_str(&format!("  {mark} {title}\n"));
        if let Some(d) = c["detail"].as_str().filter(|d| !d.is_empty() && c["level"] != "ok") {
            out.push_str(&format!("    {}\n", st.dim(d)));
        }
    }
    if let Some(opts) = r["launch_options"].as_str() {
        out.push_str(&format!("\n{}\n  {opts}\n", st.bold("Steam launch options:")));
    }
    if !ok && r["can_apply"].as_bool() == Some(true) {
        out.push_str(&format!(
            "\n{}\n",
            st.dim("Fix: `controlled rl-setup --apply` (Steam closed) or `controlled rl-setup --apply --restart-steam`.")
        ));
    }
    out
}

pub fn format_profiles(resp: &ProfilesResponse, st: &Style) -> String {
    let mut s = String::new();
    if resp.profiles.is_empty() {
        let _ = writeln!(s, "No profiles.");
        return s;
    }
    let id_w = resp
        .profiles
        .iter()
        .map(|p| p.id.len())
        .max()
        .unwrap_or(2)
        .max(2);
    let name_w = resp
        .profiles
        .iter()
        .map(|p| p.name.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let _ = writeln!(
        s,
        "  {}",
        st.bold(&format!(
            "{:<id_w$}  {:<name_w$}  DESCRIPTION",
            "ID", "NAME"
        ))
    );
    for p in &resp.profiles {
        let is_active = p.id == resp.active_profile_id;
        let marker = if is_active {
            st.green("●")
        } else {
            " ".into()
        };
        let id = format!("{:<id_w$}", p.id);
        let id = if is_active { st.bold(&id) } else { id };
        let desc = if p.description.is_empty() {
            String::new()
        } else {
            format!("  {}", st.dim(&p.description))
        };
        let pad = name_w.saturating_sub(p.name.chars().count());
        let name = if desc.is_empty() {
            p.name.clone()
        } else {
            format!("{}{}", p.name, " ".repeat(pad))
        };
        let _ = writeln!(s, "{marker} {id}  {name}{desc}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ProfileSummary;

    fn status() -> DriverStatus {
        DriverStatus {
            platform: "linux".into(),
            uinput_available: true,
            uinput_writable: false,
            evdev_readable: true,
            virtual_device_active: false,
            virtual_device_name: "Controlled Virtual Gamepad".into(),
            active_device_id: "simulator".into(),
            exclusive_grab: false,
            warnings: vec!["/dev/uinput is not writable".into()],
            setup_command: "sudo ./scripts/install-linux-udev.sh".into(),
            ..Default::default()
        }
    }

    #[test]
    fn status_summary() {
        let h = Health {
            status: "ok".into(),
            version: "0.1.0".into(),
            os: "linux".into(),
        };
        let out = format_status(
            &h,
            &status(),
            Some("rl-pro-square"),
            "http://127.0.0.1:47321",
            &Style::plain(),
        );
        assert!(out.contains("● running"), "{out}");
        assert!(out.contains("Virtual gamepad   ○ inactive"));
        assert!(out.contains("Input device      simulator"));
        assert!(out.contains("Active profile    rl-pro-square"));
        assert!(out.contains("⚠ /dev/uinput is not writable"));
        assert!(out.contains("Setup hint: sudo ./scripts/install-linux-udev.sh"));
        assert!(!out.contains('\x1b'));
    }

    #[test]
    fn healthy_status_has_no_setup_hint() {
        let h = Health {
            status: "ok".into(),
            version: "0.1.0".into(),
            os: "linux".into(),
        };
        let mut st = status();
        st.uinput_writable = true;
        st.virtual_device_active = true;
        st.warnings.clear();
        let out = format_status(&h, &st, None, "u", &Style::plain());
        assert!(out.contains("● active Controlled Virtual Gamepad"));
        assert!(!out.contains("Setup hint"));
    }

    #[test]
    fn profile_list_marks_active() {
        let resp = ProfilesResponse {
            profiles: vec![
                ProfileSummary {
                    id: "rl-native-cross".into(),
                    name: "RL Native".into(),
                    ..Default::default()
                },
                ProfileSummary {
                    id: "rl-pro-square".into(),
                    name: "RL Pro Square".into(),
                    ..Default::default()
                },
            ],
            active_profile_id: "rl-pro-square".into(),
        };
        let out = format_profiles(&resp, &Style::plain());
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[1].starts_with("  rl-native-cross"));
        assert!(lines[2].starts_with("● rl-pro-square"));
    }

    #[test]
    fn device_table() {
        let devs = vec![
            Device {
                id: "simulator".into(),
                name: "Simulator".into(),
                is_simulator: true,
                connected: true,
                ..Default::default()
            },
            Device {
                id: "event7".into(),
                name: "Sony DualSense™".into(),
                path: "/dev/input/event7".into(),
                vendor_id: 0x054c,
                product_id: 0x0ce6,
                grabbed: true,
                connected: true,
                ..Default::default()
            },
        ];
        let out = format_devices(&devs, Some(&status()), &Style::plain());
        assert!(out.contains("● simulator"), "{out}");
        assert!(out.contains("054c:0ce6"));
        assert!(out.contains("grabbed"));
        assert_eq!(
            format_devices(&[], None, &Style::plain()),
            "No controllers detected.\n"
        );
    }
}
