use anyhow::Result;
use clap::Parser;
use clap_complete::Shell;

mod completion;
mod config;
mod git;
mod manage;
mod nag;
mod nag_config;
mod nag_manage;
mod sanitizer;
mod utils;

// --- 1. CLI definition (with detailed help docs) ---

#[derive(Parser)]
#[command(name = "naj")]
#[command(version)] // Read version from Cargo.toml
#[command(author)] // Read authors from Cargo.toml
#[command(about = "A secure, idempotent Git identity switcher.")]
#[command(
    long_about = "Naj (/*ŋˤajʔ/ 'I/Me') helps you manage multiple Git identities (Work, Personal, Open Source) without messing up your local config or SSH keys.\n\nIt ensures that the correct email, signing key, and SSH command are used for every commit."
)]
pub(crate) struct NajCli {
    /// The Profile ID to switch to (e.g., 'work', 'personal').
    ///
    /// If arguments are provided after this ID, they are passed to git.
    /// Example: `naj work commit -m "fix"`
    #[arg(value_name = "PROFILE_ID")]
    profile_id: Option<String>,

    /// Git arguments to execute immediately after switching.
    ///
    /// If provided, naj runs in 'Exec' mode (temporary switch).
    #[arg(
        value_name = "GIT_ARGS",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    git_args: Vec<String>,

    /// Create a new profile interactively or with arguments.
    ///
    /// Usage: --create <NAME> <EMAIL> <ID>
    #[arg(short, long, num_args = 3, value_names = ["NAME", "EMAIL", "ID"])]
    create: Option<Vec<String>>,

    /// List all available profiles.
    #[arg(short, long)]
    list: bool,

    /// Remove a profile by ID.
    #[arg(short, long, value_name = "ID")]
    remove: Option<String>,

    /// Force switch strategy (Perform Hard Clean).
    ///
    /// This will aggressively sanitize .git/config (removing [user], [author], etc.)
    /// before applying the profile. Use this if you have "Frankenstein" config.
    #[arg(short, long)]
    force: bool,

    /// Generate shell completion script.
    ///
    /// Usage: source <(naj --completion zsh)
    #[arg(long, value_enum, value_name = "SHELL")]
    completion: Option<Shell>,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NagScope {
    Repo,
    Workspace,
}

impl Default for NagScope {
    fn default() -> Self {
        Self::Repo
    }
}

impl NagScope {
    fn as_jj_flag(self) -> &'static str {
        match self {
            Self::Repo => "--repo",
            Self::Workspace => "--workspace",
        }
    }
}

#[derive(Parser)]
#[command(name = "nag")]
#[command(version)]
#[command(author)]
#[command(about = "An experimental Jujutsu identity switcher.")]
#[command(
    long_about = "Nag is an experimental Jujutsu identity switcher. It keeps profiles in ~/.config/nag and uses Jujutsu's native repo or workspace configuration."
)]
pub(crate) struct NagCli {
    /// The Jujutsu profile ID to switch to.
    ///
    /// If arguments are provided after this ID, they are passed to jj.
    /// Example: `nag work new -m \"fix\"`
    #[arg(value_name = "PROFILE_ID")]
    profile_id: Option<String>,

    /// Jujutsu arguments to execute immediately after switching.
    #[arg(
        value_name = "JJ_ARGS",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    jj_args: Vec<String>,

    /// Config scope used when persistently binding a profile.
    #[arg(long, value_enum, value_name = "SCOPE")]
    scope: Option<NagScope>,

    /// Create a new Jujutsu profile.
    #[arg(short, long, num_args = 3, value_names = ["NAME", "EMAIL", "ID"])]
    create: Option<Vec<String>>,

    /// List all available Jujutsu profiles.
    #[arg(short, long)]
    list: bool,

    /// Remove a Jujutsu profile by ID.
    #[arg(short, long, value_name = "ID")]
    remove: Option<String>,

    /// Generate shell completion script.
    #[arg(long, value_enum, value_name = "SHELL")]
    completion: Option<Shell>,
}

// --- 2. Main entrypoint ---

fn run_naj() -> Result<()> {
    let cli = NajCli::parse();

    // Handle completion generation first (no config load — fastest path).
    if let Some(shell) = cli.completion {
        return completion::print_completion(shell);
    }

    // Load configuration
    let config = config::load_config()?;

    // Handle list
    if cli.list {
        manage::list_profiles(&config)?;
        return Ok(());
    }

    // Handle create
    if let Some(args) = cli.create {
        if args.len() == 3 {
            manage::create_profile(&config, &args[0], &args[1], &args[2])?;
        }
        return Ok(());
    }

    // Handle remove
    if let Some(id) = cli.remove {
        manage::remove_profile(&config, &id)?;
        return Ok(());
    }

    // Core logic: Switch / Setup / Exec
    if let Some(profile_id) = cli.profile_id {
        // Pass profile_id and the remaining git_args to git::run
        git::run(&config, &profile_id, &cli.git_args, cli.force)?;
    } else {
        // No profile_id and no flag: print help
        if !cli.list && cli.create.is_none() && cli.remove.is_none() && cli.completion.is_none() {
            use clap::CommandFactory;
            NajCli::command().print_help()?;
        }
    }

    Ok(())
}

fn run_nag() -> Result<()> {
    let cli = NagCli::parse();

    if let Some(shell) = cli.completion {
        return completion::print_nag_completion(shell);
    }

    let config = nag_config::load_config()?;

    if cli.list {
        nag_manage::list_profiles(&config)?;
        return Ok(());
    }

    if let Some(args) = cli.create {
        nag_manage::create_profile(&config, &args[0], &args[1], &args[2])?;
        return Ok(());
    }

    if let Some(id) = cli.remove {
        nag_manage::remove_profile(&config, &id)?;
        return Ok(());
    }

    if let Some(profile_id) = cli.profile_id {
        nag::run(
            &config,
            &profile_id,
            &cli.jj_args,
            cli.scope.unwrap_or(config.default_scope),
        )?;
    } else {
        use clap::CommandFactory;
        NagCli::command().print_help()?;
    }

    Ok(())
}

fn main() -> Result<()> {
    let executable = std::env::args_os()
        .next()
        .and_then(|path| {
            std::path::Path::new(&path)
                .file_stem()
                .map(|name| name.to_owned())
        })
        .and_then(|name| name.to_str().map(str::to_owned));

    match executable.as_deref() {
        Some("naj") => run_naj(),
        Some("nag") => run_nag(),
        _ => Err(anyhow::anyhow!(
            "This binary must be invoked as either 'naj' or 'nag'"
        )),
    }
}
