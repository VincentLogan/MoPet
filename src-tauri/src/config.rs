use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const AGENTS: [&str; 4] = ["antigravity", "codex", "claude", "deepseek"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub agents: BTreeMap<String, AgentConfig>,
    pub agent_order: Vec<String>,
    pub dock: DockConfig,
    pub behavior: BehaviorConfig,
    pub quota: QuotaConfig,
    pub max_pets: usize,
    pub mock_enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentConfig {
    pub enabled: bool,
    pub skin_id: String,
    pub quotes: Vec<String>,
    pub launch_command: String,
    pub terminal_match: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Bottom,
    Right,
    Left,
    Top,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DockConfig {
    pub edge: Edge,
    pub position: f64,
    pub size: u16,
    pub opacity: u8,
    pub gap: u16,
    pub theme: Theme,
    pub breathe: bool,
    pub mirror_left: bool,
    pub hide_fullscreen: bool,
    pub drag_reorder: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BehaviorConfig {
    pub show_timer: bool,
    pub auto_hide_sec: u64,
    pub notify_complete: bool,
    pub notify_wait: bool,
    pub sound: bool,
    pub do_not_disturb: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuotaConfig {
    pub enabled: bool,
    pub show_five_hour: bool,
    pub show_weekly: bool,
    pub poll_interval_sec: u64,
}

impl Default for QuotaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_five_hour: true,
            show_weekly: true,
            poll_interval_sec: 120,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            agents: AGENTS
                .iter()
                .map(|id| (id.to_string(), default_agent(id)))
                .collect(),
            agent_order: AGENTS.into_iter().map(str::to_owned).collect(),
            dock: DockConfig::default(),
            behavior: BehaviorConfig::default(),
            quota: QuotaConfig::default(),
            max_pets: 4,
            mock_enabled: false,
        }
    }
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            edge: Edge::Bottom,
            position: 1.0,
            size: 96,
            opacity: 100,
            gap: 4,
            theme: Theme::Dark,
            breathe: true,
            mirror_left: true,
            hide_fullscreen: true,
            drag_reorder: true,
        }
    }
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            show_timer: true,
            auto_hide_sec: 8,
            notify_complete: true,
            notify_wait: true,
            sound: true,
            do_not_disturb: false,
        }
    }
}

pub fn default_agent(agent_id: &str) -> AgentConfig {
    let quotes: &[&str] = match agent_id {
        "antigravity" => &[
            "星光校准完毕~ 主人摸摸头，思考速度 +20% ✦",
            "两个任务同步推进中，异瞳和女仆分身都在乖乖盯进度哦♪",
            "好猫猫不乱吃 Token，主人放心写代码吧！",
        ],
        "codex" => &[
            "龙角信号满格！终端里的 Codex 正在呼呼吐代码呢~",
            "哪怕只开终端 CLI，小龙娘也能稳稳盯住你的命令行哦♪",
        ],
        "claude" => &["红茶泡好啦，复杂重构交给我慢慢梳理~"],
        "deepseek" => &["深海鲸鸣探测中… 性价比和深度思考我全都要♪"],
        _ => &[],
    };
    AgentConfig {
        enabled: matches!(agent_id, "antigravity" | "codex"),
        skin_id: "default".into(),
        quotes: quotes.iter().map(ToString::to_string).collect(),
        ..AgentConfig::default()
    }
}

impl Config {
    pub fn quota_polling_active(&self) -> bool {
        self.quota.enabled && (self.quota.show_five_hour || self.quota.show_weekly)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut config: Self = serde_json::from_reader(file).map_err(io::Error::other)?;
        config.normalize();
        Ok(config)
    }

    pub fn normalize(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        self.agent_order
            .retain(|id| AGENTS.contains(&id.as_str()) && seen.insert(id.clone()));
        for id in AGENTS {
            if seen.insert(id.to_owned()) {
                self.agent_order.push(id.to_owned());
            }
            self.agents
                .entry(id.into())
                .or_insert_with(|| default_agent(id));
        }
        self.max_pets = self.max_pets.clamp(1, 8);
        self.behavior.auto_hide_sec = self.behavior.auto_hide_sec.min(3600);
        if self.quota.poll_interval_sec != 0 {
            self.quota.poll_interval_sec = self.quota.poll_interval_sec.clamp(60, 3600);
        }
        self.dock.position = if self.dock.position.is_finite() {
            self.dock.position.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.dock.size = self.dock.size.clamp(64, 140);
        self.dock.opacity = self.dock.opacity.clamp(40, 100);
        self.dock.gap = self.dock.gap.min(32);
    }

    pub fn swap_agents(&mut self, from: &str, to: &str) -> bool {
        let index = |id: &str| self.agent_order.iter().position(|agent| agent == id);
        match (index(from), index(to)) {
            (Some(a), Some(b)) if a != b => {
                self.agent_order.swap(a, b);
                true
            }
            _ => false,
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        fs::write(&temporary, bytes)?;
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(temporary);
            return Err(error);
        }
        Ok(())
    }
}

pub fn data_dir() -> io::Result<PathBuf> {
    if let Some(override_path) = env::var_os("MOPET_DATA_DIR").filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(override_path));
    }
    let root = if cfg!(target_os = "windows") {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|path| Path::new(path).is_absolute())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    root.map(|path| path.join("mopet"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法定位 MoPet 配置目录"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_dock_config_enables_drag_reordering_and_false_round_trips() {
        let mut config: Config = serde_json::from_str(r#"{"dock":{"size":104}}"#).unwrap();
        assert_eq!(config.dock.size, 104);
        assert!(config.dock.drag_reorder);
        config.dock.drag_reorder = false;
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(value["dock"]["dragReorder"], false);
        assert!(
            !serde_json::from_value::<Config>(value)
                .unwrap()
                .dock
                .drag_reorder
        );
    }
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn changes_survive_config_reload() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("mopet-config-test-{stamp}"));
        let path = root.join("config.json");
        let mut config = Config::load(&path).unwrap();
        assert!(config.agents["codex"].enabled);
        config.save(&path).unwrap();
        config.agents.get_mut("codex").unwrap().enabled = false;
        config.dock.edge = Edge::Left;
        config.dock.position = 0.3;
        config.agent_order = ["codex", "claude", "codex", "unknown"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        config.normalize();
        assert_eq!(
            config.agent_order,
            ["codex", "claude", "antigravity", "deepseek"]
        );
        assert!(config.swap_agents("claude", "deepseek"));
        config.save(&path).unwrap();

        let config = Config::load(&path).unwrap();
        assert!(!config.agents["codex"].enabled);
        assert_eq!(config.dock.edge, Edge::Left);
        assert_eq!(config.dock.position, 0.3);
        assert_eq!(
            config.agent_order,
            ["codex", "deepseek", "antigravity", "claude"]
        );
        fs::remove_dir_all(root).unwrap();
    }
}
