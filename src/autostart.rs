use std::{fs, io, path::Path};

pub fn enabled(path: &Path) -> io::Result<bool> {
    path.try_exists()
}

pub fn set(path: &Path, enable: bool, executable: &Path, config: Option<&Path>) -> io::Result<()> {
    if !enable {
        return match fs::remove_file(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }

    let mut exec = exec_argument(executable)?;
    if let Some(config) = config {
        exec.push_str(" --config ");
        exec.push_str(&exec_argument(config)?);
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Mihomo Tray\nExec={exec}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    );
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, entry)
}

fn exec_argument(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "登录自启路径必须使用 UTF-8"))?;

    // Escape the quoted Exec argument, then encode desktop-entry string escapes.
    let mut argument = String::from("\"");
    for ch in path.chars() {
        match ch {
            '\\' => argument.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                argument.push_str(r"\\");
                argument.push(ch);
            }
            '%' => argument.push_str("%%"),
            '\n' => argument.push_str(r"\n"),
            '\r' => argument.push_str(r"\r"),
            '\t' => argument.push_str(r"\t"),
            _ => argument.push(ch),
        }
    }
    argument.push('"');
    Ok(argument)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn writes_and_removes_desktop_entry() {
        let dir = TempDir::new();
        let path = dir.0.join("autostart/mihomo-tray.desktop");
        let executable = Path::new("/opt/Mihomo Tray/mihomo-tray");
        let config = Path::new("/home/user/Proxy Settings/config.toml");
        assert!(!enabled(&path).unwrap());

        set(&path, true, executable, Some(config)).unwrap();
        assert!(enabled(&path).unwrap());
        let entry = fs::read_to_string(&path).unwrap();
        assert_eq!(
            entry,
            concat!(
                "[Desktop Entry]\n",
                "Type=Application\n",
                "Name=Mihomo Tray\n",
                "Exec=\"/opt/Mihomo Tray/mihomo-tray\" --config \"/home/user/Proxy Settings/config.toml\"\n",
                "Terminal=false\n",
                "X-GNOME-Autostart-enabled=true\n",
            )
        );

        set(&path, false, executable, None).unwrap();
        assert!(!enabled(&path).unwrap());
        set(&path, false, executable, None).unwrap();
        set(&path, true, executable, None).unwrap();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("Exec=\"/opt/Mihomo Tray/mihomo-tray\"\n")
        );
    }

    #[test]
    fn escapes_reserved_characters_in_exec_paths() {
        assert_eq!(
            exec_argument(Path::new(r#"/opt/a\b"$%f`"#)).unwrap(),
            r#""/opt/a\\\\b\\"\\$%%f\\`""#,
        );
    }
}
