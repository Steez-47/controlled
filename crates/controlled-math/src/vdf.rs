//! Steam Input controller-layout `.vdf` (KeyValues) parser & exporter.
//!
//! Import is best-effort: Steam layouts store joystick settings inside
//! `"group"` blocks (`"mode" "joystick_move"` / `"joystick_camera"`), and the
//! preset's `"group_source_bindings"` maps group ids to physical sources such
//! as `"left_joystick active"`. We read those, then fall back to mode-based
//! guessing, then to any bare `"settings"` block.
//!
//! Numeric radii may be stored either on Steam's `0..32767` integer scale or as
//! `0..1` floats; values `> 1.5` are treated as integer scale.
//!
//! Export writes Steam's own keys plus `controlled_*` extension keys (which
//! Steam ignores) so a Controlled profile round-trips losslessly.

use std::fmt::Write as _;

use thiserror::Error;

use crate::types::{
    AntiDeadzoneShape, CurveMode, DeadzoneRescale, InnerShape, OuterRingBinding, OuterShape, Profile, ResponseCurve,
    SplinePoint, SquareAlgorithm, StickConfig, TriggerConfig,
};

/// Steam's full-scale integer axis value.
pub const STEAM_AXIS_MAX: f64 = 32767.0;

#[derive(Debug, Error, PartialEq)]
pub enum VdfError {
    #[error("unexpected end of input")]
    UnexpectedEof,
    #[error("unexpected '{0}' at line {1}")]
    Unexpected(String, usize),
    #[error("unterminated string starting at line {0}")]
    UnterminatedString(usize),
    #[error("no Steam Input joystick settings found in VDF")]
    NoJoystickSettings,
}

/// A KeyValues node.
#[derive(Debug, Clone, PartialEq)]
pub enum VdfValue {
    Str(String),
    Block(Vec<(String, VdfValue)>),
}

impl VdfValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            VdfValue::Str(s) => Some(s),
            VdfValue::Block(_) => None,
        }
    }

    pub fn as_block(&self) -> Option<&[(String, VdfValue)]> {
        match self {
            VdfValue::Block(b) => Some(b),
            VdfValue::Str(_) => None,
        }
    }

    /// First child with the given (case-insensitive) key.
    pub fn get(&self, key: &str) -> Option<&VdfValue> {
        self.as_block()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    /// All children with the given key.
    pub fn get_all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a VdfValue> + 'a {
        self.as_block()
            .unwrap_or(&[])
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, VdfError> {
    let mut out = Vec::new();
    let mut chars = src.chars().peekable();
    let mut line = 1usize;
    while let Some(&c) = chars.peek() {
        match c {
            '\n' => {
                line += 1;
                chars.next();
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            '/' => {
                chars.next();
                if chars.peek() == Some(&'/') {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            line += 1;
                            break;
                        }
                    }
                } else {
                    return Err(VdfError::Unexpected("/".into(), line));
                }
            }
            '{' => {
                chars.next();
                out.push((Tok::Open, line));
            }
            '}' => {
                chars.next();
                out.push((Tok::Close, line));
            }
            '[' => {
                // Platform conditional like [$WIN32] — skip.
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            '"' => {
                let start = line;
                chars.next();
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some('\\') => s.push('\\'),
                            Some('"') => s.push('"'),
                            Some(o) => {
                                s.push('\\');
                                s.push(o);
                            }
                            None => break,
                        },
                        '\n' => {
                            line += 1;
                            s.push('\n');
                        }
                        o => s.push(o),
                    }
                }
                if !closed {
                    return Err(VdfError::UnterminatedString(start));
                }
                out.push((Tok::Str(s), start));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                out.push((Tok::Str(s), line));
            }
        }
    }
    Ok(out)
}

/// Parse VDF text into a root block (a list of top-level key/value pairs).
pub fn parse_vdf(src: &str) -> Result<VdfValue, VdfError> {
    let toks = tokenize(src)?;
    let mut pos = 0usize;
    let root = parse_block(&toks, &mut pos, true)?;
    Ok(VdfValue::Block(root))
}

fn parse_block(toks: &[(Tok, usize)], pos: &mut usize, top: bool) -> Result<Vec<(String, VdfValue)>, VdfError> {
    let mut items = Vec::new();
    loop {
        let Some((tok, line)) = toks.get(*pos) else {
            return if top { Ok(items) } else { Err(VdfError::UnexpectedEof) };
        };
        match tok {
            Tok::Close => {
                if top {
                    return Err(VdfError::Unexpected("}".into(), *line));
                }
                *pos += 1;
                return Ok(items);
            }
            Tok::Open => return Err(VdfError::Unexpected("{".into(), *line)),
            Tok::Str(key) => {
                *pos += 1;
                match toks.get(*pos) {
                    Some((Tok::Str(v), _)) => {
                        *pos += 1;
                        items.push((key.clone(), VdfValue::Str(v.clone())));
                    }
                    Some((Tok::Open, _)) => {
                        *pos += 1;
                        let child = parse_block(toks, pos, false)?;
                        items.push((key.clone(), VdfValue::Block(child)));
                    }
                    Some((Tok::Close, l)) => return Err(VdfError::Unexpected("}".into(), *l)),
                    None => return Err(VdfError::UnexpectedEof),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

fn num(settings: &VdfValue, key: &str) -> Option<f64> {
    settings.get(key)?.as_str()?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn boolean(settings: &VdfValue, key: &str) -> Option<bool> {
    let s = settings.get(key)?.as_str()?.trim().to_ascii_lowercase();
    match s.as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn text<'a>(settings: &'a VdfValue, key: &str) -> Option<&'a str> {
    settings.get(key)?.as_str().map(str::trim)
}

/// Normalize a radius stored either as `0..32767` or `0..1`.
fn radius(v: f64) -> f64 {
    if v.abs() > 1.5 {
        v / STEAM_AXIS_MAX
    } else {
        v
    }
}

/// Normalize a scale that may be a percentage (`100` = 1.0) or a multiplier.
fn scale(v: f64) -> f64 {
    if v.abs() > 4.0 {
        v / 100.0
    } else {
        v
    }
}

fn parse_inner_shape(s: &str) -> Option<InnerShape> {
    Some(match s.to_ascii_lowercase().as_str() {
        // Steam Input numeric convention: 0 = cross, 1 = circle, 2 = square.
        "0" | "cross" | "axial" => InnerShape::Cross,
        "1" | "circle" | "radial" => InnerShape::Circle,
        "2" | "square" => InnerShape::Square,
        "3" | "hybrid" => InnerShape::Hybrid,
        "diamond" => InnerShape::Diamond,
        "ellipse" => InnerShape::Ellipse,
        "superellipse" => InnerShape::Superellipse,
        "none" => InnerShape::None,
        _ => return None,
    })
}

fn inner_shape_steam_code(s: InnerShape) -> &'static str {
    match s {
        InnerShape::Cross => "0",
        InnerShape::Circle | InnerShape::None | InnerShape::Ellipse | InnerShape::Superellipse => "1",
        InnerShape::Square | InnerShape::Diamond => "2",
        InnerShape::Hybrid => "3",
    }
}

fn parse_curve(settings: &VdfValue, cfg_curve: &mut ResponseCurve, cfg_exp: &mut f64) {
    // Explicit Controlled extension wins.
    if let Some(c) = text(settings, "controlled_response_curve").and_then(curve_from_name) {
        *cfg_curve = c;
        if let Some(e) = num(settings, "controlled_curve_exponent") {
            *cfg_exp = e;
        }
        return;
    }
    // Steam: `curve_exponent` is a preset index 0..=5 (5 = custom, see
    // `custom_curve_exponent`); a fractional value is treated as a raw power.
    if let Some(e) = num(settings, "curve_exponent") {
        let is_index = e.fract() == 0.0 && (0.0..=5.0).contains(&e);
        if is_index {
            *cfg_curve = match e as i64 {
                0 => ResponseCurve::Linear,
                1 => ResponseCurve::Aggressive,
                2 => ResponseCurve::Relaxed,
                3 => ResponseCurve::Wide,
                4 => ResponseCurve::ExtraWide,
                _ => ResponseCurve::Power,
            };
        } else {
            *cfg_curve = ResponseCurve::Power;
            *cfg_exp = e;
        }
    }
    if let Some(e) = num(settings, "custom_curve_exponent") {
        if *cfg_curve == ResponseCurve::Power || num(settings, "curve_exponent").is_none() {
            *cfg_curve = ResponseCurve::Power;
            // Steam stores the custom exponent ×100 in some layouts.
            *cfg_exp = if e > 10.0 { e / 100.0 } else { e };
        }
    }
}

fn curve_from_name(s: &str) -> Option<ResponseCurve> {
    serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase())).ok()
}

fn enum_name<T: serde::Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

fn enum_from_name<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase())).ok()
}

/// Apply Steam joystick `settings` keys onto a stick config.
pub fn apply_stick_settings(settings: &VdfValue, c: &mut StickConfig) {
    if let Some(v) = num(settings, "deadzone_inner_radius") {
        c.inner_deadzone = radius(v).clamp(0.0, 0.95);
    }
    if let Some(v) = num(settings, "controlled_inner_deadzone_y") {
        c.inner_deadzone_y = Some(radius(v).clamp(0.0, 0.95));
    }
    if let Some(v) = num(settings, "deadzone_outer_radius") {
        c.outer_deadzone = radius(v).clamp(0.01, 1.5);
    }
    if let Some(s) = text(settings, "controlled_inner_shape").and_then(enum_from_name::<InnerShape>) {
        c.inner_shape = s;
    } else if let Some(s) = text(settings, "deadzone_shape").and_then(parse_inner_shape) {
        c.inner_shape = s;
    }
    if let Some(v) = num(settings, "controlled_axial_deadzone") {
        c.axial_deadzone = radius(v);
    }
    if let Some(v) = num(settings, "controlled_inner_exponent") {
        c.inner_exponent = v.clamp(0.5, 8.0);
    }
    if let Some(m) = text(settings, "controlled_deadzone_rescale").and_then(enum_from_name::<DeadzoneRescale>) {
        c.deadzone_rescale = m;
    }
    if let Some(v) = num(settings, "controlled_cardinal_snap_deg") {
        c.cardinal_snap_deg = v.clamp(0.0, 20.0);
    }
    if let Some(v) = num(settings, "controlled_diagonal_snap_deg") {
        c.diagonal_snap_deg = v.clamp(0.0, 20.0);
    }

    if let Some(s) = text(settings, "controlled_outer_shape").and_then(enum_from_name::<OuterShape>) {
        c.outer_shape = s;
    } else if let Some(sq) = boolean(settings, "output_square_range").or_else(|| boolean(settings, "square_output")) {
        // Steam-style flag that maps the circular gate to a square output.
        c.outer_shape = if sq { OuterShape::Square } else { OuterShape::Circle };
    }
    if let Some(v) = num(settings, "controlled_outer_exponent") {
        c.outer_exponent = v.clamp(1.0, 12.0);
    }
    if let Some(v) = num(settings, "controlled_squareness") {
        c.squareness = v.clamp(0.0, 1.0);
    }
    if let Some(a) = text(settings, "controlled_square_algorithm").and_then(enum_from_name::<SquareAlgorithm>) {
        c.square_algorithm = a;
    }

    if let Some(v) = num(settings, "output_antideadzone_value").or_else(|| num(settings, "anti_deadzone")) {
        c.anti_deadzone = radius(v).clamp(0.0, 0.5);
    }
    if let Some(v) = num(settings, "antideadzone_buffer").or_else(|| num(settings, "anti_deadzone_buffer")) {
        c.anti_deadzone_buffer = radius(v).clamp(0.0, 0.2);
    }
    if let Some(s) = text(settings, "controlled_anti_deadzone_shape").and_then(enum_from_name::<AntiDeadzoneShape>) {
        c.anti_deadzone_shape = s;
    }

    parse_curve(settings, &mut c.response_curve, &mut c.curve_exponent);
    if let Some(m) = text(settings, "controlled_curve_mode").and_then(enum_from_name::<CurveMode>) {
        c.curve_mode = m;
    }
    if let Some(pts) = text(settings, "controlled_spline_points") {
        let parsed: Vec<SplinePoint> = pts
            .split(';')
            .filter_map(|pair| {
                let (x, y) = pair.split_once(',')?;
                Some(SplinePoint::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
            })
            .collect();
        if !parsed.is_empty() {
            c.spline_points = parsed;
        }
    }

    if let Some(v) = num(settings, "horizontal_scale").or_else(|| num(settings, "sensitivity_horiz_scale")) {
        c.horizontal_scale = scale(v);
    }
    if let Some(v) = num(settings, "vertical_scale").or_else(|| num(settings, "sensitivity_vert_scale")) {
        c.vertical_scale = scale(v);
    }
    if let Some(v) = num(settings, "rotation").or_else(|| num(settings, "rotation_deg")) {
        c.rotation_deg = v;
    }
    if let Some(v) = boolean(settings, "invert_x").or_else(|| boolean(settings, "invert_horizontal")) {
        c.invert_x = v;
    }
    if let Some(v) = boolean(settings, "invert_y").or_else(|| boolean(settings, "invert_vertical")) {
        c.invert_y = v;
    }
    if let Some(v) = boolean(settings, "swap_axes").or_else(|| boolean(settings, "controlled_swap_axes")) {
        c.swap_axes = v;
    }

    // Calibration (Controlled extension).
    let cal = &mut c.calibration;
    for (key, slot) in [
        ("controlled_center_x", &mut cal.center_x),
        ("controlled_center_y", &mut cal.center_y),
        ("controlled_scale_pos_x", &mut cal.scale_pos_x),
        ("controlled_scale_neg_x", &mut cal.scale_neg_x),
        ("controlled_scale_pos_y", &mut cal.scale_pos_y),
        ("controlled_scale_neg_y", &mut cal.scale_neg_y),
    ] {
        if let Some(v) = num(settings, key) {
            *slot = v;
        }
    }

    // Outer ring ("edge binding" in Steam).
    if let Some(v) = num(settings, "edge_binding_radius") {
        c.outer_ring.radius = radius(v);
        c.outer_ring.enabled = true;
    }
    if let Some(v) = boolean(settings, "edge_binding_invert") {
        c.outer_ring.invert = v;
    }
    if let Some(v) = boolean(settings, "controlled_outer_ring_enabled") {
        c.outer_ring.enabled = v;
    }
    if let Some(b) = text(settings, "controlled_outer_ring_binding").and_then(enum_from_name::<OuterRingBinding>) {
        c.outer_ring.binding = b;
    }
}

fn apply_trigger_settings(settings: &VdfValue, t: &mut TriggerConfig) {
    if let Some(v) = num(settings, "deadzone_inner_radius").or_else(|| num(settings, "trigger_deadzone_inner")) {
        t.inner_deadzone = radius(v).clamp(0.0, 1.0);
    }
    if let Some(v) = num(settings, "deadzone_outer_radius").or_else(|| num(settings, "trigger_deadzone_outer")) {
        t.outer_deadzone = radius(v).clamp(0.0, 1.0);
    }
    parse_curve(settings, &mut t.response_curve, &mut t.curve_exponent);
    if let Some(v) = num(settings, "adaptive_threshold").or_else(|| num(settings, "hair_trigger_threshold")) {
        t.hair_trigger_threshold = radius(v).clamp(0.0, 1.0);
    }
    if let Some(v) = boolean(settings, "hair_trigger").or_else(|| boolean(settings, "controlled_hair_trigger")) {
        t.hair_trigger_enabled = v;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    LeftStick,
    RightStick,
    LeftTrigger,
    RightTrigger,
}

fn source_from_binding(s: &str) -> Option<Source> {
    let s = s.to_ascii_lowercase();
    let first = s.split_whitespace().next()?;
    Some(match first {
        "left_joystick" | "joystick" | "left_stick" => Source::LeftStick,
        "right_joystick" | "right_stick" | "right_trackpad_as_joystick" => Source::RightStick,
        "left_trigger" => Source::LeftTrigger,
        "right_trigger" => Source::RightTrigger,
        _ => return None,
    })
}

fn find_mappings_root(root: &VdfValue) -> &VdfValue {
    root.get("controller_mappings").unwrap_or(root)
}

/// Parse a Steam `.vdf` controller layout into a [`Profile`].
pub fn import_vdf(src: &str, name: &str) -> Result<Profile, VdfError> {
    let root = parse_vdf(src)?;
    let m = find_mappings_root(&root);

    let mut profile = Profile {
        id: slugify(name),
        name: name.to_string(),
        description: text(m, "description")
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "Imported from Steam Input .vdf".to_string()),
        ..Profile::default()
    };

    // group id -> source, from the first preset that declares bindings.
    let mut bindings: Vec<(String, Source)> = Vec::new();
    for preset in m.get_all("preset") {
        if let Some(gsb) = preset.get("group_source_bindings").and_then(VdfValue::as_block) {
            for (gid, v) in gsb {
                if let Some(src) = v.as_str().and_then(source_from_binding) {
                    if !bindings.iter().any(|(_, s)| *s == src) {
                        bindings.push((gid.clone(), src));
                    }
                }
            }
        }
    }

    let mut found_any = false;
    let mut seen_left = false;
    let mut seen_right = false;
    for group in m.get_all("group") {
        let Some(settings) = group.get("settings") else { continue };
        let id = text(group, "id").unwrap_or("");
        let mode = text(group, "mode").unwrap_or("").to_ascii_lowercase();
        let src = if bindings.is_empty() {
            // No preset bindings: guess from the group mode.
            match mode.as_str() {
                "joystick_move" if !seen_left => Some(Source::LeftStick),
                "joystick_camera" | "joystick_mouse" if !seen_right => Some(Source::RightStick),
                "joystick_move" => Some(Source::RightStick),
                _ => None,
            }
        } else {
            bindings.iter().find(|(gid, _)| gid == id).map(|(_, s)| *s)
        };
        match src {
            Some(Source::LeftStick) if mode.starts_with("joystick") || mode.is_empty() => {
                apply_stick_settings(settings, &mut profile.left_stick);
                seen_left = true;
                found_any = true;
            }
            Some(Source::RightStick) if mode.starts_with("joystick") || mode.is_empty() => {
                apply_stick_settings(settings, &mut profile.right_stick);
                seen_right = true;
                found_any = true;
            }
            Some(Source::LeftTrigger) => apply_trigger_settings(settings, &mut profile.left_trigger),
            Some(Source::RightTrigger) => apply_trigger_settings(settings, &mut profile.right_trigger),
            _ => {}
        }
    }

    if !found_any {
        // Fallback: a bare settings block anywhere (hand-written snippets).
        if let Some(settings) = find_settings_with_joystick_keys(&root) {
            apply_stick_settings(settings, &mut profile.left_stick);
            found_any = true;
        }
    }
    if !found_any {
        return Err(VdfError::NoJoystickSettings);
    }
    Ok(profile)
}

const JOYSTICK_KEYS: &[&str] = &[
    "deadzone_inner_radius",
    "deadzone_outer_radius",
    "deadzone_shape",
    "output_antideadzone_value",
    "antideadzone_buffer",
    "curve_exponent",
];

fn find_settings_with_joystick_keys(v: &VdfValue) -> Option<&VdfValue> {
    if JOYSTICK_KEYS.iter().any(|k| v.get(k).and_then(VdfValue::as_str).is_some()) {
        return Some(v);
    }
    for (_, child) in v.as_block()? {
        if let Some(found) = find_settings_with_joystick_keys(child) {
            return Some(found);
        }
    }
    None
}

/// Turn a human name into a profile id slug.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "imported".into()
    } else {
        out
    }
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn to_steam_int(v: f64) -> i64 {
    (v * STEAM_AXIS_MAX).round() as i64
}

fn fmt_f(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

struct Writer {
    out: String,
    depth: usize,
}

impl Writer {
    fn kv(&mut self, k: &str, v: impl AsRef<str>) {
        let _ = writeln!(self.out, "{}\"{}\"\t\t\"{}\"", "\t".repeat(self.depth), esc(k), esc(v.as_ref()));
    }
    fn open(&mut self, k: &str) {
        let tabs = "\t".repeat(self.depth);
        let _ = writeln!(self.out, "{tabs}\"{}\"\n{tabs}{{", esc(k));
        self.depth += 1;
    }
    fn close(&mut self) {
        self.depth -= 1;
        let _ = writeln!(self.out, "{}}}", "\t".repeat(self.depth));
    }
}

fn curve_steam_index(c: ResponseCurve) -> &'static str {
    match c {
        ResponseCurve::Linear => "0",
        ResponseCurve::Aggressive => "1",
        ResponseCurve::Relaxed => "2",
        ResponseCurve::Wide => "3",
        ResponseCurve::ExtraWide => "4",
        ResponseCurve::Power | ResponseCurve::CustomSpline => "5",
    }
}

fn write_stick(w: &mut Writer, id: u32, mode: &str, c: &StickConfig) {
    w.open("group");
    w.kv("id", id.to_string());
    w.kv("mode", mode);
    w.open("inputs");
    w.close();
    w.open("settings");
    w.kv("deadzone_inner_radius", to_steam_int(c.inner_deadzone).to_string());
    w.kv("deadzone_outer_radius", to_steam_int(c.outer_deadzone).to_string());
    w.kv("deadzone_shape", inner_shape_steam_code(c.inner_shape));
    w.kv("output_antideadzone_value", to_steam_int(c.anti_deadzone).to_string());
    w.kv("antideadzone_buffer", to_steam_int(c.anti_deadzone_buffer).to_string());
    w.kv("curve_exponent", curve_steam_index(c.response_curve));
    if c.response_curve == ResponseCurve::Power {
        w.kv("custom_curve_exponent", fmt_f(c.curve_exponent));
    }
    w.kv("horizontal_scale", fmt_f(c.horizontal_scale));
    w.kv("vertical_scale", fmt_f(c.vertical_scale));
    w.kv("output_square_range", if c.outer_shape == OuterShape::Square { "1" } else { "0" });
    w.kv("rotation", fmt_f(c.rotation_deg));
    w.kv("invert_x", if c.invert_x { "1" } else { "0" });
    w.kv("invert_y", if c.invert_y { "1" } else { "0" });
    w.kv("swap_axes", if c.swap_axes { "1" } else { "0" });
    if c.outer_ring.enabled {
        w.kv("edge_binding_radius", to_steam_int(c.outer_ring.radius).to_string());
        w.kv("edge_binding_invert", if c.outer_ring.invert { "1" } else { "0" });
    }
    // Controlled extension keys (ignored by Steam) for a lossless round trip.
    w.kv("controlled_inner_shape", enum_name(&c.inner_shape));
    if let Some(y) = c.inner_deadzone_y {
        w.kv("controlled_inner_deadzone_y", fmt_f(y));
    }
    w.kv("controlled_axial_deadzone", fmt_f(c.axial_deadzone));
    w.kv("controlled_inner_exponent", fmt_f(c.inner_exponent));
    w.kv("controlled_deadzone_rescale", enum_name(&c.deadzone_rescale));
    w.kv("controlled_cardinal_snap_deg", fmt_f(c.cardinal_snap_deg));
    w.kv("controlled_diagonal_snap_deg", fmt_f(c.diagonal_snap_deg));
    w.kv("controlled_outer_shape", enum_name(&c.outer_shape));
    w.kv("controlled_outer_exponent", fmt_f(c.outer_exponent));
    w.kv("controlled_squareness", fmt_f(c.squareness));
    w.kv("controlled_square_algorithm", enum_name(&c.square_algorithm));
    w.kv("controlled_anti_deadzone_shape", enum_name(&c.anti_deadzone_shape));
    w.kv("controlled_response_curve", enum_name(&c.response_curve));
    w.kv("controlled_curve_mode", enum_name(&c.curve_mode));
    w.kv("controlled_curve_exponent", fmt_f(c.curve_exponent));
    let pts: Vec<String> = c.spline_points.iter().map(|p| format!("{},{}", fmt_f(p.x), fmt_f(p.y))).collect();
    w.kv("controlled_spline_points", pts.join(";"));
    let cal = &c.calibration;
    w.kv("controlled_center_x", fmt_f(cal.center_x));
    w.kv("controlled_center_y", fmt_f(cal.center_y));
    w.kv("controlled_scale_pos_x", fmt_f(cal.scale_pos_x));
    w.kv("controlled_scale_neg_x", fmt_f(cal.scale_neg_x));
    w.kv("controlled_scale_pos_y", fmt_f(cal.scale_pos_y));
    w.kv("controlled_scale_neg_y", fmt_f(cal.scale_neg_y));
    w.kv("controlled_outer_ring_enabled", if c.outer_ring.enabled { "1" } else { "0" });
    w.kv("controlled_outer_ring_binding", enum_name(&c.outer_ring.binding));
    w.close();
    w.close();
}

fn write_trigger(w: &mut Writer, id: u32, t: &TriggerConfig) {
    w.open("group");
    w.kv("id", id.to_string());
    w.kv("mode", "trigger");
    w.open("inputs");
    w.close();
    w.open("settings");
    w.kv("deadzone_inner_radius", to_steam_int(t.inner_deadzone).to_string());
    w.kv("deadzone_outer_radius", to_steam_int(t.outer_deadzone).to_string());
    w.kv("curve_exponent", curve_steam_index(t.response_curve));
    w.kv("controlled_response_curve", enum_name(&t.response_curve));
    w.kv("controlled_curve_exponent", fmt_f(t.curve_exponent));
    w.kv("adaptive_threshold", to_steam_int(t.hair_trigger_threshold).to_string());
    w.kv("controlled_hair_trigger", if t.hair_trigger_enabled { "1" } else { "0" });
    w.close();
    w.close();
}

/// Export a [`Profile`] as Steam Input `.vdf` controller-layout text.
pub fn export_vdf(p: &Profile) -> String {
    let mut w = Writer { out: String::new(), depth: 0 };
    w.open("controller_mappings");
    w.kv("version", "3");
    w.kv("revision", "1");
    w.kv("title", &p.name);
    w.kv("description", &p.description);
    w.kv("creator", "Controlled");
    w.kv("controller_type", "controller_xboxone");
    write_stick(&mut w, 0, "joystick_move", &p.left_stick);
    write_stick(&mut w, 1, "joystick_move", &p.right_stick);
    write_trigger(&mut w, 2, &p.left_trigger);
    write_trigger(&mut w, 3, &p.right_trigger);
    w.open("preset");
    w.kv("id", "0");
    w.kv("name", "Default");
    w.open("group_source_bindings");
    w.kv("0", "left_joystick active");
    w.kv("1", "right_joystick active");
    w.kv("2", "left_trigger active");
    w.kv("3", "right_trigger active");
    w.close();
    w.close();
    w.open("settings");
    w.close();
    w.close();
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::builtin_presets;

    const STEAM_SAMPLE: &str = r##"
"controller_mappings"
{
	"version"		"3"
	"revision"		"12"
	"title"		"#Title"
	"description"		"My RL config"
	"creator"		"76561198000000000"
	"controller_type"		"controller_ps5"
	"group"
	{
		"id"		"7"
		"mode"		"joystick_move"
		"inputs"
		{
			"click"
			{
				"activators"
				{
					"Full_Press"
					{
						"bindings"
						{
							"binding"		"xinput_button JOYSTICK_LEFT"
						}
					}
				}
			}
		}
		"settings"
		{
			"deadzone_inner_radius"		"1638"   // ~5%
			"deadzone_outer_radius"		"31456"
			"deadzone_shape"		"0"
			"output_antideadzone_value"		"6553"
			"antideadzone_buffer"		"0"
			"curve_exponent"		"3"
			"horizontal_scale"		"110"
			"vertical_scale"		"100"
		}
	}
	"group"
	{
		"id"		"8"
		"mode"		"joystick_camera"
		"settings"
		{
			"deadzone_inner_radius"		"0.1"
			"deadzone_outer_radius"		"0.9"
			"curve_exponent"		"1.7"
		}
	}
	"preset"
	{
		"id"		"0"
		"name"		"Default"
		"group_source_bindings"
		{
			"7"		"left_joystick active"
			"8"		"right_joystick active"
			"9"		"left_joystick inactive modeshift"
		}
	}
}
"##;

    #[test]
    fn parses_generic_tree_with_comments_and_conditionals() {
        let v = parse_vdf("\"a\" { \"b\" \"1\" [$WIN32] // hi\n \"c\" { unquoted value } }").unwrap();
        let a = v.get("a").unwrap();
        assert_eq!(a.get("b").unwrap().as_str(), Some("1"));
        assert_eq!(a.get("c").unwrap().get("unquoted").unwrap().as_str(), Some("value"));
    }

    #[test]
    fn parse_errors() {
        assert_eq!(parse_vdf("\"a\" {"), Err(VdfError::UnexpectedEof));
        assert!(matches!(parse_vdf("\"a\" \"b"), Err(VdfError::UnterminatedString(1))));
        assert!(matches!(parse_vdf("}"), Err(VdfError::Unexpected(_, 1))));
        assert_eq!(import_vdf("\"x\" { \"y\" \"z\" }", "n"), Err(VdfError::NoJoystickSettings));
    }

    #[test]
    fn imports_steam_layout_integer_and_float_scales() {
        let p = import_vdf(STEAM_SAMPLE, "Imported Steam Config").unwrap();
        assert_eq!(p.id, "imported-steam-config");
        assert_eq!(p.name, "Imported Steam Config");
        assert_eq!(p.description, "My RL config");
        let l = &p.left_stick;
        assert!((l.inner_deadzone - 1638.0 / 32767.0).abs() < 1e-9);
        assert!((l.outer_deadzone - 31456.0 / 32767.0).abs() < 1e-9);
        assert_eq!(l.inner_shape, InnerShape::Cross);
        assert!((l.anti_deadzone - 6553.0 / 32767.0).abs() < 1e-9);
        assert_eq!(l.response_curve, ResponseCurve::Wide);
        assert!((l.horizontal_scale - 1.1).abs() < 1e-9);
        assert!((l.vertical_scale - 1.0).abs() < 1e-9);
        let r = &p.right_stick;
        assert!((r.inner_deadzone - 0.1).abs() < 1e-9);
        assert!((r.outer_deadzone - 0.9).abs() < 1e-9);
        assert_eq!(r.response_curve, ResponseCurve::Power);
        assert!((r.curve_exponent - 1.7).abs() < 1e-9);
    }

    #[test]
    fn imports_bare_settings_snippet() {
        let src = r#""settings" { "deadzone_inner_radius" "0.08" "deadzone_shape" "circle" }"#;
        let p = import_vdf(src, "Snippet").unwrap();
        assert!((p.left_stick.inner_deadzone - 0.08).abs() < 1e-9);
        assert_eq!(p.left_stick.inner_shape, InnerShape::Circle);
    }

    #[test]
    fn mode_fallback_without_preset_bindings() {
        let src = r#""controller_mappings" {
            "group" { "id" "1" "mode" "joystick_camera" "settings" { "deadzone_inner_radius" "0.2" } }
            "group" { "id" "0" "mode" "joystick_move" "settings" { "deadzone_inner_radius" "0.07" } }
        }"#;
        let p = import_vdf(src, "x").unwrap();
        assert!((p.left_stick.inner_deadzone - 0.07).abs() < 1e-9);
        assert!((p.right_stick.inner_deadzone - 0.2).abs() < 1e-9);
    }

    fn assert_stick_close(a: &StickConfig, b: &StickConfig) {
        let tol = 1.0 / STEAM_AXIS_MAX;
        assert!((a.inner_deadzone - b.inner_deadzone).abs() <= tol);
        assert!((a.outer_deadzone - b.outer_deadzone).abs() <= tol);
        assert!((a.anti_deadzone - b.anti_deadzone).abs() <= tol);
        assert!((a.anti_deadzone_buffer - b.anti_deadzone_buffer).abs() <= tol);
        assert_eq!(a.inner_shape, b.inner_shape);
        assert_eq!(a.inner_deadzone_y, b.inner_deadzone_y);
        assert_eq!(a.outer_shape, b.outer_shape);
        assert_eq!(a.square_algorithm, b.square_algorithm);
        assert_eq!(a.anti_deadzone_shape, b.anti_deadzone_shape);
        assert_eq!(a.response_curve, b.response_curve);
        assert!((a.curve_exponent - b.curve_exponent).abs() < 1e-6);
        assert!((a.squareness - b.squareness).abs() < 1e-6);
        assert!((a.axial_deadzone - b.axial_deadzone).abs() < 1e-6);
        assert!((a.horizontal_scale - b.horizontal_scale).abs() < 1e-6);
        assert!((a.vertical_scale - b.vertical_scale).abs() < 1e-6);
        assert!((a.rotation_deg - b.rotation_deg).abs() < 1e-6);
        assert_eq!((a.invert_x, a.invert_y, a.swap_axes), (b.invert_x, b.invert_y, b.swap_axes));
        assert_eq!(a.spline_points.len(), b.spline_points.len());
        for (p, q) in a.spline_points.iter().zip(&b.spline_points) {
            assert!((p.x - q.x).abs() < 1e-6 && (p.y - q.y).abs() < 1e-6);
        }
        assert_eq!(a.calibration, b.calibration);
        assert_eq!(a.outer_ring.enabled, b.outer_ring.enabled);
        assert_eq!(a.outer_ring.invert, b.outer_ring.invert);
        assert_eq!(a.outer_ring.binding, b.outer_ring.binding);
        if a.outer_ring.enabled {
            assert!((a.outer_ring.radius - b.outer_ring.radius).abs() <= tol);
        }
    }

    #[test]
    fn export_import_round_trip_all_presets() {
        for preset in builtin_presets() {
            let text = export_vdf(&preset);
            let back = import_vdf(&text, &preset.name).unwrap_or_else(|e| panic!("{}: {e}\n{text}", preset.id));
            assert_stick_close(&back.left_stick, &preset.left_stick);
            assert_stick_close(&back.right_stick, &preset.right_stick);
            for (a, b) in [(&back.left_trigger, &preset.left_trigger), (&back.right_trigger, &preset.right_trigger)] {
                assert!((a.inner_deadzone - b.inner_deadzone).abs() <= 1.0 / STEAM_AXIS_MAX);
                assert!((a.outer_deadzone - b.outer_deadzone).abs() <= 1.0 / STEAM_AXIS_MAX);
                assert_eq!(a.response_curve, b.response_curve);
                assert_eq!(a.hair_trigger_enabled, b.hair_trigger_enabled);
                assert!((a.hair_trigger_threshold - b.hair_trigger_threshold).abs() <= 1.0 / STEAM_AXIS_MAX);
            }
            assert_eq!(back.description, preset.description);
        }
    }

    #[test]
    fn round_trip_exotic_profile() {
        let mut p = Profile {
            name: "Weird \"quoted\" name".into(),
            description: "line1\nline2".into(),
            ..Profile::default()
        };
        p.left_stick.inner_shape = InnerShape::Hybrid;
        p.left_stick.axial_deadzone = 0.12;
        p.left_stick.inner_deadzone_y = Some(0.2);
        p.left_stick.response_curve = ResponseCurve::CustomSpline;
        p.left_stick.spline_points = vec![SplinePoint::new(0.2, 0.05), SplinePoint::new(0.6, 0.7)];
        p.left_stick.rotation_deg = -3.5;
        p.left_stick.calibration.center_x = 0.02;
        p.left_stick.outer_ring.enabled = true;
        p.left_stick.outer_ring.binding = OuterRingBinding::BtnL3;
        p.left_stick.outer_ring.invert = true;
        p.right_stick.response_curve = ResponseCurve::Power;
        p.right_stick.curve_exponent = 2.3;
        p.right_trigger.hair_trigger_enabled = true;
        let text = export_vdf(&p);
        let back = import_vdf(&text, &p.name).unwrap();
        assert_eq!(back.name, p.name);
        assert_eq!(back.description, p.description);
        assert_stick_close(&back.left_stick, &p.left_stick);
        assert_stick_close(&back.right_stick, &p.right_stick);
        assert!(back.right_trigger.hair_trigger_enabled);
        // The exported text is itself valid generic VDF.
        let tree = parse_vdf(&text).unwrap();
        assert!(tree.get("controller_mappings").unwrap().get("preset").is_some());
    }

    #[test]
    fn slugify_names() {
        assert_eq!(slugify("RL Pro Square (Steam Clone)"), "rl-pro-square-steam-clone");
        assert_eq!(slugify("  !!  "), "imported");
    }
}
