use arraycraft::{catalog::Design, example, pcb};
use serde_json::{Value, json};

fn fixture() -> Value {
    let mut design = serde_json::to_value(example()).unwrap();
    design["elements"][0]["delay_us"] = json!(17.);
    design["microphone"] = json!({
        "format":"craft.microphone/1","part_id":"TEST-MIC","mpn":"Synthetic",
        "source":"Fixture only","basis":"estimated","library_revision":8,
        "library_sha256":"ab".repeat(32),"model_sha256":"cd".repeat(32),
        "port_mm":[1.,2.,0.5],"axis":[0.,0.6,0.8],"pattern":"omni"
    });
    let placement = |reference: &str, side: &str, rotation: u64, x: i64| {
        json!({
            "reference":reference,"origin_nm":[x,-5_000_000],"rotation_deg":rotation,
            "side":side, "model_key":"de".repeat(32)
        })
    };
    json!({"design":design, "board":{
        "format":"pcbcraft.array-placements/1","board_sha256":"ef".repeat(32),
        "revision":4,"thickness_nm":1_600_000,"library_sha256":"ab".repeat(32),
        "library_revision":8, "part_id":"TEST-MIC","mpn":"Synthetic",
        "placements":[placement("MIC1","top",90,10_000_000),placement("MIC2","bottom",90,-10_000_000),
                      placement("MIC3","bottom",0,15_500_000)],
        "dnp":["MIC4"]
    },"channels":["MIC2","MIC3","MIC1"]})
}

fn run(value: Value) -> Result<pcb::Review, String> {
    pcb::review(serde_json::from_value(value).map_err(|e| e.to_string())?)
}
fn close(a: [f64; 3], b: [f64; 3]) {
    for (x, y) in a.into_iter().zip(b) {
        assert!((x - y).abs() < 1e-12, "{a:?} vs {b:?}");
    }
}

#[test]
fn no_implicit_recording_order() {
    let mut v = fixture();
    for remove in [false, true] {
        v["channels"] = Value::Null;
        if remove {
            v.as_object_mut().unwrap().remove("channels");
        }
        let preview = run(v.clone()).unwrap();
        assert!(preview.design.is_none());
        assert_eq!(preview.rows[0].reference, "MIC1");
    }
}

#[test]
fn local_port_and_axis_follow_the_same_assembly_rotation_in_wav_order() {
    let result = run(fixture()).unwrap();
    let design = result.design.unwrap();
    assert_eq!(design.project.sample_rate_hz, 48000);
    assert_eq!(design.project.frequency_hz, 4000.);
    for ((row, e), (id, xyz, axis)) in result.rows.iter().zip(&design.project.elements).zip([
        ("MIC2", [-8., -4., -2.1], [0.6, 0., -0.8]),
        ("MIC3", [16.5, -7., -2.1], [0., -0.6, -0.8]),
        ("MIC1", [8., -4., 0.5], [-0.6, 0., 0.8]),
    ]) {
        assert_eq!(row.reference, id);
        assert_eq!(e.id, id);
        close(e.position_mm, xyz);
        close(e.axis, axis);
        close(row.position_mm, xyz);
        close(row.axis, axis);
        assert_eq!(e.delay_us, 0.);
    }
    assert_eq!(design.pcb.as_ref().unwrap().board.dnp, ["MIC4"]);
    let copied: Design = serde_json::from_str(&serde_json::to_string(&design).unwrap()).unwrap();
    assert_eq!(copied.evaluate().unwrap().pcb_matches, Some(true));
    assert_eq!(copied.project, design.project);
}

#[test]
fn rejected_import_never_creates_a_partial_mapping() {
    for (pointer, value) in [
        ("/channels", json!(["MIC2", "MIC1"])),
        ("/channels/0", json!("MIC4")),
        ("/channels/0", json!("MIC1")),
        ("/channels/0", json!("mic2")),
        ("/board/dnp/0", json!("miC2")),
        ("/board/library_revision", json!(9)),
        ("/board/library_sha256", json!("ef".repeat(32))),
        ("/board/board_sha256", json!("arbitrary")),
        ("/board/mpn", json!("Other")),
        ("/board/part_id", json!("Other")),
        ("/board/thickness_nm", json!(0)),
        ("/board/placements/1/reference", json!("MIC1")),
        ("/board/placements/1/model_key", json!("bc".repeat(32))),
        ("/board/placements/1/rotation_deg", json!(360)),
        ("/board/placements/1/side", json!("unknown")),
        ("/board/placements/1/origin_nm/0", json!(1.5)),
        ("/design/microphone", Value::Null),
    ] {
        let mut v = fixture();
        *v.pointer_mut(pointer).unwrap() = value;
        assert!(run(v).is_err(), "{pointer}");
    }
    let mut v = fixture();
    v["board"]
        .as_object_mut()
        .unwrap()
        .remove("library_revision");
    assert!(run(v).is_err());
    let mut v = fixture();
    v["board"]["placements"][1] = v["board"]["placements"][2].clone();
    v["board"]["placements"][1]["reference"] = json!("MIC2");
    assert!(run(v).is_err());
}

#[test]
fn edits_compare_against_stored_snapshot_and_rebinding_clears_it() {
    let mut initial = run(fixture()).unwrap().design.unwrap();
    initial.project.elements[0].gain_db = 2.;
    assert_eq!(initial.evaluate().unwrap().pcb_matches, Some(true));
    for field in 0..3 {
        let mut edited = initial.clone();
        match field {
            0 => edited.project.elements.swap(0, 1),
            1 => edited.project.elements[0].axis[0] *= -1.,
            _ => edited.project.elements[0].position_mm[0] += 0.001,
        }
        assert_eq!(edited.evaluate().unwrap().pcb_matches, Some(false));
    }
    let mut invalid = initial.clone();
    invalid.microphone.as_mut().unwrap().model_sha256 = "00".repeat(32);
    assert!(invalid.check().is_err());
    initial.bind(initial.microphone.clone().unwrap()).unwrap();
    assert!(initial.pcb.is_none());
    assert!(initial.evaluate().unwrap().pcb_matches.is_none());
}

#[test]
fn verification_refuses_geometry_edited_after_import() {
    use arraycraft::mic::{Source, VerificationRequest, verify};
    let mut design = run(fixture()).unwrap().design.unwrap();
    design.project.elements[0].position_mm[0] += 0.01;
    let request = VerificationRequest {
        channels: design
            .project
            .elements
            .iter()
            .map(|e| e.id.clone())
            .collect(),
        design,
        source: Source::Unspecified,
        azimuth_deg: 45.,
        elevation_deg: 0.,
        bearings_deg: vec![91.],
        limit_deg: None,
    };
    let path = std::path::Path::new("not-read.wav");
    assert!(
        verify(request, path, &[path])
            .unwrap_err()
            .contains("PCB 快照")
    );
}

fn acquisition(design: &Design) -> pcb::Capture {
    let source = design.pcb.as_ref().unwrap();
    pcb::Capture {
        format: "arraycraft.capture/1".into(),
        board_sha256: source.board.board_sha256.clone(),
        sample_rate_hz: 48000,
        channels: ["MIC2", "MIC3", "MIC1"].map(String::from).to_vec(),
    }
}

#[test]
fn external_capture_checks_all_fields_without_discarding_corrections() {
    let mut d = run(fixture()).unwrap().design.unwrap();
    d.project.elements[0].delay_us = 3.;
    d.project.elements[1].weight = 0.;
    let capture = acquisition(&d);
    let model = d.microphone.as_ref().unwrap();
    let mut board = d.pcb.as_ref().unwrap().board.clone();
    board.placements.reverse();
    board.revision += 1;
    let report = pcb::check_capture(&d, &board, model, &capture).unwrap();
    assert_eq!(report.imported_revision, 4);
    assert_eq!(report.current_revision, 5);
    assert_eq!(report.channels, capture.channels);
    assert_eq!(d.project.elements[0].delay_us, 3.);
    // A design that is internally consistent still has to match independent
    // board, model and capture inputs, even if their alleged hashes match.
    for field in 0..17 {
        let (mut b, mut m, mut c) = (board.clone(), model.clone(), capture.clone());
        match field {
            0 => b.board_sha256 = "00".repeat(32),
            1 => b.revision = 1 << 53,
            2 => b.placements[0].origin_nm[0] += 1,
            3 => b.placements[0].rotation_deg = 270,
            4 => b.placements[0].side = pcb::Side::Top,
            5 => b.placements[0].model_key = "ff".repeat(32),
            6 => b.dnp.clear(),
            7 => b.thickness_nm += 1,
            8 => b.library_revision = None,
            9 => m.port_mm[1] += 0.001,
            10 => m.model_sha256 = "aa".repeat(32),
            11 => m.library_revision += 1,
            12 => c.channels.swap(0, 1),
            13 => {
                c.channels.remove(1);
            }
            14 => c.sample_rate_hz = 16000,
            15 => c.board_sha256 = "aa".repeat(32),
            16 => c.format.push('1'),
            _ => unreachable!(),
        }
        assert!(pcb::check_capture(&d, &b, &m, &c).is_err(), "case {field}");
    }
    let mut detached = d.clone();
    detached.pcb = None;
    assert!(detached.check_recording().is_ok());
    assert!(pcb::check_capture(&detached, &board, model, &capture).is_err());
}

fn cli(args: &[&str], input: &Value) -> std::process::Output {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_arraycraft"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn refused(output: std::process::Output, message: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(
        error["error"].as_str().unwrap().contains(message),
        "{error}"
    );
}

#[test]
fn edited_mapping_is_visible_in_analysis_but_blocked_before_io() {
    let mut d = run(fixture()).unwrap().design.unwrap();
    d.project.elements[1].position_mm[0] += 0.001;
    let path = std::path::Path::new("not-read.wav");
    assert!(
        arraycraft::mic::calibrate(d.clone(), path, 0., 0.)
            .unwrap_err()
            .contains("PCB 快照")
    );
    let d = serde_json::to_value(d).unwrap();
    let result = cli(&["analyze", "-"], &d);
    assert!(result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["pcb_matches"],
        false
    );
    for args in [
        &["header", "-"][..],
        &["calibrate", "-", "not-read.wav", "0", "0"],
        &["locate", "-", "not-read.wav"],
        &["inspect-audio", "-", "not-read.wav"],
        &["spectrum", "-", "not-read.wav", "music", "1"],
        &["beamform", "-", "not-read.wav", "not-written.wav"],
        &["mvdr-beam", "-", "not-read.wav", "not-written.wav"],
    ] {
        refused(cli(args, &d), "PCB 快照");
    }
}

#[test]
fn cli_checks_the_same_inputs_before_header_audio_and_verification() {
    let d = run(fixture()).unwrap().design.unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pcb-check-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let paths = ["pcb.json", "mic.json", "capture.json"].map(|s| dir.join(s));
    let [b, m, c] = paths.each_ref().map(|p| p.to_str().unwrap());
    let mut capture = acquisition(&d);
    std::fs::write(
        b,
        serde_json::to_vec(&d.pcb.as_ref().unwrap().board).unwrap(),
    )
    .unwrap();
    std::fs::write(m, serde_json::to_vec(&d.microphone).unwrap()).unwrap();
    std::fs::write(c, serde_json::to_vec(&capture).unwrap()).unwrap();
    let design = serde_json::to_value(&d).unwrap();
    let out = cli(&["pcb-check", "-", b, m, c], &design);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["format"], "arraycraft.pcb-check/1");
    assert_eq!(report["channels"], design["pcb"]["channels"]);
    let args = ["header", "-", "--check-pcb", b, m, c];
    let valid = cli(&args, &design);
    assert!(valid.status.success());
    assert_eq!(valid.stdout, cli(&["header", "-"], &design).stdout);
    refused(cli(&args[..5], &design), "三个 JSON");
    capture.channels.swap(0, 1);
    std::fs::write(c, serde_json::to_vec(&capture).unwrap()).unwrap();
    refused(cli(&args, &design), "第 1 声道");
    for inputs in [
        &["locate", "-", "unopened.wav"][..],
        &["inspect-audio", "-", "unopened.wav"],
        &["spectrum", "-", "unopened.wav", "mvdr", "1"],
        &["beamform", "-", "unopened.wav", "never.wav"],
        &["mvdr-beam", "-", "unopened.wav", "never.wav"],
        &["calibrate", "-", "unopened.wav", "0", "0"],
    ] {
        refused(cli(&[inputs, &args[2..]].concat(), &design), "第 1 声道");
    }
    let request = json!({"channels":design["pcb"]["channels"],"design":design,
        "source":"synthetic","azimuth_deg":10.,"elevation_deg":0.,"bearings_deg":[20.]});
    refused(
        cli(
            &["verify", "-", "cal.wav", "test.wav", "--check-pcb", b, m, c],
            &request,
        ),
        "第 1 声道",
    );
    std::fs::remove_dir_all(dir).unwrap();
}
