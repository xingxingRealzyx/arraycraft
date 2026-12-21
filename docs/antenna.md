# 天线阵列复远场分析

`arraycraft antenna` 读取带相位和极化的阵元复电场，在给定频率上合成发射阵列的方向图。可使用 EMCraft 的 FDTD 结果，也可直接使用器件库的 `radiation` 模型。分析保留每一个有依据的采样方向。只有标量增益、S₁₁ 或归一化方向图时，缺少独立的 θ、φ 复电场，无法使用该命令。

## 快速复验

在 ArrayCraft 仓库根目录运行。以下[两端口示例](../examples/antenna-two-port.json)使用人工指定的复场，供相位、功率与极化计算验算。没有对应的实物天线。

```sh
cargo build --release --locked
target/release/arraycraft antenna examples/antenna-two-port.json
cargo test --release --locked --test antenna
```

示例频率 2,997,924,580 Hz，波长 100 mm。第二个端口沿 +X 移动 25 mm，激励为 −j。沿 +X，空间相位 +90° 抵消激励相位 −90°，两路相加得到 Eθ = 2、Eφ = j V/m。沿 −X 恰好相消。总入射功率 2 W，峰值方向的实现增益比单个端口高 3.0103 dB，θ 共极化的交叉极化鉴别度为 6.0206 dB。

### 工作台

点「天线阵列 → 导入 JSON」，选择两端口示例或下面的 `Array.json`。更换主极化会重新计算，改变俯仰和方位只切换采样读数，也可直接点击图中采样。选择「查看峰值」定位至最大采样方向。峰值为 ±Z 时，方位仅作为极化基底标签，不能解释为水平指向。零场及无法定义的对数比值显示为「—」，报告中为 null。

「导出 JSON」保存当前极化设置对应的完整报告。重新导入、计算失败或源文件变更会使旧结果失效。天线分析独立使用输入文件中的几何和馈电，保留当前麦克风工程和录音。[FigCraft 设计稿](ui-ux/ArrayCraft-Antenna.figcraft) · [六种状态](ui-ux/ArrayCraft-Antenna.png)

### 从 EMCraft 读取复场

直接导入单频 `radiation` 文件时，桌面和 CLI 均使用原点单端口 P1、入射 1 W、零旋转、θ 主极化。包含多个频点的模型须在阵列请求里指定分析频率。相邻仓库均已构建 release CLI 时，以下两种方式分别验证单端口和双阵元。

```sh
../emcraft/target/release/emcraft radiation ../emcraft/examples/patch.emcraft | target/release/arraycraft antenna - > target/single.json
python3 tests/emcraft_demo.py --demo
```

第二条命令在新目录 `dist/EMCraft-8GHz-Demo` 生成原始贴片工程、阵列输入 `Array.json`、完整报告 `Result.json` 和 `Summary.json`。两阵元沿 X 相距 18.737028625 mm，等幅同相，+Z 方向实现增益从约 −2.478 dBi 增至 0.533 dBi，±X 相消。脚本逐点比较单元增益、双阵元复场及极化功率。这个例子未施加互耦矩阵，使用同一个独立阵元场做相干叠加。

将 [EMCraft 源码](https://github.com/xingxingRealzyx/emcraft-public)检出到相邻的 `../emcraft` 目录，并构建带 `radiation` 命令的 release 版本。运行环境需满足其 PCB FDTD 求解条件。在 ArrayCraft 仓库根目录执行以下 Python 代码，可直接通过管道验证两个程序。示例中的频率、方向、极化和幅度都来自 EMCraft 的 [patch.emcraft](https://github.com/xingxingRealzyx/emcraft-public/blob/main/examples/patch.emcraft) 算例。

```python
import json
import subprocess

def run(args, data=None):
    return json.loads(subprocess.check_output(args, input=data))

field = run(["../emcraft/target/release/emcraft", "radiation",
             "../emcraft/examples/patch.emcraft"])
request = {
    "format": "arraycraft.antenna/1",
    "frequency_hz": field["fields"][0]["hz"],
    "co_polarization": "ludwig3_x",
    "elements": [{"id": "P1", "model": "patch", "position_mm": [0, 0, 0],
                  "weight": [1, 0]}],
    "models": {"patch": field}
}
out = run(["target/release/arraycraft", "antenna", "-"], json.dumps(request).encode())
assert len(out["fields"]) == len(field["fields"])
for original, sample in zip(field["fields"], out["fields"]):
    assert all(sample[key] == value for key, value in original.items())
print(out["peak"], out["warnings"])
```

本机 8 GHz 贴片示例有 37 × 72 个采样点，原点单阵元往返保持全部 2664 个样点的 θ、φ 复数值，采样峰约 −2.48 dBi，方向 +Z。该比较验证接口和数值传递。示例使用预览网格，未对实板做暗室验证。EMCraft 的原点是输出复场的相位参考点，不应再补偿到板中心。

## 输入与可追溯范围

`antenna <请求.json|->` 接受一个 `arraycraft.antenna/1` 对象。`-` 表示标准输入。CLI 的 JSON 总量限制为 4 MiB，相同模型只需在 models 里存一次。

| 字段 | 约定 |
|---|---|
| frequency_hz | 0.001 Hz 至 1 THz，必须命中各模型的同一离散频点 |
| co_polarization | theta、phi、ludwig3_x 或 ludwig3_y |
| elements | 1–256 个端口，id 唯一，model 引用 models 中的名称。position_mm 为安装原点 XYZ，rotation_deg 为绕 +Z 逆时针旋转的角度，默认为 0。weight 是入射功率波 [实部, 虚部]，单位 √W |
| models | 每个值是原始 radiation 数据、完整 craft.model/1 记录，或 `craft-library model ROOT ID radiation` 的 {pin,entry,model} 导出。可混用不同阵元的模型 |
| coupling | 可选。频点、端口编号及其顺序、来源与无源复数传输矩阵，见下节 |

按阵元模型约定，每个阵元有 phase_center_mm 和 fields。每行含 hz、azimuth_deg、elevation_deg、e_theta_v_m、e_phi_v_m。方位从 +X 转向 +Y，范围 [0,360)°。仰角从 XY 面朝 +Z 增大，范围 [−90,90]°。θ 是从 +Z 量起的极角，φ 是方位角。电场为 exp(+jωt) 约定下、1 W 入射、1 m 参考距离的复峰值，按 [实部, 虚部] 编码，单位 V/m。来源、参考阻抗和相位参考须在阵元间兼容。

输入会检查频率、角度、重复样点和极化分量完整性。选择频率后，首个阵元的方向顺序决定结果顺序。其他阵元按旋转后的全局方位与仰角匹配，使用十亿分之一度的角度键，不插值，不跨频率补值。每频点最多 32768 个方向，阵元数与方向数的乘积不超过 400 万。只支持平面内旋转。如需不同倾斜、镜像或俯仰安装，请先导出已正确变换坐标与极化的复场。

直接提供阵元复场或独立模型记录可用于研究，但不能证明该器件已正式入库。SDK 导出须含 reviewed 条目、有效摘要格式、版本与一致的料号。原始模型字节在 JSON 转码时已丢失，接收端无法重新验证外部库的文件签名或审核人身份。报告保留库和模型声明的摘要，另算解析后辐射数据的 data_sha256。正式库的源文件核对由 SDK 在导出时进行。

## 相位和极化

方向单位向量 u = (cos el cos az, cos el sin az, sin el)。绕 +Z 旋转 R 后，阵元全局相位中心 r 等于安装位置加 R·phase_center_mm。阵元局部复场必须已经以该中心为参考。绕 +Z 旋转时局部球坐标基底同步旋转，只需将方位移到全局方向。每个极化分量按同一个空间相位因子合成。

```text
w_eff = T w                              未给定传输矩阵时 T = I
E(u) = Σ w_eff,i E_i(u) exp(+j k u·r_i)
k = 2π f / 299792458                     r 换算为米
P_inc = Σ |w_i|²
U = (|Eθ|² + |Eφ|²) / (2 η₀)           η₀ = 376.730313412 Ω
G_realized = 4π U / P_inc
```

θ / φ 模式分别直接选定对应的共极化分量。Ludwig-3 取 +Z 参考轴，令 X = Eθ cos φ − Eφ sin φ，Y = Eθ sin φ + Eφ cos φ，选择其中一个作为共极化，另一个作为交叉极化。旋转应保持总功率不变。[Ludwig-3 极化定义](https://ansyshelp.ansys.com/public/Views/Secured/Electronics/v252/en/Subsystems/HFSS3DLayout/Content/HFSS/Ludwig3Polarization.htm)和[实现增益定义](https://ansyshelp.ansys.com/public/Views/Secured/Electronics/v251/en/Subsystems/HFSS/Content/HFSS/PeakRealizedGain.htm)给出相应物理量的参考。

`arraycraft.antenna-analysis/1` 在原始方向和 θ、φ 合成复场之外输出共极化与交叉极化复场、辐射强度 W/sr、总实现增益及分量增益 dBi。xpd_db 为 co_dbi 减 cross_dbi。零场的对数及无定义的比值为 null，全部样点相消时拒绝报告峰值。peak 只取所给方向的最高值，未做球面连续寻优。极点的 azimuth_defined 为 false，保留的方位仅表示极化基底标签。

## 传输矩阵的适用范围

以下可选字段可加入两端口示例。该矩阵为功率守恒的合成网络。行是输出端口，列是输入端口，排列和 elements 完全一致。

```json
{
  "coupling": {
    "frequency_hz": 2997924580,
    "element_ids": ["P1", "P2"],
    "source": "Synthetic two-port transfer for verification",
    "transfer": [
      [[0.6, 0], [0, 0.8]],
      [[0, 0.8], [0.6, 0]]
    ]
  }
}
```

T 表示指定输入功率波到模型有效激励的线性映射。检查 TᴴT 最大特征值不超过 1 + 10⁻¹⁰，防止对其他输入激励产生非物理功率放大。effective_power_w 为传输后的功率和，增益分母仍使用传输前的 incident_power_w。无矩阵时报告 coupling_applied=false。

天线端口的 S 参数给出入射波与反射波的关系，不能直接当作上述 T。应由外部网络及终端条件求出有效激励，或提供其他端口已按指定条件终接的逐端口嵌入方向图。若嵌入方向图已包含互耦及全局位置相位，不可重复施加同一影响。单阵元复场复制不会自动求得阵元间散射、地板及馈线变化。可参考[阵列互耦与嵌入方向图](https://www.mathworks.com/help/antenna/ug/mutual-coupling.html)。
