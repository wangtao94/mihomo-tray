use std::{
    env,
    error::Error,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::systemd::ServiceScope;

const TEMPLATE: &str = r#"# Mihomo REST API 地址与访问密钥
controller = "http://127.0.0.1:9090"
secret = ""
dashboard_url = "http://127.0.0.1:9090/ui"

# 服务范围可设为 system、user 或 none
service_scope = "system"
service_name = "mihomo.service"

# 状态轮询间隔（秒），至少为 1
poll_interval_secs = 15

# 左键行为可设为 dashboard 或 none
left_click = "dashboard"
"#;

#[derive(Deserialize)]
#[serde(default)]
pub struct Config {
    pub controller: String,
    pub secret: String,
    pub dashboard_url: String,
    pub service_scope: ServiceScope,
    pub service_name: String,
    pub poll_interval_secs: u64,
    pub left_click: LeftClick,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LeftClick {
    Dashboard,
    None,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            controller: "http://127.0.0.1:9090".into(),
            secret: String::new(),
            dashboard_url: "http://127.0.0.1:9090/ui".into(),
            service_scope: ServiceScope::System,
            service_name: "mihomo.service".into(),
            poll_interval_secs: 15,
            left_click: LeftClick::Dashboard,
        }
    }
}

pub fn home() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        && path.is_absolute()
    {
        return Ok(path);
    }

    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join(".config"))
        .ok_or_else(|| "无法定位配置目录，请设置 XDG_CONFIG_HOME 或 HOME".into())
}

impl Config {
    pub fn load(path: &Path, secret_override: Option<String>) -> Result<Self, Box<dyn Error>> {
        let source = read_or_create(path)
            .map_err(|err| format!("无法读取或创建配置 {}：{err}", path.display()))?;
        let mut config: Self = toml::from_str(&source)
            .map_err(|err| format!("配置 {} 解析失败：{}", path.display(), err.message()))?;
        if config.poll_interval_secs == 0 {
            return Err(
                format!("配置 {} 的 poll_interval_secs 必须至少为 1", path.display()).into(),
            );
        }
        config
            .controller
            .truncate(config.controller.trim_end_matches('/').len());
        for (key, value) in [
            ("controller", &config.controller),
            ("dashboard_url", &config.dashboard_url),
        ] {
            let valid = value.parse::<ureq::http::Uri>().is_ok_and(|url| {
                matches!(url.scheme_str(), Some("http" | "https")) && url.host().is_some()
            });
            if !valid {
                return Err(format!("配置 {} 的 {key} 必须为 HTTP(S) 地址", path.display()).into());
            }
        }
        if let Some(secret) = secret_override.filter(|secret| !secret.is_empty()) {
            config.secret = secret;
        }
        Ok(config)
    }
}

fn read_or_create(path: &Path) -> std::io::Result<String> {
    match fs::read_to_string(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        result => return result,
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(mut file) => {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(TEMPLATE.as_bytes())?;
            Ok(TEMPLATE.into())
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => fs::read_to_string(path),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn creates_commented_defaults_with_private_permissions() {
        let dir = TempDir::new();
        let path = dir.0.join("nested/config.toml");
        let config = Config::load(&path, None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), TEMPLATE);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let defaults = Config::default();
        assert_eq!(config.controller, defaults.controller);
        assert_eq!(config.secret, defaults.secret);
        assert_eq!(config.dashboard_url, defaults.dashboard_url);
        assert_eq!(config.service_scope, defaults.service_scope);
        assert_eq!(config.service_name, defaults.service_name);
        assert_eq!(config.poll_interval_secs, defaults.poll_interval_secs);
        assert!(config.left_click == defaults.left_click);
    }

    #[test]
    fn parses_toml_and_applies_mihomo_secret_override() {
        let dir = TempDir::new();
        let path = dir.0.join("config.toml");
        let source = r#"
controller = "http://localhost:1234///"
secret = "from-file"
service_scope = "user"
service_name = "proxy.service"
poll_interval_secs = 1
left_click = "none"
"#;
        fs::write(&path, source).unwrap();
        assert_eq!(
            Config::load(&path, Some(String::new())).unwrap().secret,
            "from-file"
        );
        let config = Config::load(&path, Some("from-environment".into())).unwrap();
        assert_eq!(config.secret, "from-environment");
        assert_eq!(config.controller, "http://localhost:1234");
        assert_eq!(config.dashboard_url, Config::default().dashboard_url);
        assert_eq!(config.service_scope, ServiceScope::User);
        assert_eq!(config.service_name, "proxy.service");
        assert_eq!(config.poll_interval_secs, 1);
        assert!(config.left_click == LeftClick::None);
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }

    #[test]
    fn rejects_invalid_values() {
        let dir = TempDir::new();
        let path = dir.0.join("config.toml");
        for (source, key) in [
            ("poll_interval_secs = 0", "poll_interval_secs"),
            ("poll_interval_secs = -1", "-1"),
            (r#"controller = "localhost:9090""#, "controller"),
            (r#"dashboard_url = "--help""#, "dashboard_url"),
            (r#"service_scope = "invalid""#, "invalid"),
            (r#"left_click = "invalid""#, "invalid"),
        ] {
            fs::write(&path, source).unwrap();
            let err = Config::load(&path, None).err().unwrap().to_string();
            assert!(err.contains(key), "{err}");
        }
    }
}
