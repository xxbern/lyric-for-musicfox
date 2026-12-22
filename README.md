# lyric-for-musicfox

<p align="center">
  <strong>为 <a href="https://github.com/go-musicfox/go-musicfox">go-musicfox</a> 提供 Windows 桌面歌词、任务栏歌词与播放控制</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-blue" alt="Platform">
  <img src="https://img.shields.io/badge/Language-Rust%202021-orange" alt="Language">
  <img src="https://img.shields.io/badge/UI-Slint%20(Skia%20Software)-teal" alt="UI Framework">
  <img src="https://img.shields.io/badge/License-MIT-green" alt="License">
</p>

---

## 快速开始

1. 从 [Releases](https://github.com/xxbern/lyric-for-musicfox/releases) 下载 Windows x64 完整包（`*-windows-x86_64-bundle.zip`），解压到同一目录。托盘启动播放器需要安装 Windows Terminal 并启用 `wt.exe` 应用执行别名。
2. 运行 `lyric-for-musicfox.exe`，单击托盘里的薄荷绿波形图标启动 MusicFox。登录后选择歌曲播放。
3. 右键托盘图标打开「配置」，在「桌面歌词」和「任务栏歌词」页签分别设置开关和字体，然后点击「应用设置」。

**升级到 0.3.0 时请先退出旧版歌词和播放器，同时更新两个程序。** 已有配置会保留播放器路径，请在「播放器与系统」中确认它指向新包中的 `musicfox.exe`。官方原版缺少歌词和播放控制所需的 UDP 接口。

## 在任务栏上听歌

任务栏歌词目前支持 **Windows 11 主屏横向任务栏**。开启后，将鼠标悬停在歌词上即可打开播放浮窗。窗口可以固定，也可以在「播放浮窗」设置里调整展开和收起延迟。

<p align="center">
  <img src="docs/playback-panel.png" width="380" alt="播放浮窗中的播放清单、当前歌曲和播放控制按钮">
</p>

| 想做什么 | 操作 |
| --- | --- |
| 暂停、切歌或收藏 | 点击播放按钮、上一曲、下一曲或爱心 |
| 调整进度和音量 | 拖动进度条跳转，点左下角扬声器切换到音量条 |
| 找到当前歌曲 | 点右下角列表图标打开「播放清单」，当前歌曲会高亮，上下滚动自动加载更多曲目 |
| 从其他歌单选歌 | 在「我的歌单」中打开歌单，点击歌曲后才会切换播放队列 |

## 两套独立的歌词样式

桌面和任务栏歌词可以同时开启或关闭，各自保存字体、字号、加粗、斜体、颜色和描边。桌面歌词支持拖动和锁定位置。任务栏字号可设为 8–32，默认 14，实际绘制时最高为栏高的 75%。

![任务栏歌词设置](docs/settings-taskbar.png)

[桌面样式](docs/settings-style.png) · [任务栏字体](docs/settings-taskbar-font.png) · [任务栏适配与测试说明](docs/taskbar-lyrics.md)

## 托盘与终端

单击波形图标可启动、隐藏或恢复 MusicFox 专用终端。右键打开菜单，可进入配置、重载歌词或退出。托管窗口通过 `[wt].title` 识别，请避免其他终端使用相同标题。

## 常见问题

- **开启任务栏歌词后看不到文字**。请确认主屏任务栏有足够空位。空间不足时程序会暂停任务栏显示并定期重试，桌面歌词开关保持原值。Windows 10 可使用桌面歌词。
- **播放清单为空或无响应**。先在 MusicFox 中播放一首歌，再确认旧播放器已退出、新播放器路径正确。配套播放器通过本机 UDP `16501` 发送歌词，通过 `16502` 接收控制和列表请求。
- **托盘无法启动播放器**。在终端中运行 `wt.exe` 检查执行别名，再核对「播放器与系统」中的路径。

## 命令行

```bash
# 启动歌词主程序（托盘驻留 + 悬浮窗）
lyric-for-musicfox.exe

# 打开设置面板
lyric-for-musicfox.exe --settings

# 性能测试模式（输出 UDP 与渲染延迟）
lyric-for-musicfox.exe --benchmark
```

## 配置文件说明

配置文件路径：`%APPDATA%\lyric-for-musicfox\config.toml`

```toml
[window]
width = 800               # 悬浮窗宽度 (DIP, 100~4000)
height = 80               # 悬浮窗高度 (DIP, 20~500)
pos_x = 560               # 物理坐标 X (留空则居中)
pos_y = 120               # 物理坐标 Y
stay_on_top = true        # 始终置顶
frame_less = true         # 无边框透明
desktop = true            # 启用桌面歌词
taskbar = false           # 启用主屏任务栏歌词
locked = false            # 锁定位置 (不可拖拽)

[window.flyout]
hover = true              # 悬停任务栏歌词时打开浮窗
pin = false               # 默认固定浮窗
list = true               # 允许展开播放清单
open_ms = 240
close_ms = 420

[lyric_style]
font_family = "Microsoft YaHei"  # 字体家族
font_size = 24.0                 # 桌面字号 (逻辑像素, 6~200)
taskbar_font_size = 14           # 任务栏字号 (逻辑像素, 8~32)
font_bold = false                # 加粗
font_italic = false              # 斜体
font_color = "#ffffff"           # 文本颜色 (#RRGGBB)
font_outline_color = "#000000"   # 描边颜色
font_outline_width = 1           # 描边宽度 (0~16)

[lyric_style.taskbar_font]
family = "Microsoft YaHei"
bold = false
italic = false
color = "#ffffff"
outline_color = "#000000"
outline_width = 1

[system]
receive_port = 16501      # UDP 接收端口
send_port = 16502         # 指令出站端口
log_enabled = false       # 磁盘日志开关

[wt]
musicfox_path = "C:\\Tools\\musicfox\\musicfox.exe"  # musicfox 可执行文件路径
app_dir = ""                                         # 终端启动目录
title = "MusicFoxTerminal"                           # 终端窗口标题
```

---

## 从源码构建

### 构建环境
- **系统**：Windows 10 (1809+) / Windows 11 (x86_64)
- **工具链**：当前稳定版 Rust、Visual Studio C++ 构建工具和 Windows SDK（`x86_64-pc-windows-msvc`）
- **可选播放器构建**：Linux / WSL、Git、Go 1.26、MinGW-w64（`x86_64-w64-mingw32-gcc`）。首次构建自动获取 go-musicfox `v5.4.0`，后续从本地标签构建，不改动上游工作区。

### 常用命令

```bash
# 运行单元测试
cargo test

# 编译 Windows Release 版本 (MSVC + Skia 软件渲染)
./build.sh windows

# （可选）编译打好 UDP 歌词补丁的 musicfox.exe
./build.sh musicfox
```

歌词程序：`target/x86_64-pc-windows-msvc/release/lyric-for-musicfox.exe`

补丁播放器：`target/musicfox/musicfox.exe`，手动构建后可将它复制到歌词程序旁。

## 开源协议

本项目基于 **[MIT License](LICENSE)** 授权开源。
