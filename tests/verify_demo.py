"""Run independent six-channel calibration trials, optionally on PCB geometry."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

from calibration_demo import CAL, CLI, ROOT, recording


def check(ok, message):
    if not ok:
        raise AssertionError(message)


def run(folder, original, binary):
    design = json.loads(original.read_bytes())
    check(len(design["elements"]) == 6, "This fixture requires six microphones")
    design["name"] = "六麦独立复验 · 合成录音"
    bearings = [121, 213, 302, 359]
    channels = [e["id"] for e in design["elements"]]
    request = dict(design=design, source="synthetic", channels=channels, azimuth_deg=CAL,
                   elevation_deg=0, limit_deg=2, bearings_deg=bearings)

    def write(name, data):
        (folder / name).write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    files = []
    for angle in [CAL] + bearings:
        name = "Calibrate" if angle == CAL else "Verify"
        path = folder / f"{name}-{angle:03}deg.wav"
        path.write_bytes(recording(design, angle))
        files.append(path)

    def verify(data, wav, *checks):
        return json.loads(subprocess.check_output([binary, "verify", "-", *wav, *checks], input=json.dumps(data).encode()))

    report = verify(request, files)
    check(report["status"] == "pass", report["warnings"])
    check(report["wiring"]["sufficient_directions"] and
          all(r["rms_samples"] < 0.05 for r in report["wiring"]["channels"]), "wiring residual")
    check(report["calibration"]["reference"] == channels[0], "reference order")
    check(report["before"]["mae_deg"] > 2 and report["after"]["max_abs_deg"] <= 1, "bearing regression")
    check(report["pcb_matches"] == (True if "pcb" in design else None), "PCB identity")
    check(report["pcb_check"]["status"] == ("unchecked" if design.get("pcb") else "unmapped") and
          report["hardware_validation"] == "unverified", "Unexpected verification scope")
    check(report["calibration"]["design"].get("pcb") == design.get("pcb"), "PCB metadata")
    check(len(set([report["calibration_pcm_sha256"]] + [r["pcm_sha256"] for r in report["rows"]])) == 5,
          "duplicate fingerprint")
    print("Synthetic WAV order", channels)
    for row in report["rows"]:
        print(f"{row['name']}   {row['before']['azimuth_deg']}° → {row['after']['azimuth_deg']}°")
    print("Mean absolute error", report["before"]["mae_deg"], "→", report["after"]["mae_deg"])
    write("Before.arraycraft", design)
    write("After.arraycraft", report["calibration"]["design"])
    write("Request.json", request)
    write("Verification.json", report)
    checks = []
    if design.get("pcb"):
        # This script is the recorder for these synthetic WAVs. Never derive a
        # real recorder's channel list from a project under test.
        board = design["pcb"]["board"]
        write("Board.json", board)
        write("Microphone.json", design["microphone"])
        write("Capture.json", dict(format="arraycraft.capture/1", board_sha256=board["board_sha256"],
                                   sample_rate_hz=design["sample_rate_hz"], channels=channels))
        inputs = [folder / name for name in ("Board.json", "Microphone.json", "Capture.json")]
        checks = ["--check-pcb", *inputs]
        checked = verify(request, files, *checks)
        proof = {f"{key}_file_sha256": hashlib.sha256(item.read_bytes()).hexdigest()
                 for key, item in zip(("placement", "model", "capture"), inputs)}
        proof.update(status="matched", current_revision=board["revision"])
        check(checked == dict(report, pcb_check=proof), "Expected file evidence with identical error verdict")
        write("Checked.json", checked)
    # Swap the reference and its neighbour throughout, including in the fit.
    # The mapping declaration still matches. Only multi-angle evidence can
    # tell a fixed wiring permutation from fixed per-channel timing offsets.
    with tempfile.TemporaryDirectory() as tmp:
        crossed = []
        for path in files:
            data = bytearray(path.read_bytes())
            for offset in range(44, len(data), 12):
                data[offset:offset+4] = data[offset+2:offset+4] + data[offset:offset+2]
            changed = Path(tmp) / path.name
            changed.write_bytes(data)
            crossed.append(changed)
        swapped = verify(dict(request, limit_deg=180), crossed, *checks)
        check(swapped["hardware_validation"] == "unverified", "Matched declarations cannot prove wiring")
        check(swapped["status"] == "ambiguous" and swapped["wiring"]["suspect"] and
              [r["candidate_id"] for r in swapped["wiring"]["channels"][:2]] == channels[:2][::-1],
              swapped["warnings"])
        print("Swapped reference detected", channels[:2])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--demo", type=Path, nargs="?", const=ROOT / "dist/Verification-6Mic-Demo")
    parser.add_argument("--project", type=Path, default=ROOT / "examples/six-mic.arraycraft")
    parser.add_argument("--bin", type=Path, default=CLI)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        run(folder, args.project, args.bin)
        if args.demo:
            args.demo.mkdir(parents=True, exist_ok=False)
            for path in folder.iterdir():
                with (args.demo / path.name).open("xb") as dest:
                    dest.write(path.read_bytes())


if __name__ == "__main__":
    main()
