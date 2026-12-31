# Helpers for check.ps1. Nothing here deletes files.

function Test-ReparsePoint([string]$Path) {
    [bool]([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint)
}

# Rejects a path when it, or any existing parent, is a junction, symlink or other reparse point.
function Assert-NoReparsePoint {
    param([Parameter(Mandatory)][string]$Path)
    for ($current = $Path; $current; $current = [IO.Path]::GetDirectoryName($current)) {
        if (([IO.File]::Exists($current) -or [IO.Directory]::Exists($current)) -and (Test-ReparsePoint $current)) {
            throw "'$current' is a link or other reparse point, which this script does not follow."
        }
    }
}

# Copies a file or directory to a destination that must not exist. Names are taken literally.
function Copy-SourceItem {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination,
        [string[]]$Exclude = @()
    )
    if (Test-ReparsePoint $Source) {
        throw "'$Source' is a link or other reparse point, which this script does not copy."
    }
    if ([IO.File]::Exists($Source)) {
        [IO.File]::Copy($Source, $Destination, $false)
        # Cargo compares file times and runs share its cache, so an older file restored
        # in the project would otherwise look unchanged and leave stale build output.
        [IO.File]::SetLastWriteTimeUtc($Destination, [DateTime]::UtcNow)
        return
    }
    [IO.Directory]::CreateDirectory($Destination) | Out-Null
    foreach ($item in [IO.DirectoryInfo]::new($Source).EnumerateFileSystemInfos()) {
        if ($item -is [IO.DirectoryInfo] -and $item.Name -in $Exclude) { continue }
        Copy-SourceItem $item.FullName ([IO.Path]::Combine($Destination, $item.Name)) $Exclude
    }
}

# Runs independent commands at the same time, reports all of them and throws if any did not succeed.
# A gate is @{ Directory; Command = program, arguments...; Target = optional Cargo target directory }.
function Invoke-Gates {
    param([Parameter(Mandatory)][object[]]$Gates)
    $results = @($Gates | ForEach-Object -ThrottleLimit 4 -Parallel {
        $gate = $_
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $code = 127
        $output = ''
        try {
            $ErrorActionPreference = 'Stop'
            $PSNativeCommandUseErrorActionPreference = $false
            Set-Location -LiteralPath $gate.Directory
            $application = @(Get-Command -Name $gate.Command[0] -CommandType Application)[0]
            # Keep an array even for one argument: splatting a string passes its characters.
            $arguments = @($gate.Command | Select-Object -Skip 1)
            if ($gate.Target) {
                $arguments = @($arguments[0], '--target-dir', $gate.Target) + @($arguments | Select-Object -Skip 1)
            }
            $ErrorActionPreference = 'Continue'
            $global:LASTEXITCODE = $null
            $output = & $application.Source @arguments 2>&1 | Out-String
            if ($null -ne $LASTEXITCODE) { $code = $LASTEXITCODE }
        }
        catch {
            $output += "$_"
        }
        [pscustomobject]@{
            Name = $gate.Command -join ' '; Code = $code
            Seconds = [math]::Round($watch.Elapsed.TotalSeconds, 1); Output = $output
        }
    })
    foreach ($result in $results) {
        "`n=== $($result.Name) (exit $($result.Code), $($result.Seconds) s)"
        $result.Output.TrimEnd()
    }
    $failed = @($results | Where-Object Code -ne 0)
    if ($failed -or $results.Count -ne $Gates.Count) {
        throw "Failed gates: $($failed.Name -join '; ') ($($results.Count) of $($Gates.Count) reported)"
    }
}

Export-ModuleMember -Function Assert-NoReparsePoint, Copy-SourceItem, Invoke-Gates
