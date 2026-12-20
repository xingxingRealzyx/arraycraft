//! Heuristic only. Changes of incidence remove constant hardware delays.
//! Centring removes the common timing offset, even for a swapped reference.
use super::CalibrationReport;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Wiring {
    pub usable_trials: usize,
    pub sufficient_directions: bool,
    pub suspect: bool,
    pub channels: Vec<Residual>,
}

#[derive(Debug, Serialize)]
pub struct Residual {
    pub id: String,
    pub rms_samples: f64,
    pub candidate_id: Option<String>,
}
use crate::geometry::{dot, sub};

fn direction(c: &CalibrationReport) -> [f64; 3] {
    let (s, c_az) = c.azimuth_deg.to_radians().sin_cos();
    let (z, xy) = c.elevation_deg.to_radians().sin_cos();
    [xy * c_az, xy * s, z]
}

pub(super) fn inspect(
    calibration: &CalibrationReport,
    probes: &[CalibrationReport],
    warnings: &mut Vec<String>,
) -> Wiring {
    let p = &calibration.design.project;
    let active: Vec<_> = p.elements.iter().filter(|e| e.weight > 0.).collect();
    let n = active.len();
    let deltas: Vec<_> = probes
        .iter()
        .map(|r| sub(direction(r), direction(calibration)))
        .collect();
    let independent = deltas.iter().any(|a| {
        deltas
            .iter()
            .any(|b| (a[0] * b[1] - a[1] * b[0]).abs() > 0.1)
    });
    let mut result = Wiring {
        usable_trials: probes.len(),
        sufficient_directions: independent,
        suspect: false,
        channels: vec![],
    };
    if !independent {
        warnings.push(
            "声道顺序仅按声明核对。请补充至少两个方向分散的独立水平宽带声源，以复核接线。".into(),
        );
        return result;
    }
    let mut costs = vec![vec![0.; n]; n];
    for (probe, du) in probes.iter().zip(deltas) {
        // fit = expected lag - observed lag. Its change is proportional
        // to (actual position - declared position) dot delta direction.
        let shifts: Vec<_> = probe
            .rows
            .iter()
            .filter(|r| r.enabled)
            .zip(&active)
            .map(|(r, e)| (r.delay_us - e.delay_us) * f64::from(p.sample_rate_hz) / 1e6)
            .collect();
        let mean = shifts.iter().sum::<f64>() / n as f64;
        for (i, a) in active.iter().enumerate() {
            for (j, b) in active.iter().enumerate() {
                let projected = dot(sub(b.position_mm, a.position_mm), du)
                    * f64::from(p.sample_rate_hz)
                    / (1000. * p.speed_m_s);
                costs[i][j] += (shifts[i] - mean - projected).powi(2);
            }
        }
    }
    for (i, row) in costs.iter().enumerate() {
        let rms = |j: usize| (row[j] / probes.len() as f64).sqrt();
        let candidates: Vec<_> = (0..n).filter(|&j| rms(j) < 0.25).collect();
        let candidate_id = match candidates.as_slice() {
            [j] if rms(i) > 0.5 => Some(active[*j].id.clone()),
            _ => None,
        };
        result.channels.push(Residual {
            id: active[i].id.clone(),
            rms_samples: rms(i),
            candidate_id: candidate_id.clone(),
        });
        if rms(i) <= 0.5 {
            continue;
        }
        result.suspect = true;
        let detail = candidate_id
            .map(|id| format!("，更接近 {id} 的位置"))
            .unwrap_or_default();
        warnings.push(format!(
            "{} 跨方位时差残差为 {:.2} 个采样点{detail}，请复核声道顺序、几何与声源方向",
            active[i].id,
            rms(i)
        ));
    }
    result
}
