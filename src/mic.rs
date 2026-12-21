//! Offline multi-channel microphone processing. Inputs follow array element order.
mod beam;
mod calibration;
mod spatial;
mod srp;
mod verification;

use crate::{Project, validate};
use hound::{SampleFormat, WavReader};
use serde::Serialize;
use std::path::Path;

pub use beam::{BeamSummary, header};
pub use calibration::{CalibrationReport, ChannelCorrection, calibrate};
pub use spatial::{
    DEFAULT_LOADING, MvdrReport, Peak, SpectrumMethod, SpectrumReport, mvdr_beam, spectrum,
};
pub use verification::{
    PcbCheck, Source, Verdict, VerificationReport, VerificationRequest, verify, verify_with_pcb,
};

#[derive(Debug, Serialize)]
pub struct MicReport {
    pub format: &'static str,
    pub sample_rate_hz: u32,
    pub frames: usize,
    pub channels: Vec<String>,
    pub azimuth_deg: f64,
    pub alternatives_deg: Vec<f64>,
    pub score: f64,
    /// SRP-PHAT at 0, 1, ... 359 degrees counterclockwise from +X.
    pub srp: Vec<f64>,
    pub band_hz: [f64; 2],
    pub pairs: usize,
    pub windows: usize,
    pub warnings: Vec<String>,
    pub beam: Option<BeamSummary>,
}

/// Keep the original fields when localization succeeds. Without a usable
/// horizontal estimate only the optional `beam` contains the design angles.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum BeamReport {
    Located(MicReport),
    Unlocated {
        format: &'static str,
        sample_rate_hz: u32,
        frames: usize,
        channels: Vec<String>,
        location_error: String,
        warnings: Vec<String>,
        beam: Option<BeamSummary>,
    },
}

struct Recording {
    frames: usize,
    data: Vec<f32>,
    clipped: Vec<bool>,
}

fn read(p: &Project, input: &Path) -> Result<Recording, String> {
    validate(p)?;
    if !(2..=32).contains(&p.elements.len()) || !(8000..=192000).contains(&p.sample_rate_hz) {
        return Err("声源定位支持 2 至 32 个同步声道，采样率 8 至 192 kHz".into());
    }
    let mut reader = WavReader::open(input).map_err(|e| format!("无法读取 WAV · {e}"))?;
    let spec = reader.spec();
    if spec.channels as usize != p.elements.len() || spec.sample_rate != p.sample_rate_hz {
        return Err(format!(
            "录音为 {} 声道、{} Hz，工程需要 {} 声道、{} Hz；通道顺序应与阵元列表一致",
            spec.channels,
            spec.sample_rate,
            p.elements.len(),
            p.sample_rate_hz
        ));
    }
    let frames = reader.duration() as usize;
    if frames < 256 || reader.len() > 32 * 1024 * 1024 {
        return Err("录音至少需要 256 帧，所有通道合计上限为 33,554,432 个样本".into());
    }
    let mut clipped = vec![false; p.elements.len()];
    let data = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Int, bits @ (8 | 16 | 24 | 32)) => {
            let scale = 2f32.powi(1 - bits as i32);
            reader
                .samples::<i32>()
                .enumerate()
                .map(|(i, s)| {
                    s.map(|x| {
                        let full = 1i64 << (bits - 1);
                        clipped[i % p.elements.len()] |=
                            i64::from(x) <= -full || i64::from(x) >= full - 1;
                        x as f32 * scale
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        }
        (SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .enumerate()
            .map(|(i, s)| s.inspect(|x| clipped[i % p.elements.len()] |= x.abs() >= 1.0))
            .collect::<Result<Vec<_>, _>>(),
        _ => return Err("支持 8、16、24、32 位整数 PCM 或 32 位浮点 WAV".into()),
    }
    .map_err(|e| format!("WAV 数据不完整或格式不支持 · {e}"))?;
    if data.iter().any(|x| !x.is_finite()) {
        return Err("录音包含非有限数值".into());
    }
    Ok(Recording {
        frames,
        data,
        clipped,
    })
}

fn write_beam(
    p: &Project,
    recording: &Recording,
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<BeamSummary, String> {
    let summary = beam::write(p, recording, path)?;
    if summary.clipped_samples > 0 {
        warnings.push(format!(
            "输出有 {} 帧发生削波，请降低录音增益",
            summary.clipped_samples
        ));
    }
    Ok(summary)
}

/// Require a horizontal estimate and optionally write a beam. For steering
/// with a known target and optional localization use [`beamform`].
pub fn process(p: &Project, input: &Path, output: Option<&Path>) -> Result<MicReport, String> {
    let recording = read(p, input)?;
    let mut report = srp::estimate(p, &recording)?;
    if let Some(path) = output {
        report.beam = Some(write_beam(p, &recording, path, &mut report.warnings)?);
    }
    Ok(report)
}

/// Check the recording and report localization limitations before exporting.
pub fn inspect_audio(p: &Project, input: &Path) -> Result<BeamReport, String> {
    evaluate(p, input, None)
}

/// Steer at the project target even when a horizontal bearing is unobservable.
pub fn beamform(p: &Project, input: &Path, output: &Path) -> Result<BeamReport, String> {
    evaluate(p, input, Some(output))
}

fn evaluate(p: &Project, input: &Path, output: Option<&Path>) -> Result<BeamReport, String> {
    let recording = read(p, input)?;
    let export = |warnings: &mut Vec<String>| {
        output
            .map(|path| write_beam(p, &recording, path, warnings))
            .transpose()
    };
    match srp::estimate(p, &recording) {
        Ok(mut report) => {
            report.beam = export(&mut report.warnings)?;
            Ok(BeamReport::Located(report))
        }
        Err(location_error) => {
            // A missing cross spectrum may also mean silence or DC only.
            // Do not turn an empty recording into a successful fallback.
            let n = p.elements.len();
            if !recording.data.chunks_exact(n).skip(1).any(|frame| {
                p.elements
                    .iter()
                    .enumerate()
                    .any(|(i, e)| e.weight > 0. && frame[i] != recording.data[i])
            }) {
                return Err("启用的录音通道全为静音或直流，无法合成波束".into());
            }
            let mut warnings = vec![];
            let beam = export(&mut warnings)?;
            if beam.is_some() {
                warnings.push("无法估计水平方位，已按工程指定的方向和焦距合成波束".into());
            }
            Ok(BeamReport::Unlocated {
                format: "arraycraft.microphone/1",
                sample_rate_hz: p.sample_rate_hz,
                frames: recording.frames,
                channels: p.elements.iter().map(|e| e.id.clone()).collect(),
                location_error,
                warnings,
                beam,
            })
        }
    }
}
