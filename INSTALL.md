# ArrayCraft · macOS installation / macOS 安装

**Apple silicon · macOS 13+** · [Releases](https://github.com/xingxingRealzyx/arraycraft/releases) · [Build from source](https://github.com/xingxingRealzyx/arraycraft/blob/main/README.en.md) · [源码构建](https://github.com/xingxingRealzyx/arraycraft/blob/main/README.md)

Use the public preview for Apple silicon Macs. Windows and Intel Mac installers are not included in this release. If the assets below are unavailable, follow the source build guide.

本预览包适用于 Apple 芯片 Mac。该版本暂未提供 Windows 和 Intel Mac 安装包。发布页尚未提供下列附件时，可按源码指南自行构建。

## 1. Verify the archive / 校验下载

Choose **v0.4.0-preview.1** on the Releases page. Save both files from the same release to a new folder. Run the following command in that folder before opening the ZIP.

在发布页找到 **v0.4.0-preview.1**，将该版本的两个附件存入同一个新文件夹。在终端进入该目录，解压前执行校验。

- `ArrayCraft-0.4.0-preview.1-macos-arm64.zip`
- `SHA256SUMS`

```sh
shasum -a 256 -c SHA256SUMS
```

Expect `OK` for the ZIP. To verify the GitHub Actions build attestation, use a signed-in GitHub CLI with attestation support. Stop if a check fails.

ZIP 应显示 `OK`。还可使用已登录且支持构建证明的 GitHub CLI 复核发布来源。校验失败请停止安装。

```sh
gh attestation verify ArrayCraft-0.4.0-preview.1-macos-arm64.zip \
  --repo xingxingRealzyx/arraycraft \
  --signer-workflow xingxingRealzyx/arraycraft/.github/workflows/release.yml
```

The binaries use ad hoc signatures. They have not been signed with an Apple Developer ID or notarized by Apple. If macOS blocks opening a file, keep the security settings in place and build from the public source.

这些程序使用临时签名，尚未经过 Apple Developer ID 签名和公证。若系统阻止打开，请保留安全设置并从公开源码构建。

## 2. Install / 安装

Extract the ZIP to get `ArrayCraft/`. Drag `ArrayCraft.app` into Applications and open it there. Keep the extracted folder for the CLI and examples. The application opens a six-microphone ring. The example uses ideal elements and requires no audio capture device or private microphone model.

解压后得到 `ArrayCraft/` 目录。将 `ArrayCraft.app` 拖入「应用程序」后打开。请保留解压目录以使用命令行和示例。应用默认打开六麦圆阵。该示例使用理想阵元，无需采集设备或私有麦克风模型。

## 3. Run the example / 运行示例

Open Terminal in a fresh, writable copy of the extracted `ArrayCraft/` folder. The commands use the files under `bin/` and `examples/`.

在终端进入新解压且可写的 `ArrayCraft/` 目录。命令使用其中的 `bin/` 和 `examples/`。

```sh
./bin/arraycraft analyze examples/six-mic.arraycraft > six-mic.json
```

In `six-mic.json`, expect `peak_deg` of 0° and `beamwidth_deg` near 71.61° at 4 kHz. The values describe the ideal array.

在 `six-mic.json` 中查看 4 kHz 的理想阵列结果，`peak_deg` 为 0°，`beamwidth_deg` 约为 71.61°。

## 4. Update or remove / 更新或移除

Store projects outside the installation folder. For updates, verify a fresh download, quit the app and keep the previous version until you have tested the new one. Remove the app and the extracted folder to uninstall. See `SOURCE.txt` in the preview for the source revision.

请把工程保存在安装目录之外。更新时重新下载并校验，退出应用，确认新版可用后再移除旧版。卸载时移除应用和解压目录。预览包中的 `SOURCE.txt` 记录构建所用的源码版本。
