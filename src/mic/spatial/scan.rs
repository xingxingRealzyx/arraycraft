use super::*;
use nalgebra::linalg::SymmetricEigen;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SpectrumMethod {
    Mvdr,
    Music,
}

#[derive(Debug, Serialize)]
pub struct Peak {
    pub azimuth_deg: f64,
    pub level_db: f64,
}

#[derive(Debug, Serialize)]
pub struct SpectrumReport {
    pub format: &'static str,
    pub method: SpectrumMethod,
    pub sources: usize,
    pub loading: Option<f64>,
    pub spectrum_db: Vec<f64>,
    pub peaks: Vec<Peak>,
    pub band_hz: [f64; 2],
    pub bins: usize,
    pub windows: usize,
    pub frames: usize,
    pub sample_rate_hz: u32,
    pub channels: Vec<String>,
    pub active_channels: usize,
    pub warnings: Vec<String>,
}

// Reject bins whose requested signal subspace cannot be separated. The
// eigenvalues of a Hermitian covariance are real but not ordered by nalgebra.
fn noise_projection(r: DMatrix<C>, sources: usize) -> Result<Option<DMatrix<C>>, String> {
    let m = r.nrows();
    let eig = SymmetricEigen::try_new(r, 1e-12, 1024).ok_or("MUSIC 协方差特征分解未收敛")?;
    let mut order: Vec<_> = (0..m).collect();
    let values = &eig.eigenvalues;
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    let floor = (1.7 * values[order[sources]]).max(0.001 * values[order[0]]);
    if values[order[sources - 1]] <= floor {
        return Ok(None);
    }
    let noise = eig.eigenvectors.select_columns(&order[sources..]);
    Ok(Some(&noise * noise.adjoint()))
}

fn candidates(db: &[f64], limit: usize) -> Vec<Peak> {
    let mut maxima: Vec<usize> = (0..360)
        .filter(|&i| db[i] > db[(i + 359) % 360] && db[i] >= db[(i + 1) % 360] && db[i] >= -12.)
        .collect();
    maxima.sort_by(|&a, &b| db[b].total_cmp(&db[a]));
    let mut peaks = Vec::<Peak>::new();
    for i in maxima {
        let valley = |step: usize| {
            (1..=45)
                .map(|d| db[(i + step * d) % 360])
                .take_while(|&v| v <= db[i])
                .fold(db[i], f64::min)
        };
        if db[i] - valley(1).max(valley(359)) < 0.5
            || peaks.iter().any(|peak| {
                let d = i.abs_diff(peak.azimuth_deg as usize);
                d.min(360 - d) < 8
            })
        {
            continue;
        }
        peaks.push(Peak {
            azimuth_deg: i as f64,
            level_db: db[i],
        });
        if peaks.len() == limit {
            break;
        }
    }
    peaks
}

/// Incoherent wideband Capon or MUSIC spectrum, one sample per horizontal degree.
/// MUSIC requires a model order; for Capon, sources only limits the peak list.
pub fn spectrum(
    p: &Project,
    input: &Path,
    method: SpectrumMethod,
    sources: usize,
    loading: f64,
) -> Result<SpectrumReport, String> {
    check_loading(loading)?;
    if p.focus_mm.is_some() {
        return Err("方位谱只支持远场，请先关闭近场聚焦".into());
    }
    let audio = read(p, input)?;
    let mut bank = Bank::prepare(p, &audio, true)?;
    let m = bank.sensors.len();
    if sources == 0 || sources > 8 || sources >= m {
        return Err("源数应为 1 至 8，且小于启用声道数".into());
    }
    let cov = bank.covariance(&audio, p)?;
    let energy: Vec<_> = cov.iter().map(|r| r.trace().re).collect();
    let max = energy.iter().copied().fold(0., f64::max);
    let upper = 8000f64.min(0.45 * p.sample_rate_hz as f64);
    let mut sum = vec![0.; 360];
    let mut used = vec![];
    let mut contribution = 0.;
    let mut squared = 0.;
    let mut phase_energy = 0.;
    for (k, r) in cov.into_iter().enumerate() {
        let hz = k as f64 * bank.step_hz;
        if !(300. ..=upper).contains(&hz) || energy[k] < 1e-4 * max {
            continue;
        }
        let mut coherence = 0.;
        let mut quadrature = 0.;
        for i in 0..m {
            for j in 0..i {
                let scale = r[(i, i)].re * r[(j, j)].re;
                if scale > 0. {
                    coherence += r[(i, j)].norm_sqr() / scale;
                    quadrature += r[(i, j)].im.powi(2) / scale;
                }
            }
        }
        let pairs = (m * (m - 1) / 2) as f64;
        if coherence / pairs < (2. / bank.windows as f64).max(0.08) {
            continue;
        }
        let q = match method {
            SpectrumMethod::Mvdr => loaded(r, loading)
                .cholesky()
                .ok_or("MVDR 协方差求解失败")?
                .inverse(),
            SpectrumMethod::Music => {
                let Some(q) = noise_projection(loaded(r, 0.), sources)? else {
                    continue;
                };
                q
            }
        };
        let mut powers = [0.; 360];
        let mut best: f64 = 0.;
        for (angle, power) in powers.iter_mut().enumerate() {
            let a = bank.steering(p, angle as f64, 0., hz);
            let norm = a.norm_squared();
            if norm <= 1e-12 {
                continue;
            }
            let den = a.dotc(&(&q * &a)).re / norm;
            if !den.is_finite() || den < -1e-8 {
                return Err("方位谱数值求解不稳定".into());
            }
            *power = 1. / den.max(1e-10);
            best = best.max(*power);
        }
        if best == 0. {
            continue;
        }
        let weight = (energy[k] / max).sqrt();
        for (acc, v) in sum.iter_mut().zip(powers) {
            *acc += weight * v / best;
        }
        contribution += weight;
        squared += weight * weight;
        phase_energy += weight * quadrature / pairs;
        used.push(hz);
    }
    if used.len() < 6 || contribution * contribution < 5. * squared {
        return Err("有效频点不足，请检查宽带信号、独立声源数及协方差秩".into());
    }
    let peak = sum.iter().copied().fold(0., f64::max);
    if phase_energy < 1e-5 * contribution || peak < 0.10 * contribution {
        return Err("跨通道相位或频带间方向一致性不足，无法可靠定位".into());
    }
    let db: Vec<_> = sum
        .iter()
        .map(|x| 10. * (x / peak).max(1e-12).log10())
        .collect();
    let peaks = candidates(&db, sources);
    if peaks.is_empty() || db.iter().all(|&v| v > -2.) {
        return Err("方位谱没有显著独立峰，请检查同步、信噪比和孔径".into());
    }
    if peaks.len() < sources {
        bank.warnings.push(format!(
            "仅有 {} 个可区分的候选峰，不能确认指定数量的独立声源",
            peaks.len()
        ));
    }
    if p.elevation_deg != 0. {
        bank.warnings
            .push("方位谱使用水平远场模型，不使用工程俯仰角".into());
    }
    Ok(SpectrumReport {
        format: "arraycraft.spectrum/1",
        method,
        sources,
        loading: (method == SpectrumMethod::Mvdr).then_some(loading),
        spectrum_db: db,
        peaks,
        band_hz: [used[0], *used.last().unwrap()],
        bins: used.len(),
        windows: bank.windows,
        frames: audio.frames,
        sample_rate_hz: p.sample_rate_hz,
        channels: p.elements.iter().map(|e| e.id.clone()).collect(),
        active_channels: m,
        warnings: bank.warnings,
    })
}
