//! Horizontal plane-wave localization. Average cross spectra before PHAT;
//! inverse FFT of each positive-frequency half spectrum gives the GCC samples.
use super::{MicReport, Recording};
use crate::Project;
use num_complex::Complex64 as C;
use rustfft::FftPlanner;
use std::f64::consts::TAU;

const UPSAMPLE: usize = 8;
const MAX_WINDOWS: usize = 24;
const ANGLES: usize = 360;

pub(super) fn spectra(
    recording: &Recording,
    n: usize,
    win: usize,
    count: usize,
    planner: &mut FftPlanner<f64>,
) -> Vec<Vec<Vec<C>>> {
    let mut result = vec![Vec::with_capacity(count); n];
    let fft = planner.plan_fft_forward(2 * win);
    let taper: Vec<_> = (0..win)
        .map(|k| 0.5 - 0.5 * (TAU * k as f64 / win as f64).cos())
        .collect();
    for t in 0..count {
        let start = t * (recording.frames - win) / (count - 1).max(1);
        for (i, windows) in result.iter_mut().enumerate() {
            let sample = |k| recording.data[(start + k) * n + i] as f64;
            let mean = (0..win).map(sample).sum::<f64>() / win as f64;
            let mut block = vec![C::ZERO; 2 * win];
            for k in 0..win {
                block[k].re = (sample(k) - mean) * taper[k];
            }
            fft.process(&mut block);
            block.truncate(win);
            windows.push(block);
        }
    }
    result
}

fn phat(
    a: &[Vec<C>],
    b: &[Vec<C>],
    bins: std::ops::RangeInclusive<usize>,
    gcc: &mut [C],
) -> (usize, f64) {
    gcc.fill(C::ZERO);
    let mut max_cross = 0.0_f64;
    for k in bins.clone() {
        gcc[k] = a.iter().zip(b).map(|(x, y)| x[k] * y[k].conj()).sum();
        max_cross = max_cross.max(gcc[k].norm());
    }
    // Exclude empty bins and spectral leakage far below the dominant signal.
    let mut used = 0;
    // Energy participation ratio counts effective bins even for a single
    // tone whose window sidelobes extend across many FFT samples.
    let mut sum = 0.0;
    let mut squared = 0.0;
    for k in bins {
        let r = gcc[k].norm();
        if r > 1e-4 * max_cross {
            sum += r;
            squared += r * r;
            gcc[k] /= r;
            used += 1;
        } else {
            gcc[k] = C::ZERO;
        }
    }
    let effective = if squared > 0.0 {
        sum * sum / squared
    } else {
        0.0
    };
    (used, effective)
}

fn at_lag(gcc: &[C], lag: f64) -> f64 {
    let x = lag * UPSAMPLE as f64;
    let j = (x.floor() as isize).rem_euclid(gcc.len() as isize) as usize;
    let f = x - x.floor();
    gcc[j].re * (1.0 - f) + gcc[(j + 1) % gcc.len()].re * f
}

pub(super) fn estimate(p: &Project, audio: &Recording) -> Result<MicReport, String> {
    estimate_checked(p, audio).map(|(report, _)| report)
}

pub(super) fn estimate_checked(
    p: &Project,
    audio: &Recording,
) -> Result<(MicReport, bool), String> {
    let fs = p.sample_rate_hz as f64;
    let n = p.elements.len();
    let win = 1 << audio.frames.min(2048).ilog2();
    let nfft = win * 2;
    let hz = fs / nfft as f64;
    let low = (100.0 / hz).ceil() as usize;
    let high = (8000.0_f64.min(0.45 * fs) / hz).floor() as usize;
    let spans = (audio.frames - win).div_ceil(win / 2) + 1;
    let windows = spans.min(MAX_WINDOWS);
    let mut warnings = vec![];
    let mut planner = FftPlanner::new();
    let spec = spectra(audio, n, win, windows, &mut planner);
    let mut gcc = vec![C::ZERO; nfft * UPSAMPLE];
    let inverse = planner.plan_fft_inverse(gcc.len());
    let mut directions = [(0.0, 0.0); ANGLES];
    for (k, d) in directions.iter_mut().enumerate() {
        *d = (k as f64).to_radians().sin_cos();
    }
    let mut srp = vec![0.0; ANGLES];
    let mut pairs = 0;
    let mut effective_bins = 0.0;
    let mut nearest = vec![f64::INFINITY; n];
    let mut baseline = None;
    let mut line = true;
    for i in 0..n {
        for j in 0..i {
            let (left, right) = (&p.elements[i], &p.elements[j]);
            if left.weight == 0. || right.weight == 0. {
                continue;
            }
            let a = left.position_mm;
            let b = right.position_mm;
            let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
            let dist = dx.hypot(dy);
            if dist == 0.0 {
                continue;
            }
            let per_mm = fs / (1000.0 * p.speed_m_s);
            // PHAT removes positive scalar gains. Only the differential
            // channel correction belongs here, never the steering delays.
            let correction = (left.delay_us - right.delay_us) * fs / 1e6;
            if dist * per_mm + correction.abs() >= win as f64 / 4.0 {
                return Err("最大到达时差过大，需更长的音频窗或更低的采样率".into());
            }
            let (used, effective) = phat(&spec[i], &spec[j], low..=high, &mut gcc);
            if used == 0 {
                continue;
            }
            pairs += 1;
            effective_bins += effective;
            nearest[i] = nearest[i].min(dist);
            nearest[j] = nearest[j].min(dist);
            let (ux, uy) = *baseline.get_or_insert((dx / dist, dy / dist));
            line &= (dx * uy - dy * ux).abs() <= 1e-8 * dist;
            let phase = (left.phase_deg - right.phase_deg).to_radians();
            if phase != 0. {
                let factor = C::from_polar(1., phase);
                for z in &mut gcc[low..=high] {
                    *z *= factor;
                }
            }
            inverse.process(&mut gcc);
            // With X_i conj(X_j), the GCC peak is at arrival_i - arrival_j.
            // A microphone closer to a +X source receives a negative lag.
            for (y, &(sin, cos)) in srp.iter_mut().zip(&directions) {
                let lag = -(dx * cos + dy * sin) * per_mm - correction;
                *y += at_lag(&gcc, lag) / used as f64;
            }
        }
    }
    if pairs == 0 {
        return Err("没有可用的水平麦克风对，请检查静音、声孔位置及录音通道".into());
    }
    for v in &mut srp {
        *v /= pairs as f64;
    }
    let (peak, &score) = srp
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    let mut alternatives: Vec<usize> = (0..ANGLES)
        .filter(|&k| {
            let d = k.abs_diff(peak);
            d.min(ANGLES - d) >= 5
                && srp[k] >= score - 0.02
                && srp[k] > srp[(k + ANGLES - 1) % ANGLES]
                && srp[k] >= srp[(k + 1) % ANGLES]
        })
        .collect();
    alternatives.sort_by(|&a, &b| srp[b].total_cmp(&srp[a]));
    if line {
        warnings.push("有效阵元在水平面投影共线，存在镜像方位歧义".into());
    }
    if !alternatives.is_empty() {
        warnings.push("存在接近的方向峰，单一方位不足以排除多解".into());
    }
    let narrow = effective_bins < 8.0 * pairs as f64;
    if narrow {
        warnings.push("有效频带过窄，单音可能产生多个方向峰".into());
    }
    let weak = score < 0.2 || srp.iter().all(|&x| score - x < 0.02);
    if weak {
        warnings.push("方向峰弱或不突出，请检查同步、信噪比与几何尺寸".into());
    }
    if spans > MAX_WINDOWS {
        warnings.push("长录音按时间均匀抽窗，短时事件可能被漏采".into());
    }
    if p.focus_mm.is_some() || p.elevation_deg != 0.0 {
        warnings.push("定位按水平远场计算，近场或俯仰方向可能有偏差".into());
    }
    let missing = nearest
        .iter()
        .zip(&p.elements)
        .any(|(d, e)| e.weight > 0. && !d.is_finite());
    if missing {
        warnings.push("部分声道缺少有效水平基线或信号，定位已跳过这些通道".into());
    }
    if nearest
        .iter()
        .any(|&d| d.is_finite() && 2.0 * d * high as f64 * hz > 1000.0 * p.speed_m_s)
    {
        warnings.push("定位频带上沿存在最近邻间距超过半波长的阵元，需复核空间混叠".into());
    }
    let ambiguous = line || !alternatives.is_empty() || narrow || weak || missing;
    Ok((
        MicReport {
            format: "arraycraft.microphone/1",
            sample_rate_hz: p.sample_rate_hz,
            frames: audio.frames,
            channels: p.elements.iter().map(|e| e.id.clone()).collect(),
            azimuth_deg: peak as f64,
            alternatives_deg: alternatives.into_iter().map(|a| a as f64).collect(),
            score,
            srp,
            band_hz: [low as f64 * hz, high as f64 * hz],
            pairs,
            windows,
            warnings,
            beam: None,
        },
        ambiguous,
    ))
}
