# ArrayCraft

[English](README.en.md) · [安装与校验](INSTALL.md) · [GitHub Releases](https://github.com/xingxingRealzyx/arraycraft/releases) · [贡献指南](CONTRIBUTING.md)

[GPL-3.0-only](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md) · [官网](https://pcbcraft.ai/) · [PCBCraft](https://github.com/xingxingRealzyx/pcbcraft-public) · [EMCraft](https://github.com/xingxingRealzyx/emcraft-public) · [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft)

设计阵列几何，用录音检验麦克风定位，或用复电场分析天线波束与极化。桌面工作台和命令行共用 Rust 计算代码。工程、音频与结果均保留在本地。

## 从源码分析六麦圆阵

使用 Git 和 Rust 1.88 或更高版本。本仓库的 `main` 是公开开发主线。首次构建会下载依赖，下面的示例无需访问私有器件库。Apple 芯片 Mac 可按[安装指南](INSTALL.md)使用公开预览包。

```sh
git clone https://github.com/xingxingRealzyx/arraycraft.git
cd arraycraft
cargo build --release --locked
target/release/arraycraft analyze examples/six-mic.arraycraft > target/six-mic.json
```

在 `target/six-mic.json` 中查看 `peak_deg`、`beamwidth_deg` 和 `sidelobe_db`。这个 4 kHz 理想圆阵的水平主瓣指向 **0°**，半功率宽度约 71.61°，最高副瓣约 −6.73 dB。

## 桌面工作台

点击工具栏导出按钮左侧的调节图标，或按 `⌘,` 打开[外观与语言](docs/design/README.md#09-外观与语言)。浅色、深色、跟随系统和简体中文、English 均可即时切换。偏好按应用保存在本机，不写入工程，也不会触发重新计算。

## 当前进展与后续计划

**0.4.0 · 公开预览**。新增独立录音复验和天线阵列复远场分析。

| 用途 | 当前能力与边界 |
| --- | --- |
| 通用阵列 | [数学引擎](docs/math.md)支持线阵、圆阵、面阵和任意三维坐标。最多 256 个阵元可做方向图分析，支持近场聚焦和远场转向。 |
| 麦克风阵列 | 支持 [PCB 声孔映射](docs/pcb.md)、[通道校准](docs/calibration.md)、[MVDR 和 MUSIC](docs/spatial.md)。单声源录音定位支持 2–32 个同步声道。支持[多方位校准复验与接线诊断](docs/verification.md)，已用[公开线阵实录](docs/measured.md)检查镜像歧义。自制板仍待测量。 |
| 天线及其他阵列 | 可导入 EMCraft 的单端口复场或自定义[天线阵列请求](docs/antenna.md)，按安装位置、旋转和复激励计算共极化、交叉极化与实现增益。支持外部无源传输矩阵。 |

- **P2 验证实物。** 跟进公共库中 MP34DT06JTR 候选器件的复核。正式发布后，用真实多麦板验证声孔与声道映射，并用已知方位录音比较校准前后的定位误差。
- **P3 扩展阵列类型。** 继续验证 EMCraft 多端口嵌入方向图、全波互耦与暗室数据，再扩展扬声器和超声波的阵元模型。
- **P4 验证分发流程。** 检查桌面端和 CLI 的安装、离线示例、升级回退及跨平台一致性。

## 构建工作台并试用合成录音

在 macOS 13 或更高版本上准备 Rust 1.88+、Xcode 命令行工具和 Python 3.10 或更高版本。以下命令从仓库根目录运行。首次构建需要获取 Cargo.lock 中锁定的依赖。

```sh
app/build.sh
python3 tests/recordings.py --demo
python3 tests/spatial_demo.py --demo
open dist/ArrayCraft.app
```

构建脚本使用本机架构和临时签名。工作台默认打开[六麦圆阵](examples/six-mic.arraycraft)，半径 25 mm，采样率 48 kHz，分析频率 4 kHz。点击平面图空白处可改变目标方位，拖动阵元可改变声孔位置。选择通道行可编辑 Z 坐标、朝向、增益、相位、延时和权重。点击「三维波束」后可拖动旋转，点击扫频曲线可切换频点。

在「录音验证」中打开 `dist/演示录音-37deg.wav`。该文件是带噪声的合成平面波。先查看定位结果，再点击「应用方位」，即可把工程指向声源。再次打开验证窗口可按当前设计导出单声道 WAV。定位不会自动覆盖工程的波束方向。

使用独立测量的已知方向和宽带录音，可在「录音验证」中[校准通道增益与延时](docs/calibration.md)。运行 `python3 tests/calibration_demo.py --demo` 可生成两段带有相同硬件偏差的六麦合成录音，以及校准前后的工程和报告。

在校准预览里点击「校准复验」，一次比较 1–32 段独立录音的定位误差，核对接线后再决定是否应用修正。使用 `python3 tests/verify_demo.py --demo` 生成[四方位练习](docs/verification.md)。

已绑定 PCB 的工程默认[核对当前 PCB](docs/verification.md#核对当前-pcb)。选择当前贴装、麦克风模型和独立采集配置三份 JSON。桌面和 CLI 的复验报告会分别记录核对状态与定位误差。文件匹配且误差达标也不能证明实物装配和接线正确。

点击工具栏「天线阵列」导入 [两端口示例](examples/antenna-two-port.json)，可切换主极化、选取截面、查看采样点和导出完整 JSON。也可用 [EMCraft 8 GHz 贴片联测](docs/antenna.md)生成完整的球面采样。

[多源方位谱与 MVDR 音频导出](docs/spatial.md)支持双源演示。打开 `dist/Spatial-6Mic-Demo/Array.arraycraft`，在「录音验证」里选同目录的 `Mixture.wav`，点「多源方位谱」。用 MVDR / Capon 和 MUSIC 分别计算，源数均填 2。两种方法在该合成录音中都能找到 37° 和 121°。选中其中一个方位就能导出该方向的单声道 WAV。

## 同一孔径下的取舍

运行[几何比较算例](examples/compare.rs)可调整最大阵元间距和分析频率。保持声速 343 m/s、六个理想全向阵元、等权、远场正 X 指向。

```sh
cargo run --release --locked --example compare -- 50 4000
```

| 布局 | 水平半功率宽度 | 最高副瓣相对主峰 | 半波长参考频率 |
|---|---:|---:|---:|
| 线阵，间距 10 mm | 79.7° | 0.00 dB | 17.15 kHz |
| 2×3 面阵，间距约 22.36 mm | 102.2° | −9.70 dB | 7.67 kHz |
| 圆阵，半径 25 mm | 71.6° | −6.73 dB | 6.86 kHz |

这组条件下圆阵的主瓣最窄，面阵的副瓣更低。线阵有前后等高峰，单次测量无法区分这两个方向。半波长参考频率由启用阵元的最大近邻距离估算。它用于提示空间采样风险，实际选择还要看工作频带、扫描角度、尺寸和安装条件。

## 脚本与命令行

CLI 可单独构建。工程是带版本号的 UTF-8 JSON 文件。坐标单位为 mm，使用声孔或等效相位中心。通道顺序对应录音声道，方位角从 +X 向 +Y 逆时针增加。标准输入用 `-` 表示。

```sh
cargo build --release --locked
bin=target/release/arraycraft
"$bin" example > target/demo.arraycraft
printf '%s\n' '{"kind":"grid","rows":2,"cols":3,"spacing_mm":15}' | "$bin" geometry -
"$bin" analyze target/demo.arraycraft > target/analysis.json
"$bin" header target/demo.arraycraft > target/arraycraft_beam.h
```

- `geometry` 返回可直接填入工程 elements 的阵元数组，支持线阵、圆阵、面阵与任意三维坐标。数学引擎最多分析 256 个阵元。
- `analyze` 生成水平和俯仰截面、球面采样、49 点扫频、通道系数和风险提示。报告包含软件版本和规范化工程的 SHA-256。桌面端还能导出阵元与方向图 CSV。
- `calibrate` 按已知方向生成通道校准预览和新工程，详见[校准方法与适用边界](docs/calibration.md)。
- `verify` 复用校准流程，按输入顺序复验独立 WAV，输出角度、误差统计、歧义和可疑声道。
- `antenna` 对阵列请求或单频 radiation 数据计算复场、极化与实现增益。
- `spectrum` 输出 360 个水平角度的相对谱值和候选峰。远场工程可直接用 `mvdr-beam` 离线合成工程目标的音频，两者都使用通道校准参数。
- `locate` 对 2 至 32 个同步声道估计单一水平远场声源方位，输出候选方向和歧义提示。`inspect-audio` 检查录音并尝试定位。即使无法估计水平方位，也可通过 `beamform` 或桌面的「导出波束音频」按工程目标合成单声道音频。`header` 输出可编译的 C/C++ 参考实现。
- 通用方向图使用均匀介质中的相干标量波，支持近场球面聚焦和远场真延时。未模拟房间反射及外壳绕射。天线分析单独叠加采样复电场，尚未求解阵元间的全波互耦。

详见[阵列数学与验证范围](docs/math.md)、[麦克风录音和固件说明](docs/microphone.md)。

## 从 PCB 导入声孔

绑定麦克风型号后，在「阵元模型 → 从 PCB 导入」选择 PCBCraft 导出的贴装 JSON。按 WAV 实际顺序排列位号并确认，工作台会同时变换顶底面的声孔和声轴。CLI 使用 `arraycraft pcb`，详见[操作步骤、坐标约定和无头示例](docs/pcb.md)。复用通道校正前，可用 `pcb-check` [核对当前板图、型号和采集顺序](docs/pcb.md#复核当前板图与采集配置)，录音和固件命令可用 `--check-pcb` 同步检查。

## 可选的器件库模型

PCBCraft-Library 是单独维护的私有仓库，器件和厂商模型不随本项目发布。PCBCraft 使用符号与封装，CircuitCraft 和 EMCraft 可通过公共库 SDK 提取标称元件参数。ArrayCraft 读取 `craft.microphone/1` 快照，独立工程无需安装另外三款软件。缺少型号数据时可直接使用理想阵元实验。

有权访问私有库及 SDK 时，已复核的麦克风可由命令 `craft-library microphone ROOT ID` 导出。工作台的「导入模型文件」或下列 CLI 步骤将同一型号绑定到所有通道。绑定保留现有声孔位置、权重与通道修正，采用型号的方向性和初始声轴。装配旋转可在通道中调整。模型内的声孔偏移相对封装原点，不能再叠加到声孔坐标上。

```sh
bin=target/release/arraycraft
"$bin" profile microphone.json
"$bin" bind examples/six-mic.arraycraft microphone.json > target/bound.arraycraft
"$bin" analyze target/bound.arraycraft > target/bound.json
```

快照包含型号、来源、库修订号、库及模型摘要、声孔、声轴与可选频响。报告按频率插值公共相对增益和展开相位，频带外给出提示。公共因子在归一化方向图中抵消。同一形状的方向图不能证明实物灵敏度相同。来源审核和文件一致性检查由公共库维护，导入单个交换文件只校验结构和取值。

## 设计与验证

[FigCraft 原生设计文件](docs/design/ArrayCraft.figcraft)包含七页可编辑画面。[页面说明](docs/design/README.md)记录了工作台、录音、参数、导出和告警状态。ui 目录是 macOS 应用内实际运行的资源，依赖本地 Swift 消息接口。

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --locked --release
python3 tests/recordings.py
python3 tests/calibration_demo.py
python3 tests/verify_demo.py
python3 tests/spatial_demo.py
tests/macos.sh
```

录音脚本遍历 12 个方位和 4 种整型 PCM 位深。macOS 测试在临时副本中启动 AppKit 与 WKWebView，验证内置求解器、四张图、转向、撤销和布局切换。可通过环境变量 ARRAYCRAFT_SCREENSHOT 和 ARRAYCRAFT_SPHERE_SCREENSHOT 指定 PNG 保存路径。

macOS 测试还会验证通道校准、波束导出、PCB 映射和多源方位谱。可用 `ARRAYCRAFT_SPATIAL_SCREENSHOT` 指定方位谱截图。双源脚本需要 Python 3.10 或更高版本。

另有桌面交互测试，文件选择由测试替代，计算使用真实 release CLI。需要 Node.js、Playwright 和 Chromium。

```sh
npm install --prefix target/browser-tests playwright@1.56.0
target/browser-tests/node_modules/.bin/playwright install chromium
export NODE_PATH="$PWD/target/browser-tests/node_modules"
node tests/appearance.cjs
node tests/ui.cjs
ARRAYCRAFT_TEST_THEME=dark ARRAYCRAFT_TEST_TRANSLATIONS=1 node tests/ui.cjs
```

若已生成双源示例，设置环境变量 `ARRAYCRAFT_SPATIAL_DEMO="$PWD/dist/Spatial-6Mic-Demo"` 可额外核对两种方位谱的峰值，并逐字节比对界面和命令行导出的 WAV。

设置 `ARRAYCRAFT_VERIFICATION_DEMO="$PWD/dist/Verification-6Mic-Demo"` 可逐字段比较工作台与命令行的六麦复验结果。设置 `ARRAYCRAFT_ANTENNA_DEMO="$PWD/dist/EMCraft-8GHz-Demo"` 可核对 2664 点阵列报告和极点显示。可选的[实录回归](docs/measured.md)需要单独下载作者数据。

## 许可证

Copyright © 2026 ArrayCraft contributors

本项目自研代码采用 [GNU General Public License 第 3 版](LICENSE)，仅限此版本（SPDX `GPL-3.0-only`）。软件按现状提供，不附带任何担保。第三方依赖和素材保留各自的许可与署名，详见[第三方声明](THIRD_PARTY_NOTICES.md)。单独获取的器件库、厂商模型和外部数据集不在本项目的授权范围内。
