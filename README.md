# Mihomo Tray

Mihomo Tray 是 Linux 上的 Mihomo 系统托盘。它通过 StatusNotifierItem 和 DBusMenu 接入支持 SNI 的面板，例如 niri 下的 Waybar。托盘用蓝色、橙色和青绿色分别显示规则、全局和直连模式，右下角的亮绿点表示 TUN 已开启。服务停止或控制器离线时显示灰色图标。

- 在「切换节点」下展开策略组，直接选择节点。勾选项是该组当前的选择，悬停托盘图标可查看嵌套策略组最终选中的节点。
- 规则模式列出可见的手动选择组（不含 GLOBAL），全局模式只显示 GLOBAL，直连模式隐藏节点选择。切换后立即刷新，从其他面板修改的选择会在下次轮询时同步。
- 在菜单中切换代理模式、开关 TUN 与热重载配置（通过 Mihomo REST API）。
- 启停或重启 systemd 服务，管理服务开机自启和托盘登录自启。
- 从菜单或托盘左键打开控制台。托盘支持手动刷新和定时轮询。

## 构建与安装

需要支持 Rust 2024 和 `std::fs::File::try_lock` 的 Rust 工具链。运行时需要 Linux 用户会话 D-Bus 和提供 StatusNotifierWatcher 的托盘面板。打开控制台需要 `xdg-open`。

依赖已缓存时，在项目根目录运行：

```sh
cargo build --offline --locked --release
install -Dm755 target/release/mihomo-tray ~/.local/bin/mihomo-tray
~/.local/bin/mihomo-tray
```

首次获取依赖可运行 `cargo fetch --locked`。用 `--help` 查看用法，用 `--version` 查看版本。

## 配置

首次启动会以 `0600` 权限创建 `$XDG_CONFIG_HOME/mihomo-tray/config.toml`。未设置 `XDG_CONFIG_HOME` 时使用 `~/.config/mihomo-tray/config.toml`。可通过 `mihomo-tray --config /path/to/config.toml` 指定其他文件。

| 配置项 | 默认值 | 用途 |
| --- | --- | --- |
| `controller` | `http://127.0.0.1:9090` | Mihomo REST API 基础地址，自动移除尾部斜杠 |
| `secret` | `""` | API Bearer 密钥。非空的 `MIHOMO_SECRET` 环境变量优先 |
| `dashboard_url` | `http://127.0.0.1:9090/ui` | 交给 `xdg-open` 的控制台地址 |
| `service_scope` | `"system"` | `system` 控制系统服务，`user` 控制用户服务，`none` 隐藏服务菜单 |
| `service_name` | `"mihomo.service"` | 交给 `systemctl` 的单元名 |
| `poll_interval_secs` | `15` | 状态轮询间隔，单位为秒，最小值为 1 |
| `left_click` | `"dashboard"` | `dashboard` 打开控制台，`none` 忽略激活事件 |

在 Mihomo 的 YAML 中配置对应的 `external-controller` 和 `secret`。如需使用控制台，还需在 Mihomo 中配置 Web UI，或填入已有控制台的地址。

## 使用 polkit 免密启动和停止系统服务

下例允许本地活动会话中属于 `mihomo-tray` 组的用户启动或停止 `mihomo.service`。以管理员身份创建该组、添加指定用户后，重新登录使组成员资格生效。

```sh
sudo groupadd -f mihomo-tray
sudo usermod -aG mihomo-tray "$(id -un)"
```

以管理员身份将以下内容保存为 `/etc/polkit-1/rules.d/50-mihomo-tray.rules`。

```javascript
polkit.addRule(function (action, subject) {
    if (action.id !== "org.freedesktop.systemd1.manage-units" ||
        !subject.local || !subject.active || !subject.isInGroup("mihomo-tray") ||
        action.lookup("unit") !== "mihomo.service") {
        return;
    }

    var verb = action.lookup("verb");
    if (verb === "start" || verb === "stop" || verb === "restart") {
        return polkit.Result.YES;
    }
});
```

“服务开机自启”使用 systemd 的 `manage-unit-files` 授权，按系统策略认证。该动作无法用上例的单元名条件限制为 `mihomo.service`。

## 登录自启与 systemd 用户服务

在托盘中勾选“托盘登录自启”，即可在 XDG 自启目录生成 `autostart/mihomo-tray.desktop`。启动命令记录当前可执行文件的绝对路径，并保留显式指定的 `--config`。桌面会话需要支持 XDG Autostart。

也可用 systemd 用户服务托管托盘。保存以下内容到 `~/.config/systemd/user/mihomo-tray.service`。由 systemd 托管运行（存在 `INVOCATION_ID`）时，托盘会自动隐藏菜单中的“托盘登录自启”项以避免双入口。确认桌面会话会激活 `graphical-session.target`，并启动了支持 SNI 的面板。

```ini
[Unit]
Description=Mihomo Tray
PartOf=graphical-session.target
After=graphical-session-pre.target

[Service]
ExecStart=%h/.local/bin/mihomo-tray
Restart=on-failure
RestartSec=3s

[Install]
WantedBy=graphical-session.target
```

```sh
systemctl --user daemon-reload
systemctl --user enable --now mihomo-tray.service
```

## 已知局限

- 左键行为取决于面板是否转发 StatusNotifierItem 的 `Activate` 事件，可始终从托盘菜单打开控制台。
- 模式和 TUN 切换仅作用于当前 Mihomo 进程。服务重启后由 Mihomo 的配置决定初始状态。
- 自启条目引用安装时的可执行文件路径。移动程序后需重新开启相应自启方式。

## 许可证

[MIT](LICENSE)
