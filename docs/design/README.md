# ArrayCraft 设计源稿

在 macOS 应用菜单中选择「ArrayCraft → 检查更新…」。内部预览包支持在线检查，也能选择本地签名更新目录。确认安装前先保存工程、退出主程序，再从访达打开更新后的应用。开发构建若没有更新工具，会提示使用完整的套件包。

[三款应用共用的 FigCraft 更新设计稿](https://github.com/xingxingRealzyx/pcbcraft/blob/feat/design-workbench/docs/ui-ux/PCBCraft-Updater.figcraft) · [入口与十种状态预览](https://github.com/xingxingRealzyx/pcbcraft/blob/feat/design-workbench/docs/ui-ux/PCBCraft-Updater.png) · [操作说明](https://github.com/xingxingRealzyx/pcbcraft/blob/feat/design-workbench/docs/ui-ux/Workbench.md#套件更新)。

[ArrayCraft.figcraft](ArrayCraft.figcraft) 是一个 FigCraft 原生文件，含七个可独立编辑的页面，基准内容区 1440 × 900。图中为设计示意，工程和仿真数据以应用运行结果为准。

| 页面 | 操作与反馈 |
|---|---|
| 01 阵列工作台 | 选择几何、改变传播与采样参数、调整指向。平面图以声孔标记每个阵元，鼠标拖动后转自由模式。控件、延时表与方向图联动。 |
| 02 三维波束与频率扫描 | 拖动视角，查看三维归一化波束。扫描折线留空表示该频率没有可识别的半功率交点。 |
| 03 阵元参数 | 单击阵元或通道行，编辑坐标、朝向、增益、相位、延时与权重。移除和添加阵元后保持通道顺序。 |
| 04 录音验证 | 从多通道 WAV 测水平方位，显示可能多解及适用范围。可采用方位及输出单声道。 |
| 05 工程与算法导出 | 另存可编辑工程。导出独立报告、阵元与方向图 CSV，或供固件使用的 C 参数头。 |
| 06 阵元模型与声孔基准 | 读取共享模型快照、展示来源和范围。默认理想全向，不占用正式库料号。 |
| 07 近场参数与空间采样提示 | 仅在近场显示聚焦距离。保留计算结果并提示采样风险，错误输入禁止导出过期数据。 |

窄窗口可在左右两栏和表格内滚动。平面图标尺随缩放变化，声源方向从 +X 轴逆时针计算，坐标向上为 +Y。颜色区分阵元、目标方向和状态，同时提供文字读数。

第 04 页的[录音验证补充稿](../ui-ux/ArrayCraft-Recording.figcraft)覆盖选择、读取、成功、定位受限、导出与失败。[查看预览](../ui-ux/ArrayCraft-Recording.png)。

第 06 页的[PCB 声孔导入补充稿](../ui-ux/ArrayCraft-PCB.figcraft)覆盖入口、文件选择、声道复核、错误、紧凑窗口和来源偏离状态。[查看预览](../ui-ux/ArrayCraft-PCB.png) · [操作与验证](../pcb.md)。

第 04 页的[通道校准补充稿](../ui-ux/ArrayCraft-Calibration.figcraft)覆盖已知方向输入、逐通道校正、错误、预览失效与紧凑确认。[预览图](../ui-ux/ArrayCraft-Calibration.png) · [合成演示与命令行](../calibration.md)。

第 04 页的[多源方位谱补充稿](../ui-ux/ArrayCraft-Spatial.figcraft)覆盖录音入口、MVDR 和 MUSIC 的输入与计算、选峰、导出、异常和紧凑窗口。[预览图](../ui-ux/ArrayCraft-Spatial.png) · [双源演示与命令行](../spatial.md)。
