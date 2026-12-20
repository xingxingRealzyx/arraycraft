//! Coherent vector superposition of sampled transmit far fields. Uses the
//! craft.model/1 peak phasor convention exp(+jωt) at 1 m for 1 W incident.
pub mod model;
use crate::geometry::{MAX_ELEMENTS, dot, norm, sub};
use model::{Field, Input, Radiation, Record};
use nalgebra::DMatrix;
use num_complex::Complex64 as C;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

type Pair = [f64; 2];
type Point = [f64; 3];
const SPEED: f64 = 299_792_458.;
const ETA: f64 = 376.730_313_412;

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Polarization {
    Theta,
    Phi,
    Ludwig3X,
    Ludwig3Y,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub model: String,
    pub position_mm: Point,
    #[serde(default)]
    pub rotation_deg: f64,
    /// Complex excitation in sqrt(W), referenced to the model's port.
    pub weight: Pair,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Coupling {
    pub frequency_hz: f64,
    pub element_ids: Vec<String>,
    pub source: String,
    /// Effective incident waves b = transfer * a. Not a scattering matrix.
    pub transfer: Vec<Vec<Pair>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub format: String,
    pub frequency_hz: f64,
    pub co_polarization: Polarization,
    pub elements: Vec<Element>,
    #[serde(deserialize_with = "model::models")]
    pub models: BTreeMap<String, Input>,
    pub coupling: Option<Coupling>,
}

impl Request {
    /// The direct EMCraft pipe is a single, unrotated 1 W port. More than
    /// one frequency requires an explicit choice in the array request.
    pub fn single(data: Radiation) -> Result<Self, String> {
        let hz = data.fields.first().ok_or("单端口远场缺少采样")?.hz;
        if data.fields.iter().any(|f| f.hz != hz) {
            return Err("单端口导入需要单一频率。多个频率请使用阵列请求指定分析频率。".into());
        }
        Ok(Self {
            format: "arraycraft.antenna/1".into(),
            frequency_hz: hz,
            co_polarization: Polarization::Theta,
            elements: vec![Element {
                id: "P1".into(),
                model: "port".into(),
                position_mm: [0.; 3],
                rotation_deg: 0.,
                weight: [1., 0.],
            }],
            models: BTreeMap::from([("port".into(), Input::Raw(data))]),
            coupling: None,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct Applied {
    pub id: String,
    pub model: String,
    pub phase_center_mm: Point,
    pub rotation_deg: f64,
    pub weight: Pair,
    pub effective_weight: Pair,
}

#[derive(Debug, Serialize)]
pub struct Sample {
    #[serde(flatten)]
    pub field: Field,
    pub e_co_v_m: Pair,
    pub e_cross_v_m: Pair,
    pub intensity_w_sr: f64,
    pub realized_gain_dbi: Option<f64>,
    pub co_dbi: Option<f64>,
    pub cross_dbi: Option<f64>,
    pub xpd_db: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Peak {
    pub azimuth_deg: f64,
    /// At a pole the azimuth is only a spherical-basis label.
    pub azimuth_defined: bool,
    pub elevation_deg: f64,
    pub realized_gain_dbi: f64,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub frequency_hz: f64,
    pub co_polarization: Polarization,
    pub incident_power_w: f64,
    pub effective_power_w: f64,
    pub coupling_applied: bool,
    pub coupling: Option<Coupling>,
    pub models: BTreeMap<String, Record>,
    pub elements: Vec<Applied>,
    pub fields: Vec<Sample>,
    pub peak: Peak,
    pub warnings: Vec<String>,
}

fn validate_name(s: &str, max: usize) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= max && !s.chars().any(char::is_control)
}

fn complex([re, im]: Pair) -> C {
    C::new(re, im)
}
fn pair(z: C) -> Pair {
    [z.re, z.im]
}
fn power(input: &[C]) -> f64 {
    input.iter().map(|v| v.norm_sqr()).sum()
}

impl Coupling {
    fn apply(&self, request: &Request, weights: &[C]) -> Result<Vec<C>, String> {
        let n = weights.len();
        if self.frequency_hz != request.frequency_hz
            || !validate_name(&self.source, 4096)
            || !self
                .element_ids
                .iter()
                .eq(request.elements.iter().map(|e| &e.id))
            || self.transfer.len() != n
            || self.transfer.iter().any(|row| {
                row.len() != n
                    || row
                        .iter()
                        .any(|v| !complex(*v).is_finite() || complex(*v).norm() > 1. + 1e-10)
            })
        {
            return Err("耦合传输矩阵须绑定相同频率和阵元顺序，且具有有效来源和方阵数据".into());
        }
        let t = DMatrix::from_fn(n, n, |i, j| complex(self.transfer[i][j]));
        // A passive map is contractive for *every* drive vector, not just
        // today's weights. The small tolerance admits lossless unitary maps.
        let gram = nalgebra::linalg::SymmetricEigen::try_new(t.adjoint() * &t, 1e-12, 4096)
            .ok_or("耦合传输矩阵无源性校验未收敛")?;
        if gram
            .eigenvalues
            .iter()
            .any(|x| !x.is_finite() || *x > 1. + 1e-10)
        {
            return Err("耦合传输矩阵不满足无源功率约束".into());
        }
        Ok(self
            .transfer
            .iter()
            .map(|row| row.iter().zip(weights).map(|(&c, &w)| complex(c) * w).sum())
            .collect())
    }
}

fn sin_cos(deg: f64) -> (f64, f64) {
    // Keep the poles and cardinal directions exact even for large arrays.
    match deg.rem_euclid(360.) {
        0. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        a => a.to_radians().sin_cos(),
    }
}

fn rotate([x, y, z]: Point, deg: f64) -> Point {
    let (s, c) = sin_cos(deg);
    [x * c - y * s, x * s + y * c, z]
}

fn unit(az: f64, el: f64) -> Point {
    let (s, c) = sin_cos(az);
    let (v, h) = sin_cos(el);
    [c * h, s * h, v]
}

fn polarized(pol: Polarization, az: f64, t: C, p: C) -> (C, C) {
    let (s, c) = sin_cos(az);
    match pol {
        Polarization::Theta => (t, p),
        Polarization::Phi => (p, t),
        Polarization::Ludwig3X => (t * c - p * s, t * s + p * c),
        Polarization::Ludwig3Y => (t * s + p * c, t * c - p * s),
    }
}

fn wrap(az: f64) -> f64 {
    let v = az.rem_euclid(360.);
    if v == 360. { 0. } else { v }
}

// Match rotated grids to 1 nanodegree. Do not interpolate complex samples.
fn key(az: f64, el: f64) -> (i64, i64) {
    (
        (wrap(az) * 1e9).round() as i64 % 360_000_000_000,
        (el * 1e9).round() as i64,
    )
}

fn selected(data: &Radiation, hz: f64) -> Result<Vec<&Field>, String> {
    if data
        .phase_center_mm
        .iter()
        .any(|v| !(-1e7..=1e7).contains(v))
    {
        return Err("相位中心超出范围".into());
    }
    let mut seen = BTreeSet::new();
    let mut slice = vec![];
    for f in &data.fields {
        if !(1e-3..=1e12).contains(&f.hz)
            || !(0. ..360.).contains(&f.azimuth_deg)
            || !(-90. ..=90.).contains(&f.elevation_deg)
            || !f
                .e_theta_v_m
                .iter()
                .chain(&f.e_phi_v_m)
                .all(|v| (-1e12..=1e12).contains(v))
            || !seen.insert((f.hz.to_bits(), key(f.azimuth_deg, f.elevation_deg)))
        {
            return Err("复远场样点无效、重复或角度间距不足".into());
        }
        if f.hz == hz {
            slice.push(f);
        }
    }
    if slice.is_empty() {
        return Err("没有所需频率的复远场样点，禁止跨频率外推".into());
    }
    Ok(slice)
}

fn db(v: f64) -> Option<f64> {
    (v > 0.).then(|| 10. * v.log10())
}

/// Sum fields in the global theta/phi basis at the supplied frequency only.
/// The report is a sampled prediction; mutual interactions are never inferred.
pub fn analyze(request: Request) -> Result<Report, String> {
    let req = &request;
    if req.format != "arraycraft.antenna/1"
        || !(1e-3..=1e12).contains(&req.frequency_hz)
        || !(1..=MAX_ELEMENTS).contains(&req.elements.len())
        || req.models.is_empty()
    {
        return Err("天线请求格式、频率或阵元数量无效".into());
    }
    let mut ids = BTreeSet::new();
    let mut weights = Vec::new();
    for e in &req.elements {
        if !validate_name(&e.id, 128)
            || !ids.insert(e.id.to_ascii_lowercase())
            || !req.models.contains_key(&e.model)
            || e.position_mm.iter().any(|x| !(-1e7..=1e7).contains(x))
            || !(-36000. ..=36000.).contains(&e.rotation_deg)
            || e.weight.iter().any(|x| !(-1e6..=1e6).contains(x))
        {
            return Err(format!("阵元 {} 的名称、模型、位置、旋转或激励无效", e.id));
        }
        weights.push(complex(e.weight));
    }
    let incident_power_w = power(&weights);
    if incident_power_w < 1e-24 {
        return Err("总入射功率为零或过小".into());
    }
    let effective = match &req.coupling {
        Some(c) => c.apply(req, &weights)?,
        None => weights,
    };
    let effective_power_w = power(&effective);
    if effective_power_w < 1e-24 {
        return Err("耦合后没有有效激励".into());
    }
    let mut models = BTreeMap::new();
    let mut slices = BTreeMap::new();
    for (name, model) in &req.models {
        if !validate_name(name, 128) || !req.elements.iter().any(|e| &e.model == name) {
            return Err("辐射模型名称无效或没有对应阵元".into());
        }
        models.insert(name.clone(), model.record()?);
        slices.insert(name, selected(model.data(), req.frequency_hz)?);
    }
    let first = &req.elements[0];
    let grid: Vec<_> = slices[&first.model]
        .iter()
        .map(|f| (wrap(f.azimuth_deg + first.rotation_deg), f.elevation_deg))
        .collect();
    let indices: BTreeMap<_, _> = grid
        .iter()
        .enumerate()
        .map(|(i, &(az, el))| (key(az, el), i))
        .collect();
    if indices.len() != grid.len()
        || grid.len() > 32768
        || grid.len() * req.elements.len() > 4_000_000
    {
        return Err("角度网格重复或所需叠加规模过大".into());
    }
    let mut elements = vec![];
    let mut sums = vec![[C::ZERO; 2]; grid.len()];
    let mut absolute = vec![[0.; 2]; grid.len()];
    let k = TAU * req.frequency_hz / (1000. * SPEED);
    let mut coincident = false;
    for (e, w) in req.elements.iter().zip(effective) {
        let local = rotate(req.models[&e.model].data().phase_center_mm, e.rotation_deg);
        let center = std::array::from_fn(|d| e.position_mm[d] + local[d]);
        coincident |= elements
            .iter()
            .any(|other: &Applied| norm(sub(center, other.phase_center_mm)) < 1e-6);
        let slice = &slices[&e.model];
        if slice.len() != grid.len() {
            return Err("不同阵元的复场采样网格不一致".into());
        }
        let mut seen = vec![false; grid.len()];
        for f in slice {
            let &i = indices
                .get(&key(f.azimuth_deg + e.rotation_deg, f.elevation_deg))
                .ok_or("旋转后的复场采样方向不匹配，不能猜测缺失的极化或相位")?;
            if std::mem::replace(&mut seen[i], true) {
                return Err("旋转后角度网格重复".into());
            }
            let (az, el) = grid[i];
            let phase = w * C::from_polar(1., k * dot(unit(az, el), center));
            for (d, input) in [f.e_theta_v_m, f.e_phi_v_m].into_iter().enumerate() {
                let term = phase * complex(input);
                sums[i][d] += term;
                absolute[i][d] += term.norm();
            }
        }
        elements.push(Applied {
            id: e.id.clone(),
            model: e.model.clone(),
            phase_center_mm: center,
            rotation_deg: e.rotation_deg,
            weight: e.weight,
            effective_weight: pair(w),
        });
    }
    let factor = 2. * TAU / incident_power_w;
    let fields: Vec<_> = grid
        .into_iter()
        .zip(sums)
        .zip(absolute)
        .map(|(((az, el), mut sum), bound)| {
            for (v, b) in sum.iter_mut().zip(bound) {
                if v.norm() <= 32. * f64::EPSILON * b {
                    *v = C::ZERO;
                }
            }
            let [theta, phi] = sum;
            let (co, cross) = polarized(req.co_polarization, az, theta, phi);
            let intensity_w_sr = (theta.norm_sqr() + phi.norm_sqr()) / (2. * ETA);
            let co_dbi = db(factor * co.norm_sqr() / (2. * ETA));
            let cross_dbi = db(factor * cross.norm_sqr() / (2. * ETA));
            Sample {
                field: Field {
                    hz: req.frequency_hz,
                    azimuth_deg: az,
                    elevation_deg: el,
                    e_theta_v_m: pair(theta),
                    e_phi_v_m: pair(phi),
                },
                e_co_v_m: pair(co),
                e_cross_v_m: pair(cross),
                intensity_w_sr,
                realized_gain_dbi: db(factor * intensity_w_sr),
                co_dbi,
                cross_dbi,
                xpd_db: co_dbi.zip(cross_dbi).map(|(a, b)| a - b),
            }
        })
        .collect();
    let best = fields
        .iter()
        .filter_map(|s| s.realized_gain_dbi.map(|v| (s, v)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or("所有采样方向均为零场，无法确定峰值")?;
    let peak = Peak {
        azimuth_deg: best.0.field.azimuth_deg,
        azimuth_defined: best.0.field.elevation_deg.abs() != 90.,
        elevation_deg: best.0.field.elevation_deg,
        realized_gain_dbi: best.1,
    };
    let mut warnings = vec![
        "只比较输入采样方向，峰值未连续寻优；外部场数据未在本机复核原始库或实测依据".to_string(),
    ];
    warnings.push(
        if req.coupling.is_some() {
            "应用给定的无源波传输矩阵，未求解阵列全波互耦"
        } else {
            "未提供耦合传输矩阵，按所给阵元复场独立叠加"
        }
        .to_string(),
    );
    if coincident {
        warnings.push("多个端口相位中心重合，请确认双极化或共址模型及其功率归一化".into());
    }
    if !peak.azimuth_defined {
        warnings.push("峰值位于极点，方位角仅作极化基底标签，不能用于水平指向".into());
    }
    Ok(Report {
        format: "arraycraft.antenna-analysis/1",
        frequency_hz: req.frequency_hz,
        co_polarization: req.co_polarization,
        incident_power_w,
        effective_power_w,
        coupling_applied: req.coupling.is_some(),
        coupling: request.coupling,
        models,
        elements,
        fields,
        peak,
        warnings,
    })
}
