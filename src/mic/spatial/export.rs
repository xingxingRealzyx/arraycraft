use super::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct MvdrReport {
    pub format: &'static str,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub loading: f64,
    pub fft_size: usize,
    pub windows: usize,
    pub clipped_samples: usize,
    pub frames: usize,
    pub sample_rate_hz: u32,
    pub channels: Vec<String>,
    pub active_channels: usize,
    pub warnings: Vec<String>,
}

/// Train one MVDR filter per positive-frequency bin on this recording and
/// reconstruct the full offline signal with square-root Hann overlap-add.
pub fn mvdr_beam(
    p: &Project,
    input: &Path,
    output: &Path,
    loading: f64,
) -> Result<MvdrReport, String> {
    check_loading(loading)?;
    if p.focus_mm.is_some() {
        return Err("MVDR 导出只支持远场，请先关闭近场聚焦".into());
    }
    let audio = read(p, input)?;
    let mut bank = Bank::prepare(p, &audio, false)?;
    let n = bank.fft.len();
    let m = bank.sensors.len();
    let cov = bank.covariance(&audio, p)?;
    let mut filters = Vec::with_capacity(n / 2 + 1);
    for (k, r) in cov.into_iter().enumerate() {
        let a = bank.steering(p, p.azimuth_deg, p.elevation_deg, k as f64 * bank.step_hz);
        if a.norm_squared() < 1e-8 {
            return Err("目标落在启用阵元的指向性零点".into());
        }
        let factor = loaded(r, loading).cholesky().ok_or("MVDR 协方差求解失败")?;
        let w = factor.solve(&a);
        let denominator = a.dotc(&w).re;
        if !denominator.is_finite() || denominator <= 0. {
            return Err("MVDR 权重归一化失败，请检查加载和通道".into());
        }
        let mut row = Vec::with_capacity(m);
        for (i, v) in w.iter().enumerate() {
            let h = v.conj() * bank.corrections[i][k] / denominator;
            if !h.is_finite() {
                return Err("MVDR 权重无效".into());
            }
            row.push(h);
        }
        filters.push(row);
    }
    let inverse = FftPlanner::new().plan_fft_inverse(n);
    let mut blocks = vec![vec![C::ZERO; n]; m];
    let mut spectrum = vec![C::ZERO; n];
    let mut signal = vec![0.; audio.frames];
    for offset in (0..audio.frames + n / 2).step_by(n / 2) {
        let start = offset as isize - (n / 2) as isize;
        bank.transform(&audio, start, &mut blocks, false);
        for (k, h) in filters.iter().enumerate() {
            let y: C = h.iter().zip(&blocks).map(|(v, b)| v * b[k]).sum();
            spectrum[k] = y;
            if k == 0 || k == n / 2 {
                spectrum[k].im = 0.;
            } else {
                spectrum[n - k] = y.conj();
            }
        }
        inverse.process(&mut spectrum);
        for (i, y) in spectrum.iter().enumerate() {
            if let Some(sample) = signal.get_mut((start + i as isize) as usize) {
                *sample += y.re * bank.window[i] / n as f64;
            }
        }
    }
    if signal.iter().any(|x| !x.is_finite()) {
        return Err("MVDR 输出非有限值".into());
    }
    let clipped_samples =
        super::super::beam::write_pcm(p.sample_rate_hz, output, signal.into_iter())?;
    if clipped_samples > 0 {
        bank.warnings.push(format!(
            "MVDR 输出有 {clipped_samples} 帧削波，请降低增益或增大加载"
        ));
    }
    Ok(MvdrReport {
        format: "arraycraft.mvdr-beam/1",
        azimuth_deg: p.azimuth_deg,
        elevation_deg: p.elevation_deg,
        loading,
        fft_size: n,
        windows: bank.windows,
        clipped_samples,
        frames: audio.frames,
        sample_rate_hz: p.sample_rate_hz,
        channels: p.elements.iter().map(|e| e.id.clone()).collect(),
        active_channels: m,
        warnings: bank.warnings,
    })
}
