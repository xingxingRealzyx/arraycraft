use arraycraft::{
    catalog::Design,
    example,
    mic::{self, PcbCheck, Source, Verdict, VerificationRequest},
    pcb,
};
use hound::{SampleFormat, WavSpec, WavWriter};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{f64::consts::TAU, fs, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("arraycraft-verify-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn wav(&self, name: &str, f: impl Fn(usize, usize) -> f64) -> PathBuf {
        let file = self.0.join(format!("{name}.wav"));
        let mut w = WavWriter::create(
            &file,
            WavSpec {
                channels: 6,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )
        .unwrap();
        for t in 0..4096 {
            for i in 0..6 {
                w.write_sample((f(t, i) * 32768.).round() as i16).unwrap();
            }
        }
        w.finalize().unwrap();
        file
    }

    fn source(&self, name: &str, angle: f64) -> PathBuf {
        let p = example();
        let (s, c) = angle.to_radians().sin_cos();
        self.wav(name, |t, i| {
            let [x, y, _] = p.elements[i].position_mm;
            chirp(t as f64 + (x * c + y * s) * 48. / 343.)
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn chirp(t: f64) -> f64 {
    0.4 * (TAU * t / 48000. * (500. + 3250. * t / 4096.)).sin()
}

fn request(bearings_deg: Vec<f64>) -> VerificationRequest {
    let project = example();
    VerificationRequest {
        channels: project.elements.iter().map(|e| e.id.clone()).collect(),
        design: Design {
            project,
            microphone: None,
            pcb: None,
        },
        source: Source::Synthetic,
        azimuth_deg: 37.,
        elevation_deg: 0.,
        bearings_deg,
        limit_deg: Some(2.),
    }
}

#[test]
fn wrapped_errors_use_blind_peaks_and_external_limits() {
    let f = Fixture::new("wrap");
    let cal = f.source("cal", 37.);
    let test = f.source("one", 1.);
    let mut q = request(vec![359.]);
    let original = mic::verify(q.clone(), &cal, &[&test]).unwrap();
    assert_eq!(original.rows[0].after.azimuth_deg, 1.);
    assert_eq!(original.rows[0].after.error_deg, 2.);
    assert_eq!(original.after.mae_deg, 2.);
    assert_eq!(original.status, Verdict::Pass);
    assert!(matches!(original.pcb_check, PcbCheck::Unmapped));
    assert_eq!(original.hardware_validation, "unverified");
    assert!(!original.wiring.sufficient_directions);
    q.bearings_deg[0] = 4.;
    let missed = mic::verify(q.clone(), &cal, &[&test]).unwrap();
    assert_eq!(missed.rows[0].after.error_deg, -3.);
    assert_eq!(missed.status, Verdict::Fail);
    assert_eq!(
        original.calibration.design.project,
        missed.calibration.design.project
    );
    assert_eq!(original.rows[0].after.score, missed.rows[0].after.score);
    q.limit_deg = None;
    assert_eq!(
        mic::verify(q, &cal, &[&test]).unwrap().status,
        Verdict::Unrated
    );
}

#[test]
fn checked_files_bind_the_report_without_certifying_hardware() {
    let f = Fixture::new("pcb");
    let cal = f.source("cal", 37.);
    let hold = f.source("hold", 121.);
    let mut q = request(vec![121.]);
    let model = json!({
        "format":"craft.microphone/1","part_id":"TEST-MIC","mpn":"Synthetic",
        "source":"Fixture only","basis":"estimated","library_revision":8,
        "library_sha256":"ab".repeat(32),"model_sha256":"cd".repeat(32),
        "port_mm":[0.,0.,0.],"axis":[0.,0.,1.],"pattern":"omni"
    });
    let placements = q
        .design
        .project
        .elements
        .iter()
        .map(|e| {
            let [x, y, _] = e.position_mm;
            json!({"reference":e.id,"origin_nm":[(x*1e6).round() as i64, (y*1e6).round() as i64],
               "rotation_deg":0,"side":"top","model_key":"de".repeat(32)})
        })
        .collect::<Vec<_>>();
    let mut board = json!({
        "format":"pcbcraft.array-placements/1","board_sha256":"ef".repeat(32),
        "revision":4,"thickness_nm":1_600_000,"library_sha256":"ab".repeat(32),
        "library_revision":8,"part_id":"TEST-MIC","mpn":"Synthetic",
        "placements":placements,"dnp":[]
    });
    q.design.microphone = Some(serde_json::from_value(model.clone()).unwrap());
    q.design = pcb::review(pcb::Request {
        design: q.design,
        board: serde_json::from_value(board.clone()).unwrap(),
        channels: Some(q.channels.clone()),
    })
    .unwrap()
    .design
    .unwrap();
    let comparison = mic::verify(q.clone(), &cal, &[&hold]).unwrap();
    assert_eq!(comparison.pcb_matches, Some(true));
    assert!(matches!(comparison.pcb_check, PcbCheck::Unchecked));
    let capture = json!({"format":"arraycraft.capture/1","board_sha256":board["board_sha256"],
        "sample_rate_hz":48000,"channels":q.channels});
    board["revision"] = json!(8);
    let files = [board, model, capture].map(|v| serde_json::to_vec_pretty(&v).unwrap());
    let report =
        mic::verify_with_pcb(q, &cal, &[&hold], files.each_ref().map(Vec::as_slice)).unwrap();
    assert_eq!(report.status, Verdict::Pass);
    assert!(!report.wiring.sufficient_directions);
    let encoded = serde_json::to_value(report).unwrap();
    assert_eq!(encoded["original_design"]["pcb"]["board"]["revision"], 4);
    assert_eq!(encoded["hardware_validation"], "unverified");
    let [placement, model, capture] = files.map(|file| format!("{:x}", Sha256::digest(file)));
    assert_eq!(
        encoded["pcb_check"],
        json!({
            "status":"matched","current_revision":8,
            "placement_file_sha256":placement,
            "model_file_sha256":model,
            "capture_file_sha256":capture
        })
    );
}

#[test]
fn rejects_copies_including_repacked_pcm_and_changes_to_disabled_channels() {
    let f = Fixture::new("copies");
    let cal = f.source("cal", 37.);
    let test = f.source("test", 73.);
    let mut q = request(vec![73., 99.]);
    let duplicate = f.0.join("repacked.wav");
    let mut src = hound::WavReader::open(&test).unwrap();
    let mut dest = WavWriter::create(
        &duplicate,
        WavSpec {
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
            ..src.spec()
        },
    )
    .unwrap();
    for (i, value) in src.samples::<i16>().enumerate() {
        dest.write_sample(if i % 6 == 4 {
            1.0
        } else {
            value.unwrap() as f32 / 32768.
        })
        .unwrap();
    }
    dest.finalize().unwrap();
    q.design.project.elements[4].weight = 0.;
    for pair in [[&test, &duplicate], [&cal, &test]] {
        assert!(
            mic::verify(q.clone(), &cal, &[pair[0], pair[1]])
                .unwrap_err()
                .contains("重复")
        );
    }
}

#[test]
fn complete_channel_order_and_valid_metadata_required_before_loading_wav() {
    let f = Fixture::new("params");
    let bad = f.0.join("no.wav");
    let reject = |q, key: &str| {
        assert!(mic::verify(q, &bad, &[&bad]).unwrap_err().contains(key));
    };
    let mut q = request(vec![120.]);
    q.design.project.elements[0].weight = 0.;
    q.channels.swap(0, 1);
    reject(q, "声道顺序");
    reject(request(vec![]), "独立验证");
    reject(request(vec![179., 90.]), "独立验证");
    reject(request(vec![361.]), "方位角");
    let mut q = request(vec![15.]);
    q.limit_deg = Some(f64::NAN);
    reject(q, "上限");
    let mut v = serde_json::to_value(request(vec![45.])).unwrap();
    v["path"] = "secret.wav".into();
    assert!(serde_json::from_value::<VerificationRequest>(v).is_err());
}

#[test]
fn invalid_holdout_rejects_the_entire_batch() {
    let f = Fixture::new("bad");
    let cal = f.source("cal", 37.);
    let a = f.source("good", 61.);
    for (label, bad) in [("静音", 0.), ("直流", 0.2), ("削波", 1.)] {
        let b = f.wav(label, |t, i| if i == 5 { bad } else { chirp(t as f64) });
        let err = mic::verify(request(vec![61., 1.]), &cal, &[&a, &b]).unwrap_err();
        assert!(
            err.contains("验证录音 2") && err.contains("M6") && err.contains(label),
            "{err}"
        );
    }
}

#[test]
fn linear_array_is_ambiguous_even_with_a_permissive_limit() {
    let f = Fixture::new("line");
    let mut q = request(vec![55.]);
    q.limit_deg = Some(180.);
    for (i, e) in q.design.project.elements.iter_mut().enumerate() {
        e.position_mm = [i as f64 * 15., 0., 0.];
    }
    let line = |name, deg: f64| {
        f.wav(name, |t, i| {
            chirp(t as f64 + i as f64 * 15. * deg.to_radians().cos() * 48. / 343.)
        })
    };
    let r = mic::verify(q, &line("cal", 37.), &[&line("test", 55.)]).unwrap();
    assert_eq!(r.status, Verdict::Ambiguous);
    assert_eq!(r.rows[0].status, Verdict::Ambiguous);
    assert!(!r.rows[0].after.alternatives_deg.is_empty());
}
