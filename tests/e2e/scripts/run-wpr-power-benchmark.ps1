[CmdletBinding()]
param(
    [string]$WorkspaceRoot = '',
    [string]$ExpectedGitSha = '',
    [string]$Machine = '',
    [string]$BenchmarkOutput = '',
    [string]$EnergyOutput = '',
    [string]$WprExecutable = ''
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)] [string]$Executable,
        [Parameter(Mandatory = $true)] [string[]]$Arguments
    )

    $previousErrorActionPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & $Executable @Arguments
        $exitCode = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previousErrorActionPreference
    }
    if ($exitCode -ne 0) {
        throw "$Executable failed with exit code $exitCode"
    }
}

function Test-ProjectEventCollectorIsRunning {
    param(
        [Parameter(Mandatory = $true)] [string]$Logman,
        [Parameter(Mandatory = $true)] [string]$CollectorName
    )

    $previousErrorActionPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & $Logman query $CollectorName -ets 2>&1 | Out-Null
        $exitCode = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previousErrorActionPreference
    }
    return $exitCode -eq 0
}

function Stop-ProjectEventCollector {
    param(
        [Parameter(Mandatory = $true)] [string]$Logman,
        [Parameter(Mandatory = $true)] [string]$CollectorName
    )

    if (-not (Test-ProjectEventCollectorIsRunning -Logman $Logman -CollectorName $CollectorName)) {
        return
    }
    Write-Warning "Stopping orphaned project ETW collector: $CollectorName"
    Invoke-Checked -Executable $Logman -Arguments @('stop', $CollectorName, '-ets')
}

function Resolve-ArtifactOutput {
    param(
        [Parameter(Mandatory = $true)] [string]$Workspace,
        [Parameter(Mandatory = $true)] [AllowEmptyString()] [string]$ConfiguredPath,
        [Parameter(Mandatory = $true)] [string]$DefaultRelativePath
    )

    $candidate = if ($ConfiguredPath) { $ConfiguredPath } else { $DefaultRelativePath }
    $resolved = if ([IO.Path]::IsPathRooted($candidate)) {
        [IO.Path]::GetFullPath($candidate)
    }
    else {
        [IO.Path]::GetFullPath((Join-Path $Workspace $candidate))
    }
    $artifactRoot = [IO.Path]::GetFullPath((Join-Path $Workspace 'artifacts')).TrimEnd('\') + '\'
    if (-not $resolved.StartsWith($artifactRoot, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'WPR outputs must remain below the workspace artifacts directory.'
    }
    return $resolved
}

function Resolve-WprExecutable {
    param(
        [Parameter(Mandatory = $true)] [AllowEmptyString()] [string]$ConfiguredPath
    )

    $candidate = if ($ConfiguredPath) {
        $ConfiguredPath
    }
    elseif ($env:INFINITE_VIEWER_WPR_PATH) {
        $env:INFINITE_VIEWER_WPR_PATH
    }
    else {
        Join-Path $env:SystemRoot 'System32\wpr.exe'
    }
    $command = Get-Command -Name $candidate -CommandType Application -ErrorAction Stop
    $resolved = [IO.Path]::GetFullPath($command.Source)
    if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) {
        throw "Windows Performance Recorder is missing: $resolved"
    }
    return $resolved
}

if ($env:OS -ne 'Windows_NT') {
    throw 'The WPR Power benchmark is Windows-only.'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run the WPR Power benchmark from an elevated Windows shell.'
}

$workspace = if ($WorkspaceRoot) {
    [IO.Path]::GetFullPath($WorkspaceRoot)
}
else {
    [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..'))
}
Set-Location -LiteralPath $workspace
$actualSha = (& git rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $actualSha -notmatch '^[0-9a-f]{40}$') {
    throw 'The WPR Power benchmark requires a full git SHA.'
}
if ($ExpectedGitSha -and $actualSha -ne $ExpectedGitSha) {
    throw "Expected SHA $ExpectedGitSha, received $actualSha."
}
if ((& git status --porcelain).Count -ne 0) {
    throw 'The WPR Power benchmark requires a clean worktree.'
}
$machineIdentity = if ($Machine) {
    $Machine.Trim()
}
elseif ($env:INFINITE_VIEWER_BENCH_MACHINE) {
    $env:INFINITE_VIEWER_BENCH_MACHINE.Trim()
}
else {
    ''
}
if (-not $machineIdentity) {
    throw 'Set -Machine or INFINITE_VIEWER_BENCH_MACHINE to a controlled workstation identity.'
}
$shortSha = $actualSha.Substring(0, 7)
$benchmarkPath = Resolve-ArtifactOutput -Workspace $workspace -ConfiguredPath $BenchmarkOutput `
    -DefaultRelativePath "artifacts\benchmarks\native-pan-zoom-60s-windows-$shortSha-wpr.json"
$energyPath = Resolve-ArtifactOutput -Workspace $workspace -ConfiguredPath $EnergyOutput `
    -DefaultRelativePath "artifacts\validation\windows-wpr-energy-$shortSha.json"

$binary = Join-Path $workspace 'target\release\infinite-viewer.exe'
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
    throw "Release E2E binary is missing: $binary"
}
$traceReporter = Join-Path $env:SystemRoot 'System32\tracerpt.exe'
$logman = Join-Path $env:SystemRoot 'System32\logman.exe'
$wprProfile = Join-Path $PSScriptRoot 'infinite-viewer-energy.wprp'
foreach ($requiredFile in @($traceReporter, $logman, $wprProfile)) {
    if (-not (Test-Path -LiteralPath $requiredFile -PathType Leaf)) {
        throw "Windows Performance Toolkit file is missing: $requiredFile"
    }
}
$wpr = Resolve-WprExecutable -ConfiguredPath $WprExecutable
$wprVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($wpr).FileVersion
if ($null -eq $wprVersion) { $wprVersion = '' }
$wprVersion = $wprVersion.Trim()
if (-not $wprVersion -or $wprVersion.Length -gt 128 -or $wprVersion -notmatch '^[A-Za-z0-9.() -]+$') {
    throw 'Windows Performance Recorder version is missing or unsafe to retain.'
}
Write-Output "WPR recorder version: $wprVersion"
$recordingProfile = 'InfiniteViewerEnergy'
$recordingProfileArgument = "$wprProfile!$recordingProfile"
$wprInstanceName = 'InfiniteViewerEnergyGate'
$eventCollectorName = 'Infinite Viewer Energy Collector'

$status = (& $wpr -status -instancename $wprInstanceName 2>&1 | Out-String)
$statusExitCode = $LASTEXITCODE
$instanceIsIdle = $status -match 'not recording|no trace profiles running|aucun enregistrement|aucun profil|n.enregistre pas'
if (-not $instanceIsIdle) {
    throw "WPR instance $wprInstanceName is already recording or its state cannot be established safely (exit $statusExitCode)."
}
Stop-ProjectEventCollector -Logman $logman -CollectorName $eventCollectorName

$temporaryBase = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
$analysisRoot = [IO.Path]::GetFullPath((Join-Path $temporaryBase (
    'infinite-viewer-wpr-analysis-' + [Guid]::NewGuid().ToString('N')
)))
$recordRoot = Join-Path $analysisRoot 'recording'
$recordingTempRoot = Join-Path $recordRoot 'staging'
$exportRoot = Join-Path $analysisRoot 'export'
$monitorStopPath = Join-Path $analysisRoot 'stop-process-monitor'
$processSnapshotPath = Join-Path $analysisRoot 'process-ids.json'
if (-not $analysisRoot.StartsWith($temporaryBase, [StringComparison]::OrdinalIgnoreCase) -or
    -not [IO.Path]::GetFileName($analysisRoot).StartsWith('infinite-viewer-wpr-analysis-', [StringComparison]::Ordinal)) {
    throw 'Refusing to create WPR data outside the Windows temporary directory.'
}
New-Item -ItemType Directory -Path $recordingTempRoot, $exportRoot | Out-Null
$rawTrace = Join-Path $recordRoot 'power.etl'
$traceCsv = Join-Path $exportRoot 'energy-events.csv'

try {
$env:INFINITE_VIEWER_E2E_BINARY = $binary
$env:INFINITE_VIEWER_BENCH_MACHINE = $machineIdentity
$env:INFINITE_VIEWER_WORKSTATION_BENCH_OUTPUT = $benchmarkPath
$traceStarted = $false
$traceStopped = $false
$traceStartedUnixMs = $null
$workloadExitCode = $null
$processMonitor = $null

try {
    Invoke-Checked -Executable $wpr -Arguments @(
        '-start', $recordingProfileArgument, '-filemode', '-recordtempto', $recordingTempRoot,
        '-instancename', $wprInstanceName
    )
    $traceStarted = $true
    $traceStartedUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $processMonitor = Start-Job -ArgumentList $monitorStopPath, $processSnapshotPath, $traceStartedUnixMs -ScriptBlock {
        param($StopPath, $SnapshotPath, $TraceStartedUnixMs)
        $ids = [Collections.Generic.HashSet[int]]::new()
        $names = [Collections.Generic.Dictionary[int, string]]::new()
        $observedByName = @{}
        while (-not (Test-Path -LiteralPath $StopPath)) {
            try {
                $rows = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CreationDate)
                foreach ($row in $rows) {
                    $normalizedName = ([string]$row.Name).ToLowerInvariant()
                    if (-not $observedByName.ContainsKey($normalizedName)) {
                        $observedByName[$normalizedName] = [Collections.Generic.HashSet[int]]::new()
                    }
                    [void]$observedByName[$normalizedName].Add([int]$row.ProcessId)
                }
                $roots = @($rows | Where-Object {
                    if ($_.Name -ine 'infinite-viewer.exe' -or $null -eq $_.CreationDate) { return $false }
                    $createdUnixMs = ([DateTimeOffset]$_.CreationDate).ToUnixTimeMilliseconds()
                    return $createdUnixMs -ge ($TraceStartedUnixMs - 5000)
                })
                foreach ($root in $roots) { [void]$ids.Add([int]$root.ProcessId) }
                do {
                    $added = $false
                    foreach ($row in $rows) {
                        if ($ids.Contains([int]$row.ParentProcessId) -and $ids.Add([int]$row.ProcessId)) {
                            $added = $true
                        }
                    }
                } while ($added)
                foreach ($row in $rows) {
                    if ($ids.Contains([int]$row.ProcessId)) {
                        $names[[int]$row.ProcessId] = [string]$row.Name
                    }
                }
            }
            catch {}
            Start-Sleep -Milliseconds 250
        }
        $processes = @($ids | Sort-Object | ForEach-Object {
            [ordered]@{ processId = [int]$_; name = $names[[int]$_] }
        })
        $sameNameIsolation = $true
        foreach ($name in @($names.Values | Sort-Object -Unique)) {
            $normalizedName = $name.ToLowerInvariant()
            foreach ($observedId in @($observedByName[$normalizedName])) {
                if (-not $ids.Contains([int]$observedId)) { $sameNameIsolation = $false }
            }
        }
        $json = ConvertTo-Json -InputObject ([ordered]@{
            processes = $processes
            sameNameIsolation = $sameNameIsolation
        }) -Compress -Depth 4
        [IO.File]::WriteAllText($SnapshotPath, $json, [Text.UTF8Encoding]::new($false))
    }

    $previousErrorActionPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & npm.cmd run test:desktop:workstation --workspace '@infinite-viewer/e2e'
        $workloadExitCode = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $previousErrorActionPreference
    }
}
finally {
    try {
        if ($null -ne $processMonitor) {
            [IO.File]::WriteAllText($monitorStopPath, 'stop', [Text.UTF8Encoding]::new($false))
            if (-not (Wait-Job -Job $processMonitor -Timeout 10)) {
                Stop-Job -Job $processMonitor
            }
            Receive-Job -Job $processMonitor | Out-Null
            Remove-Job -Job $processMonitor -Force
        }
    }
    finally {
        if ($traceStarted) {
            $previousErrorActionPreference = $ErrorActionPreference
            try {
                $ErrorActionPreference = 'Continue'
                & $wpr -stop $rawTrace -skipPdbGen -compress -instancename $wprInstanceName
                $stopExitCode = $LASTEXITCODE
            }
            finally {
                $ErrorActionPreference = $previousErrorActionPreference
            }
            if ($stopExitCode -eq 0) {
                $traceStopped = $true
            }
            else {
                $previousErrorActionPreference = $ErrorActionPreference
                try {
                    $ErrorActionPreference = 'Continue'
                    & $wpr -cancel -instancename $wprInstanceName
                }
                finally {
                    $ErrorActionPreference = $previousErrorActionPreference
                }
                try {
                    Stop-ProjectEventCollector -Logman $logman -CollectorName $eventCollectorName
                }
                catch {
                    Write-Warning "Failed to stop the orphaned project ETW collector: $($_.Exception.Message)"
                }
            }
        }
    }
}

    if (-not $traceStopped -or -not (Test-Path -LiteralPath $rawTrace -PathType Leaf)) {
        throw 'WPR did not produce a stopped trace.'
    }
    if (-not (Test-Path -LiteralPath $processSnapshotPath -PathType Leaf)) {
        throw 'The WPR process-tree monitor did not produce a snapshot.'
    }

    Invoke-Checked -Executable $traceReporter -Arguments @(
        '-l', $rawTrace,
        '-o', $traceCsv,
        '-of', 'CSV',
        '-en', 'Unicode',
        '-y'
    )

    if (-not $recordRoot.StartsWith($analysisRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Refusing to remove an unverified WPR recording directory.'
    }
    Remove-Item -LiteralPath $recordRoot -Recurse -Force

    Invoke-Checked -Executable 'node.exe' -Arguments @(
        (Join-Path $PSScriptRoot 'write-wpr-energy-report.mjs'),
        '--tracerpt-csv', $traceCsv,
        '--process-snapshot', $processSnapshotPath,
        '--benchmark', $benchmarkPath,
        '--trace-started-unix-ms', [string]$traceStartedUnixMs,
        '--output', $energyPath,
        '--machine', $machineIdentity,
        '--git-sha', $actualSha,
        '--recorder-version', $wprVersion,
        '--recording-profile', $recordingProfile,
        '--recording-instance', $wprInstanceName
    )
    $energyReport = Get-Content -LiteralPath $energyPath -Raw | ConvertFrom-Json
    if ($workloadExitCode -ne 0) {
        throw "The workstation workload failed with exit code $workloadExitCode; inspect $energyPath."
    }
    if ($energyReport.energyGateClosed -ne $true) {
        throw "WPR energy gate remains open; inspect $energyPath."
    }
}
finally {
    if (-not $analysisRoot.StartsWith($temporaryBase, [StringComparison]::OrdinalIgnoreCase) -or
        -not [IO.Path]::GetFileName($analysisRoot).StartsWith('infinite-viewer-wpr-analysis-', [StringComparison]::Ordinal)) {
        throw 'Refusing to remove an unverified WPR analysis directory.'
    }
    if (Test-Path -LiteralPath $analysisRoot) {
        Remove-Item -LiteralPath $analysisRoot -Recurse -Force
    }
}

Write-Output "WPR energy gate closed: $energyPath"
