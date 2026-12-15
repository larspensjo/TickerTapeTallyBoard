# Detached runner for one spike run. Waits for -StartAt, skips the run if it
# starts after -Deadline, and otherwise runs the public and holdings probes.
# -DryRun skips the probes. -DataDir sets where status, console and stderr files go.
# Keep-awake prevents idle sleep only. A closed lid, user-initiated Sleep,
# and an update restart can still interrupt the run.
#Requires -Version 7.2

param(
    [Parameter(Mandatory)] [string]$Label,
    [Parameter(Mandatory)] [datetime]$StartAt,
    [Parameter(Mandatory)] [datetime]$Deadline,
    [switch]$CompareYahoo,
    [string]$DataDir = (Join-Path $env:LOCALAPPDATA 'OutOfHoursSpikeData\ooh-ledger'),
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Note([string]$Message) {
    Add-Content -LiteralPath $Status -Value ('{0:yyyy-MM-ddTHH:mm:ss}  {1}' -f (Get-Date), $Message)
}

function Write-RunError([System.Management.Automation.ErrorRecord]$Record) {
    $message = $Record | Out-String
    if ($Stderr) {
        try {
            Add-Content -LiteralPath $Stderr -Value $message
            return
        }
        catch {
            [Console]::Error.WriteLine(($_ | Out-String))
        }
    }
    [Console]::Error.WriteLine($message)
}

function Set-KeepAwake([uint32]$Flags) {
    if ([SpikeRunWindow.NativeMethods]::SetThreadExecutionState($Flags) -eq 0) {
        throw ('SetThreadExecutionState returned 0 for flags 0x{0:X8}.' -f $Flags)
    }
}

function Get-UnbiasedInterruptTime {
    [uint64]$ticks = 0
    if (-not [SpikeRunWindow.NativeMethods]::QueryUnbiasedInterruptTime([ref]$ticks)) {
        throw 'QueryUnbiasedInterruptTime failed.'
    }
    return $ticks
}

$Status = $null
$Stderr = $null
$stderrLengthAtArming = $null
$keepAwakeHeld = $false
$checkingKeepAwake = $false
$exitCode = 0

# Catch logging errors that escape the run or its cleanup.
trap {
    Write-RunError $_
    if ($exitCode -ne 0) { exit $exitCode }
    exit 1
}

try {
    $Data = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DataDir)
    $Status = Join-Path $Data "status-$Label.txt"
    $Stderr = Join-Path $Data "stderr-$Label.txt"
    $null = [IO.Directory]::CreateDirectory($Data)
    Add-Content -LiteralPath $Stderr -Value ('run {0} armed {1:yyyy-MM-ddTHH:mm:ss}' -f $Label, (Get-Date))
    $stderrLengthAtArming = (Get-Item -LiteralPath $Stderr).Length

    $checkingKeepAwake = $true
    [uint32]$ES_CONTINUOUS = 0x80000000u
    [uint32]$ES_SYSTEM_REQUIRED = 0x00000001u
    [uint32]$keepAwakeFlags = $ES_CONTINUOUS -bor $ES_SYSTEM_REQUIRED
    Add-Type -Namespace SpikeRunWindow -Name NativeMethods -MemberDefinition @'
[DllImport("kernel32.dll")]
public static extern uint SetThreadExecutionState(uint flags);

[DllImport("kernel32.dll")]
public static extern bool QueryUnbiasedInterruptTime(out ulong ticks);
'@
    Set-KeepAwake $keepAwakeFlags
    $keepAwakeHeld = $true
    $checkingKeepAwake = $false
    Note 'KEEPAWAKE HELD'
    $armedAt = [datetime]::UtcNow
    $armedInterruptTime = Get-UnbiasedInterruptTime

    Note "WAITING pid $PID until $($StartAt.ToString('yyyy-MM-dd HH:mm')) deadline $($Deadline.ToString('yyyy-MM-dd HH:mm'))"
    while ((Get-Date) -lt $StartAt) { Start-Sleep -Seconds 20 }
    $now = Get-Date
    $wallElapsed = $now.ToUniversalTime() - $armedAt
    $awakeElapsed = [timespan]::FromTicks((Get-UnbiasedInterruptTime) - $armedInterruptTime)
    $sleepMinutes = ($wallElapsed - $awakeElapsed).TotalMinutes
    if ($sleepMinutes -ge 1) {
        Note "SLEEP about $([math]::Round($sleepMinutes)) min between arming and start"
    }
    else {
        Note 'SLEEP none detected between arming and start'
    }

    if ($now -gt $Deadline) {
        Note "SKIPPED late: started $($now.ToString('HH:mm:ss')), deadline $($Deadline.ToString('HH:mm'))"
        $exitCode = 3
    }
    else {
        Note "START $Label"
        $checkingKeepAwake = $true
        Set-KeepAwake $keepAwakeFlags
        $checkingKeepAwake = $false
        Note 'KEEPAWAKE HELD'

        if ($DryRun) {
            Note 'DRYRUN probes skipped'
        }
        else {
            Set-Location (Split-Path -Parent $PSScriptRoot)
            $probe = 'scripts/probe-out-of-hours-quotes.ps1'
            $publicArgs = @('-NoProfile', '-File', $probe, '-OutDir', '.local/logs/out-of-hours-probe',
                '-Label', "$Label-public", '-Batch')
            if ($CompareYahoo) { $publicArgs += '-CompareYahoo' }
            & pwsh @publicArgs 1> (Join-Path $Data "console-$Label-public.txt") 2>> $Stderr
            Note "public exit $LASTEXITCODE"

            $holdingsArgs = @('-NoProfile', '-File', $probe, '-SymbolFile', (Join-Path $Data 'symbols.txt'),
                '-OutDir', (Join-Path $Data 'probe'), '-Label', "$Label-holdings", '-Quiet')
            & pwsh @holdingsArgs 1> (Join-Path $Data "console-$Label-holdings.txt") 2>> $Stderr
            Note "holdings exit $LASTEXITCODE"
        }
        Note "END $Label"
    }
}
catch {
    $exitCode = if ($checkingKeepAwake) { 4 } else { 1 }
    Write-RunError $_
    if ($checkingKeepAwake) {
        Note "KEEPAWAKE FAILED: $($_.Exception.Message)"
    }
}
finally {
    try {
        if ($keepAwakeHeld) {
            try {
                Set-KeepAwake $ES_CONTINUOUS
                $releaseStatus = 'KEEPAWAKE RELEASED'
            }
            catch {
                Write-RunError $_
                $releaseStatus = "KEEPAWAKE FAILED: release failed: $($_.Exception.Message)"
                $exitCode = 4
            }
            Note $releaseStatus
        }
        if ($null -ne $stderrLengthAtArming -and (Test-Path -LiteralPath $Stderr) -and
            (Get-Item -LiteralPath $Stderr).Length -gt $stderrLengthAtArming) {
            Note "ERRORS see stderr-$Label.txt"
        }
    }
    finally {
        if ($Status) { Note 'DONE' }
    }
}

exit $exitCode
