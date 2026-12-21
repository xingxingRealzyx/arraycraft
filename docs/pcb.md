# 从 PCB 到 WAV 声道

[FigCraft 导入设计稿](ui-ux/ArrayCraft-PCB.figcraft) · [六种状态](ui-ux/ArrayCraft-PCB.png) · [录音验证](microphone.md)

PCBCraft 输出封装的装配位置。阵元的声孔偏移和声轴由麦克风型号提供。WAV 的实际声道顺序由录音链路决定，需根据原理图、数字接口配置和采集程序逐项核对。一个工程使用一个麦克风型号。

## 桌面

1. 在 PCBCraft 的「设计 → 器件来源」中选中阵元，点击「导出阵列贴装」，保存同一料号的贴装 JSON。板厚须明确定义。PCBCraft 校验自有库与封装实例，单列未装配的位号。
2. 在「阵元模型」中导入匹配的 `craft.microphone/1` 模型，再点「从 PCB 导入」。公共库的 `craft-library microphone ROOT ID` 只导出已复核模型。正式库没有对应型号时，请保持理想阵列实验与实物分析分开。
3. 选择贴装 JSON，检查库版本、摘要、板厚、装配面、声孔位置和轴向。上下移动行，使 WAV 第 1 声道对应第一行，依次类推。更换文件或调整顺序后需重新确认。
4. 应用后，阵元 ID 为 PCB 位号。原来的坐标、方向、权重和通道修正被替换，保留频率、采样率、声速、波束指向与聚焦设置。可撤销导入。确认采集链路与型号频响后，再设置通道增益、相位、延时和权重。
5. 选「录音验证」并打开对应通道数的 WAV。建议至少在两个已知方位核对轴向和顺序，防止镜像、通道互换或阵列本身的方向歧义。

## 位置约定

板面 +X 向右，+Y 向上。顶部板面 Z = 0，底部 Z = −板厚。装配原点取封装设计原点。顶面直接绕 +Z 逆时针旋转。底面先将局部 Y、Z 取反，再绕 +Z 旋转。声孔相对位置和声轴做同一旋转，仅位置加上装配原点。导入后的 `position_mm` 已是声孔位置，分析和录音时不会再次叠加偏移。

例如底面封装原点为 (12.5, 21.65) mm，板厚 1.2 mm，旋转 −90°，局部声孔 (0.25, 0.5, 0.5) mm。计算得到声孔 (12, 21.4, −1.7) mm。轴向 (0, 0.6, 0.8) 变为 (−0.6, 0, −0.8)。这套坐标和 PCBCraft 三维装配视图的局部旋转一致。实板仍需核对封装基准、底面镜像、开孔和外壳声道。

## 无头流程

以下示例假设两个 CLI 已在 PATH 中，已准备同一库版本的板图、麦克风快照和 ArrayCraft 工程。先导出 PCB 数据并绑定型号，再检查位置。模型绑定会应用所有通道的初始指向，须放在导入装配位置之前。

```sh
pcb board array-placements --open Array.PcbDoc --part-id "$PART_ID" --result Board.json
arraycraft bind Base.arraycraft Microphone.json > Bound.arraycraft
```

在同一目录用 Python 3 预览。未提供 `channels` 或传入 `null` 仅返回经过校验的板图与声孔表。按下列顺序运行两个代码块，第二步使用前一步的变量。

```python
import json
import subprocess
from pathlib import Path

def pcb(request):
    raw = subprocess.check_output(["arraycraft", "pcb", "-"], input=json.dumps(request).encode())
    return json.loads(raw)

request = {"design": json.loads(Path("Bound.arraycraft").read_bytes()),
           "board": json.loads(Path("Board.json").read_bytes())}
for row in pcb(request)["rows"]:
    print(row["reference"], row["side"], row["position_mm"], row["axis"])
```

用采集链路实际顺序替换示例数组。每个已装位号必须恰好出现一次。缺少、多出、重复、误用未装器件或几何重合都会阻止导入。

```python
request["channels"] = ["MIC2", "MIC1", "MIC6", "MIC3", "MIC5", "MIC4"]
design = pcb(request)["design"]
with Path("Mapped.arraycraft").open("x", encoding="utf-8") as f:
    json.dump(design, f, ensure_ascii=False, indent=2)
```

```sh
arraycraft analyze Mapped.arraycraft > Analysis.json
arraycraft locate Mapped.arraycraft Capture.wav > Location.json
arraycraft beamform Mapped.arraycraft Capture.wav Beam.wav
arraycraft header Mapped.arraycraft > arraycraft_beam.h
```

工程内的 `pcb` 保存贴装快照、确认过的通道顺序和声学模型摘要。修改声孔、轴向或声道排列后，仍能编辑工程和运行 `analyze`，报告会标出 `pcb_matches=false`。此时录音处理、校准、复验和固件导出会中止。可以撤销修改，或重新核对 PCB 映射。增益、延时和权重调节不改变装配来源。重新绑定或解除型号时会清除 PCB 记录。

## 复核当前板图与采集配置

内嵌快照不会跟踪板图和采集程序的后续变化。使用已校准工程时，先从 PCBCraft 重新导出当前贴装，并从器件库取得对应麦克风快照。按实际采集固件及采集时的板图记录准备 `Capture.json`。以下六声道示例中的摘要、采样率和 WAV 位号顺序均需替换。停用的通道也占用一个位置。

```json
{
  "format": "arraycraft.capture/1",
  "board_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "sample_rate_hz": 48000,
  "channels": ["MIC2", "MIC1", "MIC6", "MIC3", "MIC5", "MIC4"]
}
```

```sh
pcb board array-placements --open Array.PcbDoc --part-id "$PART_ID" --result Current.json
arraycraft pcb-check Mapped.arraycraft Current.json Microphone.json Capture.json
arraycraft locate Mapped.arraycraft Capture.wav --check-pcb Current.json Microphone.json Capture.json
arraycraft header Mapped.arraycraft --check-pcb Current.json Microphone.json Capture.json
```

`pcb-check` 仅读取文件，返回 `arraycraft.pcb-check/1`，列出导入时与现在的修订号、板图与模型摘要、料号、库版本、采样率和顺序。只保存工程可能推进修订号，若板图摘要和全部贴装字段一致，允许通过。重新布线即使没移动麦克风，也会改变板图摘要，需要重新确认。贴装清单和未装位号的文件排列可变，采集顺序必须逐项一致。完整麦克风快照也须相同，包括声孔偏移、轴向和频响。

`header`、`inspect-audio`、`calibrate`、`verify`、`locate`、`spectrum`、`beamform` 和 `mvdr-beam` 均可在最后追加上面的 `--check-pcb` 和三个文件。命令对实际参与计算的同一份工程进行检查，缺少 PCB 记录或发现不符时，读取 WAV 和创建波束文件前即以非零状态退出，错误写入标准错误。原有输出格式与通道校正值保持不变。可将一个 JSON 路径替换为 `-` 从标准输入读取。

桌面端在「校准复验」里提供[同一套外部核对](verification.md#核对当前-pcb)。Rust 调用方可使用 `Design::check_recording` 核对内嵌映射，或用 `pcb::check_capture` 同时核对三个外部来源。调用 `mic::verify_with_pcb` 时按贴装、模型、采集顺序传入三份原始字节，报告会保存 SHA-256 和核对状态。只接收 `Project` 的底层函数没有 PCB 信息。采集配置必须来自独立记录，直接抄写待检工程的声道表无法揭示接线错误。普通 WAV 的通道数和采样率也不能证明位号或板图来源，仍应做[多方位接线复验](verification.md)。

工程最多 256 个阵元，录音处理支持 2 至 32 个同步声道。当前测试覆盖合成信号。声孔变换不会检查 PCB 是否已开通声孔、声学密封、外壳遮挡或实物通道一致性。
