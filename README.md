# Naj

![Naj Banner](assets/naj-banner.jpg)

**Naj** (/*ŋˤajʔ/ 'I/Me') helps you manage multiple Git identities (Work, Personal, Open Source) without messing up your local config or SSH keys.

It ensures that the correct email, signing key, and SSH command are used for every commit.

## 🚀 Features

* **🛡️ Fail-Safe Security**: Uses "Blind Injection" to forcibly wipe global identity keys before applying a profile. If your profile lacks a key, Naj fails securely rather than falling back to your global `~/.gitconfig`.
* **⚡ Ephemeral Execution**: Run commands like `naj work commit` without modifying any files on disk. Perfect for one-off fixes.
* **💾 Persistent Switching**: Permanently bind a repository to an identity using Git's native `[include]` directive.
* **🛠️ Zero Config Setup**: Automatically handles `clone` and `init` setup, applying the correct identity immediately.
* **📂 Portable Profiles**: Profiles are stored in `~/.config/naj/profiles/`, designed to be synced via a private Git repository.

## 📦 Installation

### From Cargo

```bash
cargo install naj
```

This installs both `naj` and the experimental `nag` command. To install only
one command, use `cargo install naj --bin naj` or `cargo install naj --bin nag`.
For local development, `cargo run` defaults to `naj`; use `cargo run --bin nag`
to run the experimental Jujutsu command.

### From Source

```bash
git clone https://github.com/dotinx/naj.git
cd naj
cargo install --path .
```

## 📖 Usage

```bash
naj [OPTIONS] [PROFILE_ID] [GIT_ARGS]...
```

### Arguments

* `[PROFILE_ID]`: The Profile ID to switch to (e.g., 'work', 'personal').
* `[GIT_ARGS]...`: Git arguments to execute immediately after switching (Exec mode).

### Options

* `-c, --create <NAME> <EMAIL> <ID>`: Create a new profile interactively or with arguments.
* `-l, --list`: List all available profiles.
* `-r, --remove <ID>`: Remove a profile by ID.
* `-f, --force`: Force switch strategy (Perform Hard Clean). This aggressively sanitizes `.git/config` before applying the profile.
* `--completion <SHELL>`: Generate shell completion script. Supported shells: `bash`, `elvish`, `fish`, `powershell`, `zsh`.
* `-h, --help`: Print help.
* `-V, --version`: Print version.

## 💡 Examples

### 1. Management: Create & Remove Identities

```bash
# Syntax: naj -c <Name> <Email> <ProfileID>
naj -c "Alice Work" "alice@company.com" "work"
naj -c "Alice Hobby" "alice@gmail.com" "personal"

# List all profiles
naj -l

# Remove a profile
naj -r work
```

### 2. Setup New Projects

When you clone or init a repository, Naj automatically sets up the local config.

```bash
# Clones the repo and immediately binds it to the "work" profile
naj work clone git@github.com:company/backend.git

# Inside the repo, you can now just use standard git
cd backend
git config user.email # Output: alice@company.com
```

### 3. One-off Commands (Exec Mode)

Run a command with a specific identity *without* modifying the repository config.

```bash
# Temporarily commit as "personal" in a work repo (e.g., fixing a typo)
naj personal commit -m "Fix typo"

# Verification
naj personal config user.email
```

### 4. Switch Identity (Persistent)

Change the identity bound to an existing repository.

```bash
cd my-repo
naj work

# If the repo has "dirty" config (manually set user.name), force overwrite it:
naj work -f
```

### Shell Completion

```bash
# Enable zsh completion
source <(naj --completion zsh)
```

For `zsh`, `bash`, and `fish`, the generated script completes profile IDs
(dynamically, from `naj -l`) at the first position and delegates everything
after the profile to git's own completion. `powershell` and `elvish` fall
back to static flag completion.

## Nag (Experimental Jujutsu Support)

`nag` manages Jujutsu identities independently from Naj. It is experimental
and targets Jujutsu 0.44 or newer.

```bash
# Create an independent Jujutsu profile.
nag -c "Alice Work" "alice@company.com" work

# Create or clone with this profile, then bind it to the resulting jj repo.
nag work git init backend
nag work git clone git@github.com:company/backend.git

# Persistently bind the current repo (the default scope is repo).
cd backend
nag work

# Bind only the current jj workspace.
nag --scope workspace work

# Run one jj command with the profile without changing persistent config.
nag work new -m "Fix deployment"
```

Nag profiles live separately from Naj profiles:

* **Config File**: `~/.config/nag/config.toml`
* **Profiles**: `~/.config/nag/profiles/*.toml`
* `NAG_CONFIG_PATH`: Override the Nag config directory for testing or custom setups.

The default persistent scope is configurable in `config.toml`:

```toml
profile_dir = "~/.config/nag/profiles"
default_scope = "repo" # or "workspace"
```

`--scope repo` or `--scope workspace` overrides this setting for one command.

New profiles explicitly use `signing.backend = "none"` and
`signing.behavior = "drop"`, so a global Jujutsu signing identity is not used
accidentally. Profiles accept only Jujutsu identity, signing, and
`git.sign-on-push` settings. For example, an SSH signing profile can be:

```toml
[user]
name = "Alice Work"
email = "alice@company.com"

[signing]
behavior = "own"
backend = "ssh"
key = "ssh-ed25519 AAAA... alice@company.com"

[signing.backends.ssh]
program = "ssh-keygen"
allowed-signers = "~/.ssh/allowed_signers"
revocation-list = "~/.ssh/revocations"

[git]
sign-on-push = true
```

Temporary commands inject the profile with Jujutsu's `--config-file` option.
Persistent bindings use Jujutsu's native `--repo` or `--workspace` config and
only remove keys previously written by Nag when switching profiles. Nag does
not read, change, or migrate `~/.config/naj`.

Jujutsu has no public equivalent to Git's `core.sshCommand`, so Nag does not
map that setting. Use an SSH agent or host aliases in `~/.ssh/config` for
remote authentication. In a colocated repository, use `naj` for Git identity
and `nag` for Jujutsu identity; their profiles and configuration are separate.

### Nag Completion

```bash
source <(nag --completion zsh)
```

For `zsh`, `bash`, and `fish`, Nag completes its profile ID first and delegates
the remaining arguments to Jujutsu completion. Other supported shells use
static completion.

## ⚙️ Configuration

Naj follows the XDG Base Directory specification.

* **Config File**: `~/.config/naj/config.toml`
* **Profiles**: `~/.config/naj/profiles/*.gitconfig`

On the first run, Naj will automatically create these directories and a default configuration file.

### Environment Variables

* `NAJ_CONFIG_PATH`: Override the config directory (Useful for NixOS or testing).
* `NAJ_MOCKING=1`: Dry-run mode. Prints the constructed `git` command to stderr instead of executing it.
* `NAJ_DEBUG=1`: Emit debug traces (e.g. resolved strategy) to stderr. Debug builds only.

## 🔒 Security Design: Blind Injection

In **Exec Mode**, Naj does **not** read your local configuration to decide what to override. Instead, it aggressively injects empty values for sensitive keys before applying your profile.

**Example command generated by Naj:**

```bash
git \
  -c user.name="" \       # 1. Wipe potential leaks
  -c user.email="" \
  -c user.signingkey="" \
  -c commit.gpgsign=false \
  -c include.path=~/.config/naj/profiles/work.gitconfig \ # 2. Apply Profile
  commit ...

```

This ensures that if your "work" profile is missing a GPG key, Git will error out ("Secret key not available") rather than silently using your personal GPG key from `~/.gitconfig`.

## 📦 Build Artifacts

Use a machine running Linux to build artifacts for all targets. [rustup](https://rustup.rs/), [cross](https://github.com/cross-rs/cross), and `podman/docker` are required.

Run [build.sh](./scripts/build.sh) to build artifacts for all targets.

## 📄 License

[BSD 2-Clause License](./LICENSE)
