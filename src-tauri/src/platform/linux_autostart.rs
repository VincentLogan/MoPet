use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

pub fn desktop_path() -> io::Result<PathBuf> {
    desktop_path_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

fn desktop_path_from(
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> io::Result<PathBuf> {
    let config_dir = xdg_config_home
        .filter(|path| !path.is_empty() && Path::new(path).is_absolute())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|path| !path.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法定位 XDG 配置目录"))?;
    Ok(config_dir.join("autostart").join("mopet.desktop"))
}

fn resolve_exec_path(appimage_env: Option<OsString>, current_exe: io::Result<PathBuf>) -> io::Result<PathBuf> {
    if let Some(appimage) = appimage_env.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(appimage));
    }
    current_exe
}

/// Escape an executable path for the freedesktop Desktop Entry `Exec=` key.
pub fn escape_desktop_exec(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('%', "%%");
    let needs_quotes = raw.is_empty()
        || raw.chars().any(|ch| {
            matches!(
                ch,
                ' ' | '\t'
                    | '\n'
                    | '"'
                    | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
            )
        });
    if !needs_quotes {
        return raw;
    }
    let mut out = String::with_capacity(raw.len() + 4);
    out.push('"');
    for ch in raw.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

pub fn render_desktop_entry(exec_path: &Path) -> String {
    let exec = escape_desktop_exec(exec_path);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=MoPet\n\
         Comment=AI 编码 Agent 桌面伴侣\n\
         Exec={exec}\n\
         Icon=mopet\n\
         Terminal=false\n\
         Categories=Utility;\n\
         StartupNotify=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn is_enabled_at(path: &Path) -> bool {
    let Ok(content) = fs::read_to_string(path) else {
        return false;
    };
    for line in content.lines().map(str::trim) {
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if (key.eq_ignore_ascii_case("Hidden") && value.eq_ignore_ascii_case("true"))
                || (key.eq_ignore_ascii_case("X-GNOME-Autostart-enabled")
                    && value.eq_ignore_ascii_case("false"))
            {
                return false;
            }
        }
    }
    true
}

pub fn set_enabled_at(path: &Path, enabled: bool, exec_path: &Path) -> io::Result<()> {
    if !enabled {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let content = render_desktop_entry(exec_path);
    fs::write(path, content)
}

pub fn enabled() -> bool {
    desktop_path().is_ok_and(|path| is_enabled_at(&path))
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    let path = desktop_path().map_err(|err| err.to_string())?;
    let exec_path = if enable {
        resolve_exec_path(env::var_os("APPIMAGE"), env::current_exe())
            .map_err(|err| format!("无法定位 MoPet 可执行文件路径：{err}"))?
    } else {
        PathBuf::new()
    };
    set_enabled_at(&path, enable, &exec_path)
        .map_err(|err| format!("无法更新开机自启配置（{}）：{err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn escapes_exec_paths_per_desktop_entry_spec() {
        assert_eq!(escape_desktop_exec(Path::new("/usr/bin/mopet")), "/usr/bin/mopet");
        assert_eq!(
            escape_desktop_exec(Path::new("/home/user/My Apps/MoPet 100%.AppImage")),
            r#""/home/user/My Apps/MoPet 100%%.AppImage""#
        );
        assert_eq!(
            escape_desktop_exec(Path::new(r#"/tmp/a$b"c\d`e"#)),
            r#""/tmp/a\$b\"c\\d\`e""#
        );
    }

    #[test]
    fn resolves_xdg_path_and_prefers_appimage_executable() {
        let xdg = desktop_path_from(
            Some(OsString::from("/tmp/custom-xdg")),
            Some(OsString::from("/home/u")),
        )
        .unwrap();
        assert_eq!(xdg, PathBuf::from("/tmp/custom-xdg/autostart/mopet.desktop"));

        let fallback = desktop_path_from(
            Some(OsString::from("relative/path")),
            Some(OsString::from("/home/u")),
        )
        .unwrap();
        assert_eq!(
            fallback,
            PathBuf::from("/home/u/.config/autostart/mopet.desktop")
        );

        let appimage = resolve_exec_path(
            Some(OsString::from("/opt/MoPet.AppImage")),
            Ok(PathBuf::from("/tmp/.mount_abc/usr/bin/mopet")),
        )
        .unwrap();
        assert_eq!(appimage, PathBuf::from("/opt/MoPet.AppImage"));

        let native = resolve_exec_path(None, Ok(PathBuf::from("/usr/bin/mopet"))).unwrap();
        assert_eq!(native, PathBuf::from("/usr/bin/mopet"));
    }

    #[test]
    fn toggles_desktop_file_creation_and_removal() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mopet-autostart-{stamp}"));
        let desktop = root.join("autostart/mopet.desktop");
        assert!(!is_enabled_at(&desktop));

        let exec = Path::new("/opt/My Apps/MoPet 100%.AppImage");
        set_enabled_at(&desktop, true, exec).unwrap();
        assert!(is_enabled_at(&desktop));

        let content = fs::read_to_string(&desktop).unwrap();
        assert!(content.contains("Type=Application"));
        assert!(content.contains("Name=MoPet"));
        assert!(content.contains("Icon=mopet"));
        assert!(content.contains("StartupNotify=false"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));
        assert!(content.contains(r#"Exec="/opt/My Apps/MoPet 100%%.AppImage""#));

        set_enabled_at(&desktop, false, exec).unwrap();
        assert!(!desktop.exists());
        assert!(!is_enabled_at(&desktop));

        // Disabling again when already absent is a no-op.
        set_enabled_at(&desktop, false, exec).unwrap();
        let _ = fs::remove_dir_all(root);
    }
}
