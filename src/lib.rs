//! ArrayCraft. Geometry is in mm. Angles point from the array to the source.
//! Azimuth increases from +X to +Y. Elevation is measured above the XY plane.
mod analysis;
mod geometry;

pub mod antenna;
pub mod catalog;
pub mod mic;
pub mod pcb;

pub use analysis::{
    Report, SweepPoint, analyze, delays_us, normalized_weights, response, validate,
};
pub use geometry::{Geometry, generate};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub format: String,
    pub name: String,
    pub speed_m_s: f64,
    pub frequency_hz: f64,
    pub sample_rate_hz: u32,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    #[serde(default)]
    pub focus_mm: Option<f64>,
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub position_mm: [f64; 3],
    #[serde(default = "default_axis")]
    pub axis: [f64; 3],
    #[serde(default = "omni")]
    pub pattern: String,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub phase_deg: f64,
    #[serde(default)]
    pub delay_us: f64,
    #[serde(default = "unit")]
    pub weight: f64,
}

fn default_axis() -> [f64; 3] {
    [1., 0., 0.]
}
fn omni() -> String {
    "omni".into()
}
fn unit() -> f64 {
    1.
}

impl Element {
    pub fn new(id: impl Into<String>, position_mm: [f64; 3]) -> Self {
        Self {
            id: id.into(),
            position_mm,
            axis: default_axis(),
            pattern: omni(),
            gain_db: 0.,
            phase_deg: 0.,
            delay_us: 0.,
            weight: 1.,
        }
    }
}

pub fn example() -> Project {
    Project {
        format: "arraycraft/1".into(),
        name: "六麦环形阵列".into(),
        speed_m_s: 343.,
        frequency_hz: 4000.,
        sample_rate_hz: 48000,
        azimuth_deg: 0.,
        elevation_deg: 0.,
        focus_mm: None,
        elements: generate(&Geometry::Ring {
            count: 6,
            radius_mm: 25.,
        })
        .expect("valid example"),
    }
}
