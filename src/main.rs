mod autostart;
mod config;
mod icon;
mod lock;
mod mihomo;
mod systemd;
mod tray;
mod worker;

#[cfg(test)]
mod test_support;

use std::{
    env, error::Error, ffi::OsString, path::PathBuf, process::ExitCode, sync::mpsc, thread,
    time::Duration,
};

use ksni::blocking::TrayMethods;

use crate::{config::Config, mihomo::Client, systemd::Service, tray::MihomoTray, worker::Worker};

const HELP: &str = "Mihomo Tray · Linux 系统托盘

用法：mihomo-tray [--config <path>]

  --config <path>  指定 TOML 配置文件
  -h, --help       显示帮助
  -V, --version    显示版本
";

enum Cli {
    Run(Option<PathBuf>),
    Help,
    Version,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, String> {
    let mut config = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Cli::Help),
            Some("-V" | "--version") => return Ok(Cli::Version),
            Some("--config") if config.is_none() => {
                let path = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"-"))
                    .ok_or("--config 需要配置文件路径")?;
                config = Some(PathBuf::from(path));
            }
            Some("--config") => return Err("--config 只能指定一次".into()),
            _ => {
                return Err(format!(
                    "未知参数 {}，请使用 --help 查看用法",
                    arg.to_string_lossy()
                ));
            }
        }
    }
    Ok(Cli::Run(config))
}

fn run() -> Result<(), Box<dyn Error>> {
    let explicit_config = match parse_args(env::args_os().skip(1))? {
        Cli::Help => {
            print!("{HELP}");
            return Ok(());
        }
        Cli::Version => {
            println!("mihomo-tray {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Cli::Run(config) => config.map(std::path::absolute).transpose()?,
    };

    let lock_path = lock::path()?;
    let Some(_lock) = lock::acquire(&lock_path)
        .map_err(|err| format!("无法获取单实例锁 {}：{err}", lock_path.display()))?
    else {
        eprintln!("mihomo-tray 已在运行");
        return Ok(());
    };

    let config_home = config::home()?;
    let default_path = config_home.join("mihomo-tray/config.toml");
    let path = explicit_config.as_ref().unwrap_or(&default_path);
    let secret = match env::var("MIHOMO_SECRET") {
        Ok(secret) => Some(secret),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) => return Err("MIHOMO_SECRET 必须使用 UTF-8".into()),
    };
    let config = Config::load(path, secret)?;
    let managed_by_systemd = env::var_os("INVOCATION_ID").is_some_and(|id| !id.is_empty());
    let worker = Worker {
        client: Client::new(&config.controller, &config.secret),
        service: Service {
            scope: config.service_scope,
            name: config.service_name.clone(),
        },
        dashboard_url: config.dashboard_url,
        autostart_path: (!managed_by_systemd)
            .then(|| config_home.join("autostart/mihomo-tray.desktop")),
        executable: env::current_exe()?,
        explicit_config,
        interval: Duration::from_secs(config.poll_interval_secs),
    };

    let (sender, receiver) = mpsc::channel();
    let handle = MihomoTray {
        sender,
        scope: config.service_scope,
        service_name: config.service_name,
        left_click: config.left_click,
        show_tray_autostart: !managed_by_systemd,
        snapshot: Default::default(),
        operation_error: None,
    }
    .spawn()
    .map_err(|err| format!("无法启动 StatusNotifierItem 托盘：{err}"))?;

    thread::spawn(move || worker.run(receiver, handle))
        .join()
        .map_err(|_| "后台线程异常退出")?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("mihomo-tray: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_without_touching_configuration() {
        let parse = |args: &[&str]| parse_args(args.iter().map(OsString::from));
        assert!(matches!(parse(&["--help"]), Ok(Cli::Help)));
        assert!(matches!(parse(&["-h"]), Ok(Cli::Help)));
        assert!(matches!(parse(&["-V"]), Ok(Cli::Version)));
        assert!(matches!(parse(&["--version"]), Ok(Cli::Version)));
        assert!(matches!(parse(&[]), Ok(Cli::Run(None))));
        assert!(
            matches!(parse(&["--config", "local file.toml"]), Ok(Cli::Run(Some(path))) if path == std::path::Path::new("local file.toml"))
        );
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["--config", "--help"]).is_err());
        assert!(parse(&["--config", "one", "--config", "two"]).is_err());
        assert!(parse(&["--unknown"]).is_err());
    }
}
