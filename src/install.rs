//! `terry install`: sets terry up on this machine from this checkout. Safe to run again.
//!
//! It checks the OS first (`Os::current`, from the `cfg` flags of the build). The steps that
//! differ by OS branch on that value; the code that builds on only one OS sits behind
//! `#[cfg(unix)]` or `#[cfg(windows)]`.
//!
//! 1. Checks git (and the claude CLI, for the plugin).
//! 2. Checks the lint tools and delta on `PATH`. For each missing one it shows the install
//!    command for this system and asks; `--yes` installs without asking.
//! 3. Adds `git/delta.gitconfig` to `~/.gitconfig` with an `include.path`.
//! 4. Points `~/.claude/settings.json` at this binary: two PreToolUse hooks and `ask` rules for
//!    commit and `gh pr`. It removes terry's hooks from `~/.claude/settings.local.json`, where
//!    older installs wrote them. A backup goes to `~/.claude/backups/` first. The file is written
//!    back with its keys in A-Z order (serde_json keeps no key order).
//! 5. On macOS and Linux, links `$(brew --prefix)/bin/terry` to the binary (in `~/.cargo/bin`,
//!    where `install.sh` puts it), so a shell finds `terry` by name without a `PATH` change, and
//!    removes the `~/.local/bin/terry` link that older installs made. On Windows it links
//!    nothing: rustup puts `~/.cargo/bin` on the user's `PATH`. On every OS it checks that a
//!    shell finds `terry`. The pane plugin does not need this: it runs the binary the hooks name
//!    in settings.json.
//! 6. Installs the terry pane plugin from `plugin/` (skip with `--no-plugin`).

use std::env;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Value, json};

use crate::paths;
use crate::stamp;
use crate::text::shell_quote;

const BASH_MATCHER: &str = "Bash";
const EDIT_MATCHER: &str = "Edit|Write|MultiEdit|NotebookEdit";
const BASH_HOOK_TIMEOUT_SECONDS: u64 = 90;
const EDIT_HOOK_TIMEOUT_SECONDS: u64 = 10;
// Ask rules win over allow rules, so these keep a prompt even where a project allows the command.
const ASK_RULES: [&str; 4] = [
    "Bash(git commit *)",
    "Bash(gh pr create *)",
    "Bash(gh pr edit *)",
    "Bash(gh pr merge *)",
];
// Ask rule of an older terry that gated pushes; a settings file that has it loses it.
const RETIRED_ASK_RULES: [&str; 1] = ["Bash(git push *)"];
// Hook scripts of the Python terry; a hook entry that runs one is replaced.
const OLD_HOOK_SCRIPTS: [&str; 2] = ["diff-gate.py", "lint-fix-gate.py"];
const SMOKE_TEST_CALL: &str =
    r#"{"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": "/"}"#;

struct Options {
    os: Os,
    assume_yes: bool,
    plugin: bool,
}

/// The OS terry installs on: the one this binary was built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    /// Linux, and any other Unix.
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Os::MacOs => "macOS",
            Os::Linux => "Linux",
            Os::Windows => "Windows",
        }
    }

    /// The file name of the program `name`: `name.exe` on Windows.
    pub fn exe(self, name: &str) -> String {
        match self {
            Os::Windows => format!("{name}.exe"),
            Os::MacOs | Os::Linux => name.to_owned(),
        }
    }
}

/// A tool terry uses, and the ways to install it, best first.
struct Tool {
    name: &'static str,
    purpose: &'static str,
    installed: bool,
    installers: Vec<Installer>,
    manual: &'static str,
}

struct Installer {
    /// The program this way needs on `PATH`.
    needs: &'static str,
    command: String,
}

pub fn run(args: &[&str]) -> ExitCode {
    let mut options = Options {
        os: Os::current(),
        assume_yes: false,
        plugin: true,
    };
    for arg in args {
        match *arg {
            "--yes" => options.assume_yes = true,
            "--no-plugin" => options.plugin = false,
            other => {
                eprintln!("unknown option: {other}");
                return ExitCode::from(2);
            }
        }
    }
    match install(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `terry uninstall [--purge]`: undoes `terry install`. The shell script `uninstall.sh` runs it,
/// then removes the binary itself.
pub fn run_uninstall(args: &[&str]) -> ExitCode {
    let mut purge = false;
    for arg in args {
        match *arg {
            "--purge" => purge = true,
            other => {
                eprintln!("unknown option: {other}");
                return ExitCode::from(2);
            }
        }
    }
    match uninstall(Os::current(), purge) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}

fn uninstall(os: Os, purge: bool) -> Result<(), String> {
    step("Removing terry's hooks from the Claude Code settings files");
    remove_hooks_from(&paths::claude_settings_path())?;
    remove_hooks_from(&paths::claude_settings_local_path())?;

    step("Removing the delta include from ~/.gitconfig");
    remove_delta_include(&paths::checkout_dir().join("git").join("delta.gitconfig"))?;

    step("Removing the terry pane plugin");
    remove_plugin();

    match os {
        Os::MacOs | Os::Linux => {
            step("Removing the old ~/.local/bin/terry link");
            if !remove_old_link()? {
                println!("  ok: none found");
            }

            step("Removing the Homebrew bin link");
            match brew_bin_dir() {
                None => println!("  ok: no Homebrew, so no link"),
                Some(dir) => println!("  {}", unlink_binary(&dir, &current_binary()?)?),
            }
        }
        // `terry install` makes no link on Windows.
        Os::Windows => {}
    }

    if purge {
        step("Removing terry's exclude list and saved diffs");
        purge_data()?;
    } else {
        println!(
            "\nKept: the exclude list and saved diffs (run with --purge to remove them), the lint\n\
             tools and delta that install added, and the `ask` rules in settings.json (they may be\n\
             yours; delete `git commit` and `gh pr` rules there by hand if you want them gone)."
        );
    }
    Ok(())
}

/// Takes terry's hooks out of one Claude Code settings file, after a backup. A missing file, or a
/// file with no terry hook, is left alone.
fn remove_hooks_from(path: &Path) -> Result<(), String> {
    if !path.exists() {
        println!("  ok: no {}", path.display());
        return Ok(());
    }
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut settings: Value = serde_json::from_str(&text)
        .map_err(|error| format!("{} is not valid JSON: {error}", path.display()))?;
    if !settings.is_object() || !remove_hooks(&mut settings) {
        println!("  ok: no terry hooks in {}", path.display());
        return Ok(());
    }
    let backup = back_up(path)?;
    let text = serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    fs::write(path, text + "\n")
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    println!("  removed: terry's hooks from {}", path.display());
    if let Some(backup) = backup {
        println!("  settings backup: {}", backup.display());
    }
    Ok(())
}

fn remove_delta_include(include: &Path) -> Result<(), String> {
    let include = include.display().to_string();
    let status = Command::new("git")
        .args([
            "config",
            "--global",
            "--fixed-value",
            "--unset-all",
            "include.path",
            &include,
        ])
        .status()
        .map_err(|error| format!("cannot run git config: {error}"))?;
    // git exits 5 when the key or value is not set.
    match status.code() {
        Some(0) => println!("  removed: include.path = {include}"),
        Some(5) => println!("  ok: not included"),
        _ => {
            return Err(format!(
                "`git config --global --unset-all include.path` failed ({status})"
            ));
        }
    }
    Ok(())
}

/// Runs `claude` with `args`, for a step that is not an error when it does not work: a missing
/// `claude`, or a plugin that is not installed. It says what happened.
fn run_claude(args: &[&str]) {
    let shown = args.join(" ");
    match claude().args(args).status() {
        Ok(status) if status.success() => println!("  ok: claude {shown}"),
        Ok(_) => println!("  skipped: `claude {shown}` did not succeed (not installed?)"),
        Err(_) => println!("  skipped: the claude CLI is not on your PATH"),
    }
}

/// `claude`, by the path `PATH` finds. On Windows an npm install of it is `claude.cmd`, which
/// `Command::new("claude")` does not find: it looks only for `claude.exe`.
fn claude() -> Command {
    Command::new(paths::find_on_path("claude").unwrap_or_else(|| PathBuf::from("claude")))
}

fn remove_plugin() {
    run_claude(&["plugin", "uninstall", "terry@terry"]);
    run_claude(&["plugin", "marketplace", "remove", "terry"]);
}

fn purge_data() -> Result<(), String> {
    let config = paths::config_path();
    for path in [config.as_path(), paths::diffs_dir().as_path()] {
        let result = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        match result {
            Ok(()) => println!("  removed: {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot remove {}: {error}", path.display())),
        }
    }
    Ok(())
}

fn install(options: &Options) -> Result<(), String> {
    let checkout = paths::checkout_dir();
    let binary = current_binary()?;

    step("Checking prerequisites");
    println!("  os: {}", options.os.name());
    require("git")?;
    if options.plugin {
        require("claude")?;
    }
    println!("  ok: git{}", if options.plugin { ", claude" } else { "" });

    step("Checking the lint tools and delta");
    for tool in tools(&checkout, options.os) {
        ensure_tool(&tool, options.assume_yes);
    }

    step("Adding delta colours to ~/.gitconfig");
    add_delta_include(&checkout.join("git").join("delta.gitconfig"))?;

    step("Pointing Claude Code at the gate");
    configure_claude_settings(&binary)?;
    // Older installs wrote the hooks to settings.local.json, with the path of a build folder.
    // They would run the gate a second time, and break at the next `cargo clean`.
    remove_hooks_from(&paths::claude_settings_local_path())?;
    smoke_test(&binary)?;

    step("Making terry runnable by name in a shell");
    match options.os {
        Os::MacOs | Os::Linux => {
            remove_old_link()?;
            link_into_brew(&binary);
        }
        // Nothing to link: rustup puts ~/.cargo/bin, where the binary is, on the user's PATH.
        Os::Windows => {}
    }
    check_on_path(&binary, options.os);

    if options.plugin {
        step("Installing the terry pane plugin from this folder");
        // Claude Code keeps a cached copy of the plugin and may not refresh it on an install,
        // so a changed plugin/ could stay unloaded. Start from no copy.
        run_claude(&["plugin", "uninstall", "terry@terry", "--keep-data"]);
        let status = claude()
            .args(["plugin", "install", "terry", "--marketplace"])
            .arg(&checkout)
            .status()
            .map_err(|error| format!("cannot run claude: {error}"))?;
        if !status.success() {
            return Err(format!("`claude plugin install` failed ({status})"));
        }
    }

    println!(
        "\nterry is set up. Start a new Claude Code session (or run /reload-plugins in an open one).\n\
         Claude's git commit and gh pr create/edit/merge now stop for your review.\n\
         To turn terry off in a folder, run `terry exclude` there in your own terminal."
    );
    Ok(())
}

/// This binary, with links resolved.
fn current_binary() -> Result<PathBuf, String> {
    env::current_exe()
        .and_then(|exe| canonical(&exe))
        .map_err(|error| format!("cannot find this terry binary: {error}"))
}

/// `path` with links resolved. On Windows, `canonicalize` puts `\\?\` in front of the path
/// (`\\?\C:\Users\...`). Claude Code's settings, git and the shells do not need it, so a path
/// with a drive letter loses it.
fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let path = path.canonicalize()?;
    let plain = path
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .map(PathBuf::from);
    Ok(plain.unwrap_or(path))
}

/// Where Homebrew links the programs it installs: `$(brew --prefix)/bin`, on `PATH` for anyone
/// who uses brew from a shell, bash or zsh. None without Homebrew.
fn brew_bin_dir() -> Option<PathBuf> {
    let output = Command::new("brew")
        .arg("--prefix")
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let prefix = String::from_utf8(output.stdout).ok()?;
    let prefix = prefix.trim();
    (!prefix.is_empty()).then(|| Path::new(prefix).join("bin"))
}

/// Links `$(brew --prefix)/bin/terry` to `binary`. A link that cannot be made is a note, not an
/// error: the gate and the pane work without it.
fn link_into_brew(binary: &Path) {
    let Some(dir) = brew_bin_dir() else {
        println!("  skipped: no Homebrew, so no link in its bin folder");
        return;
    };
    match link_binary(&dir, binary) {
        Ok(line) => println!("  {line}"),
        Err(error) => println!("  skipped: {error}"),
    }
}

/// What is at `<folder>/terry`, for the link `install` makes there to the terry binary.
#[derive(Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Nothing.
    Missing,
    /// A link to the binary.
    Ours,
    /// A link to a file that is gone, such as a binary `cargo uninstall` removed.
    Dangling,
    /// A file, or a link to another file: not terry's to change.
    Other,
}

pub fn link_state(link: &Path, binary: &Path) -> LinkState {
    let Ok(meta) = fs::symlink_metadata(link) else {
        return LinkState::Missing;
    };
    if !meta.file_type().is_symlink() {
        return LinkState::Other;
    }
    match (link.canonicalize(), binary.canonicalize()) {
        (Ok(target), Ok(binary)) if target == binary => LinkState::Ours,
        (Err(_), _) => LinkState::Dangling,
        _ => LinkState::Other,
    }
}

/// Links `<dir>/terry` to `binary`. A dangling link there is replaced; a file, or a link to
/// another file, stays. Returns the line to print.
pub fn link_binary(dir: &Path, binary: &Path) -> Result<String, String> {
    let link = dir.join("terry");
    match link_state(&link, binary) {
        LinkState::Ours => {
            return Ok(format!(
                "ok: {} links to {}",
                link.display(),
                binary.display()
            ));
        }
        LinkState::Other => {
            return Ok(format!(
                "skipped: {} is not a link to this terry; terry left it alone",
                link.display()
            ));
        }
        LinkState::Dangling => fs::remove_file(&link)
            .map_err(|error| format!("cannot remove {}: {error}", link.display()))?,
        LinkState::Missing => {}
    }
    make_link(binary, &link).map_err(|error| format!("cannot link {}: {error}", link.display()))?;
    Ok(format!(
        "linked: {} -> {}",
        link.display(),
        binary.display()
    ))
}

#[cfg(unix)]
fn make_link(binary: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(binary, link)
}

/// Windows makes a link only with admin rights or in developer mode. `terry install` makes none
/// there, but `link_binary` still builds.
#[cfg(windows)]
fn make_link(binary: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(binary, link)
}

/// Removes `<dir>/terry` when it is a link to `binary`, or a dangling link. A file, or a link to
/// another file, stays. Returns the line to print.
pub fn unlink_binary(dir: &Path, binary: &Path) -> Result<String, String> {
    let link = dir.join("terry");
    match link_state(&link, binary) {
        LinkState::Missing => Ok(format!("ok: no {}", link.display())),
        LinkState::Other => Ok(format!(
            "skipped: {} is not a link to this terry; terry left it alone",
            link.display()
        )),
        LinkState::Ours | LinkState::Dangling => {
            fs::remove_file(&link)
                .map_err(|error| format!("cannot remove {}: {error}", link.display()))?;
            Ok(format!("removed: {}", link.display()))
        }
    }
}

/// Says whether `terry`, typed in a shell, runs `binary`. Only `terry exclude` and the other
/// commands you type need that; the hooks and the pane run `binary` by its full path.
fn check_on_path(binary: &Path, os: Os) {
    let found = paths::find_on_path("terry");
    match found.as_deref().map(canonical) {
        Some(Ok(path)) if path == binary => {
            println!("  ok: `terry` in a shell runs {}", binary.display())
        }
        Some(_) => println!(
            "  note: `terry` in a shell runs {}, not {}. The hooks and the pane use the second.",
            found.as_deref().unwrap_or(binary).display(),
            binary.display()
        ),
        None => {
            let dir = binary.parent().unwrap_or(binary);
            match os {
                Os::MacOs | Os::Linux => println!(
                    "  note: `terry` is not on your PATH. The hooks and the pane work without it; to type\n\
                     \x20 `terry exclude` and the like in a shell, add this line to ~/.zshrc (zsh) or\n\
                     \x20 ~/.bash_profile (bash), then open a new terminal:\n\
                     \x20   export PATH=\"{}:$PATH\"",
                    dir.display()
                ),
                Os::Windows => println!(
                    "  note: `terry` is not on your PATH. The hooks and the pane work without it; to type\n\
                     \x20 `terry exclude` and the like in a shell, run this in PowerShell, then open a new\n\
                     \x20 terminal:\n\
                     \x20   [Environment]::SetEnvironmentVariable('Path', '{};' + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')",
                    dir.display()
                ),
            }
        }
    }
}

/// The link `~/.local/bin/terry` that older installs made. Returns true when it removed one. A
/// regular file there is not terry's, so it stays.
fn remove_old_link() -> Result<bool, String> {
    let link = paths::home_dir().join(".local").join("bin").join("terry");
    let Ok(meta) = fs::symlink_metadata(&link) else {
        return Ok(false);
    };
    if !meta.file_type().is_symlink() {
        println!(
            "  skipped: {} is a file, not a link; terry left it alone",
            link.display()
        );
        return Ok(false);
    }
    fs::remove_file(&link).map_err(|error| format!("cannot remove {}: {error}", link.display()))?;
    println!("  removed: old link {}", link.display());
    Ok(true)
}

fn step(title: &str) {
    println!("\n==> {title}");
}

fn require(program: &str) -> Result<(), String> {
    paths::find_on_path(program)
        .map(|_| ())
        .ok_or_else(|| format!("{program} is not installed"))
}

/// The tools terry checks for, with the ways to install each on `os`. Each command runs in the
/// shell of `os` (see `shell`).
fn tools(checkout: &Path, os: Os) -> Vec<Tool> {
    let cargo_delta = paths::home_dir()
        .join(".cargo")
        .join("bin")
        .join(os.exe("delta"));
    let eslint_dir = checkout.join("lint");
    let installer = |needs: &'static str, command: &str| Installer {
        needs,
        command: command.to_owned(),
    };
    let (delta, ruff, shellcheck, eslint_bin, npm_ci) = match os {
        Os::MacOs | Os::Linux => (
            vec![
                installer("brew", "brew install git-delta"),
                installer("cargo", "cargo install --locked git-delta"),
            ],
            vec![
                installer("brew", "brew install ruff"),
                installer("uv", "uv tool install ruff"),
                installer("pipx", "pipx install ruff"),
                installer("curl", "curl -LsSf https://astral.sh/ruff/install.sh | sh"),
            ],
            vec![
                installer("brew", "brew install shellcheck"),
                installer("apt-get", "sudo apt-get install -y shellcheck"),
                installer("dnf", "sudo dnf install -y ShellCheck"),
                installer("pacman", "sudo pacman -S --noconfirm shellcheck"),
            ],
            "eslint",
            format!(
                "cd {} && npm ci --no-audit --no-fund",
                shell_quote(&eslint_dir.display().to_string())
            ),
        ),
        Os::Windows => (
            vec![
                installer("winget", "winget install --exact --id dandavison.delta"),
                installer("scoop", "scoop install delta"),
                installer("cargo", "cargo install --locked git-delta"),
            ],
            vec![
                installer("uv", "uv tool install ruff"),
                installer("pipx", "pipx install ruff"),
                installer(
                    "powershell",
                    "powershell -ExecutionPolicy ByPass -c \"irm https://astral.sh/ruff/install.ps1 | iex\"",
                ),
            ],
            vec![
                installer("winget", "winget install --exact --id koalaman.shellcheck"),
                installer("scoop", "scoop install shellcheck"),
                installer("choco", "choco install -y shellcheck"),
            ],
            // npm puts a `.cmd` shim beside the shell script it makes for Unix.
            "eslint.cmd",
            // A Windows path holds no `"`, so plain double quotes are safe in cmd.
            format!(
                "cd /d \"{}\" && npm ci --no-audit --no-fund",
                eslint_dir.display()
            ),
        ),
    };
    vec![
        Tool {
            name: "delta",
            purpose: "diff colours for git and the review prompt",
            installed: paths::find_on_path("delta").is_some() || paths::is_executable(&cargo_delta),
            installers: delta,
            manual: "https://dandavison.github.io/delta/installation.html",
        },
        Tool {
            name: "ruff",
            purpose: "Python lint and format check",
            installed: paths::find_on_path("ruff").is_some(),
            installers: ruff,
            manual: "https://docs.astral.sh/ruff/installation/",
        },
        Tool {
            name: "shellcheck",
            purpose: "shell script lint",
            installed: paths::find_on_path("shellcheck").is_some(),
            installers: shellcheck,
            manual: "https://github.com/koalaman/shellcheck#installing",
        },
        Tool {
            name: "eslint fallback",
            purpose: "JS/TS lint for repos with no ESLint of their own",
            installed: paths::is_executable(
                &eslint_dir.join("node_modules").join(".bin").join(eslint_bin),
            ),
            installers: vec![installer("npm", &npm_ci)],
            manual: "install Node.js and npm, then run this again",
        },
    ]
}

/// A command that runs `line` in the shell of this OS: `sh -c` on macOS and Linux.
#[cfg(unix)]
fn shell(line: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", line]);
    command
}

/// `cmd /C` on Windows. The line goes to cmd as it is (`raw_arg`): cmd does not read the `\"`
/// that `arg` would put before each quote in it.
#[cfg(windows)]
fn shell(line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("cmd");
    command.arg("/C").raw_arg(line);
    command
}

fn ensure_tool(tool: &Tool, assume_yes: bool) {
    if tool.installed {
        println!("  ok: {}", tool.name);
        return;
    }
    let Some(installer) = tool
        .installers
        .iter()
        .find(|installer| paths::find_on_path(installer.needs).is_some())
    else {
        println!(
            "  missing: {} ({}). Install it by hand: {}",
            tool.name, tool.purpose, tool.manual
        );
        return;
    };
    let question = format!(
        "  {} ({}) is not installed. Install it with `{}`?",
        tool.name, tool.purpose, installer.command
    );
    if !confirm(&question, assume_yes) {
        println!(
            "  skipped: {}. To install it later: {}",
            tool.name, installer.command
        );
        return;
    }
    match shell(&installer.command).status() {
        Ok(status) if status.success() => println!("  installed: {}", tool.name),
        Ok(status) => println!(
            "  FAILED: {} ({status}). Try it by hand: {}",
            tool.name, installer.command
        ),
        Err(error) => println!(
            "  FAILED: {} ({error}). Try it by hand: {}",
            tool.name, installer.command
        ),
    }
}

/// Asks a yes/no question on the terminal. With no terminal to ask (Claude ran this, or CI),
/// the answer is no.
fn confirm(question: &str, assume_yes: bool) -> bool {
    if assume_yes {
        println!("{question} yes (--yes)");
        return true;
    }
    match ask(question) {
        None => {
            println!("{question} no (no terminal to ask)");
            false
        }
        Some(Err(_)) => false,
        Some(Ok(answer)) => {
            answer.trim().eq_ignore_ascii_case("y") || answer.trim().eq_ignore_ascii_case("yes")
        }
    }
}

/// Puts `question` on the terminal and reads a line. None when there is no terminal: here, no
/// `/dev/tty`, which a process with no controlling terminal cannot open.
#[cfg(unix)]
fn ask(question: &str) -> Option<std::io::Result<String>> {
    let terminal = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    let mut writer = &terminal;
    let mut answer = String::new();
    Some(
        write!(writer, "{question} [y/N] ")
            .and_then(|()| writer.flush())
            .and_then(|()| std::io::BufReader::new(&terminal).read_line(&mut answer))
            .map(|_| answer),
    )
}

/// On Windows, the terminal is stdin when stdin is a console. `CONIN$` is not used: a process
/// Claude Code starts shares Claude Code's console, so reading it would take the user's keys.
#[cfg(windows)]
fn ask(question: &str) -> Option<std::io::Result<String>> {
    use std::io::IsTerminal;
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    let mut stdout = std::io::stdout();
    let mut answer = String::new();
    Some(
        write!(stdout, "{question} [y/N] ")
            .and_then(|()| stdout.flush())
            .and_then(|()| stdin.lock().read_line(&mut answer))
            .map(|_| answer),
    )
}

fn add_delta_include(include: &Path) -> Result<(), String> {
    let include = include.display().to_string();
    let listed = Command::new("git")
        .args(["config", "--global", "--get-all", "include.path"])
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run git config: {error}"))?;
    if String::from_utf8_lossy(&listed.stdout)
        .lines()
        .any(|line| line == include)
    {
        println!("  ok: already included");
        return Ok(());
    }
    let status = Command::new("git")
        .args(["config", "--global", "--add", "include.path", &include])
        .status()
        .map_err(|error| format!("cannot run git config: {error}"))?;
    if !status.success() {
        return Err(format!(
            "`git config --global --add include.path` failed ({status})"
        ));
    }
    println!("  added: include.path = {include}");
    Ok(())
}

fn configure_claude_settings(binary: &Path) -> Result<(), String> {
    let path = paths::claude_settings_path();
    let mut settings = if path.exists() {
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("{} is not valid JSON: {error}", path.display()))?
    } else {
        json!({})
    };
    let backup = back_up(&path)?;
    configure(&mut settings, binary)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    fs::write(&path, text + "\n")
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    println!("  settings: hooks run {}", binary.display());
    if let Some(backup) = backup {
        println!("  settings backup: {}", backup.display());
    }
    Ok(())
}

fn back_up(settings: &Path) -> Result<Option<PathBuf>, String> {
    if !settings.exists() {
        return Ok(None);
    }
    let dir = paths::claude_dir().join("backups");
    fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let name = settings
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".to_owned());
    // Named after the file, so two files backed up in the same second keep separate copies.
    let backup = dir.join(format!("{name}.bak-terry-{}", stamp::utc_stamp()));
    fs::copy(settings, &backup).map_err(|error| format!("cannot back up the settings: {error}"))?;
    Ok(Some(backup))
}

/// The command a hook runs: the binary's path, quoted for a POSIX shell, and the gate. On Windows
/// the path is written with `/`: `C:/Users/me/.cargo/bin/terry.exe` runs the same in Git Bash
/// (where `\` is an escape), cmd and PowerShell, and needs no quotes without a space.
pub fn hook_command(binary: &Path, gate: &str) -> String {
    let path = binary.display().to_string();
    let path = match Os::current() {
        Os::Windows => path.replace('\\', "/"),
        Os::MacOs | Os::Linux => path,
    };
    format!("{} gate {gate}", shell_quote(&path))
}

/// True for a PreToolUse entry that runs terry: this binary's gates, or the Python scripts.
fn is_terry_hook(entry: &Value) -> bool {
    entry["hooks"].as_array().into_iter().flatten().any(|hook| {
        let command = hook["command"].as_str().unwrap_or_default();
        OLD_HOOK_SCRIPTS
            .iter()
            .any(|script| command.contains(script))
            || (command.contains("terry")
                && (command.ends_with(" gate bash") || command.ends_with(" gate edit")))
    })
}

/// Adds terry's hooks (replacing older ones) and ask rules, and keeps every other setting.
pub fn configure(settings: &mut Value, binary: &Path) -> Result<(), String> {
    let root = settings
        .as_object_mut()
        .ok_or("settings.json is not a JSON object")?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("settings.json: \"hooks\" is not an object")?;
    let pre_tool_use = hooks
        .entry("PreToolUse")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("settings.json: \"hooks.PreToolUse\" is not a list")?;
    pre_tool_use.retain(|entry| !is_terry_hook(entry));
    for (matcher, gate, timeout) in [
        (BASH_MATCHER, "bash", BASH_HOOK_TIMEOUT_SECONDS),
        (EDIT_MATCHER, "edit", EDIT_HOOK_TIMEOUT_SECONDS),
    ] {
        pre_tool_use.push(json!({
            "matcher": matcher,
            "hooks": [{"type": "command", "command": hook_command(binary, gate), "timeout": timeout}],
        }));
    }

    let ask = root
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("settings.json: \"permissions\" is not an object")?
        .entry("ask")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("settings.json: \"permissions.ask\" is not a list")?;
    ask.retain(|existing| !RETIRED_ASK_RULES.iter().any(|rule| existing == rule));
    for rule in ASK_RULES {
        if !ask.iter().any(|existing| existing == rule) {
            ask.push(json!(rule));
        }
    }
    Ok(())
}

/// Removes terry's hooks, and keeps every other setting. A `hooks` object that this empties is
/// removed too. Returns true when it removed a hook. The ask rules stay: they may be the user's
/// own, and `configure` adds one only when it is missing, so terry cannot tell who owns it.
pub fn remove_hooks(settings: &mut Value) -> bool {
    let removed = remove_terry_hooks(settings);
    if removed {
        drop_if_empty(settings, "hooks");
    }
    removed
}

fn remove_terry_hooks(settings: &mut Value) -> bool {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let Some(pre_tool_use) = hooks.get_mut("PreToolUse").and_then(Value::as_array_mut) else {
        return false;
    };
    let before = pre_tool_use.len();
    pre_tool_use.retain(|entry| !is_terry_hook(entry));
    let removed = pre_tool_use.len() != before;
    if removed && pre_tool_use.is_empty() {
        hooks.remove("PreToolUse");
    }
    removed
}

/// Removes `key` from the settings when it is an empty object, which terry's removal left behind.
fn drop_if_empty(settings: &mut Value, key: &str) {
    let Some(root) = settings.as_object_mut() else {
        return;
    };
    if root
        .get(key)
        .and_then(Value::as_object)
        .is_some_and(|object| object.is_empty())
    {
        root.remove(key);
    }
}

/// Runs the installed Bash gate once on a harmless call: it must answer with no output.
fn smoke_test(binary: &Path) -> Result<(), String> {
    let mut child = Command::new(binary)
        .args(["gate", "bash"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run the gate: {error}"))?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(SMOKE_TEST_CALL.as_bytes())
        .map_err(|error| format!("cannot talk to the gate: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("the gate did not finish: {error}"))?;
    if !output.status.success() || !output.stdout.is_empty() {
        return Err(format!(
            "the gate answered a plain `ls` ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        ));
    }
    println!("  ok: the gate runs");
    Ok(())
}
