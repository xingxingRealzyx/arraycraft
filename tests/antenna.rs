use arraycraft::antenna::{Report, analyze};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn example() -> Value {
    serde_json::from_str(include_str!("../examples/antenna-two-port.json")).unwrap()
}

fn run(v: Value) -> Result<Report, String> {
    analyze(serde_json::from_value(v).map_err(|e| e.to_string())?)
}
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} != {b}");
}

#[test]
fn quarter_wave_array_preserves_polarization_and_spatial_phase() {
    let result = run(example()).unwrap();
    assert_eq!(result.fields.len(), 4);
    assert!(!result.coupling_applied);
    close(result.incident_power_w, 2.);
    close(result.effective_power_w, 2.);
    let first = &result.fields[0];
    close(first.field.e_theta_v_m[0], 2.);
    close(first.e_cross_v_m[1], 1.);
    close(first.intensity_w_sr, 5. / (2. * 376.730313412));
    close(first.xpd_db.unwrap(), 10. * 4f64.log10());
    close(result.peak.azimuth_deg, 0.);
    close(
        first.realized_gain_dbi.unwrap() - result.fields[1].realized_gain_dbi.unwrap(),
        10. * 2f64.log10(),
    );
    let null = &result.fields[2];
    assert_eq!(null.field.e_theta_v_m, [0., 0.]);
    assert_eq!(null.realized_gain_dbi, None);
    assert_eq!(null.xpd_db, None);
    let mut doubled = example();
    doubled["elements"][0]["weight"] = json!([2, 0]);
    doubled["elements"][1]["weight"] = json!([0, -2]);
    let bigger = run(doubled).unwrap();
    close(bigger.peak.realized_gain_dbi, result.peak.realized_gain_dbi);
    close(bigger.incident_power_w, 8.);
    close(bigger.fields[0].intensity_w_sr, 4. * first.intensity_w_sr);
}

#[test]
fn rotation_moves_both_sample_and_phase_center() {
    let mut v = example();
    v["elements"].as_array_mut().unwrap().pop();
    v["elements"][0]["rotation_deg"] = json!(90);
    v["models"]["synthetic"]["phase_center_mm"] = json!([25, 0, 0]);
    v["co_polarization"] = json!("ludwig3_x");
    let s = run(v.clone()).unwrap();
    close(s.elements[0].phase_center_mm[0], 0.);
    close(s.elements[0].phase_center_mm[1], 25.);
    close(s.fields[0].field.azimuth_deg, 90.);
    close(s.fields[0].field.e_theta_v_m[1], 1.);
    close(s.fields[0].field.e_phi_v_m[0], -0.5);
    close(s.fields[0].e_co_v_m[0], 0.5);
    close(s.fields[0].e_cross_v_m[1], 1.);
    close(s.fields[0].xpd_db.unwrap(), -10. * 4f64.log10());
    v["co_polarization"] = json!("ludwig3_y");
    let y = run(v).unwrap();
    assert_eq!(s.fields[0].e_co_v_m, y.fields[0].e_cross_v_m);
    assert_eq!(s.fields[0].e_cross_v_m, y.fields[0].e_co_v_m);
}

#[test]
fn complex_models_reorder_by_angle_and_filter_exact_frequency() {
    let mut v = example();
    v["elements"][1]["model"] = json!("second");
    v["co_polarization"] = json!("phi");
    let mut b = v["models"]["synthetic"].clone();
    let fields = b["fields"].as_array_mut().unwrap();
    fields[0]["e_theta_v_m"] = json!([-1, 0]);
    fields.reverse();
    let mut other = fields[0].clone();
    other["hz"] = json!(2_100_000_000);
    fields.push(other);
    v["models"]["second"] = b;
    let r = run(v.clone()).unwrap();
    assert_eq!(r.fields.len(), 4);
    assert_eq!(r.fields[0].e_cross_v_m, [0., 0.]);
    close(r.fields[0].e_co_v_m[1], 1.);
    assert_eq!(r.fields[0].xpd_db, None);
    v["frequency_hz"] = json!(2_100_000_000);
    assert!(run(v).is_err());
}

fn coupling() -> Value {
    json!({"frequency_hz":2997924580u64,"element_ids":["P1","P2"],
           "source":"synthetic passive network",
           "transfer":[[[0.6,0],[0,0.8]],[[0,0.8],[0.6,0]]]})
}

#[test]
fn passive_transfer_uses_input_power_and_checks_every_excitation() {
    let mut v = example();
    v["coupling"] = coupling();
    v["elements"][1]["weight"] = json!([0, 0]);
    let r = run(v.clone()).unwrap();
    assert!(r.coupling_applied);
    assert_eq!(r.elements[1].effective_weight, [0., 0.8]);
    close(r.effective_power_w, 1.);
    close(r.fields[0].field.e_theta_v_m[0], -0.2);
    close(r.fields[2].field.e_theta_v_m[0], 1.4);
    v["coupling"]["transfer"] = json!([[[0.5, 0], [0, 0]], [[0, 0], [0.5, 0]]]);
    let loss = run(v.clone()).unwrap();
    close(loss.incident_power_w, 1.);
    close(loss.effective_power_w, 0.25);
    v["coupling"]["transfer"] = json!([[[0.6, 0], [0.6, 0]], [[0.6, 0], [0.6, 0]]]);
    assert!(run(v).unwrap_err().contains("无源"));
}

#[test]
fn rejects_invalid_fields_correspondence_and_coupling() {
    let mut base = example();
    base["coupling"] = coupling();
    base["elements"][1]["rotation_deg"] = json!(0);
    for (path, bad) in [
        ("/coupling/source", json!("")),
        ("/coupling/element_ids", json!(["P2", "P1"])),
        ("/coupling/frequency_hz", json!(1)),
        ("/coupling/transfer", json!([[[1, 0]]])),
        ("/elements/1/id", json!("p1")),
        ("/elements/1/model", json!("unknown")),
        ("/elements/1/rotation_deg", json!(1)),
        ("/elements", json!([])),
        ("/models/synthetic/fields/1/azimuth_deg", json!(0)),
        ("/models/synthetic/fields/1/azimuth_deg", json!(360)),
        ("/models/synthetic/fields/0/e_theta_v_m", json!(3.2)),
        ("/models/synthetic/fields/0/elevation_deg", json!(-91)),
        ("/models/synthetic/fields", json!([])),
        ("/models/synthetic/kind", json!("gain")),
        ("/models/synthetic/phase_center_mm", json!([0, 1])),
        ("/co_polarization", json!("unknown")),
        ("/format", json!("other")),
    ] {
        let mut v = base.clone();
        *v.pointer_mut(path).unwrap() = bad;
        assert!(run(v).is_err(), "{path}");
    }
    let mut zero = example();
    zero["elements"][1]["position_mm"] = json!([0, 0, 0]);
    zero["elements"][1]["weight"] = json!([-1, 0]);
    assert!(run(zero).unwrap_err().contains("零场"));
}

#[test]
fn sdk_fields_and_review_contract_are_preserved() {
    let mut v = example();
    let digest = "f".repeat(64);
    let model = json!({"format":"craft.model/1","part_id":"TEST","part_revision":"test","mpn":"TEST-ONLY",
        "symbol_sha256":digest,"land_sha256":digest,"basis":"estimated","license":"TEST ONLY",
        "source":"synthetic","data":v["models"]["synthetic"]});
    v["models"]["synthetic"] = model.clone();
    assert_eq!(
        run(v.clone()).unwrap().models["synthetic"].mpn.as_deref(),
        Some("TEST-ONLY")
    );
    let exported = json!({"pin":{"library_revision":1,"library_sha256":digest,"models_revision":1,"models_sha256":digest},
         "entry":{"part_id":"TEST","kind":"radiation","sha256":digest,
                  "review":{"status":"reviewed","reviewer":"TEST ONLY","evidence":"synthetic"}},
         "model":model});
    v["models"]["synthetic"] = exported;
    let result = run(v.clone()).unwrap();
    assert_eq!(
        result.models["synthetic"].model_sha256.as_ref().unwrap(),
        &digest
    );
    v["models"]["synthetic"]["entry"]["review"] = json!({"status":"candidate"});
    assert!(run(v).unwrap_err().contains("复核"));
}

#[test]
fn cli_accepts_pipe_and_reports_invalid_data_on_stderr() {
    let invoke = |input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_arraycraft"))
            .args(["antenna", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    };
    let mut raw = example()["models"]["synthetic"].clone();
    let single = invoke(&serde_json::to_vec(&raw).unwrap());
    assert!(single.status.success());
    let field: Value = serde_json::from_slice(&single.stdout).unwrap();
    assert_eq!(field["incident_power_w"], 1.);
    assert_eq!(field["fields"][0]["e_theta_v_m"][0], 1.);
    raw["fields"][1]["hz"] = json!(1.);
    let mixed = invoke(&serde_json::to_vec(&raw).unwrap());
    assert!(!mixed.status.success() && mixed.stdout.is_empty());
    let ok = invoke(include_bytes!("../examples/antenna-two-port.json"));
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let result: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(result["format"], "arraycraft.antenna-analysis/1");
    assert_eq!(result["fields"][0]["hz"], 2997924580.);
    assert_eq!(result["fields"][0]["e_theta_v_m"][0], 2.);
    assert!(result["fields"][2]["realized_gain_dbi"].is_null());
    let bad=invoke(br#"{"format":"arraycraft.antenna/1","frequency_hz":1,"co_polarization":"theta","elements":[],"models":{}}"#);
    assert!(!bad.status.success() && bad.stdout.is_empty());
    let err: Value = serde_json::from_slice(&bad.stderr).unwrap();
    assert!(err["error"].is_string());
}

#[test]
fn polar_peak_has_no_azimuth_and_projects_z_correctly() {
    let mut v = example();
    v["models"]["synthetic"]["fields"] = json!([
        {"hz":2997924580u64,"azimuth_deg":90,"elevation_deg":90,"e_theta_v_m":[0,1],"e_phi_v_m":[0,0]}
    ]);
    v["elements"][1]["position_mm"] = json!([0, 10000000, 25]);
    let r = run(v).unwrap();
    assert!(!r.peak.azimuth_defined);
    close(r.fields[0].field.e_theta_v_m[1], 2.);
    assert_eq!(r.fields[0].cross_dbi, None);
    assert!(r.warnings.iter().any(|s| s.contains("极点")));
}
