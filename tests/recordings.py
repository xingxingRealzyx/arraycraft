"""Reproduce the noisy plane-wave sweep or generate one six-channel UI demo."""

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
PROJECT = ROOT / "examples/six-mic.arraycraft"
CLI = ROOT / "target/release/arraycraft"
DEMO = ROOT / "dist/演示录音-37deg.wav"


def recording(project, rng, degrees, width, frames):
    """Sample a continuous linear chirp at each port, then add independent noise."""
    fs = project["sample_rate_hz"]
    angle = math.radians(degrees)
    ux, uy = math.cos(angle), math.sin(angle)
    # A positive projection means an earlier arrival, hence the positive time shift.
    offsets = [
        (x * ux + y * uy) / (1000 * project["speed_m_s"])
        for x, y, _ in (e["position_mm"] for e in project["elements"])
    ]
    data = bytearray()
    scale = 1 << (width * 8 - 1)
    for n in range(frames):
        for offset in offsets:
            t = n / fs + offset
            phase = 2 * math.pi * t * (700 + t * fs / frames * 3100)
            sample = 0.5 * math.sin(phase) + 0.02 * rng.normalvariate(0, 1)
            code = round(sample * scale)
            if width == 1:
                code += 128  # WAV stores only 8-bit PCM as offset binary.
            data.extend(code.to_bytes(width, "little", signed=width > 1))
    result = io.BytesIO()
    with wave.open(result, "wb") as output:
        output.setparams((len(offsets), width, fs, frames, "NONE", "not compressed"))
        output.writeframes(data)
    return result.getvalue()


def sweep(project, rng):
    if not CLI.is_file():
        raise SystemExit("请先运行 cargo build --release --locked")
    errors = []
    with tempfile.TemporaryDirectory(prefix="arraycraft-mic-") as folder:
        wav = Path(folder) / "input.wav"
        for width in (1, 2, 3, 4):
            group = []
            for degrees in range(0, 360, 30):
                wav.write_bytes(recording(project, rng, degrees, width, 8192))
                report = json.loads(subprocess.check_output([CLI, "locate", PROJECT, wav]))
                measured = report["azimuth_deg"]
                error = abs((measured - degrees + 180) % 360 - 180)
                group.append(error)
                if error > 1:
                    errors.append(f"{width * 8} 位，输入 {degrees}°，输出 {measured}°")
            print(f"PCM {width * 8:2d} 位，{len(group)} 组，最大方位误差 {max(group):g}°")
    if errors:
        raise SystemExit("方位误差超过 1°\n" + "\n".join(errors))


def main():
    parser = argparse.ArgumentParser(description="默认复测 48 组合成平面波录音")
    parser.add_argument(
        "--demo", type=Path, nargs="?", const=DEMO, metavar="WAV",
        help="仅生成 37° 六麦演示录音，默认写入 dist/演示录音-37deg.wav",
    )
    args = parser.parse_args()
    project = json.loads(PROJECT.read_text(encoding="utf-8"))
    rng = random.Random(1)
    if args.demo is None:
        sweep(project, rng)
        return
    data = recording(project, rng, 37, 2, project["sample_rate_hz"] // 2)
    args.demo.parent.mkdir(parents=True, exist_ok=True)
    try:
        with args.demo.open("xb") as output:
            output.write(data)
    except FileExistsError:
        if args.demo.read_bytes() != data:
            raise SystemExit(f"已有其他文件，请指定新的输出路径 {args.demo}")
    print(args.demo.resolve())


if __name__ == "__main__":
    main()
