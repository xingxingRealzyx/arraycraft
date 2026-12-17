//! Offline narrowband covariance estimates shared by the two spatial scans
//! and the distortionless filter. Do not estimate a bearing to steer a beam.
mod export;
mod scan;
pub use export::{MvdrReport, mvdr_beam};
pub use scan::{Peak, SpectrumMethod, SpectrumReport, spectrum};

use super::{Recording, read};
use crate::{
    Project,
    geometry::{dot, norm, sub},
};
use nalgebra::{DMatrix, DVector};
use num_complex::Complex64 as C;
use rustfft::{Fft, FftPlanner};
use std::{f64::consts::TAU, path::Path, sync::Arc};

pub const DEFAULT_LOADING: f64 = 0.01;
const MAX_WINDOWS: usize = 128;

fn check_loading(loading: f64) -> Result<(), String> {
    if !(0.0001..=1.).contains(&loading) {
        return Err("对角加载比例须在 0.0001 至 1 之间".into());
    }
    Ok(())
}

struct Sensor {
    channel: usize,
    position: [f64; 3],
    cardioid: Option<[f64; 3]>,
    taper: f64,
}

struct Bank {
    sensors: Vec<Sensor>,
    corrections: Vec<Vec<C>>,
    fft: Arc<dyn Fft<f64>>,
    window: Vec<f64>,
    step_hz: f64,
    windows: usize,
    warnings: Vec<String>,
}

impl Bank {
    fn prepare(p: &Project, audio: &Recording, scan: bool) -> Result<Self, String> {
        let fs = p.sample_rate_hz as f64;
        let fft_size = (p.sample_rate_hz as usize)
            .div_ceil(48)
            .next_power_of_two()
            .clamp(256, 4096);
        let step_hz = fs / fft_size as f64;
        let active: Vec<_> = p
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.weight > 0.)
            .collect();
        let m = active.len();
        if scan && m < 3 {
            return Err("水平方位谱至少需要 3 个启用的非共线阵元".into());
        }
        if m < 2 {
            return Err("MVDR 至少需要 2 个启用声道".into());
        }
        let minimum = (m + 1).max(8);
        if audio.frames < (minimum + 1) * (fft_size / 2) {
            return Err(format!(
                "录音过短，协方差至少需要 {minimum} 个完整时窗，建议录制 0.5 秒以上"
            ));
        }
        let count = (audio.frames - fft_size) / (fft_size / 2) + 1;
        let windows = count.min(MAX_WINDOWS);
        let mut warnings = Vec::new();
        if count > windows {
            warnings.push(format!(
                "按时间均匀抽取 {windows} 个时窗估计协方差，短时事件可能遗漏"
            ));
        }
        let mut origin = [0.; 3];
        for (_, e) in &active {
            for (v, x) in origin.iter_mut().zip(e.position_mm) {
                *v += x / m as f64;
            }
        }
        let max_weight = active.iter().map(|(_, e)| e.weight).fold(0., f64::max);
        let reference = active[0].1.delay_us;
        let mut sensors = Vec::with_capacity(m);
        let mut corrections = Vec::with_capacity(m);
        for &(channel, e) in &active {
            if audio.clipped[channel] {
                return Err(format!("{} 含有削波样本，请降低录音增益或停用该声道", e.id));
            }
            let taper = (e.weight / max_weight).sqrt();
            if taper < 1e-4 {
                return Err(format!("{} 权重过小，请调整权重或明确停用", e.id));
            }
            sensors.push(Sensor {
                channel,
                position: sub(e.position_mm, origin),
                cardioid: (e.pattern == "cardioid").then(|| e.axis.map(|x| x / norm(e.axis))),
                taper,
            });
            // Positive correction delay lags, positive constant phase leads.
            // The first enabled channel defines the common delay reference.
            let scale = taper * 10f64.powf(e.gain_db / 20.);
            corrections.push(
                (0..=fft_size / 2)
                    .map(|k| {
                        let hz = k as f64 * step_hz;
                        C::from_polar(
                            scale,
                            e.phase_deg.to_radians() - TAU * hz * (e.delay_us - reference) * 1e-6,
                        )
                    })
                    .collect(),
            );
        }
        let mut longest = [0.; 3];
        let mut nearest = vec![f64::INFINITY; m];
        for (i, (_, a)) in active.iter().enumerate() {
            for (j, (_, b)) in active[..i].iter().enumerate() {
                let mut d = sub(a.position_mm, b.position_mm);
                if scan {
                    d[2] = 0.;
                }
                let distance = norm(d);
                let span =
                    distance / (1000. * p.speed_m_s) + (a.delay_us - b.delay_us).abs() * 1e-6;
                if span * fs >= fft_size as f64 / 8. {
                    return Err("几何与校准时差超过短时傅里叶窗的 1/8，请检查阵列和通道延时".into());
                }
                if distance > norm(longest) {
                    longest = d;
                }
                nearest[i] = nearest[i].min(distance);
                nearest[j] = nearest[j].min(distance);
            }
        }
        if scan
            && sensors.iter().all(|s| {
                let d = sub(s.position, sensors[0].position);
                (d[0] * longest[1] - d[1] * longest[0]).abs() <= 1e-5 * dot(longest, longest)
            })
        {
            return Err("阵元水平投影共线或接近共线，无法排除镜像方位，请使用 SRP 检查歧义".into());
        }
        let upper = if scan {
            8000f64.min(0.45 * fs)
        } else {
            fs / 2.
        };
        if nearest.iter().any(|d| 2. * d * upper > 1000. * p.speed_m_s) {
            let band = if scan { "扫描范围" } else { "输出频带" };
            warnings.push(format!(
                "{band}上限 {upper:.0} Hz 超过部分阵元的半波长间距限制，需复核空间混叠"
            ));
        }
        let window = (0..fft_size)
            .map(|i| (std::f64::consts::PI * (i as f64 + 0.5) / fft_size as f64).sin())
            .collect();
        Ok(Self {
            sensors,
            corrections,
            fft: FftPlanner::new().plan_fft_forward(fft_size),
            window,
            step_hz,
            windows,
            warnings,
        })
    }

    fn transform(&self, audio: &Recording, start: isize, blocks: &mut [Vec<C>], center: bool) {
        let channels = audio.clipped.len();
        for (block, sensor) in blocks.iter_mut().zip(&self.sensors) {
            let sample = |i: usize| {
                let frame = (start + i as isize) as usize;
                if frame < audio.frames {
                    f64::from(audio.data[frame * channels + sensor.channel])
                } else {
                    0.
                }
            };
            let mean = if center {
                (0..block.len()).map(sample).sum::<f64>() / block.len() as f64
            } else {
                0.
            };
            for (i, x) in block.iter_mut().enumerate() {
                *x = C::new((sample(i) - mean) * self.window[i], 0.);
            }
            self.fft.process(block);
        }
    }

    fn covariance(&self, audio: &Recording, p: &Project) -> Result<Vec<DMatrix<C>>, String> {
        let n = self.fft.len();
        let m = self.sensors.len();
        let mut blocks = vec![vec![C::ZERO; n]; m];
        let mut cov = vec![DMatrix::<C>::zeros(m, m); n / 2 + 1];
        let (mut power, mut squared) = (0., 0.);
        for t in 0..self.windows {
            let start = t * (audio.frames - n) / (self.windows - 1);
            self.transform(audio, start as isize, &mut blocks, true);
            let mut frame_power = 0.;
            for (k, r) in cov.iter_mut().enumerate() {
                for i in 0..m {
                    blocks[i][k] *= self.corrections[i][k];
                    let x = blocks[i][k];
                    frame_power += x.norm_sqr();
                    for j in 0..=i {
                        r[(j, i)] += blocks[j][k] * x.conj();
                    }
                }
            }
            power += frame_power;
            squared += frame_power * frame_power;
        }
        for r in &mut cov {
            for i in 0..m {
                for j in 0..i {
                    r[(i, j)] = r[(j, i)].conj();
                }
            }
        }
        for (i, s) in self.sensors.iter().enumerate() {
            let energy: f64 = cov[1..].iter().map(|r| r[(i, i)].re).sum();
            if !energy.is_finite() || energy <= 0. {
                return Err(format!(
                    "{} 静音、仅有直流或无有效能量，请检查同步录音",
                    p.elements[s.channel].id
                ));
            }
        }
        if power * power < 3. * squared {
            return Err("有效时窗不足，请使用持续的同步录音，避免孤立脉冲".into());
        }
        Ok(cov)
    }

    fn steering(&self, p: &Project, az: f64, el: f64, hz: f64) -> DVector<C> {
        let (sa, ca) = az.to_radians().sin_cos();
        let (se, ce) = el.to_radians().sin_cos();
        let look = [ca * ce, sa * ce, se];
        DVector::from_iterator(
            self.sensors.len(),
            self.sensors.iter().map(|s| {
                let gain = s
                    .cardioid
                    .map_or(1., |axis| 0.5 * (1. + dot(axis, look).clamp(-1., 1.)));
                let ahead = dot(s.position, look) / (1000. * p.speed_m_s);
                C::from_polar(s.taper * gain, TAU * hz * ahead)
            }),
        )
    }
}

fn loaded(mut covariance: DMatrix<C>, loading: f64) -> DMatrix<C> {
    let mean = covariance.trace().re / covariance.nrows() as f64;
    if mean <= 0. {
        return DMatrix::identity(covariance.nrows(), covariance.ncols());
    }
    covariance.unscale_mut(mean);
    for i in 0..covariance.nrows() {
        covariance[(i, i)] += loading;
    }
    covariance
}
