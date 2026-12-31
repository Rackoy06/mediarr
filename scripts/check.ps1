#Requires -Version 7
<#
.SYNOPSIS
Copies the source to a new scratch directory outside OneDrive and runs every native and web gate there.
.DESCRIPTION
Each run creates its own run-* directory under Scratch and never deletes or overwrites earlier ones.
Cargo output is shared between runs under Scratch/target. Remove old run directories yourself.
.PARAMETER Scratch
A directory outside the project.
.PARAMETER UpdateLocks
Resolves dependencies again and copies both lockfiles back to the project.
#>
param(
    [Parameter(Mandatory)][string]$Scratch,
    [switch]$UpdateLocks
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/gates.psm1" -Force

$project = [IO.Path]::GetFullPath("$PSScriptRoot/..")
$Scratch = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($Scratch, $PWD.ProviderPath))
$separator = [IO.Path]::DirectorySeparatorChar
if ("$Scratch$separator".StartsWith("$project$separator", [StringComparison]::OrdinalIgnoreCase)) {
    throw 'The scratch directory must be outside the project.'
}
Assert-NoReparsePoint $Scratch

$run = [IO.Path]::Combine($Scratch, "run-$([guid]::NewGuid().ToString('N'))")
$source = [IO.Path]::Combine($run, 'src')
$web = [IO.Path]::Combine($source, 'frontend')
[IO.Directory]::CreateDirectory($source) | Out-Null

foreach ($name in 'crates', 'frontend', 'Cargo.toml', 'Cargo.lock', 'clippy.toml', 'rust-toolchain.toml', 'Dockerfile') {
    $item = [IO.Path]::Combine($project, $name)
    # Lockfiles do not exist before the first dependency resolution.
    if ($UpdateLocks -and $name -eq 'Cargo.lock' -and -not [IO.File]::Exists($item)) { continue }
    Copy-SourceItem $item ([IO.Path]::Combine($source, $name)) -Exclude node_modules, dist, target
}
"Source copied to $source"

if ($UpdateLocks) {
    Invoke-Gates @(
        @{ Directory = $web; Command = 'npm', 'install', '--package-lock-only', '--no-audit', '--no-fund' }
        @{ Directory = $source; Command = 'cargo', 'generate-lockfile' }
    )
    foreach ($lock in 'Cargo.lock', 'frontend/package-lock.json') {
        $destination = [IO.Path]::Combine($project, $lock)
        Assert-NoReparsePoint $destination
        [IO.File]::Copy([IO.Path]::Combine($source, $lock), $destination, $true)
    }
}

Invoke-Gates @(
    @{ Directory = $web; Command = 'npm', 'ci', '--no-audit', '--no-fund' }
    @{ Directory = $source; Command = 'cargo', 'fetch', '--locked' }
)
Invoke-Gates @(
    @{ Directory = $web; Command = 'npm', 'run', 'check' }
    @{ Directory = $web; Command = 'npm', 'run', 'lint' }
    @{ Directory = $web; Command = 'npm', 'run', 'format:check' }
    @{ Directory = $web; Command = 'npm', 'test' }
)
Invoke-Gates @(, @{ Directory = $web; Command = 'npm', 'run', 'build' })
# Separate target directories let the builds run together instead of waiting on Cargo's lock.
$target = [IO.Path]::Combine($Scratch, 'target')
Invoke-Gates @(
    @{ Directory = $source; Command = 'cargo', 'fmt', '--all', '--check' }
    @{ Directory = $source; Target = "$target/clippy"; Command = 'cargo', 'clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings' }
    @{ Directory = $source; Target = "$target/test"; Command = 'cargo', 'test', '--workspace', '--locked' }
    @{ Directory = $source; Target = "$target/release"; Command = 'cargo', 'build', '--release', '--locked' }
)
"`nAll gates passed. Binary: $target/release/release/mediarr"
