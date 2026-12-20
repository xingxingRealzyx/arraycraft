# 已知方向的麦克风通道校准

用已知位置的宽带声源和同步多通道录音，测量相对增益与延时。校准用的方向来自独立测量。直接填入未经校准的定位结果会把原有角度误差保留下来。

## 六麦练习

在仓库根目录构建后运行以下命令。演示文件由 Python 3.10 以上版本生成。

```sh
cargo build --locked --release
python3 tests/calibration_demo.py --demo
```

1. 打开 `dist/Calibration-6Mic-Demo/Before.arraycraft`，选择「录音验证」，载入 `Calibrate-37deg.wav`。未校准的定位读数为 47°。
2. 点「通道校准」，填入实测方位 37°、俯仰 0°，选择「预览校准」。角度使用声孔坐标系，方位从 +X 向 +Y 增加，正俯仰朝 +Z。预览按 WAV 顺序列出参考声道、将写入的增益、延时和相关系数。
3. 点击[校准复验](verification.md)可先比较一组独立录音。核对声道顺序和更正值后勾选确认，点「应用校准」。保留原有波束目标、声孔、PCB 来源、型号和权重。可以撤销，保存前不会覆盖原文件。更换录音、修改角度或工程后要重新预览。
4. 在「录音验证」里重新选择录音，查看结果。用未参与校准的 `Verify-121deg.wav` 做第二次检查。也可以直接打开 `After.arraycraft` 与校准前对比。

| 文件 | 真实方向 | 校准前定位 | 校准后定位 |
| --- | ---: | ---: | ---: |
| Calibrate-37deg.wav | 37° | 47° | 37° |
| Verify-121deg.wav | 121° | 131° | 121° |

这两段 48 kHz、16 位、0.5 秒的合成录音使用不同的扫频和噪声，共用同一组固定通道偏差。相对增益最大误差低于 0.0002 dB，相对延时最大误差低于 0.002 µs。原始偏差和估计值见演示目录的 `Summary.json`。这些精度只对应此处的合成条件。实物阵列需用不同角度、频带和信噪比复测。

## 命令行

```sh
bin=target/release/arraycraft
demo=dist/Calibration-6Mic-Demo
"$bin" calibrate "$demo/Before.arraycraft" "$demo/Calibrate-37deg.wav" 37 0 > target/preview.json
python3 -m json.tool target/preview.json
```

检查 `arraycraft.calibration/1` 的 `reference`、`rows` 和 `warnings`。以下命令将报告中的 `design` 提取为新工程，使用另一段录音验证。原文件保持不变。

```sh
python3 - <<'PY'
import json
with open("target/preview.json", encoding="utf-8") as f:
    result = json.load(f)
with open("target/verified.arraycraft", "x", encoding="utf-8") as f:
    json.dump(result["design"], f, ensure_ascii=False, indent=2)
PY
"$bin" locate target/verified.arraycraft "$demo/Verify-121deg.wav"
"$bin" header target/verified.arraycraft > target/verified.h
```

## 测量与判据

- 采用全向、远场、同步采样。校准时至少两个正权重声道，所有启用声道的 `phase_deg` 为 0°。方位范围 −360° 到 360°，俯仰 −90° 到 90°。WAV 至少 2048 帧。使用 PDM 麦克风时先同步解调至 PCM。逐通道自动增益、可变采样时钟或不一致的滤波链会影响估计。
- 第一条启用的声道作为参考，增益和延时校正值均置零。零权重声道保留原参数，跳过校准、定位和波束等待时间计算。每次直接从原始录音估计，替换已有修正值，避免重复叠加。
- 各通道去均值并加 2048 点 Hann 窗，每窗补零到 4096 点，最多均匀取 24 窗。频带为 100 Hz 至 8 kHz 和采样率的 45% 两者中较小的上限。累加互谱，在八倍时差采样网格上求归一化互相关，再用峰顶三点抛物线细化时差。通道相对参考的增益校正为 10 log₁₀(参考带内功率 / 本通道带内功率)。延时校正等于该方向的几何到达时差减去录音测得的到达时差。
- 启用通道触及满量程、静音、有效频点不足 16 或频率加权标准差低于 300 Hz 会停止校准。参考与各通道间的几何及实测到达时差须小于 512 个采样周期。反相、出现达到主峰绝对值 90% 的其他局部峰或相关系数低于 0.80 时拒绝。低于 0.90 时建议复测。相关性不能证明实际方位输入、声道顺序及 PCB 安装正确。
- 一个声道只估计一个相对增益和一个纯延时。没有估计绝对灵敏度、频变相位、房间反射、时钟漂移或独立声学传递函数。方向图按工程中的校正值和已有阵元模型计算，不包含未经建模的硬件误差。验证实际补偿效果须另取独立录音。

[FigCraft 设计稿](ui-ux/ArrayCraft-Calibration.figcraft) · [状态预览](ui-ux/ArrayCraft-Calibration.png) · [录音格式与波束输出](microphone.md)
