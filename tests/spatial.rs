use arraycraft::{
    Project, example,
    mic::{
        SpectrumMethod::{Music, Mvdr},
        mvdr_beam, spectrum,
    },
};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::{
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Temp(PathBuf);
impl Temp {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spatial-{test}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn input(&self) -> PathBuf {
        self.0.join("input.wav")
    }
    fn output(&self) -> PathBuf {
        self.0.join("beam.wav")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, frames: usize, mut sample: impl FnMut(usize, usize) -> i16) {
    let spec = WavSpec {
        channels: 6,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut wav = WavWriter::create(path, spec).unwrap();
    for t in 0..frames {
        for i in 0..6 {
            wav.write_sample(sample(t, i)).unwrap();
        }
    }
    wav.finalize().unwrap();
}

fn chirp(path: &Path, p: &Project, az: f64) {
    let (sa, ca) = az.to_radians().sin_cos();
    write(path, 24_576, |t, i| {
        let e = &p.elements[i];
        let [x, y, _] = e.position_mm;
        let time = t as f64 / 48_000. + (ca * x + sa * y) / 343000. + e.delay_us * 1e-6;
        let phase = TAU * time * (450. + 6000. * time) - e.phase_deg.to_radians();
        (8300. * phase.sin() * 10f64.powf(-e.gain_db / 20.)).round() as i16
    });
}

#[test]
fn corrected_phase_gain_delay_muting_taper_and_wraparound() {
    let temp = Temp::new("phase");
    let mut p = example();
    p.elements[4].weight = 0.;
    for (i, e) in p.elements.iter_mut().enumerate() {
        e.gain_db = i as f64 - 2.;
        e.phase_deg = 37. * i as f64;
        e.delay_us = -9. * i as f64;
        e.weight *= 1. + (i as f64) * 0.2;
    }
    chirp(&temp.input(), &p, 359.);
    for method in [Mvdr, Music] {
        let report = spectrum(&p, &temp.input(), method, 1, 0.01).unwrap();
        assert_eq!(report.active_channels, 5);
        assert_eq!(report.channels.len(), 6);
        assert_eq!(report.spectrum_db.len(), 360);
        assert_eq!(report.loading, (method == Mvdr).then_some(0.01));
        assert!(report.spectrum_db.iter().all(|x| x.is_finite() && *x <= 0.));
        assert_eq!(report.peaks.len(), 1);
        assert!(
            (report.peaks[0].azimuth_deg - 359.).abs() <= 1. || report.peaks[0].azimuth_deg == 0.
        );
    }
    assert!(
        spectrum(&p, &temp.input(), Music, 2, 0.01)
            .unwrap_err()
            .contains("协方差秩")
    );
    let capon = spectrum(&p, &temp.input(), Mvdr, 2, 0.01).unwrap();
    assert_eq!(capon.peaks.len(), 1);
    assert!(capon.warnings.iter().any(|s| s.contains("仅有 1 个")));
}

#[test]
fn rejects_missing_spatial_or_temporal_information() {
    let temp = Temp::new("bad");
    let p = example();
    for kind in 0..6 {
        write(&temp.input(), 16_384, |t, i| match kind {
            0 => 0,
            1 => 100 + i as i16,
            2 => {
                if t == 5100 + i {
                    5000
                } else {
                    0
                }
            }
            3 => {
                if i == 3 {
                    0
                } else {
                    ((t % 17) * 31) as i16
                }
            }
            4 => {
                if t == 700 && i == 2 {
                    i16::MAX
                } else {
                    (t % 71) as i16
                }
            }
            _ => (5000. * (TAU * 1333. * (t + i) as f64 / 48000.).sin()).round() as i16,
        });
        for method in [Mvdr, Music] {
            assert!(
                spectrum(&p, &temp.input(), method, 1, 0.01).is_err(),
                "kind {kind}"
            );
        }
        if kind < 5 {
            assert!(mvdr_beam(&p, &temp.input(), &temp.output(), 0.01).is_err());
            assert!(!temp.output().exists());
        }
    }
    write(&temp.input(), 1024, |t, i| ((t + i) % 101) as i16);
    assert!(
        spectrum(&p, &temp.input(), Music, 1, 0.1)
            .unwrap_err()
            .contains("过短")
    );
    assert!(mvdr_beam(&p, &temp.input(), &temp.output(), 0.1).is_err());
}

#[test]
fn no_false_peaks_from_common_or_independent_noise() {
    let temp = Temp::new("noise");
    let p = example();
    for independent in [false, true] {
        let mut state = 13u32;
        write(&temp.input(), 32_768, |_, i| {
            if independent || i == 0 {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            }
            (state >> 18) as i16 - 8192
        });
        for method in [Mvdr, Music] {
            assert!(spectrum(&p, &temp.input(), method, 1, 0.01).is_err());
        }
    }
}

#[test]
fn known_target_is_independent_of_horizontal_observability_and_preserves_edges() {
    let temp = Temp::new("ola");
    let mut p = example();
    for (i, e) in p.elements.iter_mut().enumerate() {
        e.position_mm = [0., 0., i as f64 * 10.];
        if i >= 2 {
            e.weight = 0.;
        }
    }
    let sample = |t: usize| ((t * 7123 + 564) % 25000) as i16 - 12500;
    write(&temp.input(), 18_397, |t, i| {
        if i >= 2 { i16::MAX } else { sample(t) }
    });
    assert!(spectrum(&p, &temp.input(), Mvdr, 1, 0.01).is_err());
    let report = mvdr_beam(&p, &temp.input(), &temp.output(), 0.0001).unwrap();
    assert_eq!(report.active_channels, 2);
    assert_eq!(report.channels.len(), 6);
    assert_eq!(report.clipped_samples, 0);
    let mut wav = WavReader::open(temp.output()).unwrap();
    assert_eq!(wav.duration(), 18_397);
    assert_eq!(wav.spec().channels, 1);
    for (n, s) in wav.samples::<i16>().enumerate() {
        assert_eq!(s.unwrap(), sample(n));
    }
    let original = fs::read(temp.output()).unwrap();
    assert!(mvdr_beam(&p, &temp.input(), &temp.output(), 1.).is_err());
    assert_eq!(original, fs::read(temp.output()).unwrap());
}

#[test]
fn invalid_model_order_geometry_loading_and_nulls() {
    let temp = Temp::new("limits");
    let mut p = example();
    chirp(&temp.input(), &p, 37.);
    for count in [0, 6, 9] {
        assert!(spectrum(&p, &temp.input(), Music, count, 0.01).is_err());
    }
    for loading in [0., -1., 1.1, 1e-5, f64::NAN] {
        assert!(spectrum(&p, &temp.input(), Mvdr, 2, loading).is_err());
        assert!(mvdr_beam(&p, &temp.input(), &temp.output(), loading).is_err());
    }
    p.focus_mm = Some(1000.);
    assert!(spectrum(&p, &temp.input(), Mvdr, 2, 0.01).is_err());
    assert!(mvdr_beam(&p, &temp.input(), &temp.output(), 0.01).is_err());
    p.focus_mm = None;
    for (i, e) in p.elements.iter_mut().enumerate() {
        e.position_mm = [10. * i as f64, 0., 0.];
        e.pattern = "cardioid".into();
        e.axis = [-1., 0., 0.];
    }
    assert!(
        spectrum(&p, &temp.input(), Music, 1, 0.01)
            .unwrap_err()
            .contains("共线")
    );
    assert!(
        mvdr_beam(&p, &temp.input(), &temp.output(), 0.01)
            .unwrap_err()
            .contains("零点")
    );
    assert!(!temp.output().exists());
}

#[test]
fn cli_errors_are_json_only_and_leave_no_output() {
    let temp = Temp::new("cli");
    let project = temp.0.join("array.json");
    fs::write(&project, serde_json::to_vec(&example()).unwrap()).unwrap();
    fs::write(temp.input(), b"not a wave").unwrap();
    for args in [
        vec!["music", "-1"],
        vec!["capon", "1"],
        vec!["mvdr", "1", "nan"],
        vec!["music", "2"],
    ] {
        let r = Command::new(env!("CARGO_BIN_EXE_arraycraft"))
            .arg("spectrum")
            .arg(&project)
            .arg(temp.input())
            .args(args)
            .output()
            .unwrap();
        assert!(!r.status.success() && r.stdout.is_empty());
        let message: serde_json::Value = serde_json::from_slice(&r.stderr).unwrap();
        assert!(message["error"].is_string());
    }
    let output = Command::new(env!("CARGO_BIN_EXE_arraycraft"))
        .arg("mvdr-beam")
        .arg(&project)
        .arg(temp.input())
        .arg(temp.output())
        .output()
        .unwrap();
    assert!(!output.status.success() && output.stdout.is_empty() && !temp.output().exists());
}
