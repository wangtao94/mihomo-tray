use std::{
    path::PathBuf,
    process::{Child, Command as Process},
    sync::mpsc::{Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use ksni::blocking::Handle;

use crate::{
    autostart,
    mihomo::{Client, Error, State},
    systemd::Service,
    tray::{Command, MihomoTray, Snapshot},
};

pub struct Worker {
    pub client: Client,
    pub service: Service,
    pub dashboard_url: String,
    pub autostart_path: Option<PathBuf>,
    pub executable: PathBuf,
    pub explicit_config: Option<PathBuf>,
    pub interval: Duration,
}

impl Worker {
    pub fn run(self, commands: Receiver<Command>, handle: Handle<MihomoTray>) {
        let mut command = Command::Refresh;
        let mut openers = Vec::new();

        loop {
            let mut start_retry = false;
            let result = match command {
                Command::SetRunning(running) => self.service.set_running(running).map(|()| {
                    start_retry = running;
                }),
                Command::RestartService => self.service.restart().map(|()| {
                    start_retry = true;
                }),
                Command::ReloadConfig => self.client.reload().map_err(|err| err.to_string()),
                Command::SetTun(enabled) => {
                    self.client.set_tun(enabled).map_err(|err| err.to_string())
                }
                Command::SetMode(mode) => self.client.set_mode(mode).map_err(|err| err.to_string()),
                Command::SelectProxy(ref group, ref name) => self
                    .client
                    .select_proxy(group, name)
                    .map_err(|err| err.to_string()),
                Command::OpenDashboard => Process::new("xdg-open")
                    .arg(&self.dashboard_url)
                    .spawn()
                    .map(|child| openers.push(child))
                    .map_err(|err| format!("无法打开控制台：{err}")),
                Command::SetServiceAutostart(enabled) => self.service.set_enabled(enabled),
                Command::SetTrayAutostart(enabled) => match &self.autostart_path {
                    Some(path) => autostart::set(
                        path,
                        enabled,
                        &self.executable,
                        self.explicit_config.as_deref(),
                    )
                    .map_err(|err| format!("无法更新托盘登录自启：{err}")),
                    None => Ok(()),
                },
                Command::Refresh => Ok(()),
                Command::Quit => break,
            };
            let mut operation_error = result.err();
            reap_openers(&mut openers, &mut operation_error);

            if matches!(command, Command::OpenDashboard) {
                if handle
                    .update(|tray| tray.operation_error.clone_from(&operation_error))
                    .is_none()
                {
                    break;
                }
            } else if !self.refresh(&handle, start_retry, &operation_error) {
                break;
            }

            // Routine polling leaves the last command's error visible.
            command = loop {
                match commands.recv_timeout(self.interval) {
                    Ok(command) => break command,
                    Err(RecvTimeoutError::Timeout) => {
                        reap_openers(&mut openers, &mut operation_error);
                        if !self.refresh(&handle, false, &operation_error) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            };
        }
        handle.shutdown().wait();
    }

    fn refresh(
        &self,
        handle: &Handle<MihomoTray>,
        start_retry: bool,
        operation_error: &Option<String>,
    ) -> bool {
        let mut read_error = None;
        let running = self.service.active().unwrap_or_else(|err| {
            read_error = Some(err);
            None
        });
        let service_autostart = self.service.enabled().unwrap_or_else(|err| {
            read_error.get_or_insert(err);
            None
        });
        let tray_autostart = match &self.autostart_path {
            Some(path) => autostart::enabled(path).unwrap_or_else(|err| {
                read_error.get_or_insert_with(|| format!("无法读取托盘登录自启：{err}"));
                false
            }),
            None => false,
        };
        let api = self
            .read_api(start_retry)
            .map_err(|err| {
                read_error.get_or_insert_with(|| err.to_string());
            })
            .ok();

        let selectors = match api {
            Some(state) => self.client.selectors(state.mode).unwrap_or_else(|err| {
                read_error.get_or_insert_with(|| format!("读取策略组失败：{err}"));
                Vec::new()
            }),
            None => Vec::new(),
        };

        handle
            .update(move |tray| {
                tray.snapshot = Snapshot {
                    loaded: true,
                    api,
                    selectors,
                    running,
                    service_autostart,
                    tray_autostart,
                    read_error,
                };
                tray.operation_error.clone_from(operation_error);
            })
            .is_some()
    }

    fn read_api(&self, start_retry: bool) -> Result<State, Error> {
        let mut result = self.client.get();
        if start_retry {
            for _ in 0..2 {
                if result.is_ok() || matches!(result, Err(Error::Unauthorized)) {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
                result = self.client.get();
            }
        }
        result
    }
}

fn reap_openers(openers: &mut Vec<Child>, error: &mut Option<String>) {
    openers.retain_mut(|child| match child.try_wait() {
        Ok(None) => true,
        Ok(Some(status)) if status.success() => false,
        Ok(Some(status)) => {
            error.get_or_insert_with(|| format!("打开控制台失败：xdg-open {status}"));
            false
        }
        Err(err) => {
            error.get_or_insert_with(|| format!("无法读取 xdg-open 状态：{err}"));
            false
        }
    });
}
