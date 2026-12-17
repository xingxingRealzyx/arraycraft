//! Offline multi-channel microphone processing. Inputs follow array element order.
mod beam;
mod srp;

use crate::{Project, validate};
use hound::{SampleFormat, WavReader};
use serde::Serialize;
use std::path::Path;

pub use beam::{BeamSummary, header};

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

struct Recording {
    frames: usize,
    data: Vec<f32>,
}

fn read(p: &Project, input: &Path) -> Result<Recording, String> {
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
    let data = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Int, bits @ (8 | 16 | 24 | 32)) => {
            let scale = 2f32.powi(1 - bits as i32);
            reader
                .samples::<i32>()
                .map(|s| s.map(|x| x as f32 * scale))
                .collect::<Result<Vec<_>, _>>()
        }
        (SampleFormat::Float, 32) => reader.samples::<f32>().collect::<Result<Vec<_>, _>>(),
        _ => return Err("支持 8、16、24、32 位整数 PCM 或 32 位浮点 WAV".into()),
    }
    .map_err(|e| format!("WAV 数据不完整或格式不支持 · {e}"))?;
    if data.iter().any(|x| !x.is_finite()) {
        return Err("录音包含非有限数值".into());
    }
    Ok(Recording { frames, data })
}

/// Estimate one horizontal far-field source. If requested, also write a causal
/// mono beam aimed at the project target, never silently at the detected peak.
pub fn process(p: &Project, input: &Path, output: Option<&Path>) -> Result<MicReport, String> {
    validate(p)?;
    if !(2..=32).contains(&p.elements.len()) || !(8000..=192000).contains(&p.sample_rate_hz) {
        return Err("声源定位支持 2 至 32 个同步声道，采样率 8 至 192 kHz".into());
    }
    let recording = read(p, input)?;
    let mut report = srp::estimate(p, &recording)?;
    if let Some(path) = output {
        let summary = beam::write(p, &recording, path)?;
        if summary.clipped_samples > 0 {
            report.warnings.push(format!(
                "输出有 {} 帧发生削波，请降低录音增益",
                summary.clipped_samples
            ));
        }
        report.beam = Some(summary);
    }
    Ok(report)
}
