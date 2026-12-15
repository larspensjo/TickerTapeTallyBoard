#Requires -Version 7

param(
    [string]$Runner = (Join-Path $PSScriptRoot 'spike-run-window.ps1')
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$failures = 0

function Assert-Case([string]$Case, [string]$Name, [bool]$Passed, [string]$Found) {
    if ($Passed) {
        Write-Host "ok ${Case}: $Name"
    }
    else {
        Write-Host "FAIL ${Case}: $Name (found $Found)"
        $script:failures += 1
    }
}

function Convert-LegacyRunnerToDryRun([string]$Source) {
    # The original has no -DataDir or -DryRun. In its temporary copy, redirect
    # $Data to the case directory and remove both probe launches and the unused
    # public probe arguments before running.
    $rewrites = [ordered]@{
        '(?m)^\$Data = "[^"\r\n]+"(?=\r?$)' = '$Data = $PSScriptRoot'
        '(?m)^    \$pub = @\(''-NoProfile'', ''-File'', ''scripts/probe-out-of-hours-quotes\.ps1'', [^\r\n]+\r?\n    if \(\$CompareYahoo\) \{ \$pub \+= ''-CompareYahoo'' \}\r?\n' = ''
        '(?m)^    & pwsh @pub \*> \(Join-Path \$Data "console-\$Label-public\.txt"\)(?=\r?$)' = '    Note "DRYRUN probes skipped"; $LASTEXITCODE = 0'
        '(?m)^    & pwsh -NoProfile -File scripts/probe-out-of-hours-quotes\.ps1 [^\r\n]+(?=\r?$)' = '    $LASTEXITCODE = 0'
    }
    foreach ($pattern in $rewrites.Keys) {
        $found = [regex]::Matches($Source, $pattern)
        if ($found.Count -ne 1) {
            throw 'Legacy runner did not match the expected data path and two probe launches.'
        }
        $match = $found[0]
        $Source = $Source.Remove($match.Index, $match.Length).Insert($match.Index, $rewrites[$pattern])
    }
    if ($Source -match '&\s*pwsh\b|probe-out-of-hours-quotes\.ps1') {
        throw 'Legacy runner still contains a probe reference or pwsh invocation after rewriting.'
    }
    return $Source
}

function Invoke-DryRunner([string]$RunnerPath, [string]$Label, [string]$DataDir, [string[]]$DryRunArgs, [switch]$Late) {
    $now = Get-Date
    if ($Late) {
        $startAt = $now.AddMinutes(-1)
        $deadline = $now.AddMinutes(-2)
    }
    else {
        $startAt = $now.AddSeconds(5)
        $deadline = $now.AddMinutes(2)
    }
    $startText = $startAt.ToString('o', [cultureinfo]::InvariantCulture)
    $deadlineText = $deadline.ToString('o', [cultureinfo]::InvariantCulture)
    & $pwsh -NoProfile -NonInteractive -File $RunnerPath -Label $Label -StartAt $startText -Deadline $deadlineText @DryRunArgs `
        1> (Join-Path $DataDir 'runner-stdout.txt') 2> (Join-Path $DataDir 'runner-stderr.txt')
    return $LASTEXITCODE
}

function Invoke-CheckCase([string]$Case, [switch]$Late, [switch]$Rerun) {
    $directoryName = "spike-run-window-$([guid]::NewGuid())"
    $dataDir = Join-Path $tempRoot $directoryName
    $label = 'check'

    try {
        $null = [IO.Directory]::CreateDirectory($dataDir)
        $runnerPath = $Runner
        $dryRunArgs = @('-DryRun', '-DataDir', $dataDir)
        if ($null -ne $legacySource) {
            $runnerPath = Join-Path $dataDir 'legacy-runner.ps1'
            Set-Content -LiteralPath $runnerPath -Value $legacySource -Encoding Ascii
            $dryRunArgs = @()
        }

        $exitCode = Invoke-DryRunner $runnerPath $label $dataDir $dryRunArgs -Late:$Late
        $statusPath = Join-Path $dataDir "status-$label.txt"
        $runStderr = Join-Path $dataDir "stderr-$label.txt"
        $messages = @(if (Test-Path -LiteralPath $statusPath) {
            (Get-Content -LiteralPath $statusPath) -creplace '^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}  ', ''
        })
        $statusSummary = if ($messages.Count) { $messages -join ' | ' } else { 'no status lines' }
        if ($Rerun) {
            if ($exitCode -ne 0 -or $messages[-1] -cne 'DONE') {
                throw "First run exited $exitCode with $statusSummary"
            }
            Add-Content -LiteralPath $runStderr -Value 'Error from a previous run'
            $exitCode = Invoke-DryRunner $runnerPath $label $dataDir $dryRunArgs
            $secondRun = @(Get-Content -LiteralPath $statusPath | Select-Object -Skip $messages.Count)
            Assert-Case $Case 'no error notice in second status block' `
                ($exitCode -eq 0 -and $secondRun[-1] -clike '*  DONE' -and -not ($secondRun -clike '*  ERRORS see *')) `
                "exit $exitCode, status: $($secondRun -join ' | ')"
            return
        }

        $dryRun = [array]::IndexOf($messages, 'DRYRUN probes skipped')
        $released = [array]::IndexOf($messages, 'KEEPAWAKE RELEASED')

        if ($Late) {
            Assert-Case $Case 'exit code' ($exitCode -eq 3) $exitCode
            Assert-Case $Case 'late start skipped' ([bool]($messages -clike 'SKIPPED late:*')) $statusSummary
            Assert-Case $Case 'dry run did not reach probes' ($dryRun -eq -1) $statusSummary
            Assert-Case $Case 'keep-awake released' ($released -ge 0) $statusSummary
        }
        else {
            $armingHold = [array]::IndexOf($messages, 'KEEPAWAKE HELD')
            $sleepNote = [array]::IndexOf($messages, 'SLEEP none detected between arming and start')
            $startHold = [array]::LastIndexOf($messages, 'KEEPAWAKE HELD')
            Assert-Case $Case 'keep-awake held at arming' ($armingHold -ge 0 -and ($sleepNote -eq -1 -or $armingHold -lt $sleepNote)) $statusSummary
            Assert-Case $Case 'no sleep detected' ($sleepNote -gt $armingHold) $statusSummary
            Assert-Case $Case 'keep-awake held at start' ($startHold -gt $sleepNote -and $startHold -gt $armingHold) $statusSummary
            Assert-Case $Case 'dry run skipped probes' ($dryRun -gt $startHold) $statusSummary
            Assert-Case $Case 'keep-awake released' ($released -gt $dryRun) $statusSummary
            Assert-Case $Case 'no keep-awake failure' (-not ($messages -clike '*KEEPAWAKE FAILED*')) $statusSummary
            Assert-Case $Case 'exit code' ($exitCode -eq 0) $exitCode

            $armingSeparator = '^run {0} armed \d{{4}}-\d{{2}}-\d{{2}}T\d{{2}}:\d{{2}}:\d{{2}}\r?\n\z' -f [regex]::Escape($label)
            $stderrSummary = @(foreach ($path in @($runStderr, (Join-Path $dataDir 'runner-stderr.txt'))) {
                if (Test-Path -LiteralPath $path) {
                    $file = Get-Item -LiteralPath $path
                    if ($file.Length -eq 0) { continue }
                    if ($path -eq $runStderr -and (Get-Content -Raw -LiteralPath $path) -cmatch $armingSeparator) { continue }
                    "$($file.Name) ($($file.Length) bytes)"
                }
            })
            Assert-Case $Case 'stderr empty' ($stderrSummary.Count -eq 0) ($stderrSummary -join ', ')
        }
        Assert-Case $Case 'done is last line' ($messages.Count -gt 0 -and $messages[-1] -ceq 'DONE') $statusSummary
    }
    catch {
        Assert-Case $Case 'runner completed' $false $_.Exception.Message
    }
    finally {
        try {
            if (Test-Path -LiteralPath $dataDir) {
                $directory = Get-Item -LiteralPath $dataDir
                if ([IO.Path]::GetRelativePath($tempRoot, $directory.FullName) -cne $directoryName -or
                    ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                    throw "Unexpected temporary directory: $($directory.FullName)"
                }
                Remove-Item -LiteralPath $directory.FullName -Recurse -Force
            }
        }
        catch {
            Assert-Case $Case 'temporary directory removed' $false $_.Exception.Message
        }
    }
}

try {
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    $pwsh = Join-Path $PSHOME 'pwsh.exe'
    $Runner = (Resolve-Path -LiteralPath $Runner).ProviderPath
    $parseErrors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($Runner, [ref]$null, [ref]$parseErrors)
    if ($parseErrors.Count) { throw ($parseErrors.Message -join ' | ') }
    $parameterNames = $ast.ParamBlock.Parameters | ForEach-Object { $_.Name.VariablePath.UserPath }
    $legacySource = $null
    if ($parameterNames -notcontains 'DryRun' -or $parameterNames -notcontains 'DataDir') {
        $legacySource = Convert-LegacyRunnerToDryRun $ast.Extent.Text
    }

    Invoke-CheckCase 'short window'
    Invoke-CheckCase 'late start' -Late
    if ($null -eq $legacySource) {
        Invoke-CheckCase 'clean rerun reports no errors' -Rerun
    }
}
catch {
    Assert-Case 'setup' 'runner is usable' $false $_.Exception.Message
}

if ($failures -gt 0) {
    Write-Host "CHECK FAILED $failures"
    exit 1
}
Write-Host 'CHECK PASSED'
exit 0
