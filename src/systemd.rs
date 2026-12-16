use std::process::{Command, Output};

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ServiceScope {
    System,
    User,
    None,
}

pub struct Service {
    pub scope: ServiceScope,
    pub name: String,
}

impl Service {
    pub fn active(&self) -> Result<Option<bool>, String> {
        let Some(output) = self.run("is-active")? else {
            return Ok(None);
        };
        match (output.status.code(), state(&output).as_ref()) {
            (Some(0), "active" | "reloading" | "refreshing") => Ok(Some(true)),
            (Some(3), "inactive" | "failed" | "activating" | "deactivating" | "maintenance") => {
                Ok(Some(false))
            }
            _ => Err(self.failure("is-active", &output)),
        }
    }

    pub fn enabled(&self) -> Result<Option<bool>, String> {
        let Some(output) = self.run("is-enabled")? else {
            return Ok(None);
        };
        match (output.status.code(), state(&output).as_ref()) {
            (Some(0), "enabled" | "enabled-runtime") => Ok(Some(true)),
            (
                Some(0 | 1),
                "disabled" | "static" | "indirect" | "masked" | "masked-runtime" | "linked"
                | "linked-runtime" | "alias" | "generated" | "transient",
            ) => Ok(Some(false)),
            _ => Err(self.failure("is-enabled", &output)),
        }
    }

    pub fn set_running(&self, running: bool) -> Result<(), String> {
        self.change(if running { "start" } else { "stop" })
    }

    pub fn restart(&self) -> Result<(), String> {
        self.change("restart")
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        self.change(if enabled { "enable" } else { "disable" })
    }

    fn change(&self, action: &str) -> Result<(), String> {
        if let Some(output) = self.run(action)?
            && !output.status.success()
        {
            return Err(self.failure(action, &output));
        }
        Ok(())
    }

    fn run(&self, action: &str) -> Result<Option<Output>, String> {
        let mut cmd = Command::new("systemctl");
        match self.scope {
            ServiceScope::System => {}
            ServiceScope::User => {
                cmd.arg("--user");
            }
            ServiceScope::None => return Ok(None),
        }

        cmd.args([action, "--", &self.name])
            .output()
            .map(Some)
            .map_err(|err| format!("无法运行 systemctl {action}：{err}"))
    }

    fn failure(&self, action: &str, output: &Output) -> String {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let state = state(output);
        let detail = stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .or_else(|| (!state.is_empty()).then_some(state.as_ref()));
        let status = output.status;
        match detail {
            Some(detail) => format!("systemctl {action} {}：{}", self.name, detail.trim()),
            None => format!("systemctl {action} {}：{status}", self.name),
        }
    }
}

fn state(output: &Output) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(output.stdout.trim_ascii())
}
