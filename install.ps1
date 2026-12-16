# Set up terry on this Windows machine from this checkout. Safe to run again after a pull.
#
#   .\install.ps1               everything; asks before it installs a missing lint tool
#   .\install.ps1 --yes         install missing lint tools and delta without asking
#   .\install.ps1 --no-plugin   skip the Claude Code pane plugin
#
# If Windows refuses to run scripts, run it as:
#
#   powershell -ExecutionPolicy Bypass -File .\install.ps1
#
# It installs the terry binary with `cargo install`, into ~\.cargo\bin, then runs `terry install`,
# which does the rest: see src/install.rs. The hooks and the pane run the binary by its full path.
# rustup puts ~\.cargo\bin on your PATH, so `terry exclude` and the like work in a new terminal;
# `terry install` says what to do when it is not. This is the Windows twin of install.sh.

$ErrorActionPreference = 'Stop'

$Repo = $PSScriptRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    [Console]::Error.WriteLine('ERROR: cargo is not installed. Install Rust from https://rustup.rs, then run this again.')
    exit 1
}

Write-Host '==> Installing the terry binary with cargo'
& cargo install --path $Repo --locked --force --quiet
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

# Where `cargo install` puts binaries, as install.sh finds it.
if ($env:CARGO_INSTALL_ROOT) {
    $CargoRoot = $env:CARGO_INSTALL_ROOT
} elseif ($env:CARGO_HOME) {
    $CargoRoot = $env:CARGO_HOME
} else {
    $CargoRoot = Join-Path $HOME '.cargo'
}
$Terry = Join-Path (Join-Path $CargoRoot 'bin') 'terry.exe'

& $Terry install @args
exit $LASTEXITCODE
