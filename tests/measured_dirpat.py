"""Off-horizontal model mismatch experiment, not a recorded-waveform test.

See docs/measured.md for the KUG-IEM DirPat citation and important limitations.
Requires numpy and h5py. Run python3 tests/measured_dirpat.py --download once.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
from urllib.request import urlopen
import wave

import h5py
import numpy as np


ROOT = Path(__file__).resolve().parents[1]
WORK = ROOT / "target/measured"
NAME = "EM32_Directivity.sofa"
URL = ("https://raw.githubusercontent.com/LCAV/pyroomacoustics/"
       "5e8ebf5da31521d74f905b64a4bb06980347f1dd/pyroomacoustics/data/sofa/" + NAME)
SHA256 = "50df6ff280aa6a84206cd3114735066d2bf451532da880e7464f64089fea3e16"
SIZE = 27202167
ANGLES = list(range(0, 360, 12))
OUT = WORK / "dirpat-off-horizontal"


def check(ok, message):
    if not ok:
        raise AssertionError(message)


def write(name, data):
    (OUT / name).write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def prepare(download):
    path = WORK / NAME
    if not path.exists():
        if not download:
            raise SystemExit("See docs/measured.md or run with --download")
        with urlopen(URL, timeout=60) as response:
            data = response.read(SIZE+1)
        check(hashlib.sha256(data).hexdigest() == SHA256, "unexpected SOFA download")
        with path.open("xb") as out:
            out.write(data)
    check(path.stat().st_size == SIZE and hashlib.sha256(path.read_bytes()).hexdigest() == SHA256,
          "SOFA digest mismatch")
    with h5py.File(path, "r") as f:
        mics = f["ReceiverPosition"][:, :, 0]
        idx = np.flatnonzero(np.isclose(mics[:, 1], 90))
        check(list(idx + 1) == [2, 4, 7, 11, 18, 20, 23, 27], "unexpected equatorial subset")
        check(f["Data.SamplingRate"][0] == 44100 and not np.any(f["Data.Delay"][:]), "time base")
        sources = f["SourcePosition"][:]
        elements = []
        for i in idx:
            az, _, radius = mics[i]
            a = math.radians(az)
            xyz = [radius*1000*math.cos(a), radius*1000*math.sin(a), 0]
            elements.append(dict(id=f"EM{i+1}", position_mm=xyz, axis=[1, 0, 0], pattern="omni",
                                 gain_db=0, phase_deg=0, delay_us=0, weight=1))
        for angle in ANGLES:
            row = np.flatnonzero(np.all(np.isclose(sources, [angle, 84.375, 1.5]), axis=1)).item()
            fir = f["Data.IR"][row, idx, :]
            noise = np.random.default_rng(1000+angle).standard_normal(8192)
            if angle == 0:
                render("Wide-000.wav", noise, fir)
            shaped = np.convolve(noise, [0.125, 0.25, 0.25, 0.25, 0.125])
            render(f"Shaped-{angle:03}.wav", shaped, fir)
    return dict(format="arraycraft/1", name="DirPat EM32 · synthetic +5.625° mismatch",
                speed_m_s=343, frequency_hz=4000, sample_rate_hz=44100, azimuth_deg=0,
                elevation_deg=0, focus_mm=None, elements=elements)


def render(name, noise, fir):
    signal = np.array([np.convolve(noise, h) for h in fir]).T
    samples = np.rint(signal * 24700 / np.max(np.abs(signal))).astype("<i2")
    with wave.open(str(OUT / name), "wb") as wav:
        wav.setparams((len(fir), 2, 44100, 0, "NONE", "NONE"))
        wav.writeframes(samples.tobytes())


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--download", action="store_true")
    cli.add_argument("--bin", type=Path,
                     default=ROOT/"target/release"/("arraycraft.exe" if os.name == "nt" else "arraycraft"))
    args = cli.parse_args()
    binary = args.bin.resolve(strict=True)
    OUT.mkdir(parents=True, exist_ok=True)
    design = prepare(args.download)
    write("Before.arraycraft", design)
    broad = subprocess.run([binary, "calibrate", "Before.arraycraft", "Wide-000.wav", "0", "5.625"],
                           capture_output=True, text=True, cwd=OUT, timeout=30)
    write("WideCalibration.json", json.loads(broad.stderr if broad.returncode else broad.stdout))
    print("Unfiltered calibration:", broad.stderr.strip() if broad.returncode else "accepted")
    check(broad.returncode != 0 and "相关系数" in broad.stderr, "unexpected unfiltered calibration")
    request = dict(design=design, azimuth_deg=0, elevation_deg=5.625, source="synthetic",
                   channels=[e["id"] for e in design["elements"]], bearings_deg=ANGLES[1:], limit_deg=6)
    write("Request.json", request)
    result = subprocess.run([binary, "verify", "Request.json", *[f"Shaped-{a:03}.wav" for a in ANGLES]],
                            capture_output=True, text=True, cwd=OUT, timeout=90)
    if result.returncode:
        raise SystemExit(result.stderr)
    report = json.loads(result.stdout)
    check(report["source"] == "synthetic" and len(report["rows"]) == 29, "unexpected verification")
    write("After.arraycraft", report["calibration"]["design"])
    study = dict(eligible_for_horizontal_acceptance=False, source_elevation_deg=5.625,
                 excitation="synthetic noise through measured EM32 directional impulse responses",
                 sofa_sha256=SHA256, verification=report)
    write("Mismatch.json", study)
    check(report["status"] == "ambiguous" and report["after"]["mae_deg"] > report["before"]["mae_deg"],
          "recheck the off-horizontal model mismatch and its diagnostics")
    print("Off-horizontal synthetic stress test only:", report["status"], report["before"], report["after"])


if __name__ == "__main__":
    main()
