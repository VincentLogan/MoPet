use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::AGENTS;

const FRAMES: [&str; 6] = [
    "idle.webp",
    "work.webp",
    "eat.webp",
    "wait.webp",
    "xd.webp",
    "grin.webp",
];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skin {
    pub id: String,
    pub agent_id: String,
    pub name: String,
    pub frames: Frames,
}

#[derive(Clone, Debug, Serialize)]
pub struct Frames {
    pub idle: PathBuf,
    pub work: PathBuf,
    pub wait: PathBuf,
    pub xd: PathBuf,
    pub grin: PathBuf,
}

#[derive(Deserialize)]
struct Manifest {
    name: Option<String>,
}

#[derive(Default, Debug)]
pub struct SkinLibrary {
    skins: Vec<Skin>,
}

impl SkinLibrary {
    pub fn scan(
        user_root: &Path,
        bundled_root: Option<&Path>,
        dev_root: Option<&Path>,
    ) -> Self {
        let mut skins = BTreeMap::new();
        if let Some(bundled_root) = bundled_root {
            scan_root(bundled_root, &mut skins);
        }
        if let Some(dev_root) = dev_root {
            scan_root(dev_root, &mut skins);
        }
        scan_root(user_root, &mut skins);
        Self {
            skins: skins.into_values().collect(),
        }
    }

    pub fn skins(&self) -> &[Skin] {
        &self.skins
    }

    pub fn for_agent<'a>(&'a self, agent_id: &'a str) -> impl Iterator<Item = &'a Skin> {
        self.skins
            .iter()
            .filter(move |skin| skin.agent_id == agent_id)
    }

    pub fn primary(&self, agent_id: &str, preferred: &str) -> Option<&Skin> {
        self.skins
            .iter()
            .find(|skin| skin.agent_id == agent_id && skin.id == preferred)
            .or_else(|| self.skins.iter().find(|skin| skin.agent_id == agent_id))
    }
}

fn scan_root(root: &Path, skins: &mut BTreeMap<(String, String), Skin>) {
    for (agent_id, aliases) in AGENTS.into_iter().zip([
        ["Gemini", "antigravity"],
        ["ChatGPT", "codex"],
        ["Claude", "claude"],
        ["DeepSeek", "deepseek"],
    ]) {
        for alias in aliases {
            let Ok(entries) = fs::read_dir(root.join(alias)) else {
                continue;
            };
            for entry in entries.flatten() {
                let Some(id) = entry
                    .file_name()
                    .to_str()
                    .filter(|id| valid_skin_name(id))
                    .map(str::to_owned)
                else {
                    continue;
                };
                if let Some(frames) = read_frames(&entry.path()) {
                    let name = read_name(&entry.path())
                        .unwrap_or_else(|| default_label(agent_id, &id).into());
                    skins.insert(
                        (agent_id.into(), id.clone()),
                        Skin {
                            id,
                            agent_id: agent_id.into(),
                            name,
                            frames,
                        },
                    );
                }
            }
        }
    }
}

fn valid_skin_name(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.eq_ignore_ascii_case("test")
}

fn read_frames(dir: &Path) -> Option<Frames> {
    let dir = dir.canonicalize().ok()?;
    let frame = |name| {
        let path = dir.join(name);
        path.is_file().then_some(path)
    };
    let idle = frame("idle.webp")?;
    Some(Frames {
        work: frame("work.webp")
            .or_else(|| frame("eat.webp"))
            .unwrap_or_else(|| idle.clone()),
        wait: frame("wait.webp").unwrap_or_else(|| idle.clone()),
        xd: frame("xd.webp").unwrap_or_else(|| idle.clone()),
        grin: frame("grin.webp").unwrap_or_else(|| idle.clone()),
        idle,
    })
}

fn read_name(dir: &Path) -> Option<String> {
    let file = fs::File::open(dir.join("skin.json")).ok()?;
    let manifest: Manifest = serde_json::from_reader(file).ok()?;
    manifest.name.filter(|name| !name.trim().is_empty())
}

fn default_label<'a>(agent_id: &str, id: &'a str) -> &'a str {
    match (agent_id, id) {
        (_, "default") => "默认",
        ("antigravity", "heterochromia") => "异瞳星语",
        ("antigravity", "maid") => "星语女仆",
        ("antigravity", "sleepwear") => "星夜睡衣",
        ("antigravity", "swimsuit") => "星海泳装",
        ("antigravity", "winter") => "冬日星语",
        _ => id,
    }
}

pub fn import_skin(root: &Path, agent_id: &str, selected: &Path) -> io::Result<String> {
    if !AGENTS.contains(&agent_id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "未知的 Agent"));
    }
    let id = selected
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|id| valid_skin_name(id))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "皮肤目录名称无效"))?;
    if !selected.join("idle.webp").is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "皮肤目录缺少 idle.webp",
        ));
    }
    let parent = root.join(agent_id);
    fs::create_dir_all(&parent)?;
    let dest = parent.join(id);
    fs::create_dir(&dest)?;
    let result = FRAMES
        .into_iter()
        .chain(["skin.json"])
        .try_for_each(|name| {
            let source = selected.join(name);
            if source.is_file() {
                fs::copy(source, dest.join(name))?;
            }
            Ok::<_, io::Error>(())
        });
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&dest);
        return Err(error);
    }
    Ok(id.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn default_skins_share_a_label_unless_named_by_metadata() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mopet-defaults-{stamp}"));
        let agents = ["antigravity", "codex", "claude", "deepseek"];
        for agent in agents {
            let dir = root.join(agent).join("default");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("idle.webp"), []).unwrap();
        }
        let library = SkinLibrary::scan(&root, None, None);
        for agent in agents {
            assert_eq!(library.primary(agent, "default").unwrap().name, "默认");
        }
        fs::write(root.join("codex/default/skin.json"), r#"{"name":"自定义"}"#).unwrap();
        let custom = SkinLibrary::scan(&root, None, None);
        assert_eq!(custom.primary("codex", "default").unwrap().name, "自定义");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loads_partial_and_legacy_skin_sets_and_ignores_test_dirs() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mopet-skin-test-{stamp}"));
        let dev = root.join("assets");
        let skin = dev.join("Gemini/legacy");
        let draft = dev.join("Gemini/test");
        fs::create_dir_all(&skin).unwrap();
        fs::create_dir_all(&draft).unwrap();
        fs::write(skin.join("idle.webp"), []).unwrap();
        fs::write(skin.join("eat.webp"), []).unwrap();
        fs::write(draft.join("idle.webp"), []).unwrap();

        let user = root.join("skins");
        let library = SkinLibrary::scan(&user, None, Some(&dev));
        assert_eq!(library.skins().len(), 1);
        let frames = &library.skins()[0].frames;
        assert!(frames.work.ends_with("eat.webp"));
        assert_eq!(frames.wait, frames.idle);
        assert_eq!(frames.grin, frames.idle);

        let id = import_skin(&user, "codex", &skin).unwrap();
        let library = SkinLibrary::scan(&user, None, Some(&dev));
        assert!(library
            .primary("codex", &id)
            .unwrap()
            .frames
            .work
            .ends_with("eat.webp"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scans_three_layers_with_bundled_dev_user_priority() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mopet-skin-layers-{stamp}"));
        let bundled = root.join("bundled");
        let dev = root.join("dev");
        let user = root.join("user");

        // Bundled provides base skins for antigravity and codex.
        for rel in ["Gemini/shared", "ChatGPT/default"] {
            let dir = bundled.join(rel);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("idle.webp"), []).unwrap();
        }
        fs::write(
            bundled.join("Gemini/shared/skin.json"),
            r#"{"name":"BundledName"}"#,
        )
        .unwrap();

        // Dev overrides Gemini/shared and adds Claude/default.
        for rel in ["Gemini/shared", "Claude/default"] {
            let dir = dev.join(rel);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("idle.webp"), []).unwrap();
        }
        fs::write(dev.join("Gemini/shared/skin.json"), r#"{"name":"DevName"}"#).unwrap();

        // User overrides Gemini/shared and adds DeepSeek/custom.
        for rel in ["antigravity/shared", "deepseek/custom"] {
            let dir = user.join(rel);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("idle.webp"), []).unwrap();
        }
        fs::write(
            user.join("antigravity/shared/skin.json"),
            r#"{"name":"UserName"}"#,
        )
        .unwrap();

        let library = SkinLibrary::scan(&user, Some(&bundled), Some(&dev));
        let shared = library.primary("antigravity", "shared").unwrap();
        assert_eq!(shared.name, "UserName");
        assert!(shared.frames.idle.starts_with(user.canonicalize().unwrap()));

        // Without user layer, dev overrides bundled.
        let empty_user = root.join("empty_user");
        let without_user = SkinLibrary::scan(&empty_user, Some(&bundled), Some(&dev));
        let shared_dev = without_user.primary("antigravity", "shared").unwrap();
        assert_eq!(shared_dev.name, "DevName");
        assert!(shared_dev.frames.idle.starts_with(dev.canonicalize().unwrap()));
        assert!(without_user.primary("codex", "default").is_some());
        assert!(without_user.primary("claude", "default").is_some());

        // Release mode (dev = None) still loads bundled and lets user override.
        let release_only = SkinLibrary::scan(&user, Some(&bundled), None);
        assert_eq!(
            release_only.primary("antigravity", "shared").unwrap().name,
            "UserName"
        );
        assert!(release_only.primary("codex", "default").is_some());
        assert!(release_only.primary("claude", "default").is_none());

        fs::remove_dir_all(root).unwrap();
    }
}
