use super::Recording;
use crate::{Project, delays_us, normalized_weights, validate};
use hound::{SampleFormat, WavSpec, WavWriter};
use serde::Serialize;
use std::{f64::consts::PI, fmt::Write, fs::OpenOptions, io::BufWriter, path::Path};

const CENTER: usize = 16;
const TAPS: usize = CENTER * 2 + 1;

#[derive(Debug, Serialize)]
pub struct BeamSummary {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub focus_mm: Option<f64>,
    pub delays_samples: Vec<f64>,
    pub fir_latency_samples: usize,
    pub clipped_samples: usize,
}

struct Channel {
    delay: f64,
    gain: f64,
    filter: [f64; TAPS],
}

// Blackman-windowed fractional delay. Causal FIR adds CENTER samples to each channel.
fn taps(frac: f64) -> [f64; TAPS] {
    let mut h = std::array::from_fn(|k| {
        let angle = PI * k as f64 / CENTER as f64;
        let x = PI * (k as f64 - CENTER as f64 - frac);
        let sinc = if x.abs() < 1e-10 { 1.0 } else { x.sin() / x };
        sinc * (0.42 - 0.50 * angle.cos() + 0.08 * (2.0 * angle).cos())
    });
    let dc: f64 = h.iter().sum();
    for tap in &mut h {
        *tap /= dc;
    }
    h
}

fn plan(p: &Project) -> Result<Vec<Channel>, String> {
    validate(p)?;
    if p.frequency_hz >= 0.5 * p.sample_rate_hz as f64 {
        return Err("音频设计频率必须低于采样率的一半".into());
    }
    p.elements
        .iter()
        .zip(delays_us(p)?)
        .zip(normalized_weights(p)?)
        .map(|((e, delay_us), weight)| {
            let delay = delay_us * p.sample_rate_hz as f64 / 1e6;
            if !(0.0..=1_000_000.0).contains(&delay) {
                return Err(format!("阵元 {} 的延时超出 0 至 1,000,000 样本范围", e.id));
            }
            let phase = e.phase_deg.to_radians();
            if phase.sin().abs() > 1e-9 && weight != 0.0 {
                return Err(format!(
                    "阵元 {} 为 {}° 常相位，实数时域波束只支持 180° 的整数倍；宽带转向请用延时",
                    e.id, e.phase_deg
                ));
            }
            Ok(Channel {
                delay,
                gain: weight * phase.cos(),
                filter: taps(delay.fract()),
            })
        })
        .collect()
}

pub(super) fn write(
    p: &Project,
    recording: &Recording,
    path: &Path,
) -> Result<BeamSummary, String> {
    let channels = plan(p)?;
    let samples = (0..recording.frames).map(|t| {
        let mut y = 0.0;
        for (i, ch) in channels.iter().enumerate() {
            let Some(n) = t.checked_sub(ch.delay as usize) else {
                continue;
            };
            let mut sample = 0.0;
            for (k, &h) in ch.filter.iter().take(n + 1).enumerate() {
                sample += h * recording.data[(n - k) * channels.len() + i] as f64;
            }
            y += sample * ch.gain;
        }
        y
    });
    let clipped_samples = write_pcm(p.sample_rate_hz, path, samples)?;
    Ok(BeamSummary {
        azimuth_deg: p.azimuth_deg,
        elevation_deg: p.elevation_deg,
        focus_mm: p.focus_mm,
        delays_samples: channels.iter().map(|c| c.delay).collect(),
        fir_latency_samples: CENTER,
        clipped_samples,
    })
}

pub(super) fn write_pcm(
    sample_rate: u32,
    path: &Path,
    samples: impl Iterator<Item = f64>,
) -> Result<usize, String> {
    let spec = WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("无法新建输出 WAV（不会覆盖已有文件）· {e}"))?;
    let mut clipped_samples = 0;
    let result = (|| -> hound::Result<()> {
        let mut stream = WavWriter::new(BufWriter::new(file), spec)?;
        for y in samples {
            let code = (y * 32768.).round();
            if code < i16::MIN as f64 || code > i16::MAX as f64 {
                clipped_samples += 1;
            }
            // The Rust float-to-integer conversion saturates at the PCM rails.
            stream.write_sample(code as i16)?;
        }
        stream.finalize()
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(path);
        return Err(format!("输出 WAV 失败 · {e}"));
    }
    Ok(clipped_samples)
}

/// Export the same filter as the offline beamformer. No project strings are
/// emitted as raw source. IDs use fixed-width escaped UTF-8 bytes.
pub fn header(p: &Project) -> Result<String, String> {
    let channels = plan(p)?;
    let history = channels.iter().map(|c| c.delay as usize).max().unwrap_or(0) + TAPS;
    let mut s = format!(
        r#"/* ArrayCraft delay-and-sum · C99 / C++11. Channel IDs are UTF-8.
   history[0] = newest simultaneous samples, earlier frames follow. Zero-fill at startup.
   The common FIR latency is in addition to each requested delay. */
#ifndef ARRAYCRAFT_BEAM_H
#define ARRAYCRAFT_BEAM_H
#include <stdint.h>
#define ARRAYCRAFT_CHANNELS {}
#define ARRAYCRAFT_SAMPLE_RATE_HZ {}
#define ARRAYCRAFT_TAPS {TAPS}
#define ARRAYCRAFT_FIR_LATENCY {CENTER}
#define ARRAYCRAFT_HISTORY {history}
typedef struct {{
    const char *id;
    uint32_t offset;
    float delay_samples;
    float weight;
    float fir[ARRAYCRAFT_TAPS];
}} ArrayCraftChannel;

static const ArrayCraftChannel arraycraft_channels[ARRAYCRAFT_CHANNELS] = {{
"#,
        channels.len(),
        p.sample_rate_hz
    );
    for (ch, e) in channels.iter().zip(&p.elements) {
        s.push_str("    { \"");
        for byte in e.id.bytes() {
            write!(s, "\\{byte:03o}").unwrap();
        }
        writeln!(
            s,
            "\", {}u, {:.9e}f, {:.9e}f, {{",
            ch.delay as usize, ch.delay, ch.gain
        )
        .unwrap();
        for row in ch.filter.chunks(4) {
            s.push_str("        ");
            for &tap in row {
                write!(s, "{tap:.9e}f, ").unwrap();
            }
            s.pop();
            s.push('\n');
        }
        s.push_str("    } },\n");
    }
    s.push_str(r#"};

static inline float arraycraft_delay_sum(const float history[ARRAYCRAFT_HISTORY][ARRAYCRAFT_CHANNELS]) {
    float y = 0.0f;
    for (uint32_t i = 0; i < ARRAYCRAFT_CHANNELS; ++i) {
        const ArrayCraftChannel *ch = &arraycraft_channels[i];
        float x = 0.0f;
        for (uint32_t k = 0; k < ARRAYCRAFT_TAPS; ++k)
            x += ch->fir[k] * history[ch->offset + k][i];
        y += x * ch->weight;
    }
    return y;
}
#endif
"#);
    Ok(s)
}
