use arraycraft::{
    catalog::{Design, Profile},
    example,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

// Synthetic interchange snapshot. No published part or adjacent library checkout required.
fn snapshot() -> Value {
    json!({
        "format": "craft.microphone/1", "part_id": "TEST-MIC", "mpn": "TEST-ONLY",
        "source": "Synthetic test data", "basis": "estimated", "library_revision": 2,
        "library_sha256": "ab".repeat(32), "model_sha256": "cd".repeat(32),
        "port_mm": [0.0, -1.0, 0.5], "axis": [0.0, 1.0, 0.0], "pattern": "cardioid",
        "response": [
            {"hz": 3000., "gain_db": -1., "phase_deg": 170.},
            {"hz": 7000., "gain_db": 7., "phase_deg": 210.}
        ]
    })
}

fn profile() -> Profile {
    serde_json::from_value(snapshot()).unwrap()
}

fn design() -> Design {
    Design {
        project: example(),
        microphone: None,
        pcb: None,
    }
}

#[test]
fn strict_fields_survive_flatten_and_round_trip() {
    let mut d = design();
    for bound in [false, true] {
        if bound {
            d.bind(profile()).unwrap();
        }
        let mut doc = serde_json::to_value(&d).unwrap();
        assert_eq!(doc.get("microphone").is_some(), bound);
        assert_eq!(doc["format"], "arraycraft/1");
        let parsed: Design = serde_json::from_value(doc.clone()).unwrap();
        parsed.check().unwrap();
        assert_eq!(parsed.project, d.project);
        doc["frequncy_hz"] = json!(5000);
        assert!(serde_json::from_value::<Design>(doc).is_err());
    }
    for path in ["/elements/0", "/microphone", "/microphone/response/0"] {
        let mut doc = serde_json::to_value(&d).unwrap();
        doc.pointer_mut(path).unwrap()["unexpected"] = json!(false);
        assert!(serde_json::from_value::<Design>(doc).is_err(), "{path}");
    }
    let doc = serde_json::to_string(&d).unwrap();
    for duplicate in [r#""microphone":null"#, r#""frequency_hz":42"#] {
        let repeated = format!("{{{duplicate},{}", &doc[1..]);
        assert!(serde_json::from_str::<Design>(&repeated).is_err());
    }
}

#[test]
fn calibration_interpolates_unwrapped_degrees_without_extrapolation() {
    let m = profile();
    m.check().unwrap();
    for (hz, gain, phase) in [(3000., -1., 170.), (4000., 1., 180.), (7000., 7., 210.)] {
        let c = m.at(hz).unwrap();
        assert_eq!((c.hz, c.gain_db, c.phase_deg), (hz, gain, phase));
    }
    for hz in [0., 2999., 7001., f64::NAN, f64::INFINITY] {
        assert!(m.at(hz).is_none());
    }
}

#[test]
fn invalid_profiles_are_rejected_before_binding() {
    let mut d = design();
    d.bind(profile()).unwrap();
    let before = serde_json::to_value(&d).unwrap();
    for (path, bad) in [
        ("/format", json!("craft.microphone/2")),
        ("/mpn", json!("  ")),
        ("/source", json!("a\nb")),
        ("/basis", json!("unknown")),
        ("/library_revision", json!(0)),
        ("/library_sha256", json!("a".repeat(63))),
        ("/model_sha256", json!("A".repeat(64))),
        ("/model_sha256", json!("g".repeat(64))),
        ("/axis", json!([0., 0., 0.])),
        ("/axis", json!([1.0000008, 0., 0.])),
        ("/port_mm/2", json!(-1.0e8)),
        ("/pattern", json!("invalid")),
        ("/response/0/hz", json!(0.)),
        ("/response/1/hz", json!(3000.)),
        ("/response/1/hz", json!(1000.)),
    ] {
        let mut doc = snapshot();
        *doc.pointer_mut(path).unwrap() = bad;
        let m = serde_json::from_value(doc).unwrap();
        assert!(d.bind(m).is_err(), "{path}");
        assert_eq!(serde_json::to_value(&d).unwrap(), before);
    }
    let mut m = profile();
    m.response[0].phase_deg = f64::NAN;
    assert!(m.check().is_err());
    m.response[0].phase_deg = 0.;
    m.response[0].gain_db = f64::NEG_INFINITY;
    assert!(m.check().is_err());
}

#[test]
fn binding_preserves_acoustic_ports_weights_and_relative_calibration() {
    let mut d = design();
    d.project.elements[0].gain_db = -2.;
    d.project.elements[1].weight = 0.5;
    d.project.elements[2].delay_us = 3.;
    let mut expected = d.project.clone();
    let m = profile();
    for e in &mut expected.elements {
        e.axis = m.axis;
        e.pattern.clone_from(&m.pattern);
    }
    d.bind(m).unwrap();
    assert_eq!(d.project, expected);
    let reference = arraycraft::analyze(&expected).unwrap();
    let result = d.evaluate().unwrap();
    assert_eq!(result.report.peak_level_db, reference.peak_level_db + 1.);
    assert_eq!(result.report.azimuth_db, reference.azimuth_db);
    assert_eq!(result.report.delays_us, reference.delays_us);
    assert_eq!(result.report.weights, reference.weights);
    assert!(result.report.warnings.iter().any(|w| w.contains("估算")));
    d.project.elements[0].pattern = "omni".into();
    assert!(d.evaluate().is_err());
}

#[test]
fn missing_and_out_of_band_response_use_unit_sensitivity_with_warning() {
    let mut d = design();
    assert!(d.evaluate().unwrap().report.warnings.is_empty());
    for empty in [true, false] {
        let mut model = snapshot();
        model["basis"] = json!("measured");
        if empty {
            model.as_object_mut().unwrap().remove("response");
        }
        d.project.frequency_hz = 2000.;
        d.bind(serde_json::from_value(model).unwrap()).unwrap();
        let reference = arraycraft::analyze(&d.project).unwrap();
        let result = d.evaluate().unwrap();
        assert!(result.common_response.is_none());
        assert_eq!(result.report.peak_level_db, reference.peak_level_db);
        assert!(result.report.warnings.iter().any(|w| w.contains("未覆盖")));
        assert!(!result.report.warnings.iter().any(|w| w.contains("估算")));
    }
}

fn cli(args: &[&str], input: &Value) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_arraycraft"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    cmd.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    cmd.wait_with_output().unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_profile_bind_analyze_hashes_the_complete_normalized_design() {
    let model = success(cli(&["profile", "-"], &snapshot()));
    assert_eq!(model, snapshot());
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("catalog-{}.json", std::process::id()));
    std::fs::write(&file, model.to_string()).unwrap();
    let project = serde_json::to_value(example()).unwrap();
    let bound = cli(&["bind", "-", file.to_str().unwrap()], &project);
    std::fs::remove_file(file).unwrap();
    let mut doc = success(bound);
    assert_eq!(doc["microphone"], model);
    assert_eq!(
        doc["elements"][0]["position_mm"],
        project["elements"][0]["position_mm"]
    );
    assert_eq!(doc["elements"][0]["pattern"], "cardioid");
    let report = success(cli(&["analyze", "-"], &doc));
    let design: Design = serde_json::from_value(doc.clone()).unwrap();
    let digest = Sha256::digest(serde_json::to_vec(&design).unwrap());
    assert_eq!(report["project_sha256"], format!("{digest:x}"));
    assert_eq!(
        report["common_response"],
        json!({"hz":4000., "gain_db":1., "phase_deg":180.})
    );
    doc["microphone"]["model_sha256"] = json!("ef".repeat(32));
    let changed = success(cli(&["analyze", "-"], &doc));
    assert_ne!(report["project_sha256"], changed["project_sha256"]);
}

#[test]
fn cli_rejects_invalid_model_and_misspelled_design_keys() {
    let mut model = snapshot();
    model["library_sha256"] = json!("bad");
    let mut project = serde_json::to_value(example()).unwrap();
    project["microphon"] = snapshot();
    for (cmd, data) in [("profile", model), ("analyze", project)] {
        let out = cli(&[cmd, "-"], &data);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert!(err["error"].is_string());
    }
}
