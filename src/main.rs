use arraycraft::{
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

const HELP: &str = "ArrayCraft · 麦克风阵列设计
  arraycraft example                       生成六麦圆阵示例
  arraycraft geometry <布局.json|->        生成阵元坐标
  arraycraft profile <模型.json|->         核对麦克风交换格式
  arraycraft bind <工程|-> <模型.json>     绑定公共库快照，保留声孔位置
  arraycraft pcb <请求.json|->             预览 PCB 声孔或按指定位号顺序映射 WAV 声道
  arraycraft analyze <工程|->              求方向图、频率扫描、通道延时
  arraycraft header <工程|->               导出固件参数头文件
  arraycraft inspect-audio <工程|-> <多通道.wav>  检查录音并尝试定位
  arraycraft calibrate <工程|-> <多通道.wav> <方位角°> <俯仰角°>  按已知远场方向校准通道
  arraycraft locate <工程|-> <多通道.wav>  估计水平方位
  arraycraft spectrum <工程|-> <输入.wav> <mvdr|music> <源数> [加载比例]  水平方位谱
  arraycraft mvdr-beam <工程|-> <输入.wav> <新输出.wav> [加载比例]  输出 MVDR 单声道波束
  arraycraft beamform <工程|-> <输入.wav> <新输出.wav>  输出单通道波束
参数 - 从标准输入读取；结果写入标准输出。";
fn read_json<T: DeserializeOwned>(p: &OsStr) -> Result<T, String> {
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
    serde_json::from_slice(&buf).map_err(|e| format!("读取 JSON 失败 · {e}"))
}
fn json(v: impl Serialize) -> Result<String, String> {
    serde_json::to_string(&v).map_err(|e| e.to_string())
}
fn run() -> Result<String, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cmd = args.first().and_then(|x| x.to_str()).unwrap_or("");
    let loading = |values: &[std::ffi::OsString]| {
        values.first().map_or(Ok(mic::DEFAULT_LOADING), |x| {
            x.to_str()
                .and_then(|v| v.parse::<f64>().ok())
                .ok_or("加载比例须为数值")
        })
    };
    match (cmd, args.get(1..).unwrap_or_default()) {
        ("--version" | "-V", []) => Ok(format!("ArrayCraft {}", env!("CARGO_PKG_VERSION"))),
        ("--help" | "-h", []) => Ok(HELP.to_owned()),
        ("example", []) => json(example()),
        ("pcb", [path]) => json(pcb::review(read_json(path)?)?),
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
        ("analyze" | "header", [path]) => {
            let design: Design = read_json(path)?;
            design.check()?;
            if cmd == "header" {
                return mic::header(&design.project);
            }
            let mut result = serde_json::to_value(design.evaluate()?).map_err(|e| e.to_string())?;
            result["project_sha256"] = format!("{:x}", Sha256::digest(json(&design)?)).into();
            result["version"] = env!("CARGO_PKG_VERSION").into();
            json(result)
        }
        ("spectrum", [path, wav, method, count, rest @ ..]) if rest.len() <= 1 => {
            let design: Design = read_json(path)?;
            design.check()?;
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
            let design: Design = read_json(path)?;
            design.check()?;
            json(mic::mvdr_beam(
                &design.project,
                Path::new(wav),
                Path::new(output),
                loading(rest)?,
            )?)
        }
        ("calibrate", [path, wav, az, el]) => {
            let angle = |s: &OsStr| {
                s.to_str()
                    .and_then(|v| v.parse::<f64>().ok())
                    .ok_or_else(|| "已知声源角度必须是有效数值".to_owned())
            };
            json(mic::calibrate(
                read_json(path)?,
                Path::new(wav),
                angle(az)?,
                angle(el)?,
            )?)
        }
        ("inspect-audio" | "locate", [path, wav]) | ("beamform", [path, wav, _]) => {
            let design: Design = read_json(path)?;
            design.check()?;
            let input = Path::new(wav);
            if let Some(output) = args.get(3) {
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
