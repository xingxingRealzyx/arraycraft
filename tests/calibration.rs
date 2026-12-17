use arraycraft::{catalog::Design, example, mic::calibrate};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{f64::consts::TAU, fs, path::PathBuf, process::Command};

struct Wav(PathBuf);
impl Wav {
    fn write(&self, frames: usize, n: usize, f: impl Fn(usize, usize) -> f64) {
        let spec = WavSpec {
            channels: n as u16,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut w = WavWriter::create(&self.0, spec).unwrap();
        for t in 0..frames {
            for i in 0..n {
                w.write_sample((f(t, i) * 32768.).round() as i16).unwrap();
            }
        }
        w.finalize().unwrap();
    }
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "arraycraft-calibration-{name}-{}.wav",
            std::process::id()
        )))
    }
}
impl Drop for Wav {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn design() -> Design {
    Design {
        project: example(),
        microphone: None,
        pcb: None,
    }
}
fn chirp(n: f64) -> f64 {
    0.5 * (TAU * n / 48000. * (500. + 3250. * n / 8192.)).sin()
}

#[test]
fn independent_3d_source_fractional_delays_and_gain_are_recovered_once() {
    let input = Wav::new("3d");
    let mut d = design();
    let p = &mut d.project;
    p.azimuth_deg = -138.;
    p.elevation_deg = -17.;
    for (i, e) in p.elements.iter_mut().enumerate() {
        e.position_mm[2] = i as f64 * 13. - 40.;
        e.gain_db = 7.;
        e.delay_us = 20.;
        e.weight = i as f64 * 0.12;
    }
    p.elements[0].phase_deg = 23.;
    let gains = [0., 1., 1.45, 0.8, 0.4, 1.2];
    let shifts = [0., 0.73, 2.18, -2.37, 6.533, -3.19];
    // Known azimuth 45°, elevation 45° gives a unit vector (1/2, 1/2, 1/sqrt(2)).
    input.write(8192, 6, |n, i| {
        let [x, y, z] = p.elements[i].position_mm;
        let ahead = (0.5 * (x + y) + z / 2.0_f64.sqrt()) * 48. / 343.;
        gains[i] * chirp(n as f64 + ahead - shifts[i])
    });
    let result = calibrate(d.clone(), &input.0, 45., 45.).unwrap();
    assert_eq!(result.reference, "M2");
    assert!(!result.rows[0].enabled);
    assert!(result.rows[0].correlation.is_none());
    assert_eq!(result.design.project.elements[0], d.project.elements[0]);
    assert_eq!(result.design.project.azimuth_deg, -138.);
    assert_eq!(result.design.project.elevation_deg, -17.);
    let (mut gain_error, mut sample_error) = (0_f64, 0_f64);
    for i in 1..6 {
        let e = &result.design.project.elements[i];
        assert!(result.rows[i].correlation.unwrap() > 0.995);
        assert_eq!(e.weight, d.project.elements[i].weight);
        gain_error = gain_error.max((e.gain_db + 20. * gains[i].log10()).abs());
        sample_error = sample_error.max((e.delay_us * 0.048 + shifts[i] - shifts[1]).abs());
    }
    println!("worst errors: {gain_error} dB, {sample_error} samples");
    assert!(gain_error < 0.02 && sample_error < 0.01);
    let again = calibrate(result.design.clone(), &input.0, 45., 45.).unwrap();
    assert_eq!(again.design.project, result.design.project);
}

#[test]
fn rejects_invalid_angles_near_field_non_omni_phase_and_single_channel() {
    let input = Wav::new("conditions");
    let mut d = design();
    for (az, el) in [(361., 0.), (0., -91.), (f64::NAN, 0.)] {
        assert!(
            calibrate(d.clone(), &input.0, az, el)
                .unwrap_err()
                .contains("方位角")
        );
    }
    d.project.focus_mm = Some(500.);
    assert!(
        calibrate(d.clone(), &input.0, 0., 0.)
            .unwrap_err()
            .contains("远场")
    );
    d.project.focus_mm = None;
    d.project.elements[1].pattern = "cardioid".into();
    assert!(
        calibrate(d.clone(), &input.0, 0., 0.)
            .unwrap_err()
            .contains("全向")
    );
    d.project.elements[1].pattern = "omni".into();
    d.project.elements[1].phase_deg = 180.;
    assert!(
        calibrate(d.clone(), &input.0, 0., 0.)
            .unwrap_err()
            .contains("相位")
    );
    for e in &mut d.project.elements[1..] {
        e.weight = 0.;
    }
    assert!(
        calibrate(d, &input.0, 0., 0.)
            .unwrap_err()
            .contains("两个启用")
    );
}

#[test]
fn rejects_clipping_silence_tones_ambiguous_inverted_unrelated_and_large_lags() {
    let input = Wav::new("invalid");
    let mut d = design();
    d.project.elements.truncate(2);
    let reject = |reason: &str| {
        let err = calibrate(d.clone(), &input.0, 0., 90.).unwrap_err();
        assert!(err.contains(reason), "{reason} missing from {err}");
    };
    input.write(2047, 2, |t, _| chirp(t as f64));
    reject("2,048");
    input.write(8192, 2, |t, i| {
        if t == 8191 && i == 1 {
            1.
        } else {
            chirp(t as f64)
        }
    });
    reject("削波");
    input.write(8192, 2, |t, i| if i == 1 { 0. } else { chirp(t as f64) });
    reject("静音");
    input.write(8192, 2, |t, _| 0.4 * (TAU * t as f64 / 48.).sin());
    reject("窄");
    input.write(8192, 2, |t, _| chirp((t % 96) as f64 * 60.));
    reject("歧义");
    input.write(8192, 2, |t, i| {
        chirp(t as f64) * if i == 1 { -1. } else { 1. }
    });
    reject("反相");
    input.write(8192, 2, |t, i| {
        chirp(if i == 1 { (8192 - t) as f64 } else { t as f64 })
    });
    assert!(calibrate(d.clone(), &input.0, 0., 90.).is_err());
    input.write(8192, 2, |t, i| chirp(t as f64 - i as f64 * 560.));
    assert!(calibrate(d.clone(), &input.0, 0., 90.).is_err());
    d.project.elements[1].position_mm[0] = 10000.;
    assert!(
        calibrate(d, &input.0, 0., 0.)
            .unwrap_err()
            .contains("几何到达时差")
    );
}

#[test]
fn cli_uses_json_and_reports_structured_errors() {
    let input = Wav::new("cli");
    input.write(8192, 6, |t, _| chirp(t as f64));
    let invoke = |azimuth: &str| {
        Command::new(env!("CARGO_BIN_EXE_arraycraft"))
            .args(["calibrate", "examples/six-mic.arraycraft"])
            .arg(&input.0)
            .args([azimuth, "90"])
            .output()
            .unwrap()
    };
    let ok = invoke("-360");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(report["format"], "arraycraft.calibration/1");
    assert_eq!(report["rows"].as_array().unwrap().len(), 6);
    assert_eq!(report["frames"], 8192);
    assert_eq!(report["design"]["elevation_deg"], 0.);
    for az in ["NaN", "361", "bad"] {
        let fail = invoke(az);
        assert!(!fail.status.success() && fail.stdout.is_empty());
        let report: serde_json::Value = serde_json::from_slice(&fail.stderr).unwrap();
        assert!(report["error"].is_string());
    }
}

#[test]
fn quality_warning_and_minimum_valid_recording() {
    let input = Wav::new("quality");
    let mut d = design();
    d.project.elements.truncate(2);
    input.write(2048, 2, |n, i| {
        let t = n as f64 / 48000.;
        let up = (TAU * t * (500. + 3250. * n as f64 / 2048.)).sin();
        let down = (TAU * t * (7000. - 3250. * n as f64 / 2048.)).sin();
        0.45 * (up + if i == 1 { 0.6 * down } else { 0. })
    });
    let out = calibrate(d, &input.0, 0., 90.).unwrap();
    let confidence = out.rows[1].correlation.unwrap();
    assert!((0.80..0.90).contains(&confidence), "{confidence}");
    assert!(out.warnings.iter().any(|s| s.contains("复测")));
}

#[test]
fn board_and_microphone_identity_survive_correction() {
    let input = Wav::new("binding");
    let mut d = design();
    let microphone: arraycraft::catalog::Profile = serde_json::from_value(serde_json::json!({
        "format":"craft.microphone/1", "part_id":"TEST", "mpn":"DEMO", "source":"Fixture",
        "basis":"estimated", "library_revision":1, "library_sha256":"aa".repeat(32),
        "model_sha256":"bb".repeat(32), "port_mm":[0.,0.,0.5],"axis":[0.,0.,1.],"pattern":"omni"
    }))
    .unwrap();
    d.bind(microphone).unwrap();
    let placements = ["A1", "A2"]
        .iter()
        .enumerate()
        .map(|(i, id)| {
            serde_json::json!({
                "reference":id,"origin_nm":[i*25_000_000,0],"side":"top","rotation_deg":0,
                "model_key":"cc".repeat(32)
            })
        })
        .collect::<Vec<_>>();
    let board = serde_json::json!({
        "format":"pcbcraft.array-placements/1","board_sha256":"dd".repeat(32),
        "revision":8, "thickness_nm":1600000, "library_sha256":"aa".repeat(32),
        "library_revision":1, "part_id":"TEST", "mpn":"DEMO", "placements":placements, "dnp":[]
    });
    let request = serde_json::json!({"design":d,"board":board,"channels":["A2","A1"]});
    let original = arraycraft::pcb::review(serde_json::from_value(request).unwrap())
        .unwrap()
        .design
        .unwrap();
    input.write(8192, 2, |t, i| {
        chirp(t as f64 + i as f64 * 0.37) * if i == 0 { 1. } else { 0.5 }
    });
    let report = calibrate(original.clone(), &input.0, 0., 90.).unwrap();
    assert_eq!(report.reference, "A2");
    assert!((report.rows[1].gain_db - 6.0206).abs() < 0.02);
    assert_eq!(report.design.evaluate().unwrap().pcb_matches, Some(true));
    let after = serde_json::to_value(report.design).unwrap();
    let before = serde_json::to_value(original).unwrap();
    assert_eq!(before["pcb"], after["pcb"]);
    assert_eq!(before["microphone"], after["microphone"]);
}
