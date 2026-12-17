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
