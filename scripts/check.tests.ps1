#Requires -Version 7
# Tests for gates.psm1. Creates one new temporary directory and leaves it for the system to clean up.
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/gates.psm1" -Force

$root = [IO.Path]::Combine([IO.Path]::GetTempPath(), "mediarr-gates-$([guid]::NewGuid().ToString('N'))")
[IO.Directory]::CreateDirectory($root) | Out-Null
$script:failures = 0

function Test-Case([string]$Name, [scriptblock]$Body) {
    try { & $Body; "ok    $Name" }
    catch { "FAIL  ${Name}: $_"; $script:failures++ }
}
function Assert-Throws([scriptblock]$Body, [string]$Pattern) {
    try { & $Body | Out-Null }
    catch {
        if ("$_" -notmatch $Pattern) { throw "unexpected error: $_" }
        return
    }
    throw 'expected an error'
}
$pwsh = [Environment]::ProcessPath

Test-Case 'successful gates pass' {
    Invoke-Gates @(, @{ Directory = $root; Command = $pwsh, '-NoProfile', '-Command', 'exit 0' }) | Out-Null
}
Test-Case 'a single argument is passed whole' {
    $git = Invoke-Gates @(, @{ Directory = $root; Command = 'git', '--version' }) | Out-String
    if ($git -notmatch 'git version') { throw $git }
}
Test-Case 'a non-zero exit fails' {
    Assert-Throws { Invoke-Gates @(, @{ Directory = $root; Command = $pwsh, '-NoProfile', '-Command', 'exit 3' }) } 'Failed gates'
}
Test-Case 'a missing program fails, even beside a successful gate' {
    Assert-Throws {
        Invoke-Gates @(
            @{ Directory = $root; Command = $pwsh, '-NoProfile', '-Command', 'exit 0' }
            @{ Directory = $root; Command = 'mediarr-no-such-program', 'x' }
        )
    } 'Failed gates: mediarr-no-such-program'
}
Test-Case 'a missing working directory fails' {
    Assert-Throws { Invoke-Gates @(, @{ Directory = "$root/absent"; Command = $pwsh, '-NoProfile', '-Command', 'exit 0' }) } 'Failed gates'
}
Test-Case 'wildcard characters are copied literally and excluded folders are skipped' {
    [IO.Directory]::CreateDirectory("$root/in/[a]/node_modules") | Out-Null
    [IO.File]::WriteAllText("$root/in/[a]/file[1].txt", 'x')
    [IO.File]::WriteAllText("$root/in/[a]/node_modules/skip.txt", 'x')
    Copy-SourceItem "$root/in" "$root/out" -Exclude node_modules
    if (-not [IO.File]::Exists("$root/out/[a]/file[1].txt")) { throw 'file was not copied' }
    if ([IO.Directory]::Exists("$root/out/[a]/node_modules")) { throw 'excluded folder was copied' }
}
Test-Case 'copies are stamped as new so cached build output is rechecked' {
    [IO.File]::WriteAllText("$root/dated.txt", 'x')
    [IO.File]::SetLastWriteTimeUtc("$root/dated.txt", [DateTime]::new(2000, 1, 1))
    Copy-SourceItem "$root/dated.txt" "$root/dated-copy.txt"
    if ([IO.File]::GetLastWriteTimeUtc("$root/dated-copy.txt").Year -eq 2000) { throw 'old time was kept' }
}
Test-Case 'an existing file is not overwritten' {
    [IO.File]::WriteAllText("$root/new.txt", 'new')
    [IO.File]::WriteAllText("$root/old.txt", 'old')
    Assert-Throws { Copy-SourceItem "$root/new.txt" "$root/old.txt" } 'exists'
    if ([IO.File]::ReadAllText("$root/old.txt") -ne 'old') { throw 'file changed' }
}
Test-Case 'links are rejected, both as input and as a parent' {
    [IO.Directory]::CreateDirectory("$root/outside") | Out-Null
    [IO.Directory]::CreateDirectory("$root/tree") | Out-Null
    $type = $IsWindows ? 'Junction' : 'SymbolicLink'
    New-Item -ItemType $type -Path "$root/tree/link" -Target "$root/outside" | Out-Null
    Assert-Throws { Copy-SourceItem "$root/tree" "$root/copied" } 'reparse point'
    Assert-Throws { Assert-NoReparsePoint "$root/tree/link/child" } 'reparse point'
}

if ($script:failures) { throw "$($script:failures) script test(s) failed." }
'All script tests passed.'
