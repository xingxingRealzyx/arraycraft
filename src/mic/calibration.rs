//! Relative channel correction from a synchronous broadband recording.
//! Raw channels are compared to the first active one, not to the existing
//! corrections: applying an estimate and calibrating again is idempotent.
use super::{Recording, read, srp::spectra};
use crate::catalog::Design;
use num_complex::Complex64 as C;
use rustfft::FftPlanner;
use serde::Serialize;
use std::path::Path;

const WINDOW: usize = 2048;
const UPSAMPLE: usize = 8;
const WINDOWS: usize = 24;

#[derive(Debug, Serialize)]
pub struct ChannelCorrection {
    pub id: String,
    pub enabled: bool,
    pub gain_db: f64,
    pub delay_us: f64,
    pub correlation: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct CalibrationReport {
    pub format: &'static str,
    pub reference: String,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub sample_rate_hz: u32,
    pub frames: usize,
    pub rows: Vec<ChannelCorrection>,
    pub warnings: Vec<String>,
    pub design: Design,
}

// Effective bin count rejects a single tone even if its sidelobes span many bins.
// Reject narrow clusters too: many neighboring bins do not guarantee broadband excitation.
fn energy(
    channel: &[Vec<C>],
    bins: std::ops::RangeInclusive<usize>,
    hz: f64,
) -> Result<f64, String> {
    let mut sum = 0.;
    let mut squared = 0.;
    let mut first = 0.;
    let mut second = 0.;
    for k in bins {
        let power: f64 = channel.iter().map(|w| w[k].norm_sqr()).sum();
        let f = k as f64 * hz;
        sum += power;
        squared += power * power;
        first += f * power;
        second += f * f * power;
    }
    if sum <= 0. {
        return Err("静音或缺少有效信号".into());
    }
    if sum * sum < 16. * squared || second / sum - (first / sum).powi(2) < 300. * 300. {
        return Err("有效频带过窄，请使用宽带校准信号".into());
    }
    Ok(sum)
}

// Zero-padded spectra yield linear cross-correlations. Search all lags before
// applying the delay limit: a stronger out-of-range peak must not wrap into
// the admissible interval. Keep the sign to detect swapped polarity.
fn peak(gcc: &[C], norm: f64) -> Result<(f64, f64), String> {
    let n = gcc.len();
    let idx = (0..n)
        .max_by(|&a, &b| gcc[a].re.abs().total_cmp(&gcc[b].re.abs()))
        .unwrap();
    let center = gcc[idx].re;
    let integer = if idx > n / 2 {
        idx as f64 - n as f64
    } else {
        idx as f64
    };
    if integer.abs() >= (WINDOW * UPSAMPLE / 4) as f64 {
        return Err("相对到达时差超出校准窗口，请检查录音同步和声孔位置".into());
    }
    if center < 0. {
        return Err("互相关主峰反相，请检查极性与通道同步".into());
    }
    let left = gcc[(idx + n - 1) % n].re;
    let right = gcc[(idx + 1) % n].re;
    let curvature = 2. * center - left - right;
    if curvature <= 0. {
        return Err("无法识别互相关主峰".into());
    }
    let fraction = (right - left) / (2. * curvature);
    let correlation = ((center + 0.25 * (right - left) * fraction) / norm).min(1.);
    if correlation < 0.80 {
        return Err(format!(
            "相关系数过低 ({correlation:.3})，请检查声道顺序、同步与信噪比"
        ));
    }
    for i in 0..n {
        let d = i.abs_diff(idx);
        if d.min(n - d) <= 1 {
            continue;
        }
        let mag = gcc[i].re.abs();
        if mag >= 0.9 * center
            && mag >= gcc[(i + n - 1) % n].re.abs()
            && mag >= gcc[(i + 1) % n].re.abs()
        {
            return Err("互相关存在多个相近的峰，时差有歧义，请更换宽带信号并减少反射".into());
        }
    }
    Ok(((integer + fraction) / UPSAMPLE as f64, correlation))
}

/// Estimate the gain and additional delay to apply to each enabled channel.
/// Angles describe the calibration source in the array frame, independently
/// of the design's beam steering direction. Disabled rows stay untouched.
pub fn calibrate(
    design: Design,
    path: &Path,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Result<CalibrationReport, String> {
    let reference = check_setup(&design, azimuth_deg, elevation_deg)?;
    let recording = read(&design.project, path)?;
    fit(design, &recording, reference, azimuth_deg, elevation_deg)
}

pub(super) fn check_setup(
    design: &Design,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Result<usize, String> {
    design.check_recording()?;
    if !(-360.0..=360.0).contains(&azimuth_deg) || !(-90.0..=90.0).contains(&elevation_deg) {
        return Err("校准方位角须在 −360° 至 360°，俯仰角须在 −90° 至 90°".into());
    }
    let p = &design.project;
    if p.focus_mm.is_some() || p.elements.iter().any(|e| e.pattern != "omni") {
        return Err("校准只支持远场全向阵列".into());
    }
    let mut active = p.elements.iter().enumerate().filter(|(_, e)| e.weight > 0.);
    let reference = active
        .next()
        .map(|(i, _)| i)
        .filter(|_| active.next().is_some())
        .ok_or("校准需要至少两个启用声道")?;
    if p.elements
        .iter()
        .any(|e| e.weight > 0. && e.phase_deg != 0.)
    {
        return Err("校准要求所有启用声道的相位为 0°".into());
    }
    Ok(reference)
}

// Call after check_setup. The verification path fingerprints and evaluates
// the very same decoded samples, even if the file is changed on disk.
pub(super) fn fit(
    mut design: Design,
    recording: &Recording,
    reference: usize,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> Result<CalibrationReport, String> {
    let p = &mut design.project;
    if recording.frames < WINDOW {
        return Err("校准需要至少 2,048 帧的同步宽带录音".into());
    }
    for (e, clipped) in p.elements.iter().zip(&recording.clipped) {
        if e.weight > 0. && *clipped {
            return Err(format!("{} 含有削波样本，请降低录音增益后重新录制", e.id));
        }
    }

    let fs = f64::from(p.sample_rate_hz);
    let hz = fs / (2 * WINDOW) as f64;
    let bins = (100. / hz).ceil() as usize..=(8000_f64.min(0.45 * fs) / hz).floor() as usize;
    let spans = (recording.frames - WINDOW).div_ceil(WINDOW / 2) + 1;
    let mut warnings = vec![];
    if spans > WINDOWS {
        warnings.push("长录音按时间均匀抽窗，请确保校准信号连续稳定".into());
    }
    let mut planner = FftPlanner::new();
    let spec = spectra(
        recording,
        p.elements.len(),
        WINDOW,
        spans.min(WINDOWS),
        &mut planner,
    );
    let mut gcc = vec![C::ZERO; 2 * WINDOW * UPSAMPLE];
    let inverse = planner.plan_fft_inverse(gcc.len());
    let reference_id = p.elements[reference].id.clone();
    let origin = p.elements[reference].position_mm;
    let power_ref = energy(&spec[reference], bins.clone(), hz)
        .map_err(|err| format!("{reference_id} · {err}"))?;
    let (sa, ca) = azimuth_deg.to_radians().sin_cos();
    let (se, ce) = elevation_deg.to_radians().sin_cos();
    let direction = [ca * ce, sa * ce, se];
    let mut rows = Vec::with_capacity(p.elements.len());
    for (i, e) in p.elements.iter_mut().enumerate() {
        let enabled = e.weight > 0.;
        let correlation = if !enabled {
            None
        } else if i == reference {
            e.gain_db = 0.;
            e.delay_us = 0.;
            Some(1.)
        } else {
            let expected = -(0..3)
                .map(|d| (e.position_mm[d] - origin[d]) * direction[d])
                .sum::<f64>()
                * fs
                / (1000. * p.speed_m_s);
            if expected.abs() >= (WINDOW / 4) as f64 {
                return Err(format!("{} 的几何到达时差超出校准窗口", e.id));
            }
            let power =
                energy(&spec[i], bins.clone(), hz).map_err(|err| format!("{} · {err}", e.id))?;
            gcc.fill(C::ZERO);
            for k in bins.clone() {
                gcc[k] = spec[i]
                    .iter()
                    .zip(&spec[reference])
                    .map(|(a, b)| a[k] * b[k].conj())
                    .sum();
            }
            inverse.process(&mut gcc);
            let (lag, quality) = peak(&gcc, (power * power_ref).sqrt())
                .map_err(|err| format!("{} · {err}", e.id))?;
            if quality < 0.90 {
                warnings.push(format!("{} 相关系数仅为 {quality:.3}，建议复测", e.id));
            }
            e.gain_db = 10. * (power_ref / power).log10();
            e.delay_us = (expected - lag) * 1e6 / fs;
            Some(quality)
        };
        rows.push(ChannelCorrection {
            id: e.id.clone(),
            enabled,
            gain_db: e.gain_db,
            delay_us: e.delay_us,
            correlation,
        });
    }
    design.check()?;
    Ok(CalibrationReport {
        format: "arraycraft.calibration/1",
        reference: reference_id,
        azimuth_deg,
        elevation_deg,
        sample_rate_hz: design.project.sample_rate_hz,
        frames: recording.frames,
        rows,
        warnings,
        design,
    })
}
