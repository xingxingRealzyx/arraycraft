"""Compare a PCB far field and an equal-power half-wave pair end to end."""
import argparse
import cmath
import json
import math
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
EM = ROOT.parent / "emcraft"
NAME = ".exe" if os.name == "nt" else ""


def check(condition, message):
    if not condition:
        raise AssertionError(message)


def run(cmd, data=None):
    result = subprocess.run(cmd, input=data, capture_output=True, timeout=180)
    if result.returncode:
        raise SystemExit(result.stderr.decode())
    return json.loads(result.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arraycraft", type=Path, default=ROOT / "target/release" / ("arraycraft" + NAME))
    parser.add_argument("--emcraft", type=Path, default=EM / "target/release" / ("emcraft" + NAME))
    parser.add_argument("--demo", type=Path, nargs="?", const=ROOT / "dist/EMCraft-8GHz-Demo")
    args = parser.parse_args()
    project = EM / "examples/patch.emcraft"
    conventional = run([args.emcraft, "fields", project])
    field = conventional["fields"]
    check(conventional["converged"] and field["reliable"], "reference field not reliable")
    model = run([args.emcraft, "radiation", project])
    check(model["kind"] == "radiation" and model["phase_center_mm"] == [0]*3, "phase reference")
    check(len(model["fields"]) == 37*72, "incomplete 5-degree sphere")
    hz = 8e9
    half_mm = 299792458 * 1000 / (2 * hz)
    ports = [dict(id=f"P{i+1}", position_mm=[half_mm*i, 0, 0], model="patch", weight=[1, 0])
             for i in range(2)]
    request = dict(format="arraycraft.antenna/1", frequency_hz=hz, elements=ports[:1],
                   models={"patch": model}, co_polarization="ludwig3_x")

    def solve():
        return run([args.arraycraft, "antenna", "-"], json.dumps(request).encode())

    single = solve()
    direct = run([args.arraycraft, "antenna", "-"], json.dumps(model).encode())
    check(direct["peak"] == single["peak"] and direct["co_polarization"] == "theta",
          "direct radiation import")
    request["elements"] = ports
    pair = solve()
    check(pair["incident_power_w"] == 2 and not pair["coupling_applied"], "port normalization")
    errors = []
    for i, (raw, original, combined, gain) in enumerate(zip(
            model["fields"], single["fields"], pair["fields"], field["realized_gain_dbi"], strict=True)):
        check(all(raw[k] == original[k] for k in raw), f"single-port transfer at {i}")
        check(raw["azimuth_deg"] == field["phi_deg"][i % 72]
              and raw["elevation_deg"] == 90-field["theta_deg"][i // 72], f"grid at {i}")
        errors.append(abs(gain - original["realized_gain_dbi"]))
        az, el = map(math.radians, [raw["azimuth_deg"], raw["elevation_deg"]])
        factor = 1 + cmath.exp(1j * math.pi * math.cos(az) * math.cos(el))
        for key in ["e_theta_v_m", "e_phi_v_m"]:
            check(abs(complex(*combined[key]) - factor*complex(*raw[key])) < 2e-12, f"{key} at {i}")
        power = sum(abs(complex(*combined[key]))**2 for key in ["e_co_v_m", "e_cross_v_m"])
        check(abs(power / (2 * 376.730313412) - combined["intensity_w_sr"]) < 1e-12, f"power at {i}")
    # Independent Metal runs can have slightly different rounding.
    check(max(errors) < 0.01, f"gain disagreement {max(errors)} dB")
    delta = pair["fields"][0]["realized_gain_dbi"] - single["fields"][0]["realized_gain_dbi"]
    check(abs(delta - 10*math.log10(2)) < 1e-10, "broadside gain")
    for i in [18*72, 18*72+36]:
        check(pair["fields"][i]["realized_gain_dbi"] is None, "missing endfire null")
    summary = dict(solver=conventional["solver"], frequency_hz=hz, samples=len(errors),
                   reference_max_difference_db=max(errors), spacing_mm=half_mm,
                   broadside_increase_db=delta, single=single["peak"], pair=pair["peak"],
                   coupling_applied=pair["coupling_applied"])
    print(json.dumps(summary, indent=2))
    if args.demo:
        args.demo.mkdir(parents=True, exist_ok=False)
        (args.demo / project.name).write_bytes(project.read_bytes())
        for name, data in [("Array", request), ("Result", pair), ("Summary", summary)]:
            (args.demo / f"{name}.json").write_text(
                json.dumps(data, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
