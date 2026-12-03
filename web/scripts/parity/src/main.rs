use controlled_math::*;
use serde_json::{json, Value};

fn main() {
    let input: Value = serde_json::from_reader(std::io::stdin()).unwrap();
    let mut sticks = vec![];
    for c in input["sticks"].as_array().unwrap() {
        let cfg: StickConfig = serde_json::from_value(c["cfg"].clone()).unwrap();
        let rl: RocketLeagueConfig = serde_json::from_value(c["rl"].clone()).unwrap();
        let mut out = vec![];
        for p in c["raws"].as_array().unwrap() {
            let raw = Vec2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap());
            let o = process_stick(&cfg, raw);
            let r = simulate_rocket_league(&rl, o.output);
            out.push(json!({
                "calibrated": [o.calibrated.x, o.calibrated.y],
                "output": [o.output.x, o.output.y],
                "outer_ring_active": o.outer_ring_active,
                "rl": r,
            }));
        }
        sticks.push(json!({ "cfg": c["cfg"], "rl": c["rl"], "raws": c["raws"], "expected": out }));
    }
    let mut triggers = vec![];
    for c in input["triggers"].as_array().unwrap() {
        let cfg: TriggerConfig = serde_json::from_value(c["cfg"].clone()).unwrap();
        let exp: Vec<f64> = c["raws"].as_array().unwrap().iter().map(|v| process_trigger(&cfg, v.as_f64().unwrap())).collect();
        triggers.push(json!({ "cfg": c["cfg"], "raws": c["raws"], "expected": exp }));
    }
    let presets = builtin_presets();
    let vdf: Vec<Value> = presets.iter().map(|p| json!({ "id": p.id, "vdf_text": export_vdf(p) })).collect();
    println!("{}", serde_json::to_string(&json!({
        "generator": "controlled-math (Rust) via web/scripts parity harness",
        "sticks": sticks, "triggers": triggers, "presets": presets, "vdf_exports": vdf,
    })).unwrap());
}
