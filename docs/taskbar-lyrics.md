# Windows 任务栏歌词

## 设置与显示

「桌面歌词」和「任务栏歌词」各自维护启用开关和一套独立的样式，切换页签只改变编辑对象。保存后写入 window.desktop 与 window.taskbar。旧配置没有 desktop 时，按原来的显示方式初始化。首次编辑时将原来共用的字形和颜色复制到独立的任务栏字体配置。

![任务栏模式设置](settings-taskbar.png)

- [布局](../src/window/taskbar/mod.rs) 按任务栏 DPI 给按钮留出 8 DIP 边距，优先寻找靠近托盘的 160–420 DIP 空位。
- [Windows 实现](../src/window/taskbar/native.rs) 每秒读取一次主任务栏 UI Automation 元素，要求识别开始按钮、按钮容器和通知区。获取失败、空间不足或超过 3 秒没有更新时，移除任务栏子窗口并继续探测。同时枚举任务栏下其他进程的可见子窗口，为 Argus 等监控组件预留空间。不会移动 Explorer 按钮。
- 独立线程维护透明分层子窗口。首版使用已有的 GDI 生成字形遮罩，通过 `UpdateLayeredWindow` 绘制，对长句添加省略号。字号默认 14 DIP，最大渲染字号限制为任务栏高度的 75%，描边使用选定的颜色和宽度，暂停时降低不透明度。桌面模式继续使用 Slint。
- [主循环](../src/window/mod.rs) 复用现有歌词与配置，仅按桌面开关和锁定状态决定桌面显示与鼠标穿透。
- 自动化测试覆盖布局、配置兼容和窗口绘制（仅 Windows）。实际 Explorer、第三方任务栏、混合 DPI 和自动隐藏的行为需在 Windows 桌面验收。

## 自定义任务栏字体

在「任务栏歌词」中调整字体与描边，恢复本页默认会保留激活状态。

![任务栏字体设置](settings-taskbar-font.png)

对应的配置示例（在已有的 `[lyric_style]` 下添加字号，独立字体表可省略）：

```toml
[lyric_style]
taskbar_font_size = 18

[lyric_style.taskbar_font]
family = "Microsoft YaHei"
bold = true
color = "#ffffff"
italic = false
outline_color = "#000000"
outline_width = 1 # 设为 0 关闭描边
```

## 播放浮窗

![播放浮窗](playback-panel.png)

悬停 240 毫秒后展开，移出 420 毫秒后收起，可在「播放浮窗」中调整。浮窗按实际窗口边界判定悬停。鼠标在歌词与面板之间移动、拖动进度条或停留在面板内时保持打开。列表向远离任务栏的方向展开，播放按钮保持原位。右下角三条横线带三角形的按钮用于打开或收起列表。「播放清单」打开时定位当前歌曲，上下滚动自动加载相邻曲目。「我的歌单」也支持滚动加载。播放器通过本机 UDP 16502 单独处理当前队列请求，联网歌单加载时仍可返回播放清单。若列表无响应，请退出旧播放器，在「播放器与系统」核对同包 musicfox.exe 的路径并重新启动。打开歌单只读取数据，选择歌曲后才切换队列。当前队列按位置、歌曲 ID 和队列版本核对，防止重复曲目选错。账号登录和歌单读取留在播放器内。

## 设置窗口缩放

保留 PerMonitorV2，由 winit 处理 WM_DPICHANGED。按逻辑客户区尺寸适配不同 DPI，只在工作区或 DPI 变化后检查，跳过拖动中、最大化和最小化状态。测试覆盖模拟往返二十次、负坐标和用户手动调整尺寸。


## Argus 的做法

通过 GitHub 代理查阅 [Argus 44461eb](https://github.com/Ray-lea/Argus/tree/44461ebd2980238940e4406cdfa9691e69db6ed2)。以下链接指向该次快照。

| 参考实现 | 对歌词的影响 |
| --- | --- |
| [taskbar.rs](https://github.com/Ray-lea/Argus/blob/44461ebd2980238940e4406cdfa9691e69db6ed2/src-gpui/src/shell/taskbar.rs) 在主屏 `Shell_TrayWnd` 或副屏 `Shell_SecondaryTrayWnd` 下创建分层子窗口，独立线程处理消息 | 可以跟随任务栏的层级和自动隐藏。跨进程父子窗口可能关联输入队列，必须处理输入线程分离、DPI 上下文和 Explorer 重启。 |
| [parts.rs](https://github.com/Ray-lea/Argus/blob/44461ebd2980238940e4406cdfa9691e69db6ed2/src-gpui/src/shell/taskbar/parts.rs) 在工作线程用 UI Automation 获取按钮、小组件和通知区域边界，约每秒刷新 | Win11 的按钮可能绘制在同一 XAML 容器中。仅找到托盘边界无法推断可用宽度，固定靠右会盖住应用图标。 |
| [classic.rs](https://github.com/Ray-lea/Argus/blob/44461ebd2980238940e4406cdfa9691e69db6ed2/src-gpui/src/shell/taskbar/classic.rs) 调整经典任务栏按钮带的位置和尺寸，退出时归还空间 | Win10、StartAllBack 等需独立适配。若进程异常退出，按钮区可能无法及时恢复。经典或竖向任务栏暂不支持嵌入。 |

Argus 使用 AGPL-3.0-or-later。本项目使用 MIT，建议依据 Win32 和 UI Automation 接口独立实现。

## Windows 验收重点

- Win11 按钮居中和靠左，切换搜索框、小组件、图标标签，打开应用直到空间不足，确认按钮仍可点击，桌面开关保持不变。
- 100%、150%、200% 缩放，切换主屏、重启 Explorer、开关自动隐藏及全屏播放，检查无残影、无焦点抢占、桌面原位置不变。
- WT 冷启动与重启接管时，托盘单击只控制专用终端。重复点击不多开，最小化后可恢复，退出不关闭其他终端。分别测试路径带空格、播放器修改标题、禁用 wt.exe 别名。
