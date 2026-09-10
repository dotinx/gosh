use crate::nag_config::NagConfig;
use crate::nag_manage::{self, NagProfile};
use crate::NagScope;
use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANAGED_KEYS_KEY: &str = "nag.managed.keys";

pub fn run(config: &NagConfig, profile_id: &str, args: &[String], scope: NagScope) -> Result<()> {
    let (profile_path, profile) = nag_manage::load_profile(config, profile_id)?;

    if args.is_empty() {
        bind_profile(profile_id, &profile, scope, None)?;
    } else if let Some(target) = setup_target(args) {
        run_jj_with_profile(&profile_path, args)?;
        if !target.is_dir() {
            bail!(
                "jj completed but Nag could not locate the new repository at {:?}",
                target
            );
        }
        bind_profile(profile_id, &profile, scope, Some(&target))?;
    } else {
        run_jj_with_profile(&profile_path, args)?;
    }
    Ok(())
}

fn run_jj_with_profile(profile_path: &Path, args: &[String]) -> Result<()> {
    let mut command = Command::new("jj");
    command.arg("--config-file").arg(profile_path).args(args);
    let status = command.status().with_context(|| {
        "Failed to run jj with the selected Nag profile. Is Jujutsu (jj 0.44 or newer) installed and on PATH?"
    })?;
    if status.success() {
        Ok(())
    } else {
        bail!("Failed to run jj with the selected Nag profile")
    }
}

fn bind_profile(
    profile_id: &str,
    profile: &NagProfile,
    scope: NagScope,
    current_dir: Option<&Path>,
) -> Result<()> {
    ensure_jj_repo(current_dir)?;

    for key in managed_keys(scope, current_dir)? {
        let mut command = scoped_jj_config_command("unset", scope, current_dir);
        command.arg(&key);
        // The marker can become stale if a user edits jj config directly. Missing
        // keys are already clean, so only propagate other command failures.
        let output = run_jj_output(&mut command, "remove a previously managed Nag setting")?;
        if !output.status.success() && !missing_config_key(&output) {
            return Err(jj_failure(
                "remove a previously managed Nag setting",
                &output,
            ));
        }
    }

    let entries = nag_manage::profile_entries(profile);
    for (key, value) in &entries {
        let mut command = scoped_jj_config_command("set", scope, current_dir);
        command.arg(key).arg(value.to_string());
        run_jj_command(&mut command, "persist the Nag profile")?;
    }

    let managed_keys = toml::Value::Array(
        entries
            .iter()
            .map(|(key, _)| toml::Value::String(key.clone()))
            .collect(),
    );
    let mut marker = scoped_jj_config_command("set", scope, current_dir);
    marker.arg(MANAGED_KEYS_KEY).arg(managed_keys.to_string());
    run_jj_command(&mut marker, "record Nag-managed settings")?;

    println!(
        "Bound Jujutsu profile '{}' at {} scope",
        profile_id,
        match scope {
            NagScope::Repo => "repo",
            NagScope::Workspace => "workspace",
        }
    );
    Ok(())
}

fn missing_config_key(output: &Output) -> bool {
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr.contains("not found") || stderr.contains("doesn't exist")
}

fn ensure_jj_repo(current_dir: Option<&Path>) -> Result<()> {
    let mut command = Command::new("jj");
    if let Some(dir) = current_dir {
        command.current_dir(dir);
    }
    command.arg("root");
    let output = run_jj_output(&mut command, "check for a jj repository")?;
    if output.status.success() {
        Ok(())
    } else {
        Err(anyhow!("Not a Jujutsu repository"))
    }
}

fn scoped_jj_config_command(action: &str, scope: NagScope, current_dir: Option<&Path>) -> Command {
    let mut command = Command::new("jj");
    if let Some(dir) = current_dir {
        command.current_dir(dir);
    }
    command.args(["config", action, scope.as_jj_flag()]);
    command
}

fn managed_keys(scope: NagScope, current_dir: Option<&Path>) -> Result<Vec<String>> {
    let mut command = Command::new("jj");
    if let Some(dir) = current_dir {
        command.current_dir(dir);
    }
    command.args(["config", "list", scope.as_jj_flag(), MANAGED_KEYS_KEY]);
    let output = run_jj_output(&mut command, "read Nag-managed settings")?;
    if !output.status.success() {
        return Ok(Vec::new());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some((_, expression)) = stdout.trim().split_once('=') else {
        return Ok(Vec::new());
    };
    let document = format!("keys = {}", expression);
    let value: toml::Value =
        toml::from_str(&document).context("Jujutsu returned an invalid Nag managed-keys marker")?;
    Ok(value
        .get("keys")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect())
}

fn run_jj_command(command: &mut Command, action: &str) -> Result<()> {
    let output = run_jj_output(command, action)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(jj_failure(action, &output))
    }
}

fn run_jj_output(command: &mut Command, action: &str) -> Result<Output> {
    command.output().with_context(|| {
        format!(
            "Failed to {}. Is Jujutsu (jj 0.44 or newer) installed and on PATH?",
            action
        )
    })
}

fn jj_failure(action: &str, output: &Output) -> anyhow::Error {
    anyhow!(
        "Failed to {}: {}",
        action,
        String::from_utf8_lossy(&output.stderr).trim()
    )
}

// Nag recognizes the standard `jj git init` and `jj git clone` forms so it
// can bind the newly created repository after Jujutsu has created it.
fn setup_target(args: &[String]) -> Option<PathBuf> {
    if args.first().map(String::as_str) != Some("git") {
        return None;
    }
    match args.get(1).map(String::as_str) {
        Some("init") => {
            let positionals = positional_args(&args[2..], &["--object-hash", "--git-repo"]);
            Some(
                positionals
                    .first()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(".")),
            )
        }
        Some("clone") => {
            let positionals = positional_args(
                &args[2..],
                &[
                    "--remote",
                    "--depth",
                    "-b",
                    "--branch",
                    "-t",
                    "--tag",
                    "--object-hash",
                ],
            );
            match (positionals.first(), positionals.get(1)) {
                (_, Some(destination)) => Some(PathBuf::from(destination)),
                (Some(source), None) => Some(clone_basename(source)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn positional_args<'a>(args: &'a [String], value_flags: &[&str]) -> Vec<&'a str> {
    let mut positionals = Vec::new();
    let mut skip_next = false;
    let mut only_positionals = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if only_positionals {
            positionals.push(arg.as_str());
            continue;
        }
        if arg == "--" {
            only_positionals = true;
        } else if arg.starts_with('-') {
            if !arg.contains('=') && value_flags.contains(&arg.as_str()) {
                skip_next = true;
            }
        } else {
            positionals.push(arg.as_str());
        }
    }
    positionals
}

fn clone_basename(source: &str) -> PathBuf {
    let source = source.trim_end_matches('/').trim_end_matches(".git");
    Path::new(source)
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("repo"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn recognizes_init_and_clone_targets() {
        assert_eq!(
            setup_target(&args(&["git", "init", "--object-hash", "sha256", "repo"])),
            Some(PathBuf::from("repo"))
        );
        assert_eq!(
            setup_target(&args(&["git", "clone", "--depth", "1", "https://x/y.git"])),
            Some(PathBuf::from("y"))
        );
        assert_eq!(
            setup_target(&args(&["git", "clone", "source", "destination"])),
            Some(PathBuf::from("destination"))
        );
        assert_eq!(setup_target(&args(&["new"])), None);
    }
}
