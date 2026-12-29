# AZip

AZip 是一款简洁、注重安全的跨平台压缩与解压工具。当前提供 **macOS Apple Silicon** 版本，并为 **银河麒麟桌面操作系统 V10 SP1（x86_64）** 提供原生构建流程。界面采用 React，核心采用 Rust；macOS 使用 Tauri 2，麒麟兼容版使用支持 WebKitGTK 4.0 的 Tauri 1。

## 主要功能

- **浏览压缩包**：无需完整解压即可查看 ZIP、7Z、RAR4、RAR5、TAR、GZ、TGZ、BZ2、TBZ、TBZ2、XZ、TXZ、ZST、TZST，以及 JAR、IPA、APK、CBZ 等格式的内容。
- **解压文件**：支持完整解压、按需选择部分文件、实时进度和取消任务；RAR 同样支持加密文件及加密文件列表。
- **压缩文件**：支持 ZIP、7Z 和 TAR.GZ，支持为 ZIP、7Z 设置密码。
- **分卷压缩与解压**：ZIP、7Z 可按每卷大小生成 `.zip.001`、`.7z.001` 等分卷；可直接从第一卷浏览、完整或选择性解压及预览包内文件，支持密码、缺卷检查及同名分卷自动改名。
- **加密压缩包**：检测需要密码的压缩包，仅在必要时显示密码输入界面。
- **智能解压**：当压缩包第一层包含多个文件或目录时，自动创建以压缩包名称命名的目录；第一层已是单独目录时不重复套目录。
- **冲突处理**：目标已存在时提供覆盖、创建副本或取消等选择。
- **快速预览**：可将压缩包内的单个文件交给系统默认应用打开。
- **清理元数据**：自动忽略 Apple 系统产生的 `__MACOSX` 等无关元数据。
- **Finder 右键菜单**：在 Finder 中直接压缩或解压文件。
- **文件关联管理**：按格式设置默认打开应用，并可恢复关联前的默认应用。
- **应用更新**：通过 GitHub Releases 检查新版本。

## 下载与安装

当前版本：**0.2.13**

### macOS

1. 从 [GitHub Releases](https://github.com/awen2007/Azip/releases/latest) 下载最新的 `AZip-<版本>-arm64.dmg`。
2. 打开 DMG，将 `AZip.app` 拖入“应用程序”目录。
3. 推出 DMG 安装镜像，然后运行 AZip。

> macOS 安装包仅支持 Apple Silicon（ARM64）Mac，最低系统版本为 macOS 11。暂不提供 Intel 或 Windows 安装包。
>
> 当前版本使用临时签名，尚未进行 Apple Developer ID 签名与公证。如果 macOS 阻止首次启动，请在“应用程序”中右键 AZip 并选择“打开”，或在“系统设置 → 隐私与安全性”中查看系统提示。

### 银河麒麟 Linux

当前已加入银河麒麟 V10 SP1（x86_64）的桌面集成与 `.deb` 原生构建流程，但尚需目标机验证，暂未发布预编译 Linux 安装包。麒麟版本使用独立的 Tauri 1 兼容外壳，支持系统已有的 WebKitGTK 4.0；macOS 继续使用 Tauri 2，两者共享同一套 Rust 压缩解压核心。原生构建方法见下文“构建银河麒麟安装包”。

## 使用方法

### 解压压缩包

1. 将压缩包拖入 AZip，或点击“打开压缩包”。
2. 浏览并选择需要的文件；不选择时默认解压全部内容。
3. 点击“解压”，选择目标目录及冲突处理方式。

### 打开压缩包中的文件

双击文件，或使用对应的打开操作。AZip 会将选中的文件安全地提取到临时目录，并调用系统默认应用打开；退出 AZip 时会清理这些临时文件。

### 创建压缩包

点击“新建压缩”，添加文件或目录，然后选择 ZIP、7Z 或 TAR.GZ 格式。ZIP 和 7Z 可按需设置密码。

需要分卷时，勾选“分卷压缩”并设置每卷大小（MB 或 GB）。输出采用 7-Zip 兼容的 Split 格式，例如 `资料.zip.001`、`资料.zip.002` 或 `资料.7z.001`。

解压分卷时，将同一组全部分卷保留在同一目录，只需打开第一卷 `.zip.001` 或 `.7z.001`。AZip 会直接跨卷读取，不生成合并后的临时压缩包；支持完整解压、选择性解压、包内文件预览和加密分卷。缺少中间分卷、从后续卷打开或后缀与真实格式不一致时会给出明确提示。智能解压会去掉完整的 `.zip.001`／`.7z.001` 后缀，例如 `test00001.zip.001` 使用 `test00001` 作为目标目录名。

当前仅支持上述 ZIP/7Z Split 分卷，不支持原生 ZIP `.z01` 分卷或 RAR 多分卷。

### 使用 Finder 右键菜单

1. 打开“AZip → 设置 → Finder 右键菜单”。
2. 如果扩展未注册或路径异常，点击“一键修复”。
3. 必要时进入“系统设置 → 通用 → 登录项与扩展”，启用 AZip Finder 扩展。

启用后，可在 Finder 中右键文件或压缩包，直接调用 AZip 压缩或解压；ZIP/7Z 的 `.001` 第一卷也支持“用 AZip 智能解压”。

### 管理文件关联

在“设置 → 文件关联”中：

- 查看每种格式当前的默认打开应用。
- 勾选希望由 AZip 打开的格式，然后点击“应用关联设置”。
- 取消勾选可恢复 AZip 记录的之前默认应用。
- 点击“恢复之前”可批量恢复所有有历史记录的格式。

macOS 可能要求逐个确认默认应用更改。取消系统确认不会被视为成功，也不会丢失恢复记录。如果某个格式在首次关联前没有可识别的默认应用，则无法自动恢复该格式。

由于 macOS 按最后一个扩展名识别类型，`.001` 关联会覆盖所有使用该后缀的文件。AZip 仅接受其中的 ZIP/7Z 第一卷，其他 `.001` 文件会提示无法识别。

Linux 使用 `xdg-mime` 管理默认应用，不需要 root 权限。ZIP/7Z 的 `.001` 第一卷通过 `application/x-azip-split` 专用类型关联，只匹配 `*.zip.001` 和 `*.7z.001`，不会关联其他普通 `.001` 文件。双击另一压缩包时，已有 AZip 窗口会接收并打开它。

麒麟安装包内置 Peony 右键菜单插件（`libpeony-menu-plugin-azip.so`，安装到 `/usr/lib/x86_64-linux-gnu/peony-extensions/`）。在文件管理器或桌面右键选中文件/文件夹时会显示“用 AZip 压缩…”和“用 AZip 解压”（解压仅在选中压缩包时出现）。插件针对 `MetaData.version = 3.2.2`、Qt 5.12 的 Peony 构建；若右键菜单未立即出现，注销并重新登录桌面即可加载。

## 隐私与安全

- 压缩、解压和浏览均在本机完成，不上传文件。
- 密码仅用于当前操作，不保存到密码历史。
- 解压时检查条目路径，阻止路径穿越和不安全写入。
- Finder 扩展使用 App Sandbox。

## 本地开发

### 环境要求

通用要求：

- Node.js 20 或更高版本
- Rust 1.97.1 或更高版本

macOS 还需要 macOS 11 或更高版本、Xcode Command Line Tools。

银河麒麟 V10 SP1 x86_64 还需要 C/C++ 构建工具、pkg-config、WebKitGTK 4.0、GTK 3 和 librsvg 开发库。构建脚本会预检这些依赖，不会自动执行 `apt install`。

### 安装依赖

```bash
npm install
```

### 启动开发环境

仅启动前端：

```bash
npm run dev
```

启动完整桌面应用：

```bash
npm run dev:app
```

### 构建与测试

构建前端及 Finder 扩展：

```bash
npm run build
```

运行 Rust 核心测试：

```bash
npm run test:core
```

生成签名并校验过的发布 DMG：

```bash
npm run build:release
```

安装包输出到：

```text
release/AZip-<版本>-arm64.dmg
```

发布脚本会检查 Finder 扩展的沙盒授权、验证应用签名和 DMG，并在打包结束后删除暂存应用副本，避免历史版本重复出现在 macOS“打开方式”菜单中。

### 构建银河麒麟安装包

可优先在银河麒麟 V10 x86_64 目标机上原生构建。先确认系统具有 WebKitGTK 4.0 开发库，然后执行：

```bash
npm ci
npm run build:linux
```

也可以在已启动 Docker 的 macOS 或 Linux 开发机上，通过 Ubuntu 20.04 x86_64 容器进行兼容构建。该环境固定使用 glibc 2.31 和 WebKitGTK 4.0，与目标麒麟基线一致；在 ARM64 Mac 上会通过 Docker 的平台模拟完成编译：

```bash
npm run build:linux:container
```

容器构建同样会运行全部核心测试和安装包检查，不修改宿主机 Node.js、Rust 或依赖目录。无论采用哪种方式，都不能把未做实机验证的包标记为“已在银河麒麟验证”。

脚本会运行核心测试、生成 Debian `amd64` 安装包，并检查包内文件、桌面入口、MIME 类型和动态库依赖。输出到：

```text
release/AZip-<版本>-kylin10-amd64.deb
release/AZip-<版本>-kylin10-amd64.deb.sha256
```

构建成功后，可在存放安装包的目录中安装：

```bash
sudo apt install ./AZip-<版本>-kylin10-amd64.deb
```

安装后仍需在实际桌面环境验证首次启动、压缩解压、双击文件关联和文件管理器集成；完成这些验证前，不应将该包标记为“已在银河麒麟验证”。

## 项目结构

```text
src/                    React 界面与前端逻辑
src-tauri/              macOS Tauri 2 外壳及共享 Rust 压缩、解压、文件关联实现
src-tauri-linux/        银河麒麟 WebKitGTK 4.0 兼容外壳
macos/FinderSync/       Finder 同步扩展
macos/FileAssociations.m macOS 默认应用设置接口
linux/                  Linux 桌面入口、MIME 类型及安装刷新脚本
scripts/                构建、签名与发布脚本
```

## 第三方许可

RAR 解码使用 `unrar-rs`。其 Apache License 2.0 文本及 UnRAR 附加条款完整保存在 `src-tauri/licenses/unrar-rs.txt`，并随安装包附带于 `AZip.app/Contents/Resources/licenses/unrar-rs.txt`。

> UnRAR source code may be used in any software to handle RAR archives without limitations free of charge, but cannot be used to develop RAR (WinRAR) compatible archiver and to re-create RAR compression algorithm, which is proprietary. Distribution of modified UnRAR source code in separate form or as a part of other software is permitted, provided that full text of this paragraph, starting from “UnRAR source code” words, is included in license, or in documentation if license is not available, and in source code comments of resulting package.

## 反馈

问题或功能建议请提交到 [GitHub Issues](https://github.com/awen2007/Azip/issues)。
