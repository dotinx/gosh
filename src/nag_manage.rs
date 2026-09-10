use crate::nag_config::NagConfig;
use crate::utils::{expand_path, validate_profile_id};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NagProfile {
    pub user: UserProfile,
    pub signing: SigningProfile,
    #[serde(default)]
    pub git: GitProfile,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UserProfile {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SigningProfile {
    pub behavior: SigningBehavior,
    pub backend: SigningBackend,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "SigningBackends::is_empty")]
    pub backends: SigningBackends,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum SigningBehavior {
    Drop,
    Keep,
    Own,
    Force,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum SigningBackend {
    None,
    Gpg,
    Gpgsm,
    Ssh,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SigningBackends {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpg: Option<GpgBackend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpgsm: Option<GpgBackend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SshBackend>,
}

impl SigningBackends {
    fn is_empty(&self) -> bool {
        self.gpg.is_none() && self.gpgsm.is_none() && self.ssh.is_none()
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GpgBackend {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(rename = "allow-expired-keys", skip_serializing_if = "Option::is_none")]
    pub allow_expired_keys: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SshBackend {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(rename = "allowed-signers", skip_serializing_if = "Option::is_none")]
    pub allowed_signers: Option<String>,
    #[serde(rename = "revocation-list", skip_serializing_if = "Option::is_none")]
    pub revocation_list: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GitProfile {
    #[serde(rename = "sign-on-push", skip_serializing_if = "Option::is_none")]
    pub sign_on_push: Option<bool>,
}

fn profile_path(config: &NagConfig, id: &str) -> Result<PathBuf> {
    validate_profile_id(id)?;
    Ok(expand_path(&config.profile_dir)?.join(format!("{}.toml", id)))
}

pub fn load_profile(config: &NagConfig, id: &str) -> Result<(PathBuf, NagProfile)> {
    let path = profile_path(config, id)?;
    if !path.exists() {
        bail!("Jujutsu profile '{}' not found at {:?}", id, path);
    }
    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read Jujutsu profile '{}'", id))?;
    let profile = toml::from_str(&content)
        .with_context(|| format!("Failed to parse Jujutsu profile '{}'", id))?;
    Ok((path, profile))
}

pub fn create_profile(config: &NagConfig, name: &str, email: &str, id: &str) -> Result<()> {
    let path = profile_path(config, id)?;
    if path.exists() {
        bail!("Jujutsu profile '{}' already exists", id);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let profile = NagProfile {
        user: UserProfile {
            name: name.to_string(),
            email: email.to_string(),
        },
        signing: SigningProfile {
            behavior: SigningBehavior::Drop,
            backend: SigningBackend::None,
            key: None,
            backends: SigningBackends::default(),
        },
        git: GitProfile::default(),
    };
    let content = toml::to_string_pretty(&profile)?;
    fs::write(&path, content)
        .with_context(|| format!("Failed to create Jujutsu profile '{}'", id))?;
    println!("Created Jujutsu profile '{}'", id);
    Ok(())
}

pub fn remove_profile(config: &NagConfig, id: &str) -> Result<()> {
    let path = profile_path(config, id)?;
    if !path.exists() {
        bail!("Jujutsu profile '{}' does not exist", id);
    }
    fs::remove_file(&path).with_context(|| format!("Failed to remove Jujutsu profile '{}'", id))?;
    println!("Removed Jujutsu profile '{}'", id);
    Ok(())
}

pub fn list_profiles(config: &NagConfig) -> Result<()> {
    let dir = expand_path(&config.profile_dir)?;
    if !dir.exists() {
        println!(
            "No Jujutsu profiles found (directory {:?} does not exist)",
            dir
        );
        return Ok(());
    }
    let mut profiles = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "toml") {
            if let Some(stem) = path.file_stem() {
                profiles.push(stem.to_string_lossy().into_owned());
            }
        }
    }
    profiles.sort();
    for profile in profiles {
        println!("{}", profile);
    }
    Ok(())
}

pub fn profile_entries(profile: &NagProfile) -> Vec<(String, toml::Value)> {
    let mut entries = vec![
        (
            "user.name".to_string(),
            toml::Value::String(profile.user.name.clone()),
        ),
        (
            "user.email".to_string(),
            toml::Value::String(profile.user.email.clone()),
        ),
        (
            "signing.behavior".to_string(),
            toml::Value::String(
                match profile.signing.behavior {
                    SigningBehavior::Drop => "drop",
                    SigningBehavior::Keep => "keep",
                    SigningBehavior::Own => "own",
                    SigningBehavior::Force => "force",
                }
                .to_string(),
            ),
        ),
        (
            "signing.backend".to_string(),
            toml::Value::String(
                match profile.signing.backend {
                    SigningBackend::None => "none",
                    SigningBackend::Gpg => "gpg",
                    SigningBackend::Gpgsm => "gpgsm",
                    SigningBackend::Ssh => "ssh",
                }
                .to_string(),
            ),
        ),
    ];

    if let Some(key) = &profile.signing.key {
        entries.push(("signing.key".to_string(), toml::Value::String(key.clone())));
    }
    if let Some(gpg) = &profile.signing.backends.gpg {
        add_gpg_entries(&mut entries, "signing.backends.gpg", gpg);
    }
    if let Some(gpgsm) = &profile.signing.backends.gpgsm {
        add_gpg_entries(&mut entries, "signing.backends.gpgsm", gpgsm);
    }
    if let Some(ssh) = &profile.signing.backends.ssh {
        if let Some(program) = &ssh.program {
            entries.push((
                "signing.backends.ssh.program".to_string(),
                toml::Value::String(program.clone()),
            ));
        }
        if let Some(allowed_signers) = &ssh.allowed_signers {
            entries.push((
                "signing.backends.ssh.allowed-signers".to_string(),
                toml::Value::String(allowed_signers.clone()),
            ));
        }
        if let Some(revocation_list) = &ssh.revocation_list {
            entries.push((
                "signing.backends.ssh.revocation-list".to_string(),
                toml::Value::String(revocation_list.clone()),
            ));
        }
    }
    if let Some(sign_on_push) = profile.git.sign_on_push {
        entries.push((
            "git.sign-on-push".to_string(),
            toml::Value::Boolean(sign_on_push),
        ));
    }
    entries
}

fn add_gpg_entries(entries: &mut Vec<(String, toml::Value)>, prefix: &str, backend: &GpgBackend) {
    if let Some(program) = &backend.program {
        entries.push((
            format!("{}.program", prefix),
            toml::Value::String(program.clone()),
        ));
    }
    if let Some(allow_expired_keys) = backend.allow_expired_keys {
        entries.push((
            format!("{}.allow-expired-keys", prefix),
            toml::Value::Boolean(allow_expired_keys),
        ));
    }
}
