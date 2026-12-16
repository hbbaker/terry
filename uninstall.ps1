# Undo .\install.ps1, so terry can be installed again from scratch.
#
#   .\uninstall.ps1           remove terry's settings, plugin, delta include and binary
#   .\uninstall.ps1 --purge   also remove the exclude list and the saved diffs
#
# If Windows refuses to run scripts, run it as:
#
#   powershell -ExecutionPolicy Bypass -File .\uninstall.ps1
#
# It runs `terry uninstall` (see src/install.rs), then removes the binary that `cargo install`
# made in ~\.cargo\bin. Safe to run again. It keeps the lint tools and delta that install.ps1
# added, and this checkout. This is the Windows twin of uninstall.sh, less the links that
# install.sh makes on macOS and Linux: there are none on Windows.

$ErrorActionPreference = 'Stop'

$Repo = $PSScriptRoot

# Where `cargo install` puts binaries, as install.ps1 finds it.
if ($env:CARGO_INSTALL_ROOT) {
    $CargoRoot = $env:CARGO_INSTALL_ROOT
} elseif ($env:CARGO_HOME) {
    $CargoRoot = $env:CARGO_HOME
} else {
    $CargoRoot = Join-Path $HOME '.cargo'
}
$BinDir = Join-Path $CargoRoot 'bin'

# The terry to run `terry uninstall` with: the one on PATH, the cargo-installed one, or a build.
function Find-Terry {
    $candidates = @()
    $onPath = Get-Command terry -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($onPath) {
        $candidates += $onPath.Source
    }
    $candidates += (Join-Path $BinDir 'terry.exe')
    $candidates += (Join-Path $Repo 'target\release\terry.exe')
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
            return $candidate
        }
    }
    return $null
}

$Terry = Find-Terry
if ($Terry) {
    & $Terry uninstall @args
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
} else {
    [Console]::Error.WriteLine('terry binary not found; skipping settings, plugin and git config cleanup.')
    [Console]::Error.WriteLine('Run .\install.ps1, then .\uninstall.ps1, to clean those too.')
}

Write-Host ''
Write-Host '==> Removing the terry binary'
# Through cmd, so cargo's "not installed" message can go to nul: in Windows PowerShell, a native
# program's stderr redirected here becomes an error, which $ErrorActionPreference turns fatal.
if ((Get-Command cargo -ErrorAction SilentlyContinue)) {
    & cmd /c 'cargo uninstall terry 2>nul'
    if ($LASTEXITCODE -eq 0) {
        Write-Host '  removed: cargo-installed terry'
    } else {
        Write-Host '  ok: no cargo-installed terry'
    }
} else {
    Write-Host '  ok: no cargo, so no cargo-installed terry'
}

Write-Host ''
Write-Host 'terry is uninstalled. Run .\install.ps1 to install it again.'
