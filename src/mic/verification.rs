//! A fit uses only the first recording. The labelled holdouts are evaluated
//! twice on identical PCM, never fed back into the steering or corrections.
use super::{CalibrationReport, Recording, calibration, read, srp};
use crate::{Project, catalog::Design, pcb};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Unspecified,
    Synthetic,
    Recorded,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationRequest {
    pub design: Design,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub source: Source,
    pub channels: Vec<String>,
    pub bearings_deg: Vec<f64>,
    pub limit_deg: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Ambiguous,
    Unrated,
}

#[derive(Debug, Serialize)]
pub struct Bearing {
    pub azimuth_deg: f64,
    pub error_deg: f64,
    pub score: f64,
    pub alternatives_deg: Vec<f64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Trial {
    pub name: String,
    pub expected_deg: f64,
    pub frames: usize,
    pub pcm_sha256: String,
    pub lag_check_error: Option<String>,
    pub before: Bearing,
    pub after: Bearing,
    pub status: Verdict,
}

#[derive(Debug, Serialize)]
pub struct Statistics {
    pub mae_deg: f64,
    pub max_abs_deg: f64,
    pub rmse_deg: f64,
}

/// A match binds this run to the exact three JSON inputs, independently of
/// the error verdict and of the checks against the project's own snapshot.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PcbCheck {
    Unmapped,
    Unchecked,
    Matched {
        current_revision: u64,
        placement_file_sha256: String,
        model_file_sha256: String,
        capture_file_sha256: String,
    },
}

#[derive(Debug, Serialize)]
pub struct VerificationReport {
    pub format: &'static str,
    pub version: &'static str,
    pub source: Source,
    pub channels: Vec<String>,
    pub pcb_matches: Option<bool>,
    pub pcb_check: PcbCheck,
    pub hardware_validation: &'static str,
    pub wiring: wiring::Wiring,
    pub original_design: Design,
    pub calibration: CalibrationReport,
    pub calibration_name: String,
    pub calibration_pcm_sha256: String,
    pub limit_deg: Option<f64>,
    pub rows: Vec<Trial>,
    pub before: Statistics,
    pub after: Statistics,
    pub status: Verdict,
    pub warnings: Vec<String>,
}

fn statistics(rows: &[Trial], get: fn(&Trial) -> &Bearing) -> Statistics {
    let n = rows.len() as f64;
    let errors = rows.iter().map(|r| get(r).error_deg.abs());
    Statistics {
        mae_deg: errors.clone().sum::<f64>() / n,
        max_abs_deg: errors.clone().fold(0., f64::max),
        rmse_deg: (errors.map(|e| e * e).sum::<f64>() / n).sqrt(),
    }
}

fn locate(p: &Project, audio: &Recording, expected: f64) -> Result<(Bearing, bool), String> {
    let (r, ambiguous) = srp::estimate_checked(p, audio)?;
    let error_deg = (r.azimuth_deg - expected + 180.).rem_euclid(360.) - 180.;
    Ok((
        Bearing {
            azimuth_deg: r.azimuth_deg,
            error_deg,
            score: r.score,
            alternatives_deg: r.alternatives_deg,
            warnings: r.warnings,
        },
        ambiguous,
    ))
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

// Hash decoded active PCM, not file paths or RIFF metadata. Ignore disabled
// channels so changing an unused input cannot create another independent test.
fn fingerprint(p: &Project, audio: &Recording) -> Result<String, String> {
    let mut hash = Sha256::new();
    hash.update(p.sample_rate_hz.to_le_bytes());
    hash.update((audio.frames as u64).to_le_bytes());
    let n = p.elements.len();
    let mut buffer = Vec::with_capacity(4096 * 4);
    for (i, e) in p.elements.iter().enumerate().filter(|(_, e)| e.weight > 0.) {
        if audio.clipped[i] {
            return Err(format!("{} 含有削波样本，请降低录音增益后重新录制", e.id));
        }
        let mut varied = false;
        for frame in audio.data.chunks_exact(n) {
            let x = frame[i];
            varied |= x != audio.data[i];
            buffer.extend_from_slice(&if x == 0. { 0f32 } else { x }.to_le_bytes());
            if buffer.len() >= 4096 * 4 {
                hash.update(&buffer);
                buffer.clear();
            }
        }
        if !varied {
            return Err(format!("{} 为静音或直流，请检查声道", e.id));
        }
    }
    hash.update(&buffer);
    Ok(format!("{:x}", hash.finalize()))
}

fn verdict(ambiguous: bool, error: f64, limit: Option<f64>) -> Verdict {
    match limit {
        _ if ambiguous => Verdict::Ambiguous,
        None => Verdict::Unrated,
        Some(max) if error.abs() > max => Verdict::Fail,
        _ => Verdict::Pass,
    }
}

/// Check independent acquisition records before opening any WAV. Only hash
/// the actual bytes parsed by this call. Do not reopen paths to get evidence.
pub fn verify_with_pcb(
    request: VerificationRequest,
    calibration_path: &Path,
    files: &[&Path],
    [placement, model, capture]: [&[u8]; 3],
) -> Result<VerificationReport, String> {
    let parse = |e: serde_json::Error| format!("读取 JSON 失败 · {e}");
    let mapping = pcb::check_capture(
        &request.design,
        &serde_json::from_slice(placement).map_err(parse)?,
        &serde_json::from_slice(model).map_err(parse)?,
        &serde_json::from_slice(capture).map_err(parse)?,
    )?;
    let check = PcbCheck::Matched {
        current_revision: mapping.current_revision,
        placement_file_sha256: format!("{:x}", Sha256::digest(placement)),
        model_file_sha256: format!("{:x}", Sha256::digest(model)),
        capture_file_sha256: format!("{:x}", Sha256::digest(capture)),
    };
    let mut report = verify(request, calibration_path, files)?;
    report.pcb_check = check;
    Ok(report)
}

/// Compare horizontal single-source bearings against independently supplied
/// angles. File paths are explicit arguments, never resolved from JSON.
pub fn verify(
    request: VerificationRequest,
    calibration_path: &Path,
    files: &[&Path],
) -> Result<VerificationReport, String> {
    let VerificationRequest {
        design,
        azimuth_deg,
        elevation_deg,
        source,
        channels,
        bearings_deg,
        limit_deg,
    } = request;
    let reference = calibration::check_setup(&design, azimuth_deg, elevation_deg)?;
    let p = &design.project;
    if channels.iter().ne(p.elements.iter().map(|e| &e.id)) {
        return Err("声道顺序须与工程阵元逐项一致，包含已停用声道".into());
    }
    if !(1..=32).contains(&files.len()) || files.len() != bearings_deg.len() {
        return Err("请选择 1 至 32 段独立验证录音，并逐段提供已知水平方位角".into());
    }
    if bearings_deg.iter().any(|v| !(-360.0..=360.0).contains(v))
        || limit_deg.is_some_and(|v| !(0.0..=180.0).contains(&v))
    {
        return Err("验证方位角须在 −360° 至 360°，误差上限须在 0° 至 180°".into());
    }
    // check_setup rejects stale mappings for both calibration and verification.
    let pcb_matches = design.pcb.as_ref().map(|_| true);
    let cal_audio = read(p, calibration_path).map_err(|e| format!("校准录音 · {e}"))?;
    let calibration_pcm_sha256 =
        fingerprint(p, &cal_audio).map_err(|e| format!("校准录音 · {e}"))?;
    let calibration = calibration::fit(
        design.clone(),
        &cal_audio,
        reference,
        azimuth_deg,
        elevation_deg,
    )?;
    drop(cal_audio);
    let mut seen = HashSet::from([calibration_pcm_sha256.clone()]);
    let mut warnings = vec!["录音来源和已知方向由使用者声明，结果仅适用于本批录音。".into()];
    let mut rows = Vec::with_capacity(files.len());
    let mut probes = Vec::new();
    for (index, (&path, expected_deg)) in files.iter().zip(bearings_deg).enumerate() {
        let name = filename(path);
        let context = |err: String| format!("验证录音 {} · {name} · {err}", index + 1);
        let audio = read(p, path).map_err(&context)?;
        let pcm_sha256 = fingerprint(p, &audio).map_err(&context)?;
        if !seen.insert(pcm_sha256.clone()) {
            return Err(context(
                "与校准或其他验证录音的有效声道数据重复，请使用独立录音".into(),
            ));
        }
        let (before, a) = locate(p, &audio, expected_deg).map_err(&context)?;
        let (after, b) =
            locate(&calibration.design.project, &audio, expected_deg).map_err(&context)?;
        // An independent lag measurement can diagnose crossed wiring. Never
        // replace the calibration (or the blind estimates above) with it.
        let lag_check_error =
            match calibration::fit(design.clone(), &audio, reference, expected_deg, 0.) {
                Ok(probe) => {
                    probes.push(probe);
                    None
                }
                Err(reason) => Some(reason),
            };
        rows.push(Trial {
            name,
            expected_deg,
            frames: audio.frames,
            pcm_sha256,
            lag_check_error,
            status: verdict(a || b, after.error_deg, limit_deg),
            before,
            after,
        });
    }
    if probes.len() < rows.len() {
        warnings.push(format!(
            "{} 段复验录音未满足宽带时差测量条件，未参与接线复核，仍计入方位误差",
            rows.len() - probes.len()
        ));
    }
    let wiring = wiring::inspect(&calibration, &probes, &mut warnings);
    if wiring.suspect {
        for row in &mut rows {
            row.status = Verdict::Ambiguous;
        }
    }
    let before = statistics(&rows, |r| &r.before);
    let after = statistics(&rows, |r| &r.after);
    let ambiguous = rows.iter().any(|r| r.status == Verdict::Ambiguous);
    let status = verdict(ambiguous, after.max_abs_deg, limit_deg);
    Ok(VerificationReport {
        format: "arraycraft.verification/1",
        version: env!("CARGO_PKG_VERSION"),
        source,
        channels,
        pcb_matches,
        pcb_check: if design.pcb.is_some() {
            PcbCheck::Unchecked
        } else {
            PcbCheck::Unmapped
        },
        hardware_validation: "unverified",
        wiring,
        original_design: design,
        calibration,
        calibration_name: filename(calibration_path),
        calibration_pcm_sha256,
        limit_deg,
        rows,
        before,
        after,
        status,
        warnings,
    })
}

mod wiring;
