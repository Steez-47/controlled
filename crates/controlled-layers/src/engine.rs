//! Real-time stateful evaluator for Action Layers, smooth stick blending,
//! button remapping + turbo timing, and hip-fire Dual-Stage Triggers.

use std::collections::{BTreeMap, BTreeSet};

use controlled_math::{
    simulate_rocket_league, ProfileProcessor, StickConfig, StickOutput, StickProcessor, Vec2,
};

use crate::types::{
    ActionLayerSet, ButtonRemap, DualStageStatus, DualStageTriggerConfig, LayerTrigger,
    LayeredOutput, RawControllerInput, VirtualButton,
};

/// Internal per-layer precompiled stick processors and toggle state.
#[derive(Debug, Clone)]
struct CompiledLayer {
    left_processor: Option<StickProcessor>,
    right_processor: Option<StickProcessor>,
    toggle_active: bool,
    blend_ms: f64,
    priority: u8,
}

/// Internal per-remap turbo oscillator state.
#[derive(Debug, Clone, Copy, Default)]
struct TurboState {
    held: bool,
    phase_ms: f64,
}

/// Internal hip-fire dual-stage trigger state machine.
#[derive(Debug, Clone, Copy, Default)]
struct DualStageMachine {
    status: DualStageStatus,
    elapsed_ms: f64,
}

impl DualStageMachine {
    fn reset(&mut self) {
        self.status = DualStageStatus::Idle;
        self.elapsed_ms = 0.0;
    }

    /// Advance the hip-fire state machine and return `(status, emit_soft, emit_full)`.
    fn step(
        &mut self,
        cfg: &DualStageTriggerConfig,
        raw_trigger: f64,
        dt_ms: f64,
    ) -> (DualStageStatus, bool, bool) {
        let t = if raw_trigger.is_finite() { raw_trigger.clamp(0.0, 1.0) } else { 0.0 };
        let soft = if cfg.soft_pull_threshold.is_finite() {
            cfg.soft_pull_threshold.clamp(0.01, 0.99)
        } else {
            0.25
        };
        let full = if cfg.full_pull_threshold.is_finite() {
            cfg.full_pull_threshold.clamp(soft, 1.0)
        } else {
            0.90_f64.max(soft)
        };
        let window_ms = cfg.hip_fire_window_ms as f64;

        match self.status {
            DualStageStatus::Idle => {
                if t >= full {
                    self.elapsed_ms = 0.0;
                    if window_ms > 0.0 {
                        // Instant full pull within hip-fire window -> exclusive full pull.
                        self.status = DualStageStatus::FullPull;
                    } else {
                        self.status = DualStageStatus::SoftAndFull;
                    }
                } else if t >= soft {
                    self.elapsed_ms = 0.0;
                    if window_ms <= 0.0 {
                        self.status = DualStageStatus::SoftPull;
                    } else {
                        self.status = DualStageStatus::PendingHipFire;
                    }
                }
            }
            DualStageStatus::PendingHipFire => {
                if t < soft {
                    self.status = DualStageStatus::Idle;
                    self.elapsed_ms = 0.0;
                } else if t >= full {
                    // Reached full pull before the hip-fire window elapsed -> fast full pull.
                    self.status = DualStageStatus::FullPull;
                    self.elapsed_ms = 0.0;
                } else {
                    self.elapsed_ms += dt_ms;
                    if self.elapsed_ms >= window_ms {
                        // Intentionally held in the soft zone past the hip-fire window.
                        self.status = DualStageStatus::SoftPull;
                    }
                }
            }
            DualStageStatus::SoftPull => {
                if t < soft {
                    self.status = DualStageStatus::Idle;
                    self.elapsed_ms = 0.0;
                } else if t >= full {
                    // Escalated from intentional soft pull to full pull -> both active.
                    self.status = DualStageStatus::SoftAndFull;
                }
            }
            DualStageStatus::SoftAndFull => {
                if t < soft {
                    self.status = DualStageStatus::Idle;
                    self.elapsed_ms = 0.0;
                } else if t < full {
                    self.status = DualStageStatus::SoftPull;
                }
            }
            DualStageStatus::FullPull => {
                if t < soft {
                    self.status = DualStageStatus::Idle;
                    self.elapsed_ms = 0.0;
                } else if t < full {
                    // Wait until fully released below soft threshold to avoid soft misfire.
                    self.status = DualStageStatus::Releasing;
                }
            }
            DualStageStatus::Releasing => {
                if t < soft {
                    self.status = DualStageStatus::Idle;
                    self.elapsed_ms = 0.0;
                } else if t >= full {
                    self.status = DualStageStatus::FullPull;
                }
            }
        }

        let (emit_soft, emit_full) = match self.status {
            DualStageStatus::Idle
            | DualStageStatus::PendingHipFire
            | DualStageStatus::Releasing => (false, false),
            DualStageStatus::SoftPull => (true, false),
            DualStageStatus::FullPull => (false, true),
            DualStageStatus::SoftAndFull => (true, true),
        };

        (self.status, emit_soft, emit_full)
    }
}

/// Real-time stateful evaluator for an [`ActionLayerSet`].
#[derive(Debug, Clone)]
pub struct LayerEngine {
    layer_set: ActionLayerSet,
    base_processor: ProfileProcessor,
    compiled: Vec<CompiledLayer>,
    prev_buttons: BTreeSet<VirtualButton>,
    left_weights: Vec<f64>,
    right_weights: Vec<f64>,
    turbo_states: BTreeMap<(VirtualButton, VirtualButton), TurboState>,
    left_dual_stage: DualStageMachine,
    right_dual_stage: DualStageMachine,
    last_active: Vec<bool>,
}

/// Alias matching the expansion contract naming (`LayerStateMachine`).
pub type LayerStateMachine = LayerEngine;

impl LayerEngine {
    /// Construct a new evaluator with pre-built math processors for the base profile
    /// and all layer stick overrides.
    pub fn new(layer_set: ActionLayerSet) -> Self {
        let base_processor = ProfileProcessor::new(layer_set.base_profile.clone());
        let compiled = compile_layers(&layer_set);
        let n = compiled.len();
        Self {
            layer_set,
            base_processor,
            compiled,
            prev_buttons: BTreeSet::new(),
            left_weights: vec![0.0; n],
            right_weights: vec![0.0; n],
            turbo_states: BTreeMap::new(),
            left_dual_stage: DualStageMachine::default(),
            right_dual_stage: DualStageMachine::default(),
            last_active: vec![false; n],
        }
    }

    /// Read the active [`ActionLayerSet`].
    pub fn layer_set(&self) -> &ActionLayerSet {
        &self.layer_set
    }

    /// Replace the layer set and rebuild precompiled processors, resetting transient state.
    pub fn set_layer_set(&mut self, layer_set: ActionLayerSet) {
        *self = Self::new(layer_set);
    }

    /// Reset all runtime state (toggle latches, blend weights, turbo timers, dual-stage states).
    pub fn reset(&mut self) {
        for c in &mut self.compiled {
            c.toggle_active = false;
        }
        self.prev_buttons.clear();
        self.left_weights.fill(0.0);
        self.right_weights.fill(0.0);
        self.turbo_states.clear();
        self.left_dual_stage.reset();
        self.right_dual_stage.reset();
        self.last_active.fill(false);
    }

    /// Returns whether the layer with the given `id` was active on the most recent tick.
    pub fn is_layer_active(&self, layer_id: &str) -> bool {
        self.layer_set
            .layers
            .iter()
            .enumerate()
            .find(|(_, l)| l.id == layer_id)
            .map(|(i, _)| self.last_active.get(i).copied().unwrap_or(false))
            .unwrap_or(false)
    }

    /// Evaluate one controller tick at time delta `dt_ms` (in milliseconds).
    pub fn evaluate(&mut self, raw: &RawControllerInput, dt_ms: f64) -> LayeredOutput {
        let dt = if dt_ms.is_finite() { dt_ms.max(0.0) } else { 0.0 };

        // 1. Evaluate base sticks and triggers first (needed for OuterRing triggers & base blend).
        let base_left = self.base_processor.left_stick.process(raw.left_stick);
        let base_right = self.base_processor.right_stick.process(raw.right_stick);
        let left_trigger = self.base_processor.left_trigger.process(raw.left_trigger);
        let right_trigger = self.base_processor.right_trigger.process(raw.right_trigger);

        let left_ring_trigger = outer_ring_condition(
            &self.layer_set.base_profile.left_stick,
            base_left.calibrated_radius,
        );
        let right_ring_trigger = outer_ring_condition(
            &self.layer_set.base_profile.right_stick,
            base_right.calibrated_radius,
        );

        // 2. Evaluate trigger state for every layer.
        let n = self.layer_set.layers.len();
        let mut active_indices: Vec<usize> = Vec::with_capacity(n);

        for idx in 0..n {
            let layer = &self.layer_set.layers[idx];
            let active = match &layer.trigger {
                LayerTrigger::HoldButton(btn) => raw.buttons.contains(btn),
                LayerTrigger::ToggleButton(btn) => {
                    let is_down = raw.buttons.contains(btn);
                    let was_down = self.prev_buttons.contains(btn);
                    if is_down && !was_down {
                        self.compiled[idx].toggle_active = !self.compiled[idx].toggle_active;
                    }
                    self.compiled[idx].toggle_active
                }
                LayerTrigger::Chord(btns) => {
                    !btns.is_empty() && btns.iter().all(|b| raw.buttons.contains(b))
                }
                LayerTrigger::TriggerThreshold { is_right, threshold } => {
                    let val = if *is_right { raw.right_trigger } else { raw.left_trigger };
                    let val = if val.is_finite() { val.clamp(0.0, 1.0) } else { 0.0 };
                    let thr = if threshold.is_finite() { threshold.clamp(0.0, 1.0) } else { 0.5 };
                    val >= thr
                }
                LayerTrigger::OuterRing { is_right_stick } => {
                    if *is_right_stick {
                        right_ring_trigger
                    } else {
                        left_ring_trigger
                    }
                }
            };
            self.last_active[idx] = active;
            if active {
                active_indices.push(idx);
            }
        }

        // Order active layers by descending priority (later declaration breaks ties).
        active_indices.sort_by(|&a, &b| {
            self.compiled[b]
                .priority
                .cmp(&self.compiled[a].priority)
                .then_with(|| b.cmp(&a))
        });

        let active_layer_ids: Vec<String> =
            active_indices.iter().map(|&i| self.layer_set.layers[i].id.clone()).collect();

        // 3. Resolve highest-priority active stick override for left & right sticks.
        let dominant_left = active_indices
            .iter()
            .copied()
            .find(|&i| self.compiled[i].left_processor.is_some());
        let dominant_right = active_indices
            .iter()
            .copied()
            .find(|&i| self.compiled[i].right_processor.is_some());

        let dominant_left_layer_id =
            dominant_left.map(|i| self.layer_set.layers[i].id.clone());
        let dominant_right_layer_id =
            dominant_right.map(|i| self.layer_set.layers[i].id.clone());

        // 4. Advance smooth temporal blend weights & compute blended stick outputs.
        let left_blend_weight = update_blend_weights(
            &mut self.left_weights,
            &self.compiled,
            dominant_left,
            dt,
        );
        let right_blend_weight = update_blend_weights(
            &mut self.right_weights,
            &self.compiled,
            dominant_right,
            dt,
        );

        let left_stick = blend_stick_outputs(
            base_left,
            raw.left_stick,
            &self.left_weights,
            &self.compiled,
            dominant_left,
            true,
        );
        let right_stick = blend_stick_outputs(
            base_right,
            raw.right_stick,
            &self.right_weights,
            &self.compiled,
            dominant_right,
            false,
        );

        // 5. Collect effective button remaps (higher priority overrides lower on same `from`).
        let mut effective_remaps: BTreeMap<VirtualButton, Vec<ButtonRemap>> = BTreeMap::new();
        // Walk from lowest priority to highest so higher priority replaces lower for a given `from`.
        for &idx in active_indices.iter().rev() {
            let remaps = &self.layer_set.layers[idx].button_remaps;
            if remaps.is_empty() {
                continue;
            }
            let mut per_layer: BTreeMap<VirtualButton, Vec<ButtonRemap>> = BTreeMap::new();
            for &r in remaps {
                per_layer.entry(r.from).or_default().push(r);
            }
            for (from, list) in per_layer {
                effective_remaps.insert(from, list);
            }
        }

        // Apply button remaps + turbo timing.
        let mut out_buttons: BTreeSet<VirtualButton> = BTreeSet::new();
        // Pass through any pressed raw button that is not remapped.
        for &btn in &raw.buttons {
            if !effective_remaps.contains_key(&btn) {
                out_buttons.insert(btn);
            }
        }

        // Track which turbo keys are actively held this frame so inactive ones reset cleanly.
        let mut held_turbo_keys: BTreeSet<(VirtualButton, VirtualButton)> = BTreeSet::new();
        for (from, remap_list) in &effective_remaps {
            let pressed = raw.buttons.contains(from);
            for remap in remap_list {
                let key = (remap.from, remap.to);
                if pressed {
                    match remap.turbo_hz {
                        Some(hz) if hz.is_finite() && hz > 0.0 => {
                            held_turbo_keys.insert(key);
                            let period_ms = 1000.0 / (hz as f64);
                            let state = self.turbo_states.entry(key).or_default();
                            if !state.held {
                                state.held = true;
                                state.phase_ms = 0.0;
                            }
                            let cycle_pos = state.phase_ms % period_ms;
                            if cycle_pos < period_ms * 0.5 {
                                out_buttons.insert(remap.to);
                            }
                            state.phase_ms = (state.phase_ms + dt) % period_ms;
                        }
                        _ => {
                            out_buttons.insert(remap.to);
                        }
                    }
                }
            }
        }
        // Reset any turbo timers whose buttons are no longer held or no longer remapped.
        self.turbo_states.retain(|k, _| held_turbo_keys.contains(k));

        // 6. Emit active outer-ring bindings from the dominant stick configs.
        let left_cfg = dominant_left
            .and_then(|i| self.layer_set.layers[i].left_stick_override.as_ref())
            .unwrap_or(&self.layer_set.base_profile.left_stick);
        if left_stick.outer_ring_active {
            if let Some(btn) = VirtualButton::from_outer_ring_binding(left_cfg.outer_ring.binding) {
                out_buttons.insert(btn);
            }
        }
        let right_cfg = dominant_right
            .and_then(|i| self.layer_set.layers[i].right_stick_override.as_ref())
            .unwrap_or(&self.layer_set.base_profile.right_stick);
        if right_stick.outer_ring_active {
            if let Some(btn) = VirtualButton::from_outer_ring_binding(right_cfg.outer_ring.binding)
            {
                out_buttons.insert(btn);
            }
        }

        // 7. Evaluate Dual-Stage Trigger state machines (highest priority active layer specifying each).
        let dual_left_cfg = active_indices
            .iter()
            .find_map(|&i| self.layer_set.layers[i].dual_stage_left);
        let left_trigger_stage = if let Some(cfg) = dual_left_cfg {
            let (status, emit_soft, emit_full) =
                self.left_dual_stage.step(&cfg, raw.left_trigger, dt);
            if emit_soft {
                if let Some(btn) = cfg.soft_pull_binding {
                    out_buttons.insert(btn);
                }
            }
            if emit_full {
                if let Some(btn) = cfg.full_pull_binding {
                    out_buttons.insert(btn);
                }
            }
            status
        } else {
            self.left_dual_stage.reset();
            DualStageStatus::Idle
        };

        let dual_right_cfg = active_indices
            .iter()
            .find_map(|&i| self.layer_set.layers[i].dual_stage_right);
        let right_trigger_stage = if let Some(cfg) = dual_right_cfg {
            let (status, emit_soft, emit_full) =
                self.right_dual_stage.step(&cfg, raw.right_trigger, dt);
            if emit_soft {
                if let Some(btn) = cfg.soft_pull_binding {
                    out_buttons.insert(btn);
                }
            }
            if emit_full {
                if let Some(btn) = cfg.full_pull_binding {
                    out_buttons.insert(btn);
                }
            }
            status
        } else {
            self.right_dual_stage.reset();
            DualStageStatus::Idle
        };

        // 8. Simulate Rocket League output from the blended left stick output.
        let rl = simulate_rocket_league(&self.layer_set.base_profile.rocket_league, left_stick.output);

        // Save raw buttons for next tick's toggle edge detection.
        self.prev_buttons = raw.buttons.clone();

        LayeredOutput {
            left_stick,
            right_stick,
            left_trigger,
            right_trigger,
            buttons: out_buttons,
            active_layer_ids,
            dominant_left_layer_id,
            dominant_right_layer_id,
            left_blend_weight,
            right_blend_weight,
            left_trigger_stage,
            right_trigger_stage,
            rl,
        }
    }
}

fn compile_layers(set: &ActionLayerSet) -> Vec<CompiledLayer> {
    set.layers
        .iter()
        .map(|l| CompiledLayer {
            left_processor: l.left_stick_override.clone().map(StickProcessor::new),
            right_processor: l.right_stick_override.clone().map(StickProcessor::new),
            toggle_active: false,
            blend_ms: l.blend_ms as f64,
            priority: l.priority,
        })
        .collect()
}

fn outer_ring_condition(cfg: &StickConfig, calibrated_radius: f64) -> bool {
    let ring = &cfg.outer_ring;
    let radius = if ring.radius.is_finite() { ring.radius } else { 0.9 };
    if ring.invert {
        calibrated_radius < radius
    } else {
        calibrated_radius >= radius
    }
}

/// Update per-layer blend weights smoothly over each layer's `blend_ms`.
///
/// Returns the total non-base layer blend weight clamped to `[0.0, 1.0]`.
fn update_blend_weights(
    weights: &mut [f64],
    compiled: &[CompiledLayer],
    dominant: Option<usize>,
    dt_ms: f64,
) -> f64 {
    if weights.is_empty() {
        return 0.0;
    }

    // Check if the newly dominant layer demands an instant (0 ms) switch.
    let instant_winner = dominant.is_some_and(|idx| compiled[idx].blend_ms <= 0.0);

    for (idx, w) in weights.iter_mut().enumerate() {
        let is_winner = dominant == Some(idx);
        let blend_ms = compiled[idx].blend_ms;
        if is_winner {
            if blend_ms <= 0.0 {
                *w = 1.0;
            } else if dt_ms > 0.0 {
                *w = (*w + dt_ms / blend_ms).min(1.0);
            }
        } else if instant_winner || blend_ms <= 0.0 {
            *w = 0.0;
        } else if *w > 0.0 && dt_ms > 0.0 {
            // Decay using the faster of this layer's blend_ms or the incoming layer's blend_ms.
            let decay_ms = match dominant {
                Some(win_idx) if compiled[win_idx].blend_ms > 0.0 => {
                    blend_ms.min(compiled[win_idx].blend_ms)
                }
                _ => blend_ms,
            };
            *w = (*w - dt_ms / decay_ms).max(0.0);
        }
    }

    let sum: f64 = weights.iter().sum();
    if sum > 1.0 {
        for w in weights.iter_mut() {
            *w /= sum;
        }
        1.0
    } else {
        sum.clamp(0.0, 1.0)
    }
}

fn blend_stick_outputs(
    base: StickOutput,
    raw: Vec2,
    weights: &[f64],
    compiled: &[CompiledLayer],
    dominant: Option<usize>,
    is_left: bool,
) -> StickOutput {
    let layer_sum: f64 = weights.iter().sum();
    if layer_sum <= 1e-12 {
        return base;
    }

    let base_weight = (1.0 - layer_sum).max(0.0);
    let mut cal_x = base.calibrated.x * base_weight;
    let mut cal_y = base.calibrated.y * base_weight;
    let mut out_x = base.output.x * base_weight;
    let mut out_y = base.output.y * base_weight;
    let mut dominant_ring = base.outer_ring_active;

    for (idx, &w) in weights.iter().enumerate() {
        if w <= 1e-12 {
            continue;
        }
        let proc = if is_left {
            compiled[idx].left_processor.as_ref()
        } else {
            compiled[idx].right_processor.as_ref()
        };
        if let Some(p) = proc {
            let res = p.process(raw);
            cal_x += res.calibrated.x * w;
            cal_y += res.calibrated.y * w;
            out_x += res.output.x * w;
            out_y += res.output.y * w;
            if dominant == Some(idx) {
                dominant_ring = res.outer_ring_active;
            }
        } else {
            cal_x += base.calibrated.x * w;
            cal_y += base.calibrated.y * w;
            out_x += base.output.x * w;
            out_y += base.output.y * w;
        }
    }

    let calibrated = Vec2::new(cal_x + 0.0, cal_y + 0.0);
    let output = Vec2::new(out_x.clamp(-1.0, 1.0) + 0.0, out_y.clamp(-1.0, 1.0) + 0.0);
    StickOutput {
        raw,
        calibrated,
        output,
        calibrated_radius: calibrated.len(),
        outer_ring_active: dominant_ring,
    }
}

#[cfg(test)]
mod tests {
    use controlled_math::{
        InnerShape, OuterRingBinding, OuterRingConfig, OuterShape, Profile, ResponseCurve,
        SquareAlgorithm,
    };

    use super::*;
    use crate::types::ActionLayer;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn base_circle_profile() -> Profile {
        Profile {
            left_stick: StickConfig {
                inner_shape: InnerShape::Circle,
                inner_deadzone: 0.0,
                outer_deadzone: 1.0,
                outer_shape: OuterShape::Circle,
                squareness: 0.0,
                response_curve: ResponseCurve::Linear,
                ..StickConfig::default()
            },
            ..Profile::default()
        }
    }

    fn square_stick() -> StickConfig {
        StickConfig {
            inner_shape: InnerShape::Circle,
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            outer_shape: OuterShape::Square,
            squareness: 1.0,
            square_algorithm: SquareAlgorithm::FernandezGuasti,
            response_curve: ResponseCurve::Linear,
            ..StickConfig::default()
        }
    }

    #[test]
    fn hold_button_smooth_blends_in_and_out() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "aerial".into(),
                name: "Aerial Square".into(),
                trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                priority: 10,
                blend_ms: 100,
                left_stick_override: Some(square_stick()),
                right_stick_override: None,
                button_remaps: vec![],
                dual_stage_left: None,
                dual_stage_right: None,
            }],
        };

        let mut engine = LayerEngine::new(set);
        let d = std::f64::consts::FRAC_1_SQRT_2;

        // Rest: 100% base circle -> (0.7071, 0.7071)
        let out0 = engine.evaluate(&RawControllerInput::new().with_left_stick(d, d), 10.0);
        assert!(out0.active_layer_ids.is_empty());
        assert!(close(out0.left_blend_weight, 0.0));
        assert!(close(out0.left_stick.output.x, d));

        // Hold LB for 50ms (halfway through 100ms blend) -> 50% blend between d and 1.0
        let held = RawControllerInput::new().with_left_stick(d, d).with_button(VirtualButton::Lb);
        let out_mid = engine.evaluate(&held, 50.0);
        assert_eq!(out_mid.active_layer_ids, vec!["aerial"]);
        assert_eq!(out_mid.dominant_left_layer_id.as_deref(), Some("aerial"));
        assert!(close(out_mid.left_blend_weight, 0.5));
        assert!(close(out_mid.left_stick.output.x, 0.5 * d + 0.5 * 1.0));

        // Hold another 50ms -> 100% aerial square -> (1.0, 1.0)
        let out_full = engine.evaluate(&held, 50.0);
        assert!(close(out_full.left_blend_weight, 1.0));
        assert!(close(out_full.left_stick.output.x, 1.0));
        assert!(close(out_full.left_stick.output.y, 1.0));

        // Release LB -> after 25ms, weight decays smoothly to 0.75 (no jarring snap!)
        let released = RawControllerInput::new().with_left_stick(d, d);
        let out_rel1 = engine.evaluate(&released, 25.0);
        assert!(out_rel1.active_layer_ids.is_empty());
        assert!(close(out_rel1.left_blend_weight, 0.75));
        assert!(close(out_rel1.left_stick.output.x, 0.25 * d + 0.75 * 1.0));

        // After 75ms more -> fully back to base circle
        let out_rel2 = engine.evaluate(&released, 75.0);
        assert!(close(out_rel2.left_blend_weight, 0.0));
        assert!(close(out_rel2.left_stick.output.x, d));
    }

    #[test]
    fn toggle_button_latches_on_rising_edge_only() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "toggle-sq".into(),
                name: "Toggle".into(),
                trigger: LayerTrigger::ToggleButton(VirtualButton::R3),
                priority: 5,
                blend_ms: 0,
                left_stick_override: Some(square_stick()),
                right_stick_override: None,
                button_remaps: vec![],
                dual_stage_left: None,
                dual_stage_right: None,
            }],
        };

        let mut engine = LayerEngine::new(set);
        let pressed = RawControllerInput::new().with_button(VirtualButton::R3);
        let idle = RawControllerInput::new();

        // Press R3 -> turns ON
        assert!(engine.evaluate(&pressed, 16.0).active_layer_ids == vec!["toggle-sq"]);
        // Keep holding R3 -> stays ON (no flicker)
        assert!(engine.evaluate(&pressed, 16.0).active_layer_ids == vec!["toggle-sq"]);
        // Release R3 -> stays ON
        assert!(engine.evaluate(&idle, 16.0).active_layer_ids == vec!["toggle-sq"]);
        assert!(engine.is_layer_active("toggle-sq"));
        // Second press R3 -> turns OFF
        assert!(engine.evaluate(&pressed, 16.0).active_layer_ids.is_empty());
        assert!(!engine.is_layer_active("toggle-sq"));
    }

    #[test]
    fn chord_trigger_threshold_and_outer_ring_activation() {
        let mut base = base_circle_profile();
        base.left_stick.outer_ring = OuterRingConfig {
            enabled: true,
            radius: 0.9,
            invert: false,
            binding: OuterRingBinding::BtnL3,
        };

        let set = ActionLayerSet {
            base_profile: base,
            layers: vec![
                ActionLayer {
                    id: "chord".into(),
                    name: "Chord".into(),
                    trigger: LayerTrigger::Chord(vec![VirtualButton::Lb, VirtualButton::Rb]),
                    priority: 20,
                    blend_ms: 0,
                    left_stick_override: None,
                    right_stick_override: None,
                    button_remaps: vec![],
                    dual_stage_left: None,
                    dual_stage_right: None,
                },
                ActionLayer {
                    id: "r2-layer".into(),
                    name: "R2 Threshold".into(),
                    trigger: LayerTrigger::TriggerThreshold { is_right: true, threshold: 0.7 },
                    priority: 10,
                    blend_ms: 0,
                    left_stick_override: None,
                    right_stick_override: None,
                    button_remaps: vec![],
                    dual_stage_left: None,
                    dual_stage_right: None,
                },
                ActionLayer {
                    id: "ring-layer".into(),
                    name: "Outer Ring".into(),
                    trigger: LayerTrigger::OuterRing { is_right_stick: false },
                    priority: 5,
                    blend_ms: 0,
                    left_stick_override: None,
                    right_stick_override: None,
                    button_remaps: vec![],
                    dual_stage_left: None,
                    dual_stage_right: None,
                },
            ],
        };

        let mut engine = LayerEngine::new(set);

        // Partial chord does not fire.
        let r1 = engine.evaluate(&RawControllerInput::new().with_button(VirtualButton::Lb), 10.0);
        assert!(r1.active_layer_ids.is_empty());

        // Full chord + R2 >= 0.7 + left stick at 0.95 -> all three active in priority order!
        let r2 = engine.evaluate(
            &RawControllerInput::new()
                .with_buttons([VirtualButton::Lb, VirtualButton::Rb])
                .with_triggers(0.0, 0.8)
                .with_left_stick(0.95, 0.0),
            10.0,
        );
        assert_eq!(r2.active_layer_ids, vec!["chord", "r2-layer", "ring-layer"]);
        // Outer ring binding emits L3.
        assert!(r2.buttons.contains(&VirtualButton::L3));
    }

    #[test]
    fn priority_resolution_picks_highest_priority_stick_and_remap() {
        let low_stick = StickConfig { horizontal_scale: 0.4, ..base_circle_profile().left_stick };
        let high_stick = StickConfig { horizontal_scale: 0.9, ..base_circle_profile().left_stick };

        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![
                ActionLayer {
                    id: "low".into(),
                    name: "Low".into(),
                    trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                    priority: 1,
                    blend_ms: 0,
                    left_stick_override: Some(low_stick),
                    right_stick_override: None,
                    button_remaps: vec![
                        ButtonRemap::new(VirtualButton::South, VirtualButton::North),
                        ButtonRemap::new(VirtualButton::West, VirtualButton::Rb),
                    ],
                    dual_stage_left: None,
                    dual_stage_right: None,
                },
                ActionLayer {
                    id: "high".into(),
                    name: "High".into(),
                    trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                    priority: 10,
                    blend_ms: 0,
                    left_stick_override: Some(high_stick),
                    right_stick_override: None,
                    button_remaps: vec![ButtonRemap::new(
                        VirtualButton::South,
                        VirtualButton::East,
                    )],
                    dual_stage_left: None,
                    dual_stage_right: None,
                },
            ],
        };

        let mut engine = LayerEngine::new(set);
        let out = engine.evaluate(
            &RawControllerInput::new()
                .with_left_stick(1.0, 0.0)
                .with_buttons([VirtualButton::Lb, VirtualButton::South, VirtualButton::West]),
            10.0,
        );
        assert_eq!(out.dominant_left_layer_id.as_deref(), Some("high"));
        assert!(close(out.left_stick.output.x, 0.9));
        // South remapped by high -> East (not North); West still remapped by low -> Rb.
        assert!(out.buttons.contains(&VirtualButton::East));
        assert!(!out.buttons.contains(&VirtualButton::North));
        assert!(!out.buttons.contains(&VirtualButton::South));
        assert!(out.buttons.contains(&VirtualButton::Rb));
        assert!(!out.buttons.contains(&VirtualButton::West));
    }

    #[test]
    fn turbo_button_oscillates_at_requested_frequency() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "turbo".into(),
                name: "Turbo".into(),
                trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                priority: 1,
                blend_ms: 0,
                left_stick_override: None,
                right_stick_override: None,
                // 10 Hz => 100ms period => 50ms ON, 50ms OFF.
                button_remaps: vec![ButtonRemap::with_turbo(
                    VirtualButton::South,
                    VirtualButton::South,
                    10.0,
                )],
                dual_stage_left: None,
                dual_stage_right: None,
            }],
        };

        let mut engine = LayerEngine::new(set);
        let held = RawControllerInput::new().with_buttons([VirtualButton::Lb, VirtualButton::South]);

        // Tick at 0, 10, 20, 30, 40ms => ON; 50, 60, 70, 80, 90ms => OFF; 100ms => ON
        let mut pattern = Vec::new();
        for _ in 0..12 {
            let out = engine.evaluate(&held, 10.0);
            pattern.push(out.buttons.contains(&VirtualButton::South));
        }
        assert_eq!(
            pattern,
            vec![true, true, true, true, true, false, false, false, false, false, true, true]
        );
    }

    #[test]
    fn dual_stage_trigger_hip_fire_distinguishes_soft_vs_fast_full_pull() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "ds".into(),
                name: "Dual Stage R2".into(),
                trigger: LayerTrigger::TriggerThreshold { is_right: true, threshold: 0.05 },
                priority: 10,
                blend_ms: 0,
                left_stick_override: None,
                right_stick_override: None,
                button_remaps: vec![],
                dual_stage_left: None,
                dual_stage_right: Some(DualStageTriggerConfig {
                    soft_pull_threshold: 0.25,
                    full_pull_threshold: 0.90,
                    soft_pull_binding: Some(VirtualButton::Rb),
                    full_pull_binding: Some(VirtualButton::East),
                    hip_fire_window_ms: 50,
                }),
            }],
        };

        let mut engine = LayerEngine::new(set);

        // Scenario 1: Intentional soft pull (hold 0.5 for >= 50ms) then escalate to full (0.95).
        let s1 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.5), 10.0);
        assert_eq!(s1.right_trigger_stage, DualStageStatus::PendingHipFire);
        assert!(!s1.buttons.contains(&VirtualButton::Rb));

        let s2 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.5), 30.0);
        assert_eq!(s2.right_trigger_stage, DualStageStatus::PendingHipFire);

        let s3 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.5), 25.0);
        assert_eq!(s3.right_trigger_stage, DualStageStatus::SoftPull);
        assert!(s3.buttons.contains(&VirtualButton::Rb));
        assert!(!s3.buttons.contains(&VirtualButton::East));

        // Push further to full -> both soft (Rb) and full (East) active!
        let s4 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.95), 10.0);
        assert_eq!(s4.right_trigger_stage, DualStageStatus::SoftAndFull);
        assert!(s4.buttons.contains(&VirtualButton::Rb));
        assert!(s4.buttons.contains(&VirtualButton::East));

        // Release completely to idle.
        let s5 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.0), 10.0);
        assert_eq!(s5.right_trigger_stage, DualStageStatus::Idle);

        // Scenario 2: Fast full pull (crosses 0.5 -> 0.95 within 20ms < 50ms hip-fire window).
        let f1 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.5), 10.0);
        assert_eq!(f1.right_trigger_stage, DualStageStatus::PendingHipFire);
        let f2 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.95), 10.0);
        assert_eq!(f2.right_trigger_stage, DualStageStatus::FullPull);
        assert!(!f2.buttons.contains(&VirtualButton::Rb));
        assert!(f2.buttons.contains(&VirtualButton::East));

        // Partial release back into soft zone must NOT misfire soft pull!
        let f3 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.5), 100.0);
        assert_eq!(f3.right_trigger_stage, DualStageStatus::Releasing);
        assert!(!f3.buttons.contains(&VirtualButton::Rb));
        assert!(!f3.buttons.contains(&VirtualButton::East));

        // Full release below soft threshold returns to Idle.
        let f4 = engine.evaluate(&RawControllerInput::new().with_triggers(0.0, 0.1), 10.0);
        assert_eq!(f4.right_trigger_stage, DualStageStatus::Idle);
    }

    #[test]
    fn simultaneous_button_swap_and_zero_hip_fire_window() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "swap-and-ds".into(),
                name: "Swap + Zero Hip-Fire".into(),
                trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                priority: 10,
                blend_ms: 0,
                left_stick_override: None,
                right_stick_override: None,
                button_remaps: vec![
                    ButtonRemap::new(VirtualButton::South, VirtualButton::East),
                    ButtonRemap::new(VirtualButton::East, VirtualButton::South),
                ],
                dual_stage_left: Some(DualStageTriggerConfig {
                    soft_pull_threshold: 0.25,
                    full_pull_threshold: 0.85,
                    soft_pull_binding: Some(VirtualButton::DpadUp),
                    full_pull_binding: Some(VirtualButton::DpadDown),
                    hip_fire_window_ms: 0,
                }),
                dual_stage_right: None,
            }],
        };

        let mut engine = LayerStateMachine::new(set);
        let out = engine.evaluate(
            &RawControllerInput::new()
                .with_buttons([VirtualButton::Lb, VirtualButton::South])
                .with_triggers(0.90, 0.0),
            10.0,
        );
        // South swapped to East without losing East.
        assert!(out.buttons.contains(&VirtualButton::East));
        assert!(!out.buttons.contains(&VirtualButton::South));
        // Zero hip-fire window activates both soft & full bindings immediately at >= 0.85.
        assert_eq!(out.left_trigger_stage, DualStageStatus::SoftAndFull);
        assert!(out.buttons.contains(&VirtualButton::DpadUp));
        assert!(out.buttons.contains(&VirtualButton::DpadDown));

        engine.reset();
        assert!(!engine.is_layer_active("swap-and-ds"));
    }

    #[test]
    fn partial_blend_tap_and_release_is_continuous() {
        let set = ActionLayerSet {
            base_profile: base_circle_profile(),
            layers: vec![ActionLayer {
                id: "aerial".into(),
                name: "Aerial".into(),
                trigger: LayerTrigger::HoldButton(VirtualButton::Lb),
                priority: 10,
                blend_ms: 100,
                left_stick_override: Some(square_stick()),
                right_stick_override: None,
                button_remaps: vec![],
                dual_stage_left: None,
                dual_stage_right: None,
            }],
        };
        let mut engine = LayerEngine::new(set);
        let d = std::f64::consts::FRAC_1_SQRT_2;

        // Hold for 40ms -> weight reaches 0.40
        let held = RawControllerInput::new().with_left_stick(d, d).with_button(VirtualButton::Lb);
        let t1 = engine.evaluate(&held, 40.0);
        assert!(close(t1.left_blend_weight, 0.40));

        // Release -> decays smoothly from 0.40 down to 0.20, then 0.0 without popping!
        let released = RawControllerInput::new().with_left_stick(d, d);
        let t2 = engine.evaluate(&released, 20.0);
        assert!(close(t2.left_blend_weight, 0.20));
        assert!(t2.left_stick.output.x < t1.left_stick.output.x && t2.left_stick.output.x > d);

        let t3 = engine.evaluate(&released, 25.0);
        assert!(close(t3.left_blend_weight, 0.0));
        assert!(close(t3.left_stick.output.x, d));
    }
}
