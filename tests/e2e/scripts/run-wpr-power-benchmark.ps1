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

function New-WpaEnergyExportProfile {
    param(
        [Parameter(Mandatory = $true)] [string]$SourceProfile,
        [Parameter(Mandatory = $true)] [string]$OutputProfile
    )

    [xml]$profile = Get-Content -LiteralPath $SourceProfile -Raw
    $traceLoggingNodes = @($profile.SelectNodes("//*[local-name()='TraceLoggingGraphTreeItem']"))
    $genericEventsNodes = @($profile.SelectNodes("//*[local-name()='GenericEventsGraphTreeItem']"))
    $genericEventsPresets = @($profile.SelectNodes(
        "//*[local-name()='GenericEventsGraphTreeItem']/*[local-name()='GenericEventsGraphTreeItem.HdvViewModelPreset']/*[local-name()='HdvViewModelPreset']"
    ))
    if ($traceLoggingNodes.Count -ne 1 -or $genericEventsNodes.Count -ne 1 -or $genericEventsPresets.Count -ne 1) {
        throw 'The installed TelemetryEvents WPA profile has an unsupported table layout.'
    }
    foreach ($node in $traceLoggingNodes) {
        [void]$node.ParentNode.RemoveChild($node)
    }
    foreach ($preset in $genericEventsPresets) {
        $preset.SetAttribute('Name', 'Infinite Viewer Energy Events')
        $preset.SetAttribute('InitialFilterQuery', '')
    }

    $settings = [Xml.XmlWriterSettings]::new()
    $settings.Encoding = [Text.UTF8Encoding]::new($false)
    $settings.Indent = $true
    $writer = [Xml.XmlWriter]::Create($OutputProfile, $settings)
    try {
        $profile.Save($writer)
    }
    finally {
        $writer.Dispose()
    }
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
$wpaRoot = 'C:\Program Files (x86)\Windows Kits\10\Windows Performance Toolkit'
$wpaExporter = Join-Path $wpaRoot 'wpaexporter.exe'
$wpaCatalogProfile = Join-Path $wpaRoot 'Catalog\TelemetryEvents.wpaProfile'
$wprProfile = Join-Path $PSScriptRoot 'infinite-viewer-energy.wprp'
foreach ($requiredFile in @($wpaExporter, $wpaCatalogProfile, $wprProfile)) {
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

$status = (& $wpr -status -instancename $wprInstanceName 2>&1 | Out-String)
$statusExitCode = $LASTEXITCODE
$instanceIsIdle = $status -match 'not recording|no trace profiles running|aucun enregistrement|aucun profil|n.enregistre pas'
if (-not $instanceIsIdle) {
    throw "WPR instance $wprInstanceName is already recording or its state cannot be established safely (exit $statusExitCode)."
}

$temporaryBase = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
$analysisRoot = [IO.Path]::GetFullPath((Join-Path $temporaryBase (
    'infinite-viewer-wpr-analysis-' + [Guid]::NewGuid().ToString('N')
)))
$recordRoot = Join-Path $analysisRoot 'recording'
$exportRoot = Join-Path $analysisRoot 'export'
$monitorStopPath = Join-Path $analysisRoot 'stop-process-monitor'
$processSnapshotPath = Join-Path $analysisRoot 'process-ids.json'
if (-not $analysisRoot.StartsWith($temporaryBase, [StringComparison]::OrdinalIgnoreCase) -or
    -not [IO.Path]::GetFileName($analysisRoot).StartsWith('infinite-viewer-wpr-analysis-', [StringComparison]::Ordinal)) {
    throw 'Refusing to create WPR data outside the Windows temporary directory.'
}
New-Item -ItemType Directory -Path $recordRoot, $exportRoot | Out-Null
$rawTrace = Join-Path $recordRoot 'power.etl'
$wpaProfile = Join-Path $analysisRoot 'infinite-viewer-energy-export.wpaProfile'

try {
New-WpaEnergyExportProfile -SourceProfile $wpaCatalogProfile -OutputProfile $wpaProfile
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
        '-start', $recordingProfileArgument, '-filemode', '-recordtempto', $recordRoot,
        '-instancename', $wprInstanceName
    )
    $traceStarted = $true
    $traceStartedUnixMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $processMonitor = Start-Job -ArgumentList $monitorStopPath, $processSnapshotPath, $traceStartedUnixMs -ScriptBlock {
        param($StopPath, $SnapshotPath, $TraceStartedUnixMs)
        $ids = [Collections.Generic.HashSet[int]]::new()
        while (-not (Test-Path -LiteralPath $StopPath)) {
            try {
                $rows = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CreationDate)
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
            }
            catch {}
            Start-Sleep -Milliseconds 250
        }
        $orderedIds = @($ids | Sort-Object)
        $json = ConvertTo-Json -InputObject $orderedIds -Compress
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
            }
        }
    }
}

    if (-not $traceStopped -or -not (Test-Path -LiteralPath $rawTrace -PathType Leaf)) {
        throw 'WPR did not produce a stopped trace.'
    }
    if ($workloadExitCode -ne 0) {
        throw "The workstation workload failed with exit code $workloadExitCode."
    }
    if (-not (Test-Path -LiteralPath $processSnapshotPath -PathType Leaf)) {
        throw 'The WPR process-tree monitor did not produce a snapshot.'
    }

    Invoke-Checked -Executable $wpaExporter -Arguments @(
        '-i', $rawTrace,
        '-profile', $wpaProfile,
        '-outputfolder', $exportRoot,
        '-prefix', 'power_',
        '-delimiter', ',',
        '-outputformat', 'CSV'
    )

    if (-not $recordRoot.StartsWith($analysisRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Refusing to remove an unverified WPR recording directory.'
    }
    Remove-Item -LiteralPath $recordRoot -Recurse -Force

    Invoke-Checked -Executable 'node.exe' -Arguments @(
        (Join-Path $PSScriptRoot 'write-wpr-energy-report.mjs'),
        '--csv-directory', $exportRoot,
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
