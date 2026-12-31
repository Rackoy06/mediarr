#Requires -Version 7
<#
.SYNOPSIS
Preliminary Windows measurements of a release binary. See docs/PERFORMANCE.md.
.DESCRIPTION
Runs with the default 60 second idle sample are short runs, not the 15 minute sample that
the performance budget requires.
#>
param(
    [Parameter(Mandatory)][string]$Binary,
    [int]$Starts = 20,
    [int]$IdleSeconds = 60,
    [int]$Requests = 2000
)
$ErrorActionPreference = 'Stop'
$Binary = (Resolve-Path -LiteralPath $Binary).ProviderPath
$config = [IO.Directory]::CreateTempSubdirectory('mediarr-baseline-').FullName
$client = [Net.Http.HttpClient]::new()
$client.Timeout = [TimeSpan]::FromSeconds(5)
$init = [Diagnostics.ProcessStartInfo]::new($Binary, 'init')
$init.UseShellExecute = $false
$init.Environment['MEDIARR_CONFIG_DIR'] = $config

function Assert-Healthy {
    $body = $client.GetStringAsync($script:url).GetAwaiter().GetResult()
    if ($body -cne '{"status":"ok"}') { throw "unexpected health response: $body" }
}
function Stop-Server($Process) {
    if (-not $Process.HasExited) { $Process.Kill(); $Process.WaitForExit() }
    $Process.Dispose()
}

# Returns a healthy server and its startup time, or stops the process and throws.
function Start-Server {
    # Set only on the child, so the caller's environment is left alone.
    $start = [Diagnostics.ProcessStartInfo]::new($Binary)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.Environment['MEDIARR_CONFIG_DIR'] = $config
    $start.Environment['MEDIARR_BIND'] = '127.0.0.1:0'
    $start.RedirectStandardError = $true
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($start)
    try {
        # Waiting for the log line avoids polling: Windows delays a refused connection
        # by about half a second, which would swamp the startup time.
        do {
            $line = $process.StandardError.ReadLineAsync()
            if (-not $line.Wait([math]::Max(0, 10000 - $watch.ElapsedMilliseconds))) { throw 'server did not start' }
            if ($null -eq $line.Result) { throw 'server exited before listening' }
        } until ($line.Result -match 'Mediarr is listening.* address=(\S+)')
        $script:url = "http://$($Matches[1])/api/v1/health"
        Assert-Healthy
    }
    catch {
        Stop-Server $process
        throw
    }
    $process, $watch.Elapsed.TotalMilliseconds
}
function Get-Percentile([double[]]$Values, [double]$Percent) {
    $sorted = $Values | Sort-Object
    [math]::Round($sorted[[math]::Max(0, [math]::Ceiling($Percent / 100 * $sorted.Count) - 1)], 2)
}

$process = $null
try {
    $initialize = [Diagnostics.Process]::Start($init)
    $initialize.WaitForExit()
    if ($initialize.ExitCode -ne 0) { throw 'init failed' }
    $times = foreach ($i in 1..$Starts) {
        $process, $milliseconds = Start-Server
        $milliseconds
        Stop-Server $process
    }
    "startup ms, first run: $([math]::Round($times[0], 1))"
    $warm = $times | Select-Object -Skip 1
    "startup ms, $($warm.Count) later runs: median $(Get-Percentile $warm 50), min $(Get-Percentile $warm 0), max $(Get-Percentile $warm 100)"

    $process = $null
    $process, $null = Start-Server
    Start-Sleep -Seconds 5
    $process.Refresh(); $cpu = $process.TotalProcessorTime; $watch = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $IdleSeconds
    $process.Refresh()
    $percent = ($process.TotalProcessorTime - $cpu).TotalSeconds / $watch.Elapsed.TotalSeconds * 100
    "idle CPU over $IdleSeconds s: $([math]::Round($percent, 3))% of one logical CPU, $([math]::Round($percent / [Environment]::ProcessorCount, 3))% of host"
    "idle working set MiB: $([math]::Round($process.WorkingSet64 / 1MB, 1)); private MiB: $([math]::Round($process.PrivateMemorySize64 / 1MB, 1))"

    $latency = foreach ($i in 1..$Requests) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        Assert-Healthy
        $watch.Elapsed.TotalMilliseconds
    }
    "liveness ms, $Requests sequential requests on one connection: p50 $(Get-Percentile $latency 50), p95 $(Get-Percentile $latency 95), p99 $(Get-Percentile $latency 99)"
    $process.Refresh()
    "peak working set MiB: $([math]::Round($process.PeakWorkingSet64 / 1MB, 1))"
}
finally {
    if ($process) { try { Stop-Server $process } catch [InvalidOperationException] { } }
    $client.Dispose()
    # Only the files Mediarr creates; the non-recursive delete fails if there are others.
    foreach ($name in 'mediarr.db', 'mediarr.db-wal', 'mediarr.db-shm', 'mediarr.lock') {
        [IO.File]::Delete([IO.Path]::Combine($config, $name))
    }
    [IO.Directory]::Delete($config)
}
"release binary bytes: $((Get-Item -LiteralPath $Binary).Length)"
