"""Opt-in, hardware-recorded ULA regression. See docs/measured.md for provenance.

    cargo build --locked --release
    python3 tests/measured_ula.py --download
    python3 tests/measured_ula.py
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
from urllib.request import urlopen
import wave


ROOT = Path(__file__).resolve().parents[1]
WORK = ROOT / "target/measured"
COMMIT = "b8081da961bc6864b1c367dafc1fd00cb4d6fa26"
BASE = f"https://raw.githubusercontent.com/WwHhYy666/ULA_End_Fire_Robust_ASL/{COMMIT}/data/data_sample"
# Every two-metre sample at this revision. Only broadside is used for fitting.
CALIBRATION = "90d2m_122.wav"
FILES = {
    CALIBRATION: "f39bd9541052754430b1ef62eeb97c578ccd0321bf52a41f8f9d7d6ae1094f88",
    "20d2m_034.wav": "ecd8e571579541ea80f55b4afa103a13c52b5e3307330d79b0f31d8230f73688",
    "20d2m_218.wav": "7dc277b2135d45e81c8459f6121dc58704b2b512c89ce33676cf7f1910358093",
    "40d2m_191.wav": "2a71cdd87b43bf359b7945db2006f59e522ff6ca1d30808445698e6ebb5b97b1",
    "50d2m_133.wav": "0309dae971e936dc3cd7d304698e207f876119905ac4bebfce4eea1104ff4f82",
    "70d2m_156.wav": "cacd43b2669265884733d23d48aa1d69aa6425c5d02e63b6fc52205c34d21556",
    "100d2m_055.wav": "998c62b55b7b55166a25383b0fb761838434bd8209fd9ec04acd2e92a95906ae",
    "150d2m_065.wav": "42f45e64021fcfb2d015feb37591c1c0ff9a6c20a633d77a047037d0855c10ac",
    "150d2m_123.wav": "42df5bd7d38c895968de03c8ecaed3e18e4769d1b8207b280d150f4fe7988e1c",
    "160d2m_057.wav": "f8145b620c438bec4c445b29ef74b9d137635653a094fb9bc2d0179f551dee86",
}


def check(ok, message):
    if not ok:
        raise AssertionError(message)


def write(name, data):
    (WORK / name).write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def prepare(name, download):
    original = WORK / name
    if not original.exists():
        if not download:
            raise SystemExit(f"Missing {name}. See docs/measured.md or rerun with --download.")
        with urlopen(f"{BASE}/{name}", timeout=30) as response:
            raw = response.read(192045)
        check(hashlib.sha256(raw).hexdigest() == FILES[name], f"download SHA-256 mismatch: {name}")
        with original.open("xb") as f:
            f.write(raw)
    check(original.stat().st_size == 192044, f"unexpected byte length: {name}")
    check(hashlib.sha256(original.read_bytes()).hexdigest() == FILES[name], f"SHA-256 mismatch: {name}")
    dst = WORK / "four-channel" / name
    with wave.open(str(original)) as src:
        check(src.getparams()[:5] == (6, 2, 16000, 16000, "NONE"), f"unexpected PCM format: {name}")
        pcm = src.readframes(16000)
    # measure.m reads channels 1..4. Retain the original little-endian samples,
    # frame order, level, duration and sample clock. No mixing or resampling.
    with wave.open(str(dst), "wb") as out:
        out.setparams((4, 2, 16000, 0, "NONE", "NONE"))
        out.writeframes(b"".join(pcm[n:n+8] for n in range(0, len(pcm), 12)))
    return dst


def project():
    # The reference uses x_m = -35m mm, and source direction x = -cos(phi).
    # Reflect BOTH into ArrayCraft's +X reference frame without reordering WAV.
    elements = [
        dict(id=f"M{i+1}", position_mm=[35*i, 0, 0], axis=[1, 0, 0], pattern="omni",
             gain_db=0, phase_deg=0, delay_us=0, weight=1)
        for i in range(4)
    ]
    return dict(format="arraycraft/1", name="Measured ULA · 2 m", speed_m_s=349.04723337839715,
                frequency_hz=4000, sample_rate_hz=16000, azimuth_deg=90, elevation_deg=0,
                focus_mm=None, elements=elements)


def half_plane(rows, stage):
    # Apply the fixed 0..180 degree experimental domain, never choose the peak
    # closest to the label. Keep the unmodified full-circle report separately.
    estimates = [abs((row[stage]["azimuth_deg"] + 180) % 360 - 180) for row in rows]
    errors = [abs(d - row["expected_deg"]) for d, row in zip(estimates, rows)]
    return dict(azimuth_deg=estimates, abs_error_deg=errors, mae_deg=statistics.mean(errors),
                rmse_deg=math.sqrt(statistics.mean(v*v for v in errors)),
                max_abs_deg=max(errors), within_6_deg=sum(v <= 6 for v in errors))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--download", action="store_true", help="fetch missing public samples (1.92 MB)")
    cli.add_argument("--bin", type=Path,
                     default=ROOT / "target/release" / ("arraycraft.exe" if os.name == "nt" else "arraycraft"))
    args = cli.parse_args()
    binary = args.bin.resolve(strict=True)
    (WORK / "four-channel").mkdir(parents=True, exist_ok=True)
    paths = [prepare(name, args.download) for name in FILES]
    angles = [int(p.name.split("d")[0]) for p in paths[1:]]
    design = project()
    request = dict(design=design, azimuth_deg=90, elevation_deg=0, source="recorded",
                   channels=[e["id"] for e in design["elements"]], bearings_deg=angles, limit_deg=6)
    write("Before.arraycraft", design)
    write("Verify.json", request)
    proc = subprocess.run([binary, "verify", "-", *paths], input=json.dumps(request), text=True,
                          cwd=WORK, capture_output=True, encoding="utf-8", timeout=90)
    if proc.returncode:
        raise SystemExit(proc.stderr.strip())
    result = json.loads(proc.stdout)
    write("Verification.json", result)
    write("After.arraycraft", result["calibration"]["design"])
    rows = result["rows"]
    check(result["source"] == "recorded" and result["channels"] == request["channels"],
          "source or channel order changed")
    check([r["expected_deg"] for r in rows] == angles, "held-out order or labels changed")
    check(len({result["calibration_pcm_sha256"], *(r["pcm_sha256"] for r in rows)}) == len(paths),
          "duplicate PCM in calibration or verification")
    summary = dict(source=BASE, calibration=CALIBRATION, held_out=list(FILES)[1:],
                   expected_deg=angles, full_circle_status=result["status"],
                   before=half_plane(rows, "before"), after=half_plane(rows, "after"))
    write("HalfPlane.json", summary)
    print(json.dumps(summary, indent=2))
    check(result["status"] == "ambiguous" and all(r["status"] == "ambiguous" for r in rows),
          "a line array cannot disambiguate the two half-planes")
    # Fold first, so a different choice between equal mirror peaks on another
    # platform does not look like a regression. Allow one SRP grid cell.
    baseline = {
        "before": [21, 28, 51, 51, 67, 97, 141, 141, 155],
        "after": [22, 29, 51, 52, 69, 98, 140, 144, 157],
    }
    for key in ("before", "after"):
        check(all(row[key]["alternatives_deg"] for row in rows), f"missing mirror candidates: {key}")
        for name, measured, expected in zip(summary["held_out"], summary[key]["azimuth_deg"], baseline[key]):
            check(abs(measured - expected) <= 1, f"changed half-plane peak: {key} {name} {measured}")


if __name__ == "__main__":
    main()
