//! Physical placement exchange. Board XY is in the PCB drawing frame. Z = 0
//! is the upper surface. Local coordinates use the package's front view.
use crate::{
    Element,
    catalog::{Design, Profile},
    geometry::{MAX_ELEMENTS, check_positions},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub reference: String,
    pub model_key: String,
    pub origin_nm: [i64; 2],
    pub side: Side,
    pub rotation_deg: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub format: String,
    pub board_sha256: String,
    pub revision: u64,
    pub thickness_nm: u64,
    pub library_sha256: String,
    // An isolated, unpublished test library has no release number. Its
    // library digest still has to match the microphone profile exactly.
    #[serde(deserialize_with = "required_revision")]
    pub library_revision: Option<u64>,
    pub part_id: String,
    pub mpn: String,
    pub placements: Vec<Placement>,
    pub dnp: Vec<String>,
}

fn required_revision<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    Option::deserialize(d)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub board: Board,
    /// One-based WAV channel n uses the reference at index n - 1.
    pub channels: Vec<String>,
    pub model_sha256: String,
}

/// Independent acquisition configuration in WAV input order, including
/// disabled channels. A WAV header alone does not identify its PCB or pins.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub format: String,
    pub board_sha256: String,
    pub sample_rate_hz: u32,
    pub channels: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MappingCheck<'a> {
    pub format: &'static str,
    pub board_sha256: &'a str,
    pub imported_revision: u64,
    pub current_revision: u64,
    pub part_id: &'a str,
    pub library_revision: Option<u64>,
    pub library_sha256: &'a str,
    pub model_sha256: &'a str,
    pub sample_rate_hz: u32,
    pub channels: &'a [String],
}

/// Check without importing, reordering or discarding existing calibration.
/// PCBCraft hashes board contents independently of the edit counter. Saving
/// the same data can change that counter without changing the board.
pub fn check_capture<'a>(
    design: &'a Design,
    current: &Board,
    model: &Profile,
    capture: &Capture,
) -> Result<MappingCheck<'a>, String> {
    design.check_recording()?;
    let source = design.pcb.as_ref().ok_or("当前工程缺少 PCB 贴装快照")?;
    let saved = &source.board;
    if capture.format != "arraycraft.capture/1" {
        return Err("录音配置格式应为 arraycraft.capture/1".into());
    }
    if current.board_sha256 != saved.board_sha256 {
        return Err("当前 PCB 与导入时的板图摘要不同，请核对板图并重新导入".into());
    }
    if capture.board_sha256 != saved.board_sha256 {
        return Err("采集配置的板图摘要与工程不一致".into());
    }
    if design.microphone.as_ref() != Some(model) {
        return Err("当前麦克风模型与工程快照不一致，请核对库版本和完整声学参数".into());
    }
    // Compare all physical fields even when the supplied digests match.
    // The exchange list order has no significance for WAV channel order.
    let canonical = |mut b: Board| {
        b.revision = 0;
        b.placements.sort_by(|a, b| a.reference.cmp(&b.reference));
        b.dnp.sort();
        b
    };
    if current.revision > (1 << 53) - 1 || canonical(current.clone()) != canonical(saved.clone()) {
        return Err("当前 PCB 贴装、板厚、库来源或修订号与工程不相符".into());
    }
    if capture.sample_rate_hz != design.project.sample_rate_hz {
        return Err("采集采样率与工程不一致".into());
    }
    if capture.channels.len() != source.channels.len() {
        return Err("采集声道数与 PCB 映射不一致，须包含停用声道".into());
    }
    for (i, (actual, expected)) in capture.channels.iter().zip(&source.channels).enumerate() {
        if actual != expected {
            return Err(format!(
                "采集第 {} 声道为 {actual}，PCB 映射要求 {expected}",
                i + 1
            ));
        }
    }
    Ok(MappingCheck {
        format: "arraycraft.pcb-check/1",
        board_sha256: &saved.board_sha256,
        imported_revision: saved.revision,
        current_revision: current.revision,
        part_id: &saved.part_id,
        library_revision: saved.library_revision,
        library_sha256: &saved.library_sha256,
        model_sha256: &source.model_sha256,
        sample_rate_hz: capture.sample_rate_hz,
        channels: &source.channels,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub design: Design,
    pub board: Board,
    pub channels: Option<Vec<String>>,
}

#[derive(Serialize)]
pub struct Row {
    pub reference: String,
    pub side: Side,
    pub position_mm: [f64; 3],
    pub axis: [f64; 3],
}

#[derive(Serialize)]
pub struct Review {
    // A preview never emits an applicable project with implicit WAV order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design: Option<Design>,
    pub board: Board,
    pub rows: Vec<Row>,
}

fn sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Placement {
    fn transform(&self, profile: &Profile, thickness: f64) -> Element {
        let back = matches!(self.side, Side::Bottom);
        let (sin, cos) = f64::from(self.rotation_deg).to_radians().sin_cos();
        let rotate = |[x, y, z]: [f64; 3]| {
            // Match the 3D assembly's Rz(angle) Rx(pi) on the back.
            let (y, z) = if back { (-y, -z) } else { (y, z) };
            [cos * x - sin * y, sin * x + cos * y, z]
        };
        let [x, y] = self.origin_nm.map(|n| n as f64 / 1e6);
        let [dx, dy, dz] = rotate(profile.port_mm);
        let z = if back { -thickness } else { 0. };
        let mut element = Element::new(&self.reference, [x + dx, y + dy, z + dz]);
        element.axis = rotate(profile.axis);
        element.pattern.clone_from(&profile.pattern);
        element
    }
}

impl Source {
    fn elements(&self, model: &Profile) -> Result<Vec<Element>, String> {
        let b = &self.board;
        if b.format != "pcbcraft.array-placements/1"
            || !sha256(&b.board_sha256)
            || b.revision > (1 << 53) - 1
            || !(1..=100_000_000).contains(&b.thickness_nm)
        {
            return Err("PCB 文件格式、摘要、修订号或板厚无效".into());
        }
        if b.part_id != model.part_id
            || b.mpn != model.mpn
            || self.model_sha256 != model.model_sha256
        {
            return Err("PCB 料号、MPN 或声学模型与当前绑定不匹配".into());
        }
        if let Some(revision) = b.library_revision
            && revision != model.library_revision
        {
            return Err(format!(
                "模型库版本不匹配。当前模型来自公共库 #{}，文件来自公共库 #{revision}。",
                model.library_revision
            ));
        }
        if b.library_sha256 != model.library_sha256 {
            return Err("模型与 PCB 的器件库 SHA-256 不匹配".into());
        }
        if !(1..=MAX_ELEMENTS).contains(&b.placements.len()) {
            return Err(format!("板上须有 1 至 {MAX_ELEMENTS} 个已安装的同型号阵元"));
        }
        let mut seen = BTreeSet::new();
        for name in b
            .dnp
            .iter()
            .chain(b.placements.iter().map(|p| &p.reference))
        {
            if name.is_empty()
                || name.len() > 128
                || name.trim() != name
                || name.chars().any(char::is_control)
                || !seen.insert(name.to_ascii_uppercase())
            {
                return Err(format!("PCB 位号为空、重复或与未装配器件冲突 · {name}"));
            }
        }
        let mut parts = BTreeMap::new();
        for p in &b.placements {
            if !sha256(&p.model_key)
                || p.model_key != b.placements[0].model_key
                || p.rotation_deg >= 360
                || p.origin_nm
                    .iter()
                    .any(|n| n.unsigned_abs() > 10_000_000_000_000)
            {
                return Err(format!("{} 的封装模型不一致或装配参数无效", p.reference));
            }
            parts.insert(&p.reference, p);
        }
        if self.channels.len() != parts.len() {
            return Err("WAV 声道数须与已安装的阵元数一致".into());
        }
        let mut elements = Vec::with_capacity(parts.len());
        for (index, name) in self.channels.iter().enumerate() {
            let p = parts.remove(name).ok_or_else(|| {
                format!(
                    "WAV 第 {} 声道的位号重复、未装配或不存在 · {name}",
                    index + 1
                )
            })?;
            elements.push(p.transform(model, b.thickness_nm as f64 / 1e6));
        }
        check_positions(&elements)?;
        Ok(elements)
    }

    pub(crate) fn matches(&self, design: &Design) -> Result<bool, String> {
        let m = design
            .microphone
            .as_ref()
            .ok_or("PCB 导入记录缺少麦克风型号")?;
        let expected = self.elements(m)?;
        let same =
            |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9);
        Ok(expected.len() == design.project.elements.len()
            && expected.iter().zip(&design.project.elements).all(|(a, b)| {
                a.id == b.id && same(a.axis, b.axis) && same(a.position_mm, b.position_mm)
            }))
    }
}

pub fn review(request: Request) -> Result<Review, String> {
    let Request {
        mut design,
        board,
        channels,
    } = request;
    design.check()?;
    let model = design.microphone.as_ref().ok_or("请先导入麦克风模型")?;
    let confirmed = channels.is_some();
    let order = channels.unwrap_or_else(|| {
        board
            .placements
            .iter()
            .map(|p| p.reference.clone())
            .collect()
    });
    let source = Source {
        board,
        channels: order,
        model_sha256: model.model_sha256.clone(),
    };
    let elements = source.elements(model)?;
    let sides: BTreeMap<_, _> = source
        .board
        .placements
        .iter()
        .map(|p| (&p.reference, p.side))
        .collect();
    let rows = elements
        .iter()
        .map(|e| Row {
            reference: e.id.clone(),
            side: sides[&e.id],
            position_mm: e.position_mm,
            axis: e.axis,
        })
        .collect();
    let board = source.board.clone();
    let design = if confirmed {
        design.project.elements = elements;
        design.pcb = Some(source);
        design.check()?;
        Some(design)
    } else {
        None
    };
    Ok(Review {
        design,
        board,
        rows,
    })
}
