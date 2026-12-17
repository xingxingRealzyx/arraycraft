"""Reproducible two-source plane waves, independent calibration and output checks."""
import argparse
import itertools
import json
import math
from pathlib import Path
import random
import struct
import subprocess
import tempfile
import wave

from calibration_demo import CAL, CLI, GAIN_DB, LAG_US, ROOT, recording

DEMO = ROOT / "dist/Spatial-6Mic-Demo"
TARGET, OTHER = 37, 121
FS, FRAMES = 48000, 48000
MARGIN = 48


def filtered(noise, advance):
    # Directly sample an independent band-limited field at a fractional arrival
    # time. No ArrayCraft steering coefficients or time-domain filters are used.
    taps = []
    for j in range(-MARGIN, MARGIN + 1):
        x = j - advance
        def lowpass(hz):
            return (math.sin(math.tau * hz / FS * x) / (math.pi * x)
                    if x else 2 * hz / FS)
        taps.append((lowpass(5800) - lowpass(900)) * (0.5 + 0.5 * math.cos(math.pi * j / MARGIN)))
    return [sum(map(float.__mul__, noise[n:n + len(taps)], taps)) for n in range(FRAMES)]


def save_wav(path, channels):
    with wave.open(str(path), "wb") as out:
        out.setparams((len(channels), 2, FS, FRAMES, "NONE", "uncompressed"))
        row = struct.Struct("<" + "h" * len(channels))
        out.writeframes(b"".join(row.pack(*(round(v * 32768) for v in values))
                                 for values in zip(*channels, strict=True)))


def mixture(folder, design, angles, seed):
    rng = random.Random(seed)
    sources = [[rng.gauss(0., level) for _ in range(FRAMES + 2 * MARGIN)]
               for level in (0.12, 0.18)]
    clean = [filtered(x, 0.) for x in sources]
    channels = []
    for i, e in enumerate(design["elements"]):
        x, y, _ = e["position_mm"]
        parts = []
        for noise, angle in zip(sources, angles):
            theta = math.radians(angle)
            travel = (x * math.cos(theta) + y * math.sin(theta)) / (1000 * design["speed_m_s"])
            parts.append(filtered(noise, FS * (travel - LAG_US[i] * 1e-6)))
        gain = 10 ** (GAIN_DB[i] / 20)
        channels.append([(a + b) * gain + rng.gauss(0., 0.0005) for a, b in zip(*parts)])
    save_wav(folder / "Mixture.wav", channels)
    for angle, channel in zip(angles, clean):
        save_wav(folder / f"Reference-{angle}.wav", [channel])
    return clean


def require(ok, message):
    if not ok:
        raise ValueError(message)


def metrics(audio, clean):
    with wave.open(str(audio), "rb") as wav:
        require((wav.getsampwidth(), wav.getnchannels(), wav.getframerate(), wav.getnframes())
                == (2, 1, FS, FRAMES), "invalid output WAV")
        values = [n / 32768 for n, in struct.iter_unpack("<h", wav.readframes(FRAMES))]
    # Fit both reference signals jointly. Report the unmodelled residual as
    # well, so a small coefficient alone cannot hide a distorted output.
    a, b = clean
    def dot(x, y):
        return sum(i * j for i, j in zip(x, y, strict=True))
    aa, ab, bb = dot(a, a), dot(a, b), dot(b, b)
    ay, by = dot(a, values), dot(b, values)
    det = aa * bb - ab * ab
    keep, leak = (ay * bb - by * ab) / det, (by * aa - ay * ab) / det
    residual = sum((v - keep * x) ** 2 for v, x in zip(values, a))
    return {"target_gain_db": 20 * math.log10(abs(keep)),
            "interferer_gain_db": 20 * math.log10(abs(leak)),
            "input_sir_db": 10 * math.log10(aa / bb),
            "output_target_to_error_db": 10 * math.log10(keep * keep * aa / residual)}


def run(folder, angles=(TARGET, OTHER), seed=4521):
    def cli(*args):
        return json.loads(subprocess.check_output([CLI, *args]))

    def save(name, data):
        path = folder / name
        path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        return path

    raw = json.loads((ROOT / "examples/six-mic.arraycraft").read_bytes())
    raw.update(name="六麦双源远场实验", azimuth_deg=angles[0])
    before = save("Before.arraycraft", raw)
    calibration = folder / "Calibrate-37.wav"
    calibration.write_bytes(recording(raw, CAL))
    result = cli("calibrate", before, calibration, str(CAL), "0")
    save("Calibration.json", result)
    project = save("Array.arraycraft", result["design"])
    clean = mixture(folder, raw, angles, seed)
    wav = folder / "Mixture.wav"
    summary = {"synthetic": True, "truth_deg": list(angles), "sample_rate_hz": FS}
    for method in ("mvdr", "music"):
        report = cli("spectrum", project, wav, method, "2")
        save(method + ".json", report)
        peaks = sorted(p["azimuth_deg"] for p in report["peaks"])
        print(method, peaks, report["bins"], "bins")
        require(len(report["spectrum_db"]) == 360 and len(peaks) == 2, "missing source")
        error = min(max(abs((a - b + 180) % 360 - 180) for a, b in zip(order, angles))
                    for order in itertools.permutations(peaks))
        require(error <= 2, f"bearing error {error}°")
        summary[method] = peaks
    out = folder / f"MVDR-{angles[0]}.wav"
    report = cli("mvdr-beam", project, wav, out, "0.01")
    save("Beam.json", report)
    summary.update(metrics(out, clean))
    print(summary)
    require(report["clipped_samples"] == 0 and abs(summary["target_gain_db"]) < 1
            and summary["interferer_gain_db"] < -15 and summary["output_target_to_error_db"] > 8,
            "MVDR failed to preserve target or reject interference")
    save("Summary.json", summary)
    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--demo", type=Path, nargs="?", const=DEMO)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="arraycraft-spatial-") as temp:
        folder = Path(temp)
        run(folder)
        checks = []
        for case, directions in enumerate(((359, 145), (74, 248)), start=1):
            with tempfile.TemporaryDirectory(prefix="arraycraft-holdout-") as child:
                checks.append(run(Path(child), directions, 4521 + case))
        (folder / "Holdouts.json").write_text(json.dumps(checks, indent=2) + "\n", encoding="utf-8")
        if args.demo:
            args.demo.mkdir(parents=True, exist_ok=True)
            files = [(args.demo / f.name, f.read_bytes()) for f in folder.iterdir()]
            for path, data in files:
                require(not path.exists() or path.read_bytes() == data, f"请使用新目录 · {path}")
            for path, data in files:
                if not path.exists():
                    with path.open("xb") as f:
                        f.write(data)
            print(args.demo.resolve())
