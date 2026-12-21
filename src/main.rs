use arraycraft::{
    antenna,
    catalog::{Design, Profile},
    example, generate, mic, pcb,
};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "ArrayCraft · 阵列设计与波束分析
  arraycraft example                       生成六麦圆阵示例
  arraycraft geometry <布局.json|->        生成阵元坐标
  arraycraft profile <模型.json|->         核对麦克风交换格式
  arraycraft bind <工程|-> <模型.json>     绑定公共库快照，保留声孔位置
  arraycraft pcb <请求.json|->             预览 PCB 声孔或按指定位号顺序映射 WAV 声道
  arraycraft pcb-check <工程|-> <贴装.json> <模型.json> <采集.json>  核对当前 PCB 与采集顺序
  arraycraft antenna <请求或单频复场|->   合成天线复场并计算极化和实现增益
  arraycraft analyze <工程|->              求方向图、频率扫描、通道延时
  arraycraft header <工程|->               导出固件参数头文件
  arraycraft inspect-audio <工程|-> <多通道.wav>  检查录音并尝试定位
  arraycraft calibrate <工程|-> <多通道.wav> <方位角°> <俯仰角°>  按已知远场方向校准通道
  arraycraft verify <请求.json|-> <校准.wav> <验证.wav> ...  按已知方位独立验证校准效果
  arraycraft locate <工程|-> <多通道.wav>  估计水平方位
  arraycraft spectrum <工程|-> <输入.wav> <mvdr|music> <源数> [加载比例]  水平方位谱
  arraycraft mvdr-beam <工程|-> <输入.wav> <新输出.wav> [加载比例]  输出 MVDR 单声道波束
  arraycraft beamform <工程|-> <输入.wav> <新输出.wav>  输出单通道波束
录音、校准、复验及 header 可在末尾加 --check-pcb <贴装.json> <模型.json> <采集.json>。
参数 - 从标准输入读取；结果写入标准输出。";
fn read_input(p: &OsStr) -> Result<Vec<u8>, String> {
    let r: Box<dyn Read> = if p == "-" {
        Box::new(io::stdin())
    } else {
        Box::new(std::fs::File::open(p).map_err(|e| format!("{p:?} · {e}"))?)
    };
    let mut buf = vec![];
    let limit = 4 * 1024 * 1024;
    r.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() > limit as usize {
        return Err("输入 JSON 超出 4 MiB".into());
    }
    Ok(buf)
}
fn read_json<T: DeserializeOwned>(p: &OsStr) -> Result<T, String> {
    serde_json::from_slice(&read_input(p)?).map_err(|e| format!("读取 JSON 失败 · {e}"))
}
fn json(v: impl Serialize) -> Result<String, String> {
    serde_json::to_string(&v).map_err(|e| e.to_string())
}

fn check_pcb<'a>(
    design: &'a Design,
    files: &[std::ffi::OsString],
) -> Result<pcb::MappingCheck<'a>, String> {
    let [board, profile, capture] = files else {
        return Err("核对 PCB 需要贴装、麦克风模型及采集配置三个 JSON 文件".into());
    };
    pcb::check_capture(
        design,
        &read_json(board)?,
        &read_json(profile)?,
        &read_json(capture)?,
    )
}

fn run() -> Result<String, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cmd = args.first().and_then(|x| x.to_str()).unwrap_or("");
    let params = args.get(1..).unwrap_or_default();
    let (params, external) = if let Some(i) = params.iter().position(|s| s == "--check-pcb") {
        if !matches!(
            cmd,
            "header"
                | "inspect-audio"
                | "locate"
                | "spectrum"
                | "mvdr-beam"
                | "beamform"
                | "calibrate"
                | "verify"
        ) {
            return Err(HELP.into());
        }
        (&params[..i], Some(&params[i + 1..]))
    } else {
        (params, None)
    };
    // Check the same in-memory design that will be processed. Do this before
    // opening any WAV or creating an output, even for a multi-file verification.
    let check = |d: &Design| {
        if let Some(files) = external {
            check_pcb(d, files)?;
            Ok(())
        } else {
            d.check_recording()
        }
    };
    let recording_design = |path: &OsStr| {
        let d: Design = read_json(path)?;
        check(&d)?;
        Ok::<_, String>(d)
    };
    let loading = |values: &[std::ffi::OsString]| {
        values.first().map_or(Ok(mic::DEFAULT_LOADING), |x| {
            x.to_str()
                .and_then(|v| v.parse::<f64>().ok())
                .ok_or("加载比例须为数值")
        })
    };
    match (cmd, params) {
        ("--version" | "-V", []) => Ok(format!("ArrayCraft {}", env!("CARGO_PKG_VERSION"))),
        ("--help" | "-h", []) => Ok(HELP.to_owned()),
        ("example", []) => json(example()),
        ("antenna", [path]) => {
            let buf = read_input(path)?;
            let request = match serde_json::from_slice(&buf) {
                Ok(request) => request,
                Err(e) => {
                    let model = serde_json::from_slice(&buf)
                        .map_err(|m| format!("读取阵列请求失败 · {e}。读取单端口复场失败 · {m}"))?;
                    antenna::Request::single(model)?
                }
            };
            json(antenna::analyze(request)?)
        }
        ("pcb", [path]) => json(pcb::review(read_json(path)?)?),
        ("pcb-check", [path, files @ ..]) => json(check_pcb(&read_json(path)?, files)?),
        ("geometry", [path]) => json(generate(&read_json(path)?)?),
        ("profile", [path]) => {
            let profile: Profile = read_json(path)?;
            profile.check()?;
            json(profile)
        }
        ("bind", [path, model]) if model != "-" => {
            let mut design: Design = read_json(path)?;
            design.bind(read_json(model)?)?;
            design.check()?;
            json(design)
        }
        ("header", [path]) => mic::header(&recording_design(path)?.project),
        ("analyze", [path]) => {
            let design: Design = read_json(path)?;
            let mut result = serde_json::to_value(design.evaluate()?).map_err(|e| e.to_string())?;
            result["project_sha256"] = format!("{:x}", Sha256::digest(json(&design)?)).into();
            result["version"] = env!("CARGO_PKG_VERSION").into();
            json(result)
        }
        ("spectrum", [path, wav, method, count, rest @ ..]) if rest.len() <= 1 => {
            let design = recording_design(path)?;
            let method = match method.to_str() {
                Some("mvdr") => mic::SpectrumMethod::Mvdr,
                Some("music") => mic::SpectrumMethod::Music,
                _ => return Err("方位谱方法应为 mvdr 或 music".into()),
            };
            let sources = count
                .to_str()
                .and_then(|x| x.parse().ok())
                .ok_or("源数须为正整数")?;
            json(mic::spectrum(
                &design.project,
                Path::new(wav),
                method,
                sources,
                loading(rest)?,
            )?)
        }
        ("mvdr-beam", [path, wav, output, rest @ ..]) if rest.len() <= 1 => {
            let design = recording_design(path)?;
            json(mic::mvdr_beam(
                &design.project,
                Path::new(wav),
                Path::new(output),
                loading(rest)?,
            )?)
        }
        ("verify", [path, calibration, holdouts @ ..]) => {
            let request: mic::VerificationRequest = read_json(path)?;
            let files: Vec<_> = holdouts.iter().map(Path::new).collect();
            if let Some(inputs) = external {
                let [board, model, capture] = inputs else {
                    return Err("核对 PCB 需要贴装、麦克风模型及采集配置三个 JSON 文件".into());
                };
                return json(mic::verify_with_pcb(
                    request,
                    Path::new(calibration),
                    &files,
                    [read_input(board)?, read_input(model)?, read_input(capture)?]
                        .each_ref()
                        .map(Vec::as_slice),
                )?);
            }
            json(mic::verify(request, Path::new(calibration), &files)?)
        }
        ("calibrate", [path, wav, az, el]) => {
            let angle = |s: &OsStr| {
                s.to_str()
                    .and_then(|v| v.parse::<f64>().ok())
                    .ok_or_else(|| "已知声源角度必须是有效数值".to_owned())
            };
            json(mic::calibrate(
                recording_design(path)?,
                Path::new(wav),
                angle(az)?,
                angle(el)?,
            )?)
        }
        ("inspect-audio" | "locate", [path, wav]) | ("beamform", [path, wav, _]) => {
            let design = recording_design(path)?;
            let input = Path::new(wav);
            if let Some(output) = params.get(2) {
                json(mic::beamform(&design.project, input, Path::new(output))?)
            } else if cmd == "inspect-audio" {
                json(mic::inspect_audio(&design.project, input)?)
            } else {
                json(mic::process(&design.project, input, None)?)
            }
        }
        _ => Err(HELP.into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(s) => {
            if writeln!(io::stdout().lock(), "{s}").is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("{}", serde_json::json!({"error":error}));
            ExitCode::FAILURE
        }
    }
}
