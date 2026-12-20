# 四麦线阵实录复验

本例用第三方线阵的十段实录复测通道校准和声源定位。九段留出录音都出现了镜像方位，完整报告保留 `ambiguous`。半平面统计仅适用于声源已知在阵列同一侧的实验条件。此结果不能代表 PCBCraft 自制板、特定麦克风型号或 360° 唯一定位能力。

## 复现

在 ArrayCraft 仓库根目录运行。脚本只使用 Python 标准库。首次加 `--download` 从作者的公开样例目录读取缺少的文件，共约 1.92 MB。再次运行可离线复查。

```sh
cargo build --locked --release
python3 tests/measured_ula.py --download
python3 tests/measured_ula.py
```

原始 WAV 不随仓库分发。所有音频、示例工程和报告只写入 `target/measured/`。手动准备时把[作者的 2 m 样例](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/tree/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/data/data_sample)放在该目录，保留原文件名。脚本核对固定版本的 SHA-256、PCM 格式和帧数。有变更时停止，不覆盖原文件。

## 录音和角度

- WwHhYy666 在[数据说明](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/blob/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/README.md)中将样本标注为真实英语语音录音，文件名给出方位角、距离和片段编号。本例按其水平单声源实验设定，使用该次提交中全部 2 m 样例。方位和通道顺序取自上游记录，未独立复测场地、声源和录音链。
- 每个 WAV 为 16 kHz、16 位 PCM，时长 1 秒。文件有六路，遵循[作者的通道读取顺序](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/blob/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/matlab/experiment/measure.m#L152-L161)只取前四路。每帧按原顺序保留前八字节，不重采样、不对齐、不混音。处理后的文件保存在 `four-channel/`。
- [阵列坐标](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/blob/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/matlab/experiment/measure.m#L20-L43)沿负 X 轴排列，[参考方向向量](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/blob/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/matlab/experiment/measure.m#L290-L298)的 X 分量为 `−cos(φ)`。转换为 ArrayCraft 的 `+cos(φ)` 约定，同时翻转麦克风的 X 坐标，保持方向投影和通道顺序不变。M1 到 M4 依次对应 WAV 第 1 到 4 路，X 坐标为 0、35、70、105 mm，Y 与 Z 均为 0。声速按[作者给定的环境参数与公式](https://github.com/WwHhYy666/ULA_End_Fire_Robust_ASL/blob/b8081da961bc6864b1c367dafc1fd00cb4d6fa26/matlab/experiment/measure.m#L581-L591)取约 349.047 m/s。
- 唯一校准输入为正侧向 `90d2m_122.wav`，方位 90°、俯仰 0°。其余九段来自七个不同方位，各段等权。脚本检查校准和复验文件的 PCM 摘要互不相同。相同角度的两段可能共用录音环境，不能据此推断跨场地表现。

## 结果如何读

`Before.arraycraft` 和 `After.arraycraft` 可在桌面打开。`Verify.json` 是 CLI 的请求，`Verification.json` 保存 `arraycraft verify` 的原始输出，包括通道修正、主峰、候选方位、误差和告警。全圆主峰在 0° 与 360° 两侧可能互换。本机这一轮的全圆主峰平均绝对误差校准前后均为 67.11°，两次都无法消除镜像歧义。M1 和 M4 还有跨方位时差残差提示，建议复核几何与方向。

为对应作者 0° 到 180° 的搜索范围，`HalfPlane.json` 对每个主峰应用固定折叠 `min(θ, 360° − θ)`，全过程不根据真值挑峰。表中 6° 为上游评估参考阈值。

| 半平面指标 | 校准前 | 校准后 |
| --- | ---: | ---: |
| 平均绝对误差 | 5.56° | 5.11° |
| 均方根误差 | 6.60° | 6.32° |
| 最大绝对误差 | 11° | 11° |
| 误差不超过 6° | 5 / 9 | 6 / 9 |

校准后并非每段都有改善。例如 `20d2m_218.wav` 从 28° 变成 29°，而 `150d2m_123.wav` 从 141° 变成 144°。四个共线阵元共享几何镜像歧义，通道增益和时延校正无法解决它。脚本通过表示成功复现各段半平面峰值和全圆歧义提示，容许一个 1° 扫描格点的偏差。它不把超限样本改判为合格。

## 独立限制用例 · 非水平声源与球形阵列

本节单独测试模型失配。输入为**合成噪声与实测脉冲响应的卷积**，请求使用 `synthetic` 标记。全部声源的俯仰角为 +5.625°，不符合水平单声源验证条件，不得用于水平定位验收。上面的四麦实录统计不包含这组数据。

使用奥地利格拉茨音乐与表演艺术大学 KUG-IEM 的 [DirPat 项目](https://opendata.iem.at/projects/dirpat/)，采集者 Manuel Brandner、Matthias Frank、Daniel Rudrich，参考其 *DirPat* 论文，AES Convention 144，2018，Paper 425。[Pyroomacoustics 数据页](https://pyroomacoustics.readthedocs.io/en/latest/pyroomacoustics.datasets.sofa.html)将此组数据列为 CC0。原 SOFA 内嵌许可字段未明确许可，仓库只提供脚本，按需从[固定版本](https://github.com/LCAV/pyroomacoustics/blob/5e8ebf5da31521d74f905b64a4bb06980347f1dd/pyroomacoustics/data/sofa/EM32_Directivity.sofa)下载约 27.2 MB。

脚本需要 NumPy 与 h5py。首次下载后即可离线运行。

```sh
python3 tests/measured_dirpat.py --download
python3 tests/measured_dirpat.py
```

1. 取 EM32 半径 42 mm 球体赤道上的八个接收器，按原文件序号 2、4、7、11、18、20、23、27 排列。按这份文件中的余纬角约定，距离 1.5 m、余纬 84.375° 对应俯仰 +5.625°。每隔 12° 取一组，保留 0° 作校准，另 29 个方向作对照。
2. 各方位独立生成 8,192 个高斯噪声样本，随机种子为 1000 加方位角。同一方位各通道使用相同激励，分别与各自的 256 抽头响应卷积。采样率 44.1 kHz，通道间共用幅度归一系数。
3. 原始白噪声校准被拒绝，EM20 相关系数仅 0.730。保留拒绝记录。第二组将所有方向的激励统一经过系数为 `[0.125, 0.25, 0.25, 0.25, 0.125]` 的低通滤波器，再卷积，沿用默认校准门槛。

本机第二组的原始水平方位主峰平均绝对误差为 2.31°，套用单方向增益与时延校正后增至 11.69°，最大绝对误差由 4° 增至 37°，报告为 `ambiguous`。该计算把阵元按全向点接收器近似，无法据此区分球体散射、频率响应和非水平声源各自的影响。这组结果说明单次校准成功仍需独立复验。

`target/measured/dirpat-off-horizontal/` 保存独立工程、合成 WAV、白噪声校准记录 `WideCalibration.json` 和带有 `eligible_for_horizontal_acceptance=false` 的 `Mismatch.json`。
