use std::{
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{reset_time, AgentQuota, Poller, QuotaStatus, QuotaWindow};
use crate::state::now_ms;

const USAGE: &[&str] = &["usage", "--json"];
const LEGACY: &[&str] = &["--print", "/usage", "--output-format", "json"];
const TIMEOUT: Duration = Duration::from_secs(30);
const OUTPUT_LIMIT: u64 = 256 * 1024;

#[derive(Default)]
pub struct Cli {
    legacy: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Error {
    Cancelled,
    Timeout,
    Missing,
    Failed,
    Auth,
    Unsupported,
}

fn binary(home: &Path) -> Option<PathBuf> {
    if let Some(path) = env::var_os("MOPET_AGY_BIN").filter(|path| !path.is_empty()) {
        return Some(path.into());
    }
    let path = env::var_os("PATH").unwrap_or_default();
    #[cfg(target_os = "windows")]
    {
        let roots = env::split_paths(&path)
            .chain([home.join(".local/bin"), home.join(".local/opt/antigravity")])
            .chain(env::var_os("APPDATA").map(|root| PathBuf::from(root).join("npm")))
            .chain(env::var_os("LOCALAPPDATA").into_iter().flat_map(|root| {
                let root = PathBuf::from(root);
                [
                    root.join("Programs/Antigravity"),
                    root.join("Programs/Antigravity/bin"),
                    root.join("Programs/Antigravity CLI"),
                ]
            }));
        roots
            .flat_map(|root| ["agy.exe", "agy.cmd", "agy.bat"].map(|bin| root.join(bin)))
            .find(|candidate| candidate.is_file())
    }
    #[cfg(not(target_os = "windows"))]
    env::split_paths(&path)
        .map(|dir| dir.join("agy"))
        .chain([
            home.join(".local/bin/agy"),
            home.join(".local/opt/antigravity/agy"),
            PathBuf::from("/usr/local/bin/agy"),
        ])
        .chain(cfg!(target_os = "macos").then(|| PathBuf::from("/opt/homebrew/bin/agy")))
        .find(|file| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            {
                file.is_file()
            }
        })
}

fn stop(
    child: &mut Child,
    #[cfg(target_os = "windows")] job: Option<std::os::windows::io::OwnedHandle>,
) {
    #[cfg(unix)]
    {
        // The CLI can have descendants holding its pipes; stop the entire isolated group.
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(target_os = "windows")]
    crate::platform::windows_quota::stop_tree(child, job);
    let _ = child.kill();
    let _ = child.wait();
}

fn command_output(
    bin: &Path,
    args: &[&str],
    poller: &Poller,
    generation: u64,
    deadline: Instant,
) -> Result<Vec<u8>, Error> {
    let mut command = Command::new(bin);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("BROWSER", "false")
        .env("NO_BROWSER", "1")
        .env("CI", "true");
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XAUTHORITY",
        "DESKTOP_STARTUP_ID",
        "XDG_ACTIVATION_TOKEN",
    ] {
        command.env_remove(key);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(target_os = "windows")]
    crate::platform::windows_quota::hide_console(&mut command);
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    let mut child = poller
        .start_if_current(generation, || command.spawn())
        .ok_or(Error::Cancelled)?
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::Missing
            } else {
                Error::Failed
            }
        })?;
    #[cfg(target_os = "windows")]
    let job = crate::platform::windows_quota::attach_job(&child);
    let (send, receive) = mpsc::channel();
    for (index, mut pipe) in [
        Box::new(child.stdout.take().unwrap()) as Box<dyn Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ]
    .into_iter()
    .enumerate()
    {
        let send = send.clone();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = pipe.by_ref().take(OUTPUT_LIMIT + 1).read_to_end(&mut bytes);
            let _ = send.send((
                index,
                result
                    .ok()
                    .filter(|size| *size as u64 <= OUTPUT_LIMIT)
                    .map(|_| bytes),
            ));
        });
    }
    drop(send);
    let mut output = [None, None];
    loop {
        let error = if !poller.current(generation) {
            Some(Error::Cancelled)
        } else if Instant::now() >= deadline {
            Some(Error::Timeout)
        } else {
            None
        };
        if let Some(error) = error {
            stop(
                &mut child,
                #[cfg(target_os = "windows")]
                job,
            );
            return Err(error);
        }
        while let Ok((index, bytes)) = receive.try_recv() {
            let Some(bytes) = bytes else {
                stop(
                    &mut child,
                    #[cfg(target_os = "windows")]
                    job,
                );
                return Err(Error::Failed);
            };
            output[index] = Some(bytes);
        }
        match child.try_wait() {
            Ok(Some(status)) if output.iter().all(Option::is_some) => {
                let [stdout, stderr] = output.map(Option::unwrap);
                if status.success() {
                    return Ok(stdout);
                }
                return Err(classify(&stderr, &stdout));
            }
            Ok(_) => (),
            Err(_) => {
                stop(
                    &mut child,
                    #[cfg(target_os = "windows")]
                    job,
                );
                return Err(Error::Failed);
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn classify(stderr: &[u8], stdout: &[u8]) -> Error {
    let diagnostic = [
        String::from_utf8_lossy(stderr),
        String::from_utf8_lossy(stdout),
    ]
    .join(" ")
    .to_ascii_lowercase();
    if [
        "unknown command",
        "unknown subcommand",
        "unknown flag",
        "unknown option",
        "unrecognized option",
        "unrecognized argument",
        "flag provided but not defined",
    ]
    .iter()
    .any(|part| diagnostic.contains(part))
    {
        Error::Unsupported
    } else if [
        "auth",
        "log in",
        "login",
        "not logged",
        "sign in",
        "unauthorized",
    ]
    .iter()
    .any(|part| diagnostic.contains(part))
    {
        Error::Auth
    } else {
        Error::Failed
    }
}

impl Cli {
    pub fn query(&mut self, home: &Path, poller: &Poller, generation: u64) -> Option<AgentQuota> {
        let now = now_ms();
        let Some(bin) = binary(home) else {
            return Some(AgentQuota::unavailable("未找到官方 agy 命令", now));
        };
        self.query_bin(&bin, poller, generation, TIMEOUT)
    }

    fn query_bin(
        &mut self,
        bin: &Path,
        poller: &Poller,
        generation: u64,
        timeout: Duration,
    ) -> Option<AgentQuota> {
        let mut output = command_output(
            bin,
            if self.legacy { LEGACY } else { USAGE },
            poller,
            generation,
            Instant::now() + timeout,
        );
        if output.as_ref().is_ok_and(|bytes| {
            serde_json::from_slice::<Value>(bytes)
                .ok()
                .is_some_and(|row| {
                    row["status"]
                        .as_str()
                        .is_some_and(|status| status.eq_ignore_ascii_case("error"))
                        && classify(bytes, &[]) == Error::Unsupported
                })
        }) {
            output = Err(Error::Unsupported);
        }
        if matches!(output, Err(Error::Unsupported)) && !self.legacy {
            output = command_output(bin, LEGACY, poller, generation, Instant::now() + timeout);
            self.legacy = output
                .as_ref()
                .ok()
                .and_then(|bytes| parse(bytes, now_ms()))
                .is_some();
        }
        let now = now_ms();
        match output {
            Ok(bytes) => Some(parse(&bytes, now).unwrap_or_else(|| {
                if classify(&bytes, &[]) == Error::Auth {
                    AgentQuota::unavailable("请先在终端登录 agy", now)
                } else {
                    AgentQuota::transient("agy 未返回可用额度", "上次刷新失败，暂显示缓存", now)
                }
            })),
            Err(Error::Cancelled) => None,
            Err(Error::Timeout) => Some(AgentQuota::transient(
                "agy 额度查询超时",
                "上次刷新超时，暂显示缓存",
                now,
            )),
            Err(Error::Failed) => Some(AgentQuota::transient(
                "agy 额度查询失败",
                "上次刷新失败，暂显示缓存",
                now,
            )),
            Err(error) => Some(AgentQuota::unavailable(
                match error {
                    Error::Missing => "未找到官方 agy 命令",
                    Error::Auth => "请先在终端登录 agy",
                    Error::Unsupported => "当前 agy 版本不支持额度查询",
                    _ => "agy 额度查询失败",
                },
                now,
            )),
        }
    }
}

fn bucket_kind(bucket: &Value) -> Option<bool> {
    for field in ["window", "id", "name"] {
        let Some(label) = bucket[field].as_str() else {
            continue;
        };
        let label: String = label
            .to_ascii_lowercase()
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect();
        if label.contains("5h") || label == "300m" || label.starts_with("300min") {
            return Some(false);
        }
        if label.contains("week")
            || label.contains("7d")
            || label.contains("7day")
            || label.starts_with("10080m")
        {
            return Some(true);
        }
    }
    match bucket["window_minutes"]
        .as_u64()
        .or_else(|| bucket["window"].as_u64())
    {
        Some(240..=360) => Some(false),
        Some(7200..) => Some(true),
        _ => None,
    }
}

fn group_windows(group: &Value) -> (Option<QuotaWindow>, Option<QuotaWindow>) {
    let mut five_hour = None;
    let mut weekly = None;
    if let Some(buckets) = group["buckets"].as_array() {
        for bucket in buckets {
            let Some(is_weekly) = bucket_kind(bucket) else {
                continue;
            };
            let remaining = bucket["remaining_fraction"]
                .as_f64()
                .map(|value| value * 100.0)
                .or_else(|| bucket["remaining_percent"].as_f64())
                .or_else(|| bucket["used_percent"].as_f64().map(|value| 100.0 - value));
            let Some(remaining) = remaining else { continue };
            let window = QuotaWindow {
                remaining_pct: remaining.clamp(0.0, 100.0).round() as u8,
                resets_at: ["reset_time", "resets_at", "resetTime"]
                    .into_iter()
                    .find_map(|key| reset_time(&bucket[key])),
            };
            (if is_weekly {
                &mut weekly
            } else {
                &mut five_hour
            })
            .get_or_insert(window);
        }
    }
    (five_hour, weekly)
}

fn parse(bytes: &[u8], now: u64) -> Option<AgentQuota> {
    let row: Value = serde_json::from_slice(bytes).ok()?;
    let groups = row["command"]["data"]["groups"]
        .as_array()
        .or_else(|| row["groups"].as_array())?;
    let groups: Vec<_> = groups
        .iter()
        .filter_map(|group| {
            let (five_hour, weekly) = group_windows(group);
            if five_hour.is_none() && weekly.is_none() {
                return None;
            }
            let name = ["name", "id"]
                .into_iter()
                .filter_map(|key| group[key].as_str())
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            Some((name, five_hour, weekly))
        })
        .collect();
    let index = groups
        .iter()
        .position(|(name, _, _)| name.contains("gemini"))
        .unwrap_or(0);
    let (_, five_hour, weekly) = groups.get(index)?.clone();
    let extra = groups
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, (name, five, week))| {
            let label = if name.contains("claude") && name.contains("gpt") {
                "Claude/GPT"
            } else if name.contains("claude") {
                "Claude"
            } else if name.contains("gpt") {
                "GPT"
            } else if name.contains("gemini") {
                "Gemini"
            } else {
                "其他模型"
            };
            let parts = [("5h", five), ("周", week)]
                .into_iter()
                .filter_map(|(period, window)| {
                    window
                        .as_ref()
                        .map(|window| format!("{period} {}%", window.remaining_pct))
                })
                .collect::<Vec<_>>();
            format!("{label} {}", parts.join(" · "))
        })
        .collect::<Vec<_>>();
    Some(AgentQuota {
        five_hour,
        weekly,
        extra_summary: (!extra.is_empty()).then(|| extra.join("；")),
        updated_at: Some(now),
        ..AgentQuota::status(QuotaStatus::Ready, None)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const SAMPLE: &str = r#"{"command":{"data":{"groups":[{"name":"Claude/GPT","buckets":[{"window":"300m","remaining_percent":25}]},{"name":"Gemini","buckets":[{"id":"gemini-5h","remaining_fraction":0.834,"reset_time":"1970-01-01T00:00:00Z"},{"window":"7d","used_percent":20,"reset_time":"2030-01-01T00:00:00Z"}]}]}}}"#;
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = env::temp_dir().join(format!(
                "mopet-quota-agy-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn executable(&self, contents: &str) -> PathBuf {
            let path = self.0.join("agy");
            fs::write(&path, format!("#!/bin/sh\n{contents}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn legacy_retry_gets_its_own_timeout_budget() {
        let fixture = Fixture::new();
        let path = fixture.executable(&format!(
            "sleep 0.4\nif [ \"$1\" = usage ]; then echo 'unknown command' >&2; exit 1; fi\nprintf '%s\\n' '{SAMPLE}'"
        ));
        let poller = Poller::new(&Config::default());
        let (_, generation) = poller.wait();
        let quota = Cli::default()
            .query_bin(&path, &poller, generation, Duration::from_millis(650))
            .unwrap();
        assert_eq!(quota.status, QuotaStatus::Ready);
    }

    #[test]
    fn prefers_gemini_and_uses_real_shape_and_fallback_fields() {
        let quota = parse(SAMPLE.as_bytes(), 1200).unwrap();
        assert_eq!(
            quota.five_hour.unwrap(),
            QuotaWindow {
                remaining_pct: 83,
                resets_at: None
            }
        );
        assert_eq!(quota.weekly.unwrap().remaining_pct, 80);
        assert_eq!(quota.extra_summary.as_deref(), Some("Claude/GPT 5h 25%"));
        assert_eq!(
            parse(
                br#"{"groups":[{"buckets":[{"window_minutes":300,"remaining_percent":10}]}]}"#,
                0
            )
            .unwrap()
            .five_hour
            .unwrap()
            .remaining_pct,
            10
        );
    }

    #[test]
    fn runs_official_form_and_remembers_legacy_command() {
        let fixture = Fixture::new();
        let mut cli = Cli::default();
        let poller = Poller::new(&Config::default());
        let bin = fixture.executable(&format!(
            "[ \"$1\" = usage ] && [ \"$2\" = --json ] || exit 2\nprintf '%s' '{SAMPLE}'"
        ));
        assert_eq!(
            cli.query_bin(&bin, &poller, 0, Duration::from_secs(3))
                .unwrap()
                .status,
            QuotaStatus::Ready
        );
        let count = fixture.0.join("calls");
        let bin = fixture.executable(&format!("if [ \"$1\" = usage ]; then echo usage >> '{}' ; echo 'unknown command usage' >&2; exit 2; fi\n[ \"$*\" = '--print /usage --output-format json' ] || exit 3\nprintf '%s' '{SAMPLE}'", count.display()));
        for _ in 0..2 {
            assert_eq!(
                cli.query_bin(&bin, &poller, 0, Duration::from_secs(3))
                    .unwrap()
                    .status,
                QuotaStatus::Ready
            );
        }
        assert_eq!(fs::read_to_string(count).unwrap(), "usage\n");
    }

    #[test]
    fn blocks_interactive_login_sanitizes_errors_and_does_not_start_disabled_work() {
        let fixture = Fixture::new();
        let mut cli = Cli::default();
        let mut config = Config::default();
        let poller = Poller::new(&config);
        let bin = fixture.executable("[ \"$BROWSER\" = false ] && [ \"$NO_BROWSER\" = 1 ] && [ -z \"$DISPLAY\" ] && [ -z \"$DBUS_SESSION_BUS_ADDRESS\" ] || exit 3\nread answer && exit 4\necho 'authentication required: sensitive test placeholder' >&2\nexit 1");
        let auth = cli
            .query_bin(&bin, &poller, 0, Duration::from_secs(3))
            .unwrap();
        assert_eq!(auth.note, Some("请先在终端登录 agy"));
        assert_eq!(
            cli.query_bin(
                &fixture.0.join("missing"),
                &poller,
                0,
                Duration::from_secs(3)
            )
            .unwrap()
            .note,
            Some("未找到官方 agy 命令")
        );
        config.quota.enabled = false;
        poller.configure(&config);
        let marker = fixture.0.join("started");
        let bin = fixture.executable(&format!("echo started > '{}'", marker.display()));
        assert!(cli
            .query_bin(&bin, &poller, 0, Duration::from_secs(3))
            .is_none());
        assert!(!marker.exists());
    }

    #[test]
    fn timeout_kills_and_reaps_the_child() {
        let fixture = Fixture::new();
        let mut cli = Cli::default();
        let pid = fixture.0.join("pid");
        let bin = fixture.executable(&format!("echo $$ > '{}'\nexec sleep 10", pid.display()));
        let poller = Poller::new(&Config::default());
        let start = Instant::now();
        let quota = cli
            .query_bin(&bin, &poller, 0, Duration::from_millis(210))
            .unwrap();
        assert_eq!(quota.note, Some("agy 额度查询超时"));
        assert!(start.elapsed() < Duration::from_secs(2));
        #[cfg(target_os = "linux")]
        assert!(!std::path::Path::new(&format!(
            "/proc/{}",
            fs::read_to_string(pid).unwrap().trim()
        ))
        .exists());
    }
}
