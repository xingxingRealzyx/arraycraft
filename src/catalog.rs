//! Stable profile interchange, independent of the shared library's storage format.
//! An array design stores acoustic port positions, never package origins.
use crate::{Project, Report, analyze, validate};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub format: String,
    pub part_id: String,
    pub mpn: String,
    pub source: String,
    pub basis: String,
    pub library_revision: u64,
    pub library_sha256: String,
    pub model_sha256: String,
    pub port_mm: [f64; 3],
    pub axis: [f64; 3],
    pub pattern: String,
    #[serde(default)]
    pub response: Vec<Calibration>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    pub hz: f64,
    pub gain_db: f64,
    pub phase_deg: f64,
}

impl Profile {
    pub fn check(&self) -> Result<(), String> {
        let digest = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        if self.format != "craft.microphone/1"
            || self.library_revision == 0
            || !digest(&self.library_sha256)
            || !digest(&self.model_sha256)
            || !matches!(self.basis.as_str(), "measured" | "vendor" | "estimated")
            || [&self.part_id, &self.mpn, &self.source]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 4096 || s.chars().any(char::is_control))
        {
            return Err("缺少有效的麦克风型号、库版本、来源或 SHA-256 摘要".into());
        }
        // Match the shared library's tolerance on the squared axis length.
        let norm_sq = self.axis.iter().map(|a| a * a).sum::<f64>();
        if !matches!(self.pattern.as_str(), "omni" | "cardioid")
            || !norm_sq.is_finite()
            || (norm_sq - 1.).abs() > 1e-6
            || self.port_mm.iter().any(|v| !v.is_finite() || v.abs() > 1e7)
        {
            return Err("无效的声孔、单位朝向或阵元指向性".into());
        }
        let mut previous = 0.;
        for c in &self.response {
            if !c.hz.is_finite()
                || c.hz <= previous
                || !c.gain_db.is_finite()
                || !c.phase_deg.is_finite()
            {
                return Err("频响须按正频率递增，增益和相位须为有限数".into());
            }
            previous = c.hz;
        }
        Ok(())
    }

    /// Interpolate dB and unwrapped degrees on a linear frequency axis. No extrapolation.
    pub fn at(&self, hz: f64) -> Option<Calibration> {
        let i = self.response.partition_point(|c| c.hz < hz);
        let b = self.response.get(i)?;
        if b.hz == hz {
            return Some(b.clone());
        }
        let a = self.response.get(i.checked_sub(1)?)?;
        let t = (hz - a.hz) / (b.hz - a.hz);
        Some(Calibration {
            hz,
            gain_db: (1. - t) * a.gain_db + t * b.gain_db,
            phase_deg: (1. - t) * a.phase_deg + t * b.phase_deg,
        })
    }
}

// With flatten, only the outer deserializer sees keys left over after Project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    #[serde(flatten)]
    pub project: Project,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphone: Option<Profile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pcb: Option<crate::pcb::Source>,
}

#[derive(Serialize)]
pub struct Evaluation<'a> {
    #[serde(flatten)]
    pub report: Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pcb_matches: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pcb: Option<&'a crate::pcb::Source>,
    pub microphone: Option<&'a Profile>,
    pub common_response: Option<Calibration>,
}

impl Design {
    fn validate_mapping(&self) -> Result<Option<bool>, String> {
        if let Some(m) = &self.microphone {
            m.check()?;
            if self.project.elements.iter().any(|e| e.pattern != m.pattern) {
                return Err("工程阵元与绑定型号的指向性不同，请先解除型号绑定".into());
            }
        }
        validate(&self.project)?;
        self.pcb
            .as_ref()
            .map(|source| source.matches(self))
            .transpose()
    }

    /// Keep an edited array available for analysis, undo and PCB re-import.
    pub fn check(&self) -> Result<(), String> {
        self.validate_mapping().map(|_| ())
    }

    /// Audio and firmware use channels by index. Never let an edited PCB
    /// mapping bind its saved corrections to a different set of ports.
    pub fn check_recording(&self) -> Result<(), String> {
        if self.validate_mapping()? == Some(false) {
            return Err("工程声孔或声道与 PCB 快照不一致，请重新确认 PCB 映射".into());
        }
        Ok(())
    }
    pub fn bind(&mut self, m: Profile) -> Result<(), String> {
        m.check()?;
        for e in &mut self.project.elements {
            e.axis = m.axis;
            e.pattern.clone_from(&m.pattern);
        }
        self.pcb = None;
        self.microphone = Some(m);
        Ok(())
    }
    pub fn evaluate(&self) -> Result<Evaluation<'_>, String> {
        let pcb_matches = self.validate_mapping()?;
        let mut report = analyze(&self.project)?;
        let common_response = self
            .microphone
            .as_ref()
            .and_then(|m| m.at(self.project.frequency_hz));
        // Identical transducers share a common complex factor, which cancels
        // from the normalized spatial pattern and relative delay weights.
        if let Some(c) = &common_response {
            report.peak_level_db += c.gain_db;
        } else if self.microphone.is_some() {
            report
                .warnings
                .push("型号频响未覆盖当前频点，使用单位灵敏度近似".into());
        }
        if self
            .microphone
            .as_ref()
            .is_some_and(|m| m.basis == "estimated")
        {
            report.warnings.push("使用估算模型，未依据实测校准".into());
        }
        Ok(Evaluation {
            pcb_matches,
            pcb: self.pcb.as_ref(),
            report,
            microphone: self.microphone.as_ref(),
            common_response,
        })
    }
}
