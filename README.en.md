# ArrayCraft

[简体中文](README.md) · [Install](INSTALL.md) · [Contribute](CONTRIBUTING.md) · [Website](https://pcbcraft.ai/en/) · [Releases](https://github.com/xingxingRealzyx/arraycraft/releases)

ArrayCraft designs linear, circular, planar and arbitrary 3D arrays. Use it to estimate directivity, test microphone localization with synchronized audio, or combine measured or simulated complex antenna fields. Its macOS workbench and CLI share a Rust engine. The examples run locally with no account, private library or hardware required.

## Analyze a six-microphone ring

For the Apple silicon preview, follow the [installation guide](INSTALL.md). To use the CLI from source on macOS or Linux, install Git, Rust 1.88 or newer and Cargo. The first build downloads the locked dependencies.

```sh
git clone https://github.com/xingxingRealzyx/arraycraft.git
cd arraycraft
cargo build --release --locked
target/release/arraycraft analyze examples/six-mic.arraycraft > target/six-mic.json
```

The [sample project](examples/six-mic.arraycraft) places six equal-weight omnidirectional microphones on a ring of radius 25 mm. At 4 kHz the predicted horizontal peak is **0°** along +X. Look for `peak_deg`, `beamwidth_deg` (about 71.61° at half power) and `sidelobe_db` (about −6.73 dB). Positions are in millimeters. Positive azimuth rotates from +X toward +Y.

On macOS 13 or newer with the Xcode command-line tools, build and open the workbench from the repository root.

```sh
app/build.sh
open dist/ArrayCraft.app
```

The workbench starts with the same six microphones. Move an element or change the target direction to inspect its effect on the beam. Press **⌘,** to change language or appearance.

## Try a known source direction

From the source tree after the release build, use Python 3.10 or newer to generate a synchronized, six-channel test recording. The script synthesizes the signal and noise without recording your microphone.

```sh
python3 tests/recordings.py --demo
target/release/arraycraft locate examples/six-mic.arraycraft "dist/演示录音-37deg.wav" > target/located.json
```

The expected `azimuth_deg` is **37°**. For real recordings, keep project elements in WAV channel order and check alternative directions. A linear array can give mirrored bearings. Use separate recordings to calibrate the channels and evaluate the correction.

For mapped arrays, [calibration verification](docs/verification.md#核对当前-pcb) defaults to checking the current placement, microphone profile and independent capture record. Choose the three JSON files in the app or append `--check-pcb Board.json Microphone.json Capture.json` to the CLI verification command after the WAV files. The report records the checked revision and file digests separately from the angular error verdict. A match and a passing error limit do not certify assembly or wiring. Projects without a PCB mapping still work with recordings alone.

| Task | Guide |
| --- | --- |
| Understand the scalar model, aperture and spacing | [Array math](docs/math.md) |
| Use actual PCB port positions and channel order | [Placement mapping](docs/pcb.md) |
| Locate a source or export a microphone beam | [Audio and firmware](docs/microphone.md) |
| Estimate gain and delay errors | [Calibration](docs/calibration.md) · [Independent verification](docs/verification.md) |
| Separate two synthetic sources at 37° and 121° | [MVDR and MUSIC](docs/spatial.md) |

Geometry analysis supports up to 256 elements. Single-source audio localization uses 2 to 32 synchronous channels. The scalar model assumes a uniform medium. Room reflections, clock drift and enclosure effects need hardware tests.

## Combine antenna fields

```sh
target/release/arraycraft antenna examples/antenna-two-port.json > target/antenna.json
```

The [synthetic two-port input](examples/antenna-two-port.json) gives 2 W incident power and a sampled peak along +X. The report explicitly records `coupling_applied: false`. You can supply a passive transfer matrix or [import complex far fields](docs/antenna.md) from EMCraft. ArrayCraft computes polarized field sums on the supplied directions. It does not solve full-wave mutual coupling.

The optional [recorded-data regression](docs/measured.md) uses external audio obtained separately. The repository contains no supplier library or third-party recording archive.

## Development and licensing

The `main` branch of [this public repository](https://github.com/xingxingRealzyx/arraycraft) is the development branch for ArrayCraft. See [Contributing](CONTRIBUTING.md) for test commands and the review process. Use a small, redistributable example in public reports. Keep private projects, restricted supplier data and credentials out of issues and pull requests.

Original code is released under [GNU GPL version 3 only](LICENSE) (`GPL-3.0-only`), without warranty. Dependencies and third-party assets retain their own terms. See the [third-party notices](THIRD_PARTY_NOTICES.md). Separately obtained part libraries, models and datasets are outside this license.

[PCBCraft](https://github.com/xingxingRealzyx/pcbcraft-public) · [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) · [EMCraft](https://github.com/xingxingRealzyx/emcraft-public)
