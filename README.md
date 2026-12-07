# BiliOverlay

BiliOverlay 是一个面向 Linux Wayland 桌面的简易 Bilibili 直播弹幕悬浮工具，主要为 [niri](https://github.com/YaLTeR/niri) 设计。

它由一个 GTK4 Layer Shell 悬浮程序和一个 Firefox 配套扩展组成。扩展读取已登录直播页面中出现的弹幕，BiliOverlay 将发送者和弹幕内容显示在桌面任意位置。观看直播、写代码、打游戏或使用其他窗口时，不需要反复切回直播页面，也能获得类似“弹幕姬”的消息查看体验。

> BiliOverlay 不是 Bilibili 官方客户端，也不会代替直播页面。Firefox 中的直播间页面仍需保持打开。

## 功能

- 在 niri/Wayland 桌面上方显示可移动的弹幕悬浮窗
- 使用 GTK4 Layer Shell，使浮层保持在普通窗口之上
- 显示弹幕发送者；无法取得用户名时使用 UID 标识
- 对多个浏览器连接收到的重复弹幕统一去重
- 过滤过长消息、关键词和指定用户
- 支持展开、收起、隐藏、暂停和恢复显示
- 支持弹幕区域鼠标穿透，不影响下层窗口操作
- 使用浅色半透明弹幕背景板，提高不同字体颜色下的可读性
- 提供 `bilioverlayctl`，可绑定到 niri 快捷键
- 提供 systemd 用户服务模板，可在登录后自动启动
- 保存本次运行经过处理的临时消息日志，方便排查提取问题

## 工作原理

```text
Bilibili 直播页面
        │
        │ Firefox 扩展读取页面中新增的弹幕
        ▼
ws://127.0.0.1:17321
        │
        │ 本机 JSON 消息
        ▼
BiliOverlay
        │
        ├─ 用户名/UID 提取
        ├─ 去重与过滤
        └─ GTK4 Layer Shell 悬浮显示
```

桥接服务只监听本机地址 `127.0.0.1`。扩展只读取直播页面已经显示的弹幕，不会读取或传输 Cookie。

## 环境要求

- Linux
- Wayland
- niri，或其他支持 Layer Shell 的合成器
- GTK4
- GTK4 Layer Shell
- Rust 工具链
- Firefox

Arch Linux 可以安装以下依赖：

```sh
sudo pacman -S --needed rust gtk4 gtk4-layer-shell
```

## 构建与安装

克隆项目后，在项目目录运行：

```sh
cargo install --path . --locked
```

Cargo 默认将程序安装到：

```text
~/.cargo/bin/bilioverlay
~/.cargo/bin/bilioverlayctl
```

如果 `~/.cargo/bin` 没有加入 `PATH`，可以使用完整路径启动：

```sh
/home/你的用户名/.cargo/bin/bilioverlay
```

或者把 Cargo 程序目录加入 shell 环境：

```sh
echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> ~/.zshrc
source ~/.zshrc
```

## 首次启动

运行：

```sh
bilioverlay
```

首次启动会创建配置文件：

```text
~/.config/bilioverlay/config.toml
```

配置直播间房间号：

```toml
[room]
room_id = 123456
auto_connect = true
```

`room_id` 是直播间地址末尾的数字。例如：

```text
https://live.bilibili.com/123456
                              └─ room_id
```

房间号主要用于悬浮窗状态提示。实际弹幕来自 Firefox 中已登录并打开的直播页面。

## 安装 Firefox 配套扩展

1. 在 Firefox 地址栏打开 `about:debugging#/runtime/this-firefox`。
2. 点击“临时载入附加组件…”。
3. 选择项目中的 `extension/manifest.json`。
4. 保持 BiliOverlay 正在运行。
5. 在 Firefox 中打开 Bilibili 直播间并刷新页面。
6. 页面出现新弹幕后，悬浮窗会显示发送者和弹幕内容。

扩展当前以 Firefox 临时扩展方式加载。关闭 Firefox 后临时扩展会被卸载，下次启动 Firefox 时需要重新载入。

修改扩展代码后，需要在临时扩展页面点击“重新载入”，并刷新直播间页面。

## 使用方法

启动主程序：

```sh
bilioverlay
```

可使用以下控制命令：

```sh
bilioverlayctl status   # 查看当前状态
bilioverlayctl show     # 展开弹幕面板
bilioverlayctl compact  # 收起为迷你按钮
bilioverlayctl hide     # 隐藏弹幕面板
bilioverlayctl toggle   # 在展开和收起之间切换
bilioverlayctl pause    # 暂停显示，仍继续接收弹幕
bilioverlayctl resume   # 恢复显示
```

展开状态下可以拖动顶部控制栏移动悬浮窗。隐藏或暂停显示不会断开 Firefox 扩展连接。

## niri 快捷键

可以在 niri 配置的 `binds` 中加入：

```kdl
Mod+Shift+O { spawn "bilioverlayctl" "toggle"; }
Mod+Ctrl+Shift+O { spawn "bilioverlayctl" "hide"; }
```

如果 `~/.cargo/bin` 不在 niri 的环境变量中，请使用完整路径：

```kdl
Mod+Shift+O { spawn "/home/你的用户名/.cargo/bin/bilioverlayctl" "toggle"; }
Mod+Ctrl+Shift+O { spawn "/home/你的用户名/.cargo/bin/bilioverlayctl" "hide"; }
```

## 配置

默认配置示例：

```toml
[room]
room_id = 0
auto_connect = true

[overlay]
mode = "expanded"
monitor = "focused"
width = 520
height = 160
x_offset = 24
y_offset = 24
opacity = 0.92
font_size = 14
track_count = 4
message_lifetime_seconds = 10
click_through = true

[filter]
enabled = true
show_danmaku = true
show_super_chat = true
show_gift = true
show_user_enter = false
show_system = false
max_message_length = 120
max_messages_per_second = 10
blocked_users = []
blocked_keywords = []

[control]
socket_path = "$XDG_RUNTIME_DIR/bilioverlay.sock"
```

常用选项：

| 配置项 | 说明 |
| --- | --- |
| `x_offset` / `y_offset` | 悬浮窗初始位置 |
| `width` / `height` | 悬浮窗尺寸 |
| `opacity` | 窗口透明度，范围会限制在 `0.1` 到 `1.0` |
| `font_size` | 弹幕字号 |
| `message_lifetime_seconds` | 单条弹幕保留时间 |
| `click_through` | 是否让弹幕主体区域鼠标穿透 |
| `max_message_length` | 允许显示的最大消息长度 |
| `max_messages_per_second` | 每秒最多显示的消息数量 |
| `blocked_users` | 屏蔽的用户 UID 列表 |
| `blocked_keywords` | 屏蔽关键词列表 |

修改配置后需要重启 BiliOverlay。

## 登录后自动启动

项目提供 systemd 用户服务模板：

```sh
mkdir -p ~/.config/systemd/user
cp contrib/bilioverlay.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now bilioverlay.service
```

查看服务状态：

```sh
systemctl --user status bilioverlay.service
```

查看实时日志：

```sh
journalctl --user -u bilioverlay.service -f
```

如果服务文件中的程序路径与实际安装位置不同，请先编辑 `~/.config/systemd/user/bilioverlay.service` 中的 `ExecStart`。

## 弹幕调试日志

BiliOverlay 会把本次运行中经过统一去重的浏览器消息保存为 JSON Lines：

```text
$XDG_RUNTIME_DIR/bilioverlay-messages.jsonl
```

查看已有消息：

```sh
cat "$XDG_RUNTIME_DIR/bilioverlay-messages.jsonl"
```

实时查看：

```sh
tail -f "$XDG_RUNTIME_DIR/bilioverlay-messages.jsonl"
```

每次启动 BiliOverlay 时都会先清空该文件，避免跨次运行积累历史记录。

## 隐私与安全

- WebSocket 桥接只监听 `127.0.0.1:17321`，不会对局域网或公网开放。
- Firefox 扩展只转发页面中已经显示的弹幕数据。
- BiliOverlay 不要求导入 Bilibili Cookie。
- 程序不会执行弹幕文字或将弹幕作为 Shell 命令运行。
- 临时消息日志可能包含用户名、UID 和弹幕内容，分享日志前请自行检查隐私信息。

## 已知限制

- 目前依赖 Firefox 直播页面的 DOM 结构；Bilibili 页面更新后，弹幕选择器可能需要同步调整。
- Firefox 临时扩展在浏览器关闭后会被卸载。
- 当前主要针对 niri 开发和测试，其他 Wayland 合成器的置顶行为可能不同。
- 直播页面必须保持打开，BiliOverlay 本身不会登录 Bilibili 或建立官方弹幕连接。

## 项目结构

```text
assets/                 GTK 样式
contrib/                systemd 用户服务模板
extension/              Firefox 弹幕桥接扩展
src/app.rs              应用启动和事件循环
src/control.rs          Unix Socket 控制服务
src/event.rs            弹幕事件模型
src/filter.rs           消息过滤
src/overlay.rs          GTK4 Layer Shell 悬浮窗
src/source/browser.rs   Firefox WebSocket 桥接、日志与去重
src/bin/bilioverlayctl.rs
                        命令行控制工具
```

## 开发与测试

格式化代码：

```sh
cargo fmt
```

运行测试：

```sh
cargo test
```

检查 Firefox 扩展脚本语法：

```sh
node --check extension/content.js
node --check extension/background.js
```

## 免责声明

本项目是非官方个人工具，与哔哩哔哩及 niri 项目无隶属关系。请遵守 Bilibili 服务条款，并仅在法律和平台规则允许的范围内使用。
