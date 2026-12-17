//! Coherent receive array in a homogeneous medium. Positive phase leads,
//! positive delay lags. The look vector points *to* the source.
use crate::Project;
use crate::geometry::{centroid, check_positions, dot, norm, sub};
use num_complex::Complex64;
use serde::Serialize;
use std::collections::HashSet;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub azimuth_db: Vec<f64>,
    pub elevation_db: Vec<f64>,
    pub sphere_db: Vec<Vec<f64>>,
    pub delays_us: Vec<f64>,
    pub weights: Vec<f64>,
    pub peak_deg: f64,
    pub peak_level_db: f64,
    pub target_db: f64,
    pub beamwidth_deg: Option<f64>,
    pub sidelobe_db: Option<f64>,
    pub sweep: Vec<SweepPoint>,
    pub aperture_mm: f64,
    pub min_spacing_mm: Option<f64>,
    pub spacing_limit_hz: Option<f64>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SweepPoint {
    pub frequency_hz: f64,
    pub peak_deg: f64,
    pub beamwidth_deg: Option<f64>,
    pub sidelobe_db: Option<f64>,
}

fn angles(az: f64, el: f64) -> Result<(), String> {
    if !(-36_000.0..=36_000.0).contains(&az) || !(-90.0..=90.0).contains(&el) {
        return Err("方位角须为 ±36000° 内的有限数，俯仰角须在 ±90° 内".into());
    }
    Ok(())
}

const MIN_HZ: f64 = 1e-3;
const MAX_HZ: f64 = 1e12;
const NULL_LEVEL: f64 = 1e-12;

fn frequency(hz: f64) -> Result<(), String> {
    if !(MIN_HZ..=MAX_HZ).contains(&hz) {
        return Err("分析频率须在 0.001 Hz 至 1 THz 之间".into());
    }
    Ok(())
}

pub fn validate(p: &Project) -> Result<(), String> {
    if p.format != "arraycraft/1" {
        return Err("工程格式应为 arraycraft/1".into());
    }
    if p.name.trim().is_empty() || p.name.len() > 512 || p.name.chars().any(char::is_control) {
        return Err("工程名称不可为空或包括控制字符，最多 512 字节".into());
    }
    if !(1e-3..=1e12).contains(&p.speed_m_s) || p.sample_rate_hz == 0 {
        return Err("传播速度须在 0.001 至 10¹² m/s 之间，采样率须为正数".into());
    }
    frequency(p.frequency_hz)?;
    angles(p.azimuth_deg, p.elevation_deg)?;
    if let Some(r) = p.focus_mm
        && !(1e-3..=1e12).contains(&r)
    {
        return Err("聚焦距离须在 0.001 至 10¹² mm 之间".into());
    }
    check_positions(&p.elements)?;
    let origin = centroid(&p.elements);
    let mut ids = HashSet::new();
    for (i, e) in p.elements.iter().enumerate() {
        if e.id.trim().is_empty()
            || e.id.len() > 128
            || e.id.chars().any(char::is_control)
            || !ids.insert(e.id.trim())
        {
            return Err(format!(
                "第 {} 个阵元标识须唯一、非空且不超过 128 字节",
                i + 1
            ));
        }
        if !matches!(e.pattern.as_str(), "omni" | "cardioid") {
            return Err(format!("{} 的指向性须为 omni 或 cardioid", e.id));
        }
        if !(1e-12..=1e12).contains(&norm(e.axis)) {
            return Err(format!("{} 的朝向须为有效非零向量", e.id));
        }
        if !(-160.0..=160.0).contains(&e.gain_db)
            || !(-36_000.0..=36_000.0).contains(&e.phase_deg)
            || !(-1e9..=1e9).contains(&e.delay_us)
            || !(0.0..=1e6).contains(&e.weight)
        {
            return Err(format!("{} 的增益、相位、延时或权重超出范围", e.id));
        }
        // The whole focus sphere is sampled. Exclude singular points even when
        // the current look direction doesn't coincide with a sensor.
        if let Some(r) = p.focus_mm
            && (norm(sub(e.position_mm, origin)) - r).abs() < 1e-6
        {
            return Err(format!("聚焦球面与 {} 重合，请调整聚焦距离", e.id));
        }
    }
    if p.elements.iter().all(|e| e.weight == 0.) {
        return Err("至少需要一个正权重阵元".into());
    }
    Ok(())
}

fn unit(az: f64, el: f64) -> [f64; 3] {
    // Keep poles exactly independent of azimuth even for large apertures.
    let components = |a: f64| match a % 360. {
        0. => (0., 1.),
        90. | -270. => (1., 0.),
        180. | -180. => (0., -1.),
        270. | -90. => (-1., 0.),
        a => a.to_radians().sin_cos(),
    };
    let (sa, ca) = components(az);
    let (se, ce) = components(el);
    [ca * ce, sa * ce, se]
}

// Returns path difference, spreading relative to centroid, and the local
// direction to the source. Rationalization preserves small path differences.
fn path(position: [f64; 3], look: [f64; 3], focus: Option<f64>) -> (f64, f64, [f64; 3]) {
    let projection = dot(position, look);
    if let Some(r) = focus {
        let ray = sub(look.map(|u| u * r), position);
        let d = norm(ray);
        let difference = (dot(position, position) - 2. * r * projection) / (d + r);
        (difference, r / d, ray.map(|x| x / d))
    } else {
        (-projection, 1., look)
    }
}

fn steering(p: &Project) -> Vec<f64> {
    let origin = centroid(&p.elements);
    let look = unit(p.azimuth_deg, p.elevation_deg);
    // Remove the common offset first. Large equal channel delays would
    // otherwise erase the much smaller propagation times of RF arrays.
    let base = p
        .elements
        .iter()
        .filter(|e| e.weight > 0.)
        .map(|e| e.delay_us)
        .fold(f64::INFINITY, f64::min);
    let mut result: Vec<_> = p
        .elements
        .iter()
        .map(|e| {
            let (delta, _, _) = path(sub(e.position_mm, origin), look, p.focus_mm);
            -delta * (1000. / p.speed_m_s) + (e.delay_us - base)
        })
        .collect();
    // Muted channels keep their stored calibration, but cannot change
    // the active beam's common latency or required history buffer.
    let min = result
        .iter()
        .zip(&p.elements)
        .filter_map(|(&t, e)| (e.weight > 0.).then_some(t))
        .fold(f64::INFINITY, f64::min);
    for (t, e) in result.iter_mut().zip(&p.elements) {
        *t = if e.weight > 0. { *t - min } else { 0. };
    }
    result
}

/// Nonnegative receive delays in element order. The earliest receiver waits longest.
pub fn delays_us(p: &Project) -> Result<Vec<f64>, String> {
    validate(p)?;
    Ok(steering(p))
}

fn amplitudes(p: &Project) -> Vec<f64> {
    // Scale before multiplying by gain to avoid underflow for small weights.
    let scale = p.elements.iter().map(|e| e.weight).fold(0., f64::max);
    let mut w: Vec<_> = p
        .elements
        .iter()
        .map(|e| (e.weight / scale) * 10f64.powf(e.gain_db / 20.))
        .collect();
    let sum: f64 = w.iter().sum();
    for a in &mut w {
        *a /= sum;
    }
    w
}

/// Real channel amplitudes including gain, normalized to unit sum.
pub fn normalized_weights(p: &Project) -> Result<Vec<f64>, String> {
    validate(p)?;
    Ok(amplitudes(p))
}

struct Channel {
    position: [f64; 3],
    cardioid: Option<[f64; 3]>,
    delay_us: f64,
    phase: f64,
    amplitude: f64,
}

struct Beam {
    channels: Vec<Channel>,
    us_per_mm: f64,
    focus: Option<f64>,
}

impl Beam {
    fn new(p: &Project) -> Self {
        let origin = centroid(&p.elements);
        let channels = p
            .elements
            .iter()
            .zip(steering(p))
            .zip(amplitudes(p))
            .map(|((e, delay_us), amplitude)| Channel {
                position: sub(e.position_mm, origin),
                cardioid: (e.pattern == "cardioid").then(|| e.axis.map(|x| x / norm(e.axis))),
                delay_us,
                phase: (e.phase_deg % 360.).to_radians(),
                amplitude,
            })
            .collect();
        Self {
            channels,
            us_per_mm: 1000. / p.speed_m_s,
            focus: p.focus_mm,
        }
    }

    fn check_precision(&self, hz: f64) -> Result<(), String> {
        // |path difference| <= |position| for both plane and spherical waves.
        // Reject combinations for which even one f64 relative rounding step
        // can already consume 0.001 rad of the phase.
        for ch in &self.channels {
            let max_us = ch.delay_us + norm(ch.position) * self.us_per_mm;
            if ch.amplitude > 0. && hz * max_us * 1e-6 * f64::EPSILON * TAU > 0.001 {
                return Err(
                    "频率与时延组合超出相位计算精度，请降低频率或缩短阵列孔径与通道延时".into(),
                );
            }
        }
        Ok(())
    }

    fn at(&self, look: [f64; 3], frequency: f64) -> Complex64 {
        let mut sum = Complex64::ZERO;
        for ch in &self.channels {
            let (delta, spread, ray) = path(ch.position, look, self.focus);
            let polar = ch
                .cardioid
                .map_or(1., |a| 0.5 * (1. + dot(a, ray).clamp(-1., 1.)));
            let cycles = frequency * (ch.delay_us + delta * self.us_per_mm) / 1e6;
            let phase = ch.phase - TAU * cycles.fract();
            sum += Complex64::from_polar(ch.amplitude * spread * polar, phase);
        }
        sum
    }
}

/// Complex response relative to the incident field at the centroid.
/// Angles and frequency describe the test wave, not a change in steering.
pub fn response(
    p: &Project,
    azimuth_deg: f64,
    elevation_deg: f64,
    frequency_hz: f64,
) -> Result<Complex64, String> {
    validate(p)?;
    angles(azimuth_deg, elevation_deg)?;
    frequency(frequency_hz)?;
    let beam = Beam::new(p);
    beam.check_precision(frequency_hz)?;
    Ok(beam.at(unit(azimuth_deg, elevation_deg), frequency_hz))
}

fn db(amplitude: f64) -> f64 {
    20. * amplitude.max(1e-6).log10()
}

fn maximum(xs: &[f64]) -> f64 {
    xs.iter().copied().fold(0., f64::max)
}

fn relative(xs: &[f64], peak: f64) -> Vec<f64> {
    xs.iter().map(|&x| db(x / peak)).collect()
}

// Use a circular cut. Opposite equal-height lobes are not discarded.
fn metrics(cut: &[f64], target: f64, frequency_hz: f64) -> SweepPoint {
    let peak = maximum(cut);
    let nearest = |i: usize| ((i as f64 - target + 180.).rem_euclid(360.) - 180.).abs();
    let center = (0..360)
        .filter(|&i| peak <= NULL_LEVEL || cut[i] >= peak * (1. - 1e-11))
        .min_by(|&i, &j| nearest(i).total_cmp(&nearest(j)))
        .unwrap();
    let mut result = SweepPoint {
        frequency_hz,
        peak_deg: center as f64,
        beamwidth_deg: None,
        sidelobe_db: None,
    };
    if peak <= NULL_LEVEL {
        return result;
    }
    let sample = |offset: i32| cut[(center as i32 + offset).rem_euclid(360) as usize];
    let half = peak * FRAC_1_SQRT_2;
    let crossing = |dir: i32| {
        let k = (1..360).find(|&k| sample(k * dir) < half)?;
        let prev = sample((k - 1) * dir);
        Some((k - 1) as f64 + (prev - half) / (prev - sample(k * dir)))
    };
    result.beamwidth_deg = crossing(-1).zip(crossing(1)).map(|(l, r)| l + r);
    // First rise beyond each trough defines the exclusion region of the main lobe.
    let trough =
        |dir: i32| (1..360).find(|&k| sample((k + 1) * dir) > sample(k * dir) + peak * 1e-10);
    if let (Some(l), Some(r)) = (trough(-1), trough(1))
        && l + r < 359
    {
        let second = ((r + 1)..(360 - l)).map(sample).fold(0., f64::max);
        result.sidelobe_db = Some(db(second / peak));
    }
    result
}

fn dimensions(p: &Project) -> (f64, Option<f64>, Option<f64>) {
    let mut aperture: f64 = 0.;
    let mut min = f64::INFINITY;
    let mut gap: f64 = 0.;
    for (i, a) in p.elements.iter().enumerate() {
        let mut near = f64::INFINITY;
        for (j, b) in p.elements.iter().enumerate() {
            if i == j {
                continue;
            }
            let d = norm(sub(a.position_mm, b.position_mm));
            aperture = aperture.max(d);
            min = min.min(d);
            if a.weight > 0. && b.weight > 0. {
                near = near.min(d);
            }
        }
        if near.is_finite() {
            gap = gap.max(near);
        }
    }
    (
        aperture,
        min.is_finite().then_some(min),
        (gap > 0.).then(|| p.speed_m_s * 500. / gap),
    )
}

/// Directly evaluate the receive field on the two cuts and a 5° spherical grid.
/// Decibels are relative to a common sampled peak, floored at −120 dB.
pub fn analyze(p: &Project) -> Result<Report, String> {
    validate(p)?;
    let beam = Beam::new(p);
    let hz = p.frequency_hz;
    // Shift the four-octave window in whole octaves at the input bounds.
    // Every returned point can be used directly as a new project frequency.
    let mut first = if hz > MAX_HZ / 2. { -48 } else { -36 };
    while hz * 2f64.powi(first / 12) < MIN_HZ {
        first += 12;
    }
    let last = first + 48;
    beam.check_precision(hz * 2f64.powi(last / 12))?;
    let dirs: Vec<_> = (0..360)
        .map(|az| unit(az as f64, p.elevation_deg))
        .collect();
    let cut_at = |f| {
        dirs.iter()
            .map(|&u| beam.at(u, f).norm())
            .collect::<Vec<_>>()
    };
    let azimuth = cut_at(hz);
    let elevation: Vec<_> = (-90..=90)
        .map(|el| beam.at(unit(p.azimuth_deg, el as f64), hz).norm())
        .collect();
    let sphere: Vec<Vec<_>> = (-90..=90)
        .step_by(5)
        .map(|el| {
            (0..360)
                .step_by(5)
                .map(|az| beam.at(unit(az as f64, el as f64), hz).norm())
                .collect()
        })
        .collect();
    let target = beam.at(unit(p.azimuth_deg, p.elevation_deg), hz).norm();
    let peak = sphere.iter().map(|row| maximum(row)).fold(
        maximum(&azimuth).max(maximum(&elevation)).max(target),
        f64::max,
    );
    if peak <= NULL_LEVEL {
        return Err("所有采样方向的响应均接近零，请检查阵元权重与相位".into());
    }
    let selected = metrics(&azimuth, p.azimuth_deg, hz);
    let sweep = (first..=last)
        .map(|step| {
            if step == 0 {
                return selected.clone();
            }
            let f = hz * 2f64.powf(step as f64 / 12.);
            metrics(&cut_at(f), p.azimuth_deg, f)
        })
        .collect();
    let (aperture_mm, min_spacing_mm, spacing_limit_hz) = dimensions(p);
    let mut warnings = Vec::new();
    if hz >= p.sample_rate_hz as f64 / 2. {
        warnings.push("频率达到或超过采样率的一半，结果仅用于连续波分析".into());
    }
    if let Some(limit) = spacing_limit_hz
        && hz > limit
    {
        let value = if limit < 0.1 {
            format!("{limit:.3e}")
        } else {
            format!("{limit:.1}")
        };
        warnings.push(format!(
            "超过最大近邻间距的半波长参考值 {value} Hz，请检查空间混叠"
        ));
    }
    if selected.sidelobe_db.is_some_and(|v| v > -0.5) {
        warnings.push("方位截面存在近等高峰，可能出现方向歧义".into());
    }
    if maximum(&azimuth) <= NULL_LEVEL {
        warnings.push("当前方位截面响应接近零，无法确定主瓣方位，显示设定方向".into());
    } else if selected.beamwidth_deg.is_none() {
        warnings.push("方位截面没有可分辨的半功率边界".into());
    }
    if target < peak * FRAC_1_SQRT_2 {
        warnings.push("目标方向低于采样峰值的半功率，请检查朝向、相位与延时".into());
    }
    if (aperture_mm * 1e-3 * hz / p.speed_m_s) * 5f64.to_radians() > 0.5 {
        warnings.push("孔径相对波长较大，5° 球面采样可能漏掉窄波束".into());
    }
    Ok(Report {
        format: "arraycraft.analysis/1",
        azimuth_db: relative(&azimuth, peak),
        elevation_db: relative(&elevation, peak),
        sphere_db: sphere.iter().map(|row| relative(row, peak)).collect(),
        delays_us: beam.channels.iter().map(|e| e.delay_us).collect(),
        weights: beam.channels.iter().map(|e| e.amplitude).collect(),
        peak_deg: selected.peak_deg,
        peak_level_db: db(peak),
        target_db: db(target / peak),
        beamwidth_deg: selected.beamwidth_deg,
        sidelobe_db: selected.sidelobe_db,
        sweep,
        aperture_mm,
        min_spacing_mm,
        spacing_limit_hz,
        warnings,
    })
}
