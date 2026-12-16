# Install details

## What the installer changes

`install.sh` (macOS and Linux) and `install.ps1` (Windows) install the binary with
`cargo install` and run `terry install`. `terry install` checks the OS first, and changes only
these things outside the checkout:

| What | Change |
| --- | --- |
| Missing lint tools and delta | Installs each one only after you say yes, with whichever installer this machine has: brew, uv, pipx, apt, dnf or pacman on macOS and Linux; winget, scoop, choco, uv or pipx on Windows. `--yes` installs all of them without a question. |
| `~/.gitconfig` | Adds `include.path` for `git/delta.gitconfig`. |
| `~/.claude/settings.json` | Adds two `PreToolUse` hooks that run the terry binary, and `ask` rules for commit and `gh pr`. A backup goes to `~/.claude/backups/` first. terry writes the file back with its keys in A–Z order. |
| `~/.claude/settings.local.json` | Removes the terry hooks, if an older install wrote them there (they run a build folder path, run the gate a second time, and break at `cargo clean`). A backup goes to `~/.claude/backups/` first. Nothing else in the file changes. |
| `~/.cargo/bin/terry` | The binary, put there by `cargo install` (`terry.exe` on Windows). |
| `$(brew --prefix)/bin/terry` | A link to the binary, so `terry` works in a shell. Only on macOS and Linux, only with Homebrew, and only when nothing else is there. |
| Claude Code plugins | Installs the `terry` pane plugin from `plugin/`. It removes the installed copy first, so Claude Code does not keep a stale cached copy. |

Run the installer again after a `git pull`. Use `--no-plugin` (`./install.sh --no-plugin` or
`.\install.ps1 --no-plugin`) to skip the pane.

On Windows, `~` is your user folder (`USERPROFILE`, such as `C:\Users\you`): the settings are in
`C:\Users\you\.claude\settings.json`, and the binary is `C:\Users\you\.cargo\bin\terry.exe`.

## Where terry installs, and why

The binary goes to `~/.cargo/bin/terry` (under `$CARGO_HOME`, or `$CARGO_INSTALL_ROOT` if you set
it). Claude Code does not need that folder on your `PATH`. The gate hooks in
`~/.claude/settings.json` run the binary by its full path, and the pane plugin reads that same path
from those hooks. So the hooks and the pane always run the same terry, and a new `./install.sh`
moves both.

Only you need `terry` by name, when you type `terry exclude` or `terry status` in a shell.
`~/.cargo/bin` is on `PATH` with the Rust of rustup, but not with the Rust of Homebrew. So the
installer links `$(brew --prefix)/bin/terry` to the binary: `/opt/homebrew/bin` on Apple silicon,
`/usr/local/bin` on Intel. That folder is on `PATH` for anyone who uses brew, in bash or zsh, and it
needs no `sudo`. The installer leaves alone a file there, or a link to another program. Without
Homebrew, the last step of the installer names the line to add to `~/.zshrc` (zsh) or
`~/.bash_profile` (bash).

Older versions linked the binary into `~/.local/bin`. That folder is not on `PATH` by default on
macOS, so the pane could not run `terry` and wrongly said "terry is off in this folder". If the
pane says it cannot run `terry status`, run `./install.sh` again.

On Windows the installer makes no link. rustup puts `~\.cargo\bin` on your user `PATH`, so `terry`
works in a new terminal. When it does not, the last step of the installer gives a PowerShell line
that adds the folder to your user `PATH`.

The hooks name the binary with `/` on Windows (`C:/Users/you/.cargo/bin/terry.exe gate bash`). That
spelling runs the same in Git Bash, cmd and PowerShell, and the pane reads it from there.

## Uninstall

```sh
./uninstall.sh            # remove terry, so ./install.sh can start from scratch
./uninstall.sh --purge    # also remove the exclude list and the saved diffs
```

On Windows, run `.\uninstall.ps1` or `.\uninstall.ps1 --purge` in PowerShell.

The script reverses the install:

- It takes the terry hooks out of `~/.claude/settings.json` and `~/.claude/settings.local.json`.
  A backup of each goes to `~/.claude/backups/` first. Your other settings stay.
- It removes the delta `include.path` from `~/.gitconfig`.
- On macOS and Linux, it removes the `$(brew --prefix)/bin/terry` link (only when it points at
  terry, or at nothing), and the `~/.local/bin/terry` link that older installs made.
- It uninstalls the pane plugin and removes the binary.

It keeps the lint tools and delta (you chose to install them), this checkout, and the `ask` rules
for `git commit` and `gh pr` in `settings.json`. You may have had those rules before terry, so
delete them by hand if you want them gone.

You can run it as often as you like. A step that has nothing to do says so.

## How approval works

The approval is tied to a hash of the command, the folder and the patch. It works once and expires
after 30 minutes. If the diff changes, you review it in the pane again.

The permission prompt stays as the last check, because a plugin cannot answer it. The built-in
security plugin of Claude Code keeps permission decisions from third-party plugins.

Only the plugin writes approvals (`src/approvals.rs`), and only you change the exclude list. The
gates deny any Claude shell command or file edit that names `~/.claude/diffs/approvals` or the
config file of terry. They also deny any Claude command that runs `terry exclude` or
`terry include`. A Claude edit to the `.terry` file of a project asks, because that file can switch
lint off. This blocks the plain ways around the review. A forged approval still reaches only the
permission prompt: with the full diff, or, if it claims to come from the pane, with the pane open
again beside the prompt and a line under it that says the diff was not approved there.
