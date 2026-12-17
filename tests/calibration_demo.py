"""Generate and verify two independent recordings with fixed channel mismatch."""

import argparse
import io
import json
import math
from pathlib import Path
import random
import subprocess
import tempfile
import wave

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / "target/release/arraycraft"
DEMO = ROOT / "dist/Calibration-6Mic-Demo"
# Physical offsets relative to M1. The required corrections have opposite signs.
GAIN_DB = [0, -1.25, 0.84, -1.73, 1.22, -0.51]
LAG_US = [0, -8.25, -25.75, -34.5, -26.125, -8.625]
CAL = 37
CHECK = 121


def recording(project, degrees):
    """Two independently sampled noisy chirps with the same six hardware errors."""
    rng = random.Random(degrees)
    fs = project["sample_rate_hz"]
    frames = fs // 2
    angle = math.radians(degrees)
    ux, uy = math.cos(angle), math.sin(angle)
    start, end = (500, 7000) if degrees == CAL else (6200, 650)
    offsets = []
    for channel, element in enumerate(project["elements"]):
        x, y, _ = element["position_mm"]
        ahead = (x * ux + y * uy) / (1000 * project["speed_m_s"])
        offsets.append((ahead - 1e-6 * LAG_US[channel], 10 ** (GAIN_DB[channel] / 20)))
    data = bytearray()
    for n in range(frames):
        for offset, gain in offsets:
            t = n / fs + offset
            phase = 2 * math.pi * t * (start + t * fs / frames * (end - start) / 2)
            sample = gain * 0.5 * math.sin(phase) + 0.001 * rng.normalvariate(0, 1)
            data.extend(round(sample * 32768).to_bytes(2, "little", signed=True))
    result = io.BytesIO()
    with wave.open(result, "wb") as output:
        output.setparams((len(offsets), 2, fs, frames, "NONE", "not compressed"))
        output.writeframes(data)
    return result.getvalue()


def run(folder):
    design = json.loads((ROOT / "examples/six-mic.arraycraft").read_text(encoding="utf-8"))
    design["name"] = "六麦校准演示"

    def save(name, value):
        path = folder / name
        path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        return path

    def solve(*args):
        return json.loads(subprocess.check_output([CLI, *args]))

    original = save("Before.arraycraft", design)
    source = folder / f"Calibrate-{CAL}deg.wav"
    source.write_bytes(recording(design, CAL))
    report = solve("calibrate", original, source, str(CAL), "0")
    save("Calibration.json", report)
    corrected = save("After.arraycraft", report["design"])
    summary = {
        "synthetic": True,
        "sample_rate_hz": design["sample_rate_hz"],
        "reference": report["reference"],
        "raw_gain_db": GAIN_DB,
        "raw_lag_us": LAG_US,
        "estimated_gain_db": [r["gain_db"] for r in report["rows"]],
        "estimated_delay_us": [r["delay_us"] for r in report["rows"]],
        "tests": [],
    }
    for row, gain, lag in zip(report["rows"], GAIN_DB, LAG_US, strict=True):
        if abs(row["gain_db"] + gain) > 0.05 or abs(row["delay_us"] + lag) > 0.25:
            raise SystemExit(f"校准结果超出误差阈值 {row}")
    # Generate the independent validation stimulus only after fixing the corrections.
    check = folder / f"Verify-{CHECK}deg.wav"
    check.write_bytes(recording(design, CHECK))
    for wav, expected in [(source, CAL), (check, CHECK)]:
        result = {"wav": wav.name, "source_deg": expected, "elevation_deg": 0}
        for key, project in [("before", original), ("after", corrected)]:
            located = solve("locate", project, wav)
            save(f"Location-{expected}deg-{key}.json", located)
            result[key + "_deg"] = located["azimuth_deg"]
        summary["tests"].append(result)
        print(f"{wav.name}   {result['before_deg']:g}° → {result['after_deg']:g}°   目标 {expected}°")
        if abs(result["after_deg"] - expected) > 1:
            raise SystemExit("校准后的定位误差超过 1°")
    save("Summary.json", summary)


def main():
    parser = argparse.ArgumentParser(description="生成并验证六麦远场通道校准示例")
    parser.add_argument("--demo", type=Path, nargs="?", const=DEMO, metavar="DIR",
                        help="保留工程、校准与验证录音和定位报告，默认目录 dist/Calibration-6Mic-Demo")
    args = parser.parse_args()
    if not CLI.is_file():
        raise SystemExit("请先运行 cargo build --release --locked")
    with tempfile.TemporaryDirectory(prefix="arraycraft-calibration-") as temp:
        folder = Path(temp)
        run(folder)
        if args.demo is None:
            return
        args.demo.mkdir(parents=True, exist_ok=True)
        files = [(args.demo / f.name, f.read_bytes()) for f in folder.iterdir()]
        for out, data in files:
            if out.exists() and out.read_bytes() != data:
                raise SystemExit(f"已有其他文件，请指定新目录 {out}")
        for out, data in files:
            if not out.exists():
                with out.open("xb") as stream:
                    stream.write(data)
        print(args.demo.resolve())


if __name__ == "__main__":
    main()
