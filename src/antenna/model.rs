//! The portable radiation payload is identical to craft.model/1 data.
//! SDK export metadata is preserved as a declaration, not a trusted signature.
use super::{Pair, Point, validate_name};
use serde::{
    Deserialize, Serialize,
    de::{Error, MapAccess, Visitor},
};
use std::{collections::BTreeMap, fmt};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub hz: f64,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub e_theta_v_m: Pair,
    pub e_phi_v_m: Pair,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Radiation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Radiation {
    pub kind: Kind,
    pub phase_center_mm: Point,
    pub fields: Vec<Field>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    Vendor,
    Measured,
    Estimated,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub format: String,
    pub part_id: String,
    pub mpn: String,
    pub part_revision: String,
    pub symbol_sha256: String,
    pub land_sha256: String,
    pub basis: Basis,
    pub source: String,
    pub license: String,
    pub data: Radiation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub library_revision: u64,
    pub library_sha256: String,
    pub models_revision: u64,
    pub models_sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
pub enum Review {
    Reviewed { reviewer: String, evidence: String },
    Candidate,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub part_id: String,
    pub kind: Kind,
    pub sha256: String,
    pub review: Review,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub pin: Pin,
    pub entry: Entry,
    pub model: Model,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Input {
    Raw(Radiation),
    Source(Box<Model>),
    Sdk(Box<Export>),
}

#[derive(Debug, Serialize)]
pub struct Record {
    pub data_sha256: String,
    pub part_id: Option<String>,
    pub mpn: Option<String>,
    pub source: Option<String>,
    pub basis: Option<Basis>,
    pub library_sha256: Option<String>,
    pub model_sha256: Option<String>,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
}

impl Input {
    pub fn data(&self) -> &Radiation {
        match self {
            Self::Raw(r) => r,
            Self::Source(m) => &m.data,
            Self::Sdk(e) => &e.model.data,
        }
    }

    pub(super) fn record(&self) -> Result<Record, String> {
        use sha2::{Digest, Sha256};
        let data_sha256 = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(self.data()).map_err(|e| e.to_string())?)
        );
        let (model, export) = match self {
            Self::Raw(_) => (None, None),
            Self::Source(m) => (Some(m.as_ref()), None),
            Self::Sdk(e) => (Some(&e.model), Some(e)),
        };
        if let Some(m) = model
            && (m.format != "craft.model/1"
                || m.part_id.is_empty()
                || !m
                    .part_id
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b"_-".contains(&x))
                || [&m.source, &m.mpn, &m.part_revision]
                    .into_iter()
                    .any(|s| !validate_name(s, 4096))
                || m.license.trim().is_empty()
                || !digest(&m.symbol_sha256)
                || !digest(&m.land_sha256))
        {
            return Err("器件型号、资源摘要或辐射来源无效".into());
        }
        if let Some(e) = export {
            let Review::Reviewed { reviewer, evidence } = &e.entry.review else {
                return Err("公共库候选模型尚未完成复核".into());
            };
            if e.model.part_id != e.entry.part_id
                || reviewer.trim().is_empty()
                || evidence.trim().is_empty()
                || e.pin.library_revision == 0
                || e.pin.models_revision == 0
                || ![&e.pin.library_sha256, &e.pin.models_sha256, &e.entry.sha256]
                    .into_iter()
                    .all(|s| digest(s))
            {
                return Err("公共库模型、复核记录或版本摘要不匹配".into());
            }
        }
        Ok(Record {
            data_sha256,
            part_id: model.map(|m| m.part_id.clone()),
            mpn: model.map(|m| m.mpn.clone()),
            source: model.map(|m| m.source.clone()),
            basis: model.map(|m| m.basis),
            library_sha256: export.map(|e| e.pin.library_sha256.clone()),
            model_sha256: export.map(|e| e.entry.sha256.clone()),
        })
    }
}

// Reject ambiguous duplicate aliases instead of keeping the last model.
pub(super) fn models<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Input>, D::Error> {
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = BTreeMap<String, Input>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("辐射模型名称与数据")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, Input>()? {
                if result.insert(name, value).is_some() {
                    return Err(A::Error::custom("辐射模型名称重复"));
                }
            }
            Ok(result)
        }
    }
    d.deserialize_map(Unique)
}
