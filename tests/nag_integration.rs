use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct TestEnv {
    temp: TempDir,
    nag_config: PathBuf,
    home: PathBuf,
    jj_config: PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let temp = TempDir::new().expect("create temporary test directory");
        let home = temp.path().join("home");
        fs::create_dir_all(home.join(".config")).expect("create isolated config home");
        let jj_config = temp.path().join("jj-user.toml");
        fs::write(
            &jj_config,
            r#"
[user]
name = "Global User"
email = "global@example.test"

[signing]
behavior = "force"
backend = "gpg"
key = "GLOBAL-KEY"
"#,
        )
        .expect("write isolated jj user config");

        Self {
            nag_config: temp.path().join("nag"),
            home,
            jj_config,
            temp,
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("NAG_CONFIG_PATH", &self.nag_config)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("JJ_CONFIG", &self.jj_config);
        command
    }

    fn nag(&self) -> Command {
        self.command(env!("CARGO_BIN_EXE_nag"))
    }

    fn jj(&self) -> Command {
        self.command("jj")
    }

    fn profile_path(&self, id: &str) -> PathBuf {
        self.nag_config
            .join("profiles")
            .join(format!("{}.toml", id))
    }

    fn create_profile(&self, name: &str, email: &str, id: &str) {
        let mut command = self.nag();
        command.args(["-c", name, email, id]);
        assert_success(&mut command);
    }

    fn init_repo(&self, name: &str) -> PathBuf {
        let repo = self.temp.path().join(name);
        let mut command = self.jj();
        command
            .args(["--config", "signing.behavior=drop", "git", "init"])
            .arg(&repo);
        assert_success(&mut command);
        repo
    }
}

fn assert_success(command: &mut Command) -> Output {
    let output = command.output().expect("run command");
    assert!(
        output.status.success(),
        "command failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output
}

fn output(command: &mut Command) -> Output {
    command.output().expect("run command")
}

fn repo_config(env: &TestEnv, repo: &Path, scope: &str, key: &str) -> Output {
    let mut command = env.jj();
    command
        .current_dir(repo)
        .args(["config", "list", scope, key]);
    output(&mut command)
}

fn assert_repo_config_contains(env: &TestEnv, repo: &Path, scope: &str, key: &str, value: &str) {
    let output = repo_config(env, repo, scope, key);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(value),
        "expected {key} to contain {value:?}, got {stdout:?}"
    );
}

fn assert_repo_config_missing(env: &TestEnv, repo: &Path, scope: &str, key: &str) {
    let output = repo_config(env, repo, scope, key);
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).trim().is_empty(),
        "expected {key} to be absent, got {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn nag_initializes_its_own_config_and_manages_profiles() {
    let env = TestEnv::new();

    let mut list = env.nag();
    list.arg("-l");
    assert_success(&mut list);
    assert!(env.nag_config.join("config.toml").exists());
    assert!(env.nag_config.join("profiles").is_dir());
    assert!(!env.home.join(".config/naj").exists());

    env.create_profile("Work User", "work@example.test", "work");
    let profile = fs::read_to_string(env.profile_path("work")).expect("read Nag profile");
    assert!(profile.contains("behavior = \"drop\""));
    assert!(profile.contains("backend = \"none\""));

    let mut list = env.nag();
    list.arg("-l");
    let listed = assert_success(&mut list);
    assert!(String::from_utf8_lossy(&listed.stdout).contains("work"));

    let mut remove = env.nag();
    remove.args(["-r", "work"]);
    assert_success(&mut remove);
    assert!(!env.profile_path("work").exists());

    fs::write(
        env.profile_path("invalid"),
        r#"
[user]
name = "Invalid User"
email = "invalid@example.test"

[signing]
behavior = "drop"
backend = "none"

[unexpected]
value = "not allowed"
"#,
    )
    .expect("write invalid profile");
    let mut invalid = env.nag();
    invalid.args(["invalid", "config", "get", "user.email"]);
    let invalid = output(&mut invalid);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown field"));
}

#[test]
fn temporary_execution_overrides_global_identity_without_persisting() {
    let env = TestEnv::new();
    env.create_profile("Work User", "work@example.test", "work");
    let repo = env.init_repo("temporary-repo");

    let mut email = env.nag();
    email
        .current_dir(&repo)
        .args(["work", "config", "get", "user.email"]);
    let email = assert_success(&mut email);
    assert_eq!(
        String::from_utf8_lossy(&email.stdout).trim(),
        "work@example.test"
    );

    let mut signing = env.nag();
    signing
        .current_dir(&repo)
        .args(["work", "config", "get", "signing.backend"]);
    let signing = assert_success(&mut signing);
    assert_eq!(String::from_utf8_lossy(&signing.stdout).trim(), "none");

    let mut behavior = env.nag();
    behavior
        .current_dir(&repo)
        .args(["work", "config", "get", "signing.behavior"]);
    let behavior = assert_success(&mut behavior);
    assert_eq!(String::from_utf8_lossy(&behavior.stdout).trim(), "drop");

    assert_repo_config_missing(&env, &repo, "--repo", "user.email");
    assert_repo_config_missing(&env, &repo, "--repo", "nag.managed.keys");
}

#[test]
fn persistent_profiles_clean_only_nag_managed_signing_keys() {
    let env = TestEnv::new();
    env.create_profile("Plain User", "plain@example.test", "plain");

    fs::write(
        env.profile_path("gpg"),
        r#"
[user]
name = "GPG User"
email = "gpg@example.test"

[signing]
behavior = "own"
backend = "gpg"
key = "GPG-KEY"

[signing.backends.gpg]
program = "gpg-test"
allow-expired-keys = true
"#,
    )
    .expect("write GPG profile");
    fs::write(
        env.profile_path("ssh"),
        r#"
[user]
name = "SSH User"
email = "ssh@example.test"

[signing]
behavior = "force"
backend = "ssh"
key = "ssh-ed25519 AAAATEST"

[signing.backends.ssh]
program = "ssh-keygen-test"
allowed-signers = "/tmp/allowed-signers"
revocation-list = "/tmp/revocations"

[git]
sign-on-push = true
"#,
    )
    .expect("write SSH profile");
    let repo = env.init_repo("switch-repo");

    let mut bind_gpg = env.nag();
    bind_gpg.current_dir(&repo).arg("gpg");
    assert_success(&mut bind_gpg);
    assert_repo_config_contains(
        &env,
        &repo,
        "--repo",
        "signing.backends.gpg.program",
        "gpg-test",
    );
    assert_repo_config_contains(&env, &repo, "--repo", "signing.key", "GPG-KEY");

    let mut bind_ssh = env.nag();
    bind_ssh.current_dir(&repo).arg("ssh");
    assert_success(&mut bind_ssh);
    assert_repo_config_missing(&env, &repo, "--repo", "signing.backends.gpg.program");
    assert_repo_config_contains(
        &env,
        &repo,
        "--repo",
        "signing.backends.ssh.allowed-signers",
        "/tmp/allowed-signers",
    );
    assert_repo_config_contains(&env, &repo, "--repo", "git.sign-on-push", "true");

    let mut bind_plain = env.nag();
    bind_plain.current_dir(&repo).arg("plain");
    assert_success(&mut bind_plain);
    assert_repo_config_missing(&env, &repo, "--repo", "signing.key");
    assert_repo_config_missing(&env, &repo, "--repo", "signing.backends.ssh.program");
    assert_repo_config_missing(&env, &repo, "--repo", "git.sign-on-push");
    assert_repo_config_contains(&env, &repo, "--repo", "signing.backend", "none");
    assert_repo_config_contains(&env, &repo, "--repo", "signing.behavior", "drop");
}

#[test]
fn supports_workspace_scope_and_profiled_init_and_clone() {
    let env = TestEnv::new();
    env.create_profile("Work User", "work@example.test", "work");
    let repo = env.init_repo("workspace-repo");

    let mut workspace = env.nag();
    workspace
        .current_dir(&repo)
        .args(["--scope", "workspace", "work"]);
    assert_success(&mut workspace);
    assert_repo_config_contains(
        &env,
        &repo,
        "--workspace",
        "user.email",
        "work@example.test",
    );
    assert_repo_config_missing(&env, &repo, "--repo", "nag.managed.keys");

    let initialized = env.temp.path().join("profiled-init");
    let mut init = env.nag();
    init.args(["work", "git", "init"]).arg(&initialized);
    assert_success(&mut init);
    assert_repo_config_contains(
        &env,
        &initialized,
        "--repo",
        "user.email",
        "work@example.test",
    );
    let mut log = env.jj();
    log.current_dir(&initialized)
        .args(["log", "-r", "@", "-T", "author.email()"]);
    let log = assert_success(&mut log);
    assert!(String::from_utf8_lossy(&log.stdout).contains("work@example.test"));

    let non_colocated = env.temp.path().join("non-colocated");
    let mut non_colocated_init = env.jj();
    non_colocated_init
        .args([
            "--config",
            "signing.behavior=drop",
            "git",
            "init",
            "--no-colocate",
        ])
        .arg(&non_colocated);
    assert_success(&mut non_colocated_init);
    assert!(!non_colocated.join(".git").exists());
    let mut bind_non_colocated = env.nag();
    bind_non_colocated.current_dir(&non_colocated).arg("work");
    assert_success(&mut bind_non_colocated);
    assert_repo_config_contains(
        &env,
        &non_colocated,
        "--repo",
        "user.email",
        "work@example.test",
    );

    let source = env.temp.path().join("source.git");
    let mut git = Command::new("git");
    git.args(["init", "--bare"]).arg(&source);
    assert_success(&mut git);
    let clone = env.temp.path().join("profiled-clone");
    let mut clone_command = env.nag();
    clone_command
        .args(["work", "git", "clone"])
        .arg(&source)
        .arg(&clone);
    assert_success(&mut clone_command);
    assert_repo_config_contains(&env, &clone, "--repo", "user.email", "work@example.test");
}

#[test]
fn uses_configured_default_scope_when_cli_scope_is_omitted() {
    let env = TestEnv::new();
    fs::create_dir_all(&env.nag_config).expect("create Nag config directory");
    fs::write(
        env.nag_config.join("config.toml"),
        format!(
            "profile_dir = {:?}\ndefault_scope = \"workspace\"\n",
            env.nag_config.join("profiles").to_string_lossy()
        ),
    )
    .expect("write Nag config");
    env.create_profile("Work User", "work@example.test", "work");
    let repo = env.init_repo("configured-scope-repo");

    let mut bind = env.nag();
    bind.current_dir(&repo).arg("work");
    assert_success(&mut bind);
    assert_repo_config_contains(
        &env,
        &repo,
        "--workspace",
        "user.email",
        "work@example.test",
    );
    assert_repo_config_missing(&env, &repo, "--repo", "nag.managed.keys");
}

#[test]
fn reports_a_clear_error_when_jj_is_not_on_path() {
    let env = TestEnv::new();
    env.create_profile("Work User", "work@example.test", "work");
    let empty_path = env.temp.path().join("empty-path");
    fs::create_dir(&empty_path).expect("create empty PATH directory");

    let mut command = env.nag();
    command.env("PATH", &empty_path).args(["work", "status"]);
    let output = output(&mut command);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Jujutsu (jj 0.44 or newer)"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
