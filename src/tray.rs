use std::sync::mpsc::Sender;

use ksni::{
    Icon, ToolTip, Tray,
    menu::{CheckmarkItem, MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu},
};

use crate::{
    config::LeftClick,
    icon,
    mihomo::{Mode, Selector, State},
    systemd::ServiceScope,
};

const MODES: [(Mode, &str); 3] = [
    (Mode::Rule, "规则模式 (Rule)"),
    (Mode::Global, "全局代理 (Global)"),
    (Mode::Direct, "直接连接 (Direct)"),
];

pub enum Command {
    SetRunning(bool),
    RestartService,
    ReloadConfig,
    SetTun(bool),
    SetMode(Mode),
    SelectProxy(String, String),
    OpenDashboard,
    SetServiceAutostart(bool),
    SetTrayAutostart(bool),
    Refresh,
    Quit,
}

#[derive(Default)]
pub struct Snapshot {
    pub loaded: bool,
    pub api: Option<State>,
    pub selectors: Vec<Selector>,
    pub running: Option<bool>,
    pub service_autostart: Option<bool>,
    pub tray_autostart: bool,
    pub read_error: Option<String>,
}

pub struct MihomoTray {
    pub sender: Sender<Command>,
    pub scope: ServiceScope,
    pub service_name: String,
    pub left_click: LeftClick,
    pub show_tray_autostart: bool,
    pub snapshot: Snapshot,
    pub operation_error: Option<String>,
}

impl MihomoTray {
    fn send(&self, command: Command) {
        let _ = self.sender.send(command);
    }

    fn summary(&self) -> String {
        let state = &self.snapshot;
        if !state.loaded {
            return "正在读取状态…".into();
        }
        let service = match state.running {
            Some(true) => "服务运行中 · ",
            Some(false) => "服务已停止 · ",
            None if self.scope != ServiceScope::None => "服务状态未知 · ",
            None => "",
        };
        match state.api {
            Some(api) => {
                let mode = MODES.iter().find(|(mode, _)| *mode == api.mode).unwrap().1;
                let tun = if api.tun.enable { "开启" } else { "关闭" };
                format!("{service}API 在线 · {mode} · TUN {tun}")
            }
            None => format!("{service}API 离线 · 模式未知 · TUN 未知"),
        }
    }
}

impl Tray for MihomoTray {
    fn id(&self) -> String {
        "mihomo-tray".into()
    }

    fn title(&self) -> String {
        "Mihomo Tray".into()
    }

    fn tool_tip(&self) -> ToolTip {
        let mut description = self.summary();
        for group in &self.snapshot.selectors {
            let node = group.node.as_deref().unwrap_or("未知");
            description.push_str(&format!(
                "\n{} → {}",
                tooltip_text(&group.name),
                tooltip_text(node)
            ));
        }
        ToolTip {
            title: "Mihomo Tray".into(),
            description,
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        if self.left_click == LeftClick::Dashboard {
            self.send(Command::OpenDashboard);
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let online = self
            .snapshot
            .api
            .filter(|_| self.snapshot.running != Some(false));
        vec![icon::icon(
            online.map(|state| state.mode),
            online.is_some_and(|state| state.tun.enable),
        )]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let state = &self.snapshot;
        let api_online = state.api.is_some();
        let tun = state.api.is_some_and(|api| api.tun.enable);
        let running = state.running.unwrap_or_default();
        let service_autostart = state.service_autostart.unwrap_or_default();
        let tray_autostart = state.tray_autostart;
        let managed = self.scope != ServiceScope::None;

        let mut menu = vec![status_item(self.summary())];
        if let Some(error) = self.operation_error.as_ref().or(state.read_error.as_ref()) {
            let mut chars = error.lines().next().unwrap_or_default().chars();
            let mut short: String = chars.by_ref().take(128).collect();
            if chars.next().is_some() {
                short.push('…');
            }
            menu.push(status_item(format!("错误 · {}", short.replace('_', "__"))));
        }
        menu.push(MenuItem::Separator);
        if managed {
            menu.push(
                CheckmarkItem {
                    label: format!("运行服务 ({})", self.service_name.replace('_', "__")),
                    checked: running,
                    activate: Box::new(move |tray: &mut Self| {
                        tray.send(Command::SetRunning(!running))
                    }),
                    ..Default::default()
                }
                .into(),
            );
            menu.push(action_item("重启服务", || Command::RestartService));
        }
        menu.extend([
            StandardItem {
                label: "重载配置".into(),
                enabled: api_online,
                activate: Box::new(|tray: &mut Self| tray.send(Command::ReloadConfig)),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "TUN 模式".into(),
                checked: tun,
                enabled: api_online,
                activate: Box::new(move |tray: &mut Self| tray.send(Command::SetTun(!tun))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            RadioGroup {
                selected: MODES
                    .iter()
                    .position(|(mode, _)| state.api.is_some_and(|api| api.mode == *mode))
                    .unwrap_or(MODES.len()),
                select: Box::new(|tray: &mut Self, index| {
                    if let Some((mode, _)) = MODES.get(index) {
                        tray.send(Command::SetMode(*mode));
                    }
                }),
                options: MODES
                    .iter()
                    .map(|(_, label)| RadioItem {
                        label: (*label).into(),
                        enabled: api_online,
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
            MenuItem::Separator,
        ]);
        if !state.selectors.is_empty() {
            menu.push(status_item("切换节点".into()));
            menu.extend(state.selectors.iter().map(selector_menu));
            menu.push(MenuItem::Separator);
        }
        menu.extend([
            action_item("↗ 打开控制台", || Command::OpenDashboard),
            MenuItem::Separator,
        ]);
        if managed {
            menu.push(
                CheckmarkItem {
                    label: "服务开机自启".into(),
                    checked: service_autostart,
                    activate: Box::new(move |tray: &mut Self| {
                        tray.send(Command::SetServiceAutostart(!service_autostart));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if self.show_tray_autostart {
            menu.push(
                CheckmarkItem {
                    label: "托盘登录自启".into(),
                    checked: tray_autostart,
                    activate: Box::new(move |tray: &mut Self| {
                        tray.send(Command::SetTrayAutostart(!tray_autostart));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        menu.extend([
            action_item("↻ 刷新状态", || Command::Refresh),
            MenuItem::Separator,
            action_item("退出", || Command::Quit),
        ]);
        menu
    }
}

fn tooltip_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn selector_menu(group: &Selector) -> MenuItem<MihomoTray> {
    let name = group.name.clone();
    let choices = group.choices.clone();
    let radio = RadioGroup {
        selected: choices
            .iter()
            .position(|c| c == &group.selected)
            .unwrap_or(choices.len()),
        options: choices
            .iter()
            .map(|choice| RadioItem {
                label: choice.replace('_', "__"),
                ..Default::default()
            })
            .collect(),
        select: Box::new(move |tray: &mut MihomoTray, index| {
            if let Some(choice) = choices.get(index) {
                tray.send(Command::SelectProxy(name.clone(), choice.clone()));
            }
        }),
    };
    SubMenu {
        label: format!("{} → {}", group.name, group.selected).replace('_', "__"),
        submenu: vec![radio.into()],
        ..Default::default()
    }
    .into()
}

fn status_item(label: String) -> MenuItem<MihomoTray> {
    StandardItem {
        label,
        enabled: false,
        ..Default::default()
    }
    .into()
}

fn action_item(label: &str, command: fn() -> Command) -> MenuItem<MihomoTray> {
    StandardItem {
        label: label.into(),
        activate: Box::new(move |tray: &mut MihomoTray| tray.send(command())),
        ..Default::default()
    }
    .into()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn has_tray_autostart_item(show_tray_autostart: bool) -> bool {
        let (sender, _receiver) = mpsc::channel();
        let tray = MihomoTray {
            sender,
            scope: ServiceScope::System,
            service_name: "mihomo.service".into(),
            left_click: LeftClick::Dashboard,
            show_tray_autostart,
            snapshot: Snapshot::default(),
            operation_error: None,
        };
        tray.menu().into_iter().any(|item| {
            matches!(
                item,
                MenuItem::Checkmark(CheckmarkItem { ref label, .. }) if label == "托盘登录自启"
            )
        })
    }

    #[test]
    fn hides_tray_autostart_when_managed_externally() {
        assert!(has_tray_autostart_item(true));
        assert!(!has_tray_autostart_item(false));
    }

    #[test]
    fn menu_selects_original_names_and_tooltip_shows_resolved_node() {
        let (sender, receiver) = mpsc::channel();
        let mut tray = MihomoTray {
            sender,
            scope: ServiceScope::None,
            service_name: String::new(),
            left_click: LeftClick::Dashboard,
            show_tray_autostart: false,
            snapshot: Snapshot {
                loaded: true,
                api: Some(State {
                    mode: Mode::Rule,
                    tun: Default::default(),
                }),
                selectors: vec![Selector {
                    name: "A_B".into(),
                    selected: "auto".into(),
                    choices: vec!["HK_1".into(), "auto".into()],
                    node: Some("JP<&>".into()),
                }],
                ..Default::default()
            },
            operation_error: None,
        };
        assert!(
            tray.tool_tip()
                .description
                .contains("A_B → JP&lt;&amp;&gt;")
        );
        let group = tray
            .menu()
            .into_iter()
            .find_map(|item| match item {
                MenuItem::SubMenu(group) => Some(group),
                _ => None,
            })
            .unwrap();
        assert_eq!(group.label, "A__B → auto");
        let MenuItem::RadioGroup(radio) = &group.submenu[0] else {
            panic!()
        };
        assert_eq!(radio.selected, 1);
        assert_eq!(radio.options[0].label, "HK__1");
        (radio.select)(&mut tray, 0);
        assert!(
            matches!(receiver.try_recv(), Ok(Command::SelectProxy(g,n)) if g == "A_B" && n == "HK_1")
        );
    }

    #[test]
    fn includes_restart_and_reload_actions() {
        let (sender, _receiver) = mpsc::channel();
        let tray = MihomoTray {
            sender,
            scope: ServiceScope::System,
            service_name: "mihomo.service".into(),
            left_click: LeftClick::Dashboard,
            show_tray_autostart: false,
            snapshot: Snapshot::default(),
            operation_error: None,
        };
        let labels: Vec<String> = tray
            .menu()
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Standard(StandardItem { label, .. }) => Some(label),
                _ => None,
            })
            .collect();
        assert!(labels.iter().any(|label| label == "重启服务"));
        assert!(labels.iter().any(|label| label == "重载配置"));
    }
}
