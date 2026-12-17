use arraycraft::{
    Geometry, Project, example, generate,
    mic::{BeamReport, beamform, header, inspect_audio, process},
};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::{
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Files(PathBuf);

impl Files {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("arraycraft-{test}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const FRAMES: usize = 8192;
fn chirp(sample: f64) -> f64 {
    let t = sample / 48000.;
    0.6 * (TAU * (500.0 * t + (6500.0 * 48000.0 / FRAMES as f64) * t * t / 2.)).sin()
}

// Generate a continuous plane wave independently of ArrayCraft's steering code.
// A source on the positive X side is heard first at the most positive X.
fn wave(p: &Project, path: &Path, azimuth: f64, frames: usize) -> f64 {
    let (sin, cos) = azimuth.to_radians().sin_cos();
    let offsets: Vec<_> = p
        .elements
        .iter()
        .map(|e| {
            let [x, y, _] = e.position_mm;
            (x * cos + y * sin) * 48.0 / 343.0
        })
        .collect();
    let spec = WavSpec {
        channels: p.elements.len() as u16,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut wav = WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        for &off in &offsets {
            wav.write_sample((chirp(n as f64 + off) * 32768.).round() as i16)
                .unwrap();
        }
    }
    wav.finalize().unwrap();
    offsets.into_iter().fold(f64::INFINITY, f64::min)
}

fn mono(path: &Path) -> Vec<f64> {
    let mut w = WavReader::open(path).unwrap();
    assert_eq!(w.spec().channels, 1);
    assert_eq!(w.spec().sample_rate, 48000);
    w.samples::<i16>()
        .map(|s| s.unwrap() as f64 / 32768.)
        .collect()
}

#[test]
fn planar_ring_localizes_chirp_and_preserves_fractional_delay_alignment() {
    let files = Files::new("ring");
    let input = files.0.join("six.wav");
    let output = files.0.join("mono.wav");
    let mut p = example();
    p.azimuth_deg = 37.;
    let reference = wave(&p, &input, p.azimuth_deg, FRAMES);
    let r = process(&p, &input, Some(&output)).unwrap();
    assert!((r.azimuth_deg - 37.).abs() <= 1., "{r:?}");
    assert!(r.score > 0.90 && r.alternatives_deg.is_empty(), "{r:?}");
    assert_eq!(r.srp.len(), 360);
    assert_eq!(r.pairs, 15);
    let beam = r.beam.unwrap();
    assert_eq!(beam.clipped_samples, 0);
    let data = mono(&output);
    assert_eq!(data.len(), FRAMES);
    let rms = |samples: &[f64]| {
        let energy: f64 = samples
            .iter()
            .enumerate()
            .skip(64)
            .map(|(n, &v)| {
                (v - chirp(n as f64 + reference - beam.fir_latency_samples as f64)).powi(2)
            })
            .sum();
        (energy / (samples.len() - 64) as f64).sqrt()
    };
    let error = rms(&data);
    println!(
        "ring {}° score {:.6}, RMS {error:.8}",
        r.azimuth_deg, r.score
    );
    assert!(error < 0.00005, "time-domain RMS error {error}");
    // An opposite look direction must change the beam, never the raw DOA estimate.
    p.azimuth_deg = -143.;
    let off = files.0.join("off.wav");
    let other = process(&p, &input, Some(&off)).unwrap();
    assert_eq!(other.azimuth_deg, r.azimuth_deg);
    println!("off-axis RMS {:.6}", rms(&mono(&off)));
    assert!(rms(&mono(&off)) > 0.2);
    assert!(process(&p, &input, Some(&output)).is_err());
    assert_eq!(data, mono(&output));
}

#[test]
fn line_reports_mirror_ambiguity() {
    let files = Files::new("line");
    let input = files.0.join("line.wav");
    let mut p = example();
    p.elements = generate(&Geometry::Line {
        count: 4,
        spacing_mm: 30.,
    })
    .unwrap();
    wave(&p, &input, 60., FRAMES);
    let r = process(&p, &input, None).unwrap();
    let mut peaks = r.alternatives_deg;
    peaks.push(r.azimuth_deg);
    // Lines are placed along Y, so reflection across the Y axis preserves all arrival times.
    for angle in [60., 120.] {
        assert!(peaks.iter().any(|v| (v - angle).abs() <= 1.), "{peaks:?}");
    }
    assert!(r.warnings.iter().any(|s| s.contains("镜像")));
    assert!(r.warnings.iter().any(|s| s.contains("混叠")));
    assert!(r.beam.is_none());
}

#[test]
fn vertical_beam_cli_aligns_an_overhead_chirp_without_faking_a_bearing() {
    let files = Files::new("vertical");
    let input = files.0.join("six.wav");
    let output = files.0.join("mono.wav");
    let project = files.0.join("vertical.arraycraft");
    let mut p = example();
    p.elevation_deg = 90.;
    for (i, e) in p.elements.iter_mut().enumerate() {
        e.position_mm = [0., 0., i as f64 * 10.];
    }
    fs::write(&project, serde_json::to_vec(&p).unwrap()).unwrap();
    // A plane wave arriving from +Z has the same offsets as an equivalent
    // line rotated onto +X with a source on +X.
    let mut horizontal = p.clone();
    for e in &mut horizontal.elements {
        e.position_mm.swap(0, 2);
    }
    wave(&horizontal, &input, 0., FRAMES);
    let cli = |cmd: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_arraycraft"));
        c.arg(cmd).arg(&project).arg(&input);
        c
    };
    let locate = cli("locate").output().unwrap();
    assert!(!locate.status.success());
    let failure: serde_json::Value = serde_json::from_slice(&locate.stderr).unwrap();
    assert!(failure["error"].as_str().unwrap().contains("水平麦克风对"));
    let preview = cli("inspect-audio").output().unwrap();
    assert!(preview.status.success());
    let check: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(check["location_error"], failure["error"]);
    assert!(check["beam"].is_null());
    assert!(check.get("azimuth_deg").is_none());
    assert!(!output.exists());
    let result = cli("beamform").arg(&output).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let r: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["location_error"], failure["error"]);
    for key in ["azimuth_deg", "score", "srp", "alternatives_deg"] {
        assert!(r.get(key).is_none());
    }
    assert_eq!(r["beam"]["elevation_deg"], 90.);
    assert_eq!(r["beam"]["clipped_samples"], 0);
    assert_eq!(r["channels"].as_array().unwrap().len(), 6);
    assert!(!r["warnings"].as_array().unwrap().is_empty());
    let samples = mono(&output);
    assert_eq!(samples.len(), FRAMES);
    let mse = samples
        .iter()
        .enumerate()
        .skip(64)
        .map(|(i, x)| (x - chirp(i as f64 - 16.)).powi(2))
        .sum::<f64>()
        / (FRAMES - 64) as f64;
    assert!(mse.sqrt() < 0.00005, "vertical RMS error {}", mse.sqrt());
    assert!(beamform(&p, &input, &output).is_err());
    assert_eq!(mono(&output), samples);
    let invalid_output = files.0.join("invalid.wav");
    p.elements[0].phase_deg = 45.;
    assert!(
        beamform(&p, &input, &invalid_output)
            .unwrap_err()
            .contains("常相位")
    );
    p.elements[0].phase_deg = 0.;
    fs::OpenOptions::new()
        .write(true)
        .open(&input)
        .unwrap()
        .set_len(512)
        .unwrap();
    assert!(beamform(&p, &input, &invalid_output).is_err());
    assert!(inspect_audio(&p, &input).is_err());
    assert!(!invalid_output.exists());
}

#[test]
fn beam_export_does_not_require_the_srp_window_to_span_the_aperture() {
    let files = Files::new("wide");
    let input = files.0.join("two.wav");
    let output = files.0.join("mono.wav");
    let mut p = example();
    p.elements = generate(&Geometry::Line {
        count: 2,
        spacing_mm: 600.,
    })
    .unwrap();
    wave(&p, &input, 0., 256);
    let error = process(&p, &input, None).unwrap_err();
    assert!(error.contains("最大到达时差"));
    let BeamReport::Unlocated { location_error, .. } = beamform(&p, &input, &output).unwrap()
    else {
        panic!("expected a beam without a horizontal estimate");
    };
    assert_eq!(location_error, error);
    assert_eq!(mono(&output).len(), 256);
}

#[test]
fn invalid_audio_or_beam_cannot_silently_produce_a_result() {
    let files = Files::new("errors");
    let mut p = example();
    let input = files.0.join("wave.wav");
    let output = files.0.join("mono.wav");
    wave(&p, &input, 14., 100);
    assert!(process(&p, &input, None).is_err());
    assert!(beamform(&p, &input, &output).is_err());
    wave(&p, &input, 14., 1024);
    p.sample_rate_hz = 16000;
    assert!(process(&p, &input, None).is_err());
    assert!(beamform(&p, &input, &output).is_err());
    p.sample_rate_hz = 48000;
    p.elements[0].phase_deg = 90.;
    assert!(header(&p).is_err());
    assert!(process(&p, &input, Some(&output)).is_err());
    assert!(beamform(&p, &input, &output).is_err());
    assert!(!output.exists());
    p.elements[0].phase_deg = 180.;
    assert!(header(&p).is_ok());
    let spec = WavSpec {
        channels: 6,
        sample_rate: 48000,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    for sample in [0.0_f32, 0.1, f32::NAN] {
        let mut w = WavWriter::create(&input, spec).unwrap();
        for _ in 0..6144 {
            w.write_sample(sample).unwrap();
        }
        w.finalize().unwrap();
        assert!(process(&p, &input, Some(&output)).is_err());
        assert!(beamform(&p, &input, &output).is_err());
        assert!(inspect_audio(&p, &input).is_err());
        assert!(!output.exists());
    }
}

#[test]
fn c_and_cpp_reference_match_offline_pcm() {
    let files = Files::new("c-header");
    let mut p = example();
    p.azimuth_deg = -47.;
    p.elements[0].gain_db = -4.;
    p.elements[1].weight = 0.;
    p.elements[2].id = "麦克风 */ \"".into();
    p.elements[3].phase_deg = 180.;
    let input = files.0.join("six.wav");
    let output = files.0.join("mono.wav");
    wave(&p, &input, p.azimuth_deg, 1024);
    let report = beamform(&p, &input, &output).unwrap();
    let old_output = files.0.join("strict.wav");
    let strict = process(&p, &input, Some(&old_output)).unwrap();
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        serde_json::to_value(strict).unwrap()
    );
    assert_eq!(fs::read(&old_output).unwrap(), fs::read(&output).unwrap());
    fs::write(files.0.join("beam.h"), header(&p).unwrap()).unwrap();
    let raw: Vec<_> = WavReader::open(&input)
        .unwrap()
        .samples::<i16>()
        .map(|s| s.unwrap())
        .collect();
    let n = p.elements.len();
    // Exercise a filled streaming ring buffer at sample 600.
    let mut fixture = String::from(
        "#include \"beam.h\"\n#include <stdio.h>\nstatic const float x[][ARRAYCRAFT_CHANNELS] = {\n",
    );
    for row in raw.chunks_exact(n).take(601).rev() {
        fixture.push('{');
        for v in row {
            fixture.push_str(&format!("{v}/32768.f,"));
        }
        fixture.push_str("},\n");
    }
    fixture.push_str(
        "};\nint main(void){ printf(\"%.9g\", (double)arraycraft_delay_sum(x)); return 0; }\n",
    );
    let expected = mono(&output)[600];
    for (compiler, standard, name) in [
        ("cc", "-std=c99", "test.c"),
        ("c++", "-std=c++17", "test.cpp"),
    ] {
        if Command::new(compiler).arg("--version").output().is_err() {
            continue;
        }
        fs::write(files.0.join(name), &fixture).unwrap();
        let c = Command::new(compiler)
            .current_dir(&files.0)
            .args([standard, "-Wall", "-Wextra", "-Werror", name, "-o", "test"])
            .output()
            .unwrap();
        assert!(c.status.success(), "{}", String::from_utf8_lossy(&c.stderr));
        let run = Command::new(files.0.join("test")).output().unwrap();
        let value: f64 = std::str::from_utf8(&run.stdout).unwrap().parse().unwrap();
        println!("compiled {compiler} sample {value:.8} WAV {expected:.8}");
        assert!((value - expected).abs() < 2e-5, "{value} vs {expected}");
    }
}

#[test]
fn a_clean_tone_still_warns_about_narrow_band() {
    let files = Files::new("tone");
    let input = files.0.join("tone.wav");
    let mut p = example();
    let spec = WavSpec {
        channels: 6,
        sample_rate: 48000,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut w = WavWriter::create(&input, spec).unwrap();
    for n in 0..4096 {
        for e in &p.elements {
            let t = n as f64 / 48000. + e.position_mm[0] / 343000.;
            w.write_sample((0.5 * (TAU * 1300. * t).sin()) as f32)
                .unwrap();
        }
    }
    w.finalize().unwrap();
    p.focus_mm = Some(100.);
    let r = process(&p, &input, None).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("过窄")));
    assert!(r.warnings.iter().any(|w| w.contains("水平远场")));
}

#[test]
fn localization_obeys_relative_calibration_independent_of_steering() {
    let files = Files::new("corrected");
    let input = files.0.join("corrected.wav");
    let mut p = example();
    p.azimuth_deg = 225.;
    let mut wave_geometry = p.clone();
    for (i, e) in p.elements.iter_mut().enumerate() {
        let [x, y, _] = e.position_mm;
        // Raw wave appears at 90° because of channel lag. Correct its
        // arrival back to 0° without applying the chosen beam direction.
        wave_geometry.elements[i].position_mm = [y, -x, 0.];
        e.delay_us = (y - x) * 1000. / 343. + 70.;
    }
    wave(&wave_geometry, &input, 0., FRAMES);
    let raw = process(&example(), &input, None).unwrap();
    assert_eq!(raw.azimuth_deg, 90.);
    p.elements[0].weight = 0.;
    let expected = header(&p).unwrap();
    for offset in [1e8, -1e8] {
        p.elements[0].delay_us = offset;
        assert_eq!(header(&p).unwrap(), expected);
    }
    let calibrated = process(&p, &input, None).unwrap();
    assert_eq!(calibrated.azimuth_deg, 0.);
    assert_eq!(calibrated.pairs, 10);
    assert!(calibrated.score > 0.95);
    p.elements[1].delay_us = 1e8;
    assert!(process(&p, &input, None).unwrap_err().contains("时差"));
}
