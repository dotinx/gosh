use crate::utils::expand_path;
use crate::NagScope;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Debug)]
pub struct NagConfig {
    pub profile_dir: String,
    #[serde(default)]
    pub default_scope: NagScope,
}

impl Default for NagConfig {
    fn default() -> Self {
        Self {
            profile_dir: "~/.config/nag/profiles".to_string(),
            default_scope: NagScope::Repo,
        }
    }
}

pub fn get_config_root() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("NAG_CONFIG_PATH") {
        return Ok(PathBuf::from(path));
    }
    let config_dir =
        dirs::config_dir().ok_or_else(|| anyhow::anyhow!("Could not find config directory"))?;
    Ok(config_dir.join("nag"))
}

pub fn load_config() -> Result<NagConfig> {
    let root = get_config_root()?;
    let config_path = root.join("config.toml");

    if !config_path.exists() {
        return initialize_config(&root, &config_path);
    }

    let content = fs::read_to_string(&config_path).context("Failed to read Nag config file")?;
    toml::from_str(&content).context("Failed to parse Nag config file")
}

fn initialize_config(root: &Path, config_path: &Path) -> Result<NagConfig> {
    fs::create_dir_all(root).context("Failed to create Nag config root")?;

    let profile_dir = if let Ok(path) = std::env::var("NAG_CONFIG_PATH") {
        PathBuf::from(path)
            .join("profiles")
            .to_string_lossy()
            .to_string()
    } else {
        "~/.config/nag/profiles".to_string()
    };
    let escaped_profile_dir = profile_dir.replace('\\', "\\\\");
    let generated = format!(
        r#"# Nag Configuration
#
# Nag is experimental and keeps Jujutsu profiles separate from Naj's Git profiles.

profile_dir = "{}"
default_scope = "repo"
"#,
        escaped_profile_dir
    );

    fs::write(config_path, &generated).context("Failed to write default Nag config")?;
    fs::create_dir_all(expand_path(&profile_dir)?)
        .context("Failed to create Nag profile directory")?;
    toml::from_str(&generated).context("Failed to parse generated Nag config")
}
