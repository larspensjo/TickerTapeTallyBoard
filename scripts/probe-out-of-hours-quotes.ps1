<#
.SYNOPSIS
    Probes Nasdaq's public quote service for out-of-hours trades and the previous regular close.

.DESCRIPTION
    This is a live endpoint-shape probe for the out-of-hours quote spike
    (docs/spikes/OutOfHoursQuoteSpike.md). For each symbol it sends the quote
    request the app would send:

        https://api.nasdaq.com/api/quote/{SYMBOL}/info?assetclass=stocks|etf

    with the app's user agent and "Accept: application/json". It records the
    HTTP status, response time, envelope code, market status, what primaryData
    and secondaryData hold, the shape of every timestamp, isRealTime, and any
    field that could carry an offset or epoch. From each answer it works out,
    as the app would:

      - the trade (primaryData) and the close (secondaryData) in ET wall time;
      - whether the trade is newer than the close day at 16:00 ET ("fresh");
      - the session of the trade by ET time of day;
      - the trade's age at the probe, using Windows' Eastern time zone (the
        probe may use the clock; the app will not).

    Symbols are passed as "SYMBOL" (asset class stocks) or "SYMBOL:etf". The
    probe opens no ledger: deriving the holdings set is a separate, read-only
    step described in the spike document.

    Output goes to a new folder per run under -OutDir: one raw body per request,
    facts.json (per request) and aggregate.json (counts only). With -Quiet the
    console and the run log show only aggregates, never a symbol, price or
    name; use it for the holdings set, whose -OutDir must be under scratch.

    The probe is deliberately small: it stops at -MaxRequests, sends requests
    -DelaySeconds apart (or, with -Concurrency above 1, as one burst at that
    concurrency), retries nothing, and ends a sequential run at the first answer
    that can mean throttling or blocking (HTTP 401, 403, 429, 503 or 999, or a
    timeout).

.EXAMPLE
    # Public probe set, with the wrong-class, batch and Yahoo comparisons.
    pwsh -File scripts/probe-out-of-hours-quotes.ps1 -OutDir .local/logs/out-of-hours-probe -Label A -WrongClass -Batch -CompareYahoo

.EXAMPLE
    # Holdings set from a scratch file, aggregates only on the console.
    pwsh -File scripts/probe-out-of-hours-quotes.ps1 -SymbolFile <scratch>\symbols.txt -OutDir <scratch>\probe -Label M1 -Quiet
#>
#Requires -Version 7
[CmdletBinding()]
param(
    [string[]]$Symbols = @('MSFT', 'KO', 'TSM', 'BRK.B', 'BRK/B', 'BRK-B', 'QQQ:etf', 'SPY:etf'),
    # One symbol per line (same "SYMBOL[:etf]" form). Used instead of -Symbols when given.
    [string]$SymbolFile,
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    # Run name from the spike's run table (M1, M2, P, R, A, W, burst ...).
    [string]$Label = "run",
    [string]$BaseUrl = "https://api.nasdaq.com/api/quote",
    [string]$UserAgent,
    [ValidateRange(1, 4)]
    [int]$Concurrency = 1,
    [ValidateRange(1, 60)]
    [int]$DelaySeconds = 1,
    [ValidateRange(1, 80)]
    [int]$MaxRequests = 40,
    [int]$TimeoutSeconds = 20,
    # Also ask each symbol under the other asset class (S2).
    [switch]$WrongClass,
    # Also try the multi-symbol watchlist request with every symbol (S4).
    [switch]$Batch,
    # Also read Yahoo's latest 1-minute bar with pre- and post-market data (S6). Public set only.
    [switch]$CompareYahoo,
    # Aggregates only on the console and in the run log (holdings set).
    [switch]$Quiet
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
if ($SymbolFile) {
    $Symbols = @(Get-Content -LiteralPath $SymbolFile)
}
# "pwsh -File" passes a comma-separated list as one string, so split it here.
$Symbols = @($Symbols | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($Symbols.Count -eq 0) { throw "No symbols to probe." }

if ([string]::IsNullOrWhiteSpace($UserAgent)) {
    # The app's user agent is "<backend package name>/<workspace version>".
    $PackageName = (Get-Content (Join-Path $RepoRoot "backend/Cargo.toml") |
        Select-String '^name\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
    $PackageVersion = (Get-Content (Join-Path $RepoRoot "Cargo.toml") |
        Select-String '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
    $UserAgent = "$PackageName/$PackageVersion"
}

# One new folder per run; the probe never writes into an existing run folder and never deletes.
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$RunDir = Join-Path $OutDir ("{0}-{1}" -f (Get-Date).ToString("yyyyMMdd-HHmmss"), ($Label -replace '[^A-Za-z0-9_-]', '_'))
if (Test-Path -LiteralPath $RunDir) { throw "Run folder $RunDir already exists; wait a second and start again." }
New-Item -ItemType Directory -Path $RunDir | Out-Null
$LogPath = Join-Path $RunDir "probe.log"

$Eastern = [TimeZoneInfo]::FindSystemTimeZoneById("Eastern Standard Time")
$ProbeUtc = [DateTime]::UtcNow
$ProbeEt = [TimeZoneInfo]::ConvertTimeFromUtc($ProbeUtc, $Eastern)

function Write-Line {
    param([string]$Text, [switch]$Detail)
    if ($Detail -and $Quiet) { return }
    $line = "{0}  {1}" -f (Get-Date).ToString("yyyy-MM-ddTHH:mm:ss.fff"), $Text
    Write-Host $line
    Add-Content -Path $LogPath -Value $line
}

function Get-SafeName {
    param([string]$Text)
    return ($Text -replace '[^A-Za-z0-9]', '_').Trim('_').ToLowerInvariant()
}

# One HTTP GET through curl.exe. Kept as text so parallel runspaces can rebuild it.
$FetchText = @'
param($Url, $BodyPath, $UserAgent, $TimeoutSeconds)
$connect = [Math]::Min(10, $TimeoutSeconds)
$watch = [System.Diagnostics.Stopwatch]::StartNew()
$written = & curl.exe --silent --show-error --globoff --compressed `
    --max-time $TimeoutSeconds --connect-timeout $connect `
    --user-agent $UserAgent --header "Accept: application/json" `
    --output $BodyPath --write-out "%{http_code}|%{http_version}" $Url 2>&1
$watch.Stop()
$text = ($written | Out-String).Trim()
$parts = $text.Split('|')
$status = 0
if ($parts.Count -ge 2) { [void][int]::TryParse($parts[0], [ref]$status) }
@{
    Url        = $Url
    BodyPath   = $BodyPath
    StatusCode = $status
    Millis     = [int]$watch.ElapsedMilliseconds
    Transport  = if ($status -eq 0) { $text } else { "" }
    Body       = if (Test-Path $BodyPath) { Get-Content -LiteralPath $BodyPath -Raw } else { "" }
}
'@
$Fetch = [scriptblock]::Create($FetchText)

function Test-Throttled {
    param($Response)
    if ($Response.StatusCode -in 0, 401, 403, 429, 503, 999) { return $true }
    return $Response.Body -match '(?i)too many requests|rate limit|access denied'
}

# The shape of a text with its data removed: digits become 9, month names become Mon.
function Get-Form {
    param([string]$Text)
    if ($null -eq $Text) { return $null }
    $form = $Text -replace '\d', '9'
    return $form -replace '\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*\b', 'Mon'
}

# "Dec 8, 2026 3:12 AM ET" and close forms that contain such a date-time; date-only forms give 16:00.
function ConvertFrom-EtText {
    param([string]$Text)
    if ([string]::IsNullOrWhiteSpace($Text)) { return $null }
    $culture = [Globalization.CultureInfo]::InvariantCulture
    $m = [regex]::Match($Text, '([A-Z][a-z]{2})[a-z]*\.? (\d{1,2}),? (\d{4}),? (\d{1,2}):(\d{2}) ?([AP]M)')
    if ($m.Success) {
        $raw = "{0} {1} {2} {3}:{4} {5}" -f $m.Groups[1].Value, $m.Groups[2].Value, $m.Groups[3].Value, $m.Groups[4].Value, $m.Groups[5].Value, $m.Groups[6].Value
        return [datetime]::ParseExact($raw, 'MMM d yyyy h:mm tt', $culture)
    }
    $d = [regex]::Match($Text, '([A-Z][a-z]{2})[a-z]*\.? (\d{1,2}),? (\d{4})')
    if ($d.Success) {
        $raw = "{0} {1} {2}" -f $d.Groups[1].Value, $d.Groups[2].Value, $d.Groups[3].Value
        return [datetime]::ParseExact($raw, 'MMM d yyyy', $culture).AddHours(16)
    }
    return $null
}

function Get-Session {
    param([datetime]$Et)
    $minutes = $Et.Hour * 60 + $Et.Minute
    if ($minutes -ge 240 -and $minutes -lt 570) { return "pre_market" }
    if ($minutes -ge 570 -and $minutes -lt 960) { return "regular" }
    if ($minutes -ge 960 -and $minutes -lt 1200) { return "after_hours" }
    return "overnight"
}

function ConvertTo-Number {
    param($Text)
    if ($null -eq $Text) { return $null }
    $clean = ([string]$Text) -replace '[^0-9.\-]', ''
    $value = 0.0
    if ([double]::TryParse($clean, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$value)) { return $value }
    return $null
}

# Every property path in the answer whose name or value hints at an offset, epoch or venue.
function Find-Hints {
    param($Node, [string]$Path = "")
    $hits = [System.Collections.Generic.List[string]]::new()
    if ($null -eq $Node) { return $hits }
    if ($Node -is [System.Management.Automation.PSCustomObject]) {
        foreach ($p in $Node.PSObject.Properties) {
            $child = if ($Path) { "$Path.$($p.Name)" } else { $p.Name }
            if ($p.Name -match '(?i)epoch|utc|offset|timezone|unix|venue|exchange|disclaimer|source') { $hits.Add($child) }
            if ($p.Value -is [string] -and $p.Value -match '(?i)\b1[6-9]\d{8}\b|[+-]\d{2}:\d{2}$|GMT|UTC') { $hits.Add("$child=value") }
            foreach ($h in (Find-Hints $p.Value $child)) { $hits.Add($h) }
        }
    }
    elseif ($Node -is [array]) {
        for ($i = 0; $i -lt [Math]::Min($Node.Count, 3); $i++) {
            foreach ($h in (Find-Hints $Node[$i] "$Path[$i]")) { $hits.Add($h) }
        }
    }
    return $hits
}

function Get-QuoteFacts {
    param([string]$Body)
    $facts = [ordered]@{ parsed = $false }
    try { $json = $Body | ConvertFrom-Json -Depth 30 } catch { $facts.error = "not JSON"; return $facts }
    $facts.r_code = $json.status.rCode
    $facts.status_messages = @($json.status.bCodeMessage | ForEach-Object { Get-Form ($_.errorMessage) }) -join " | "
    $data = $json.data
    if ($null -eq $data) { $facts.error = "no data"; return $facts }
    $facts.parsed = $true
    $facts.data_keys = @($data.PSObject.Properties.Name) -join ","
    $facts.answered_symbol = $data.symbol
    $facts.exchange = $data.exchange
    $facts.asset_class = $data.assetClass
    $facts.is_nasdaq_listed = $data.isNasdaqListed
    $facts.market_status = $data.marketStatus
    foreach ($side in 'primaryData', 'secondaryData') {
        $block = $data.$side
        $prefix = if ($side -eq 'primaryData') { 'primary' } else { 'secondary' }
        if ($null -eq $block) { $facts["${prefix}_present"] = $false; continue }
        $facts["${prefix}_present"] = $true
        $facts["${prefix}_keys"] = @($block.PSObject.Properties.Name) -join ","
        $facts["${prefix}_price"] = ConvertTo-Number $block.lastSalePrice
        $facts["${prefix}_price_form"] = Get-Form $block.lastSalePrice
        $facts["${prefix}_change_form"] = Get-Form $block.netChange
        $facts["${prefix}_timestamp"] = $block.lastTradeTimestamp
        $facts["${prefix}_timestamp_form"] = Get-Form $block.lastTradeTimestamp
        $facts["${prefix}_is_real_time"] = $block.isRealTime
        $et = ConvertFrom-EtText $block.lastTradeTimestamp
        $facts["${prefix}_et"] = if ($et) { $et.ToString("yyyy-MM-ddTHH:mm") } else { $null }
    }
    $facts.notification_forms = @($data.notifications | ForEach-Object { $_.eventTypes | ForEach-Object { Get-Form $_.message } }) -join " | "
    $facts.hints = @(Find-Hints $data) -join ","

    # As the app would: the trade is primaryData, the baseline is secondaryData's close day.
    if ($facts.primary_et -and $facts.secondary_et) {
        $trade = [datetime]$facts.primary_et
        $close = ([datetime]$facts.secondary_et).Date.AddHours(16)
        $facts.fresh = $trade -gt $close
        $facts.trade_session = Get-Session $trade
        $facts.age_minutes = [int]($ProbeEt - $trade).TotalMinutes
        $facts.overnight_last_hour = ($facts.trade_session -eq 'overnight') -and $facts.age_minutes -le 60
        if ($facts.primary_price -and $facts.secondary_price) {
            $facts.change_percent = [Math]::Round(100 * ($facts.primary_price - $facts.secondary_price) / $facts.secondary_price, 3)
        }
    }
    return $facts
}

# --- Build the request list ---------------------------------------------------------------

$entries = foreach ($raw in $Symbols) {
    $parts = $raw.Split(':')
    $class = if ($parts.Count -ge 2 -and $parts[1] -match '(?i)^etf$') { 'etf' } else { 'stocks' }
    [pscustomobject]@{ Symbol = $parts[0].Trim(); Class = $class }
}

$requests = [System.Collections.Generic.List[object]]::new()
$index = 0
foreach ($e in $entries) {
    $index++
    $classes = @($e.Class)
    if ($WrongClass) { $classes += if ($e.Class -eq 'etf') { 'stocks' } else { 'etf' } }
    foreach ($class in $classes) {
        # Holdings bodies are named by position only, so file names carry no symbol.
        $name = if ($Quiet) { "q{0:d3}" -f $index } else { Get-SafeName $e.Symbol }
        $requests.Add([pscustomobject]@{
                Kind     = "quote"
                Index    = $index
                Symbol   = $e.Symbol
                Class    = $class
                Intended = ($class -eq $e.Class)
                Url      = ("{0}/{1}/info?assetclass={2}" -f $BaseUrl.TrimEnd('/'), [uri]::EscapeDataString($e.Symbol), $class)
                BodyPath = Join-Path $RunDir ("{0}_{1}.json" -f $name, $class)
            })
    }
}
if ($Batch) {
    $query = ($entries | ForEach-Object { "symbol=" + [uri]::EscapeDataString(("{0}|{1}" -f $_.Symbol, $_.Class).ToLowerInvariant()) }) -join "&"
    $requests.Add([pscustomobject]@{
            Kind = "batch"; Index = 0; Symbol = ""; Class = ""; Intended = $true
            Url = ("{0}/watchlist?{1}" -f $BaseUrl.TrimEnd('/'), $query)
            BodyPath = Join-Path $RunDir "batch_watchlist.json"
        })
}
if ($CompareYahoo) {
    foreach ($e in $entries) {
        $yahoo = $e.Symbol -replace '[./]', '-'
        $requests.Add([pscustomobject]@{
                Kind = "yahoo"; Index = 0; Symbol = $e.Symbol; Class = $e.Class; Intended = $true
                Url = "https://query1.finance.yahoo.com/v8/finance/chart/{0}?interval=1m&range=1d&includePrePost=true" -f [uri]::EscapeDataString($yahoo)
                BodyPath = Join-Path $RunDir ("yahoo_{0}.json" -f (Get-SafeName $e.Symbol))
            })
    }
}
if ($requests.Count -gt $MaxRequests) {
    Write-Line "request list of $($requests.Count) exceeds the cap of $MaxRequests; only the first $MaxRequests are sent"
    $requests = [System.Collections.Generic.List[object]]@($requests | Select-Object -First $MaxRequests)
}

Write-Line ("probe started label={0} symbols={1} requests={2} concurrency={3} delay={4}s user_agent={5} probe_et={6:yyyy-MM-ddTHH:mm} quiet={7}" -f `
        $Label, $entries.Count, $requests.Count, $Concurrency, $DelaySeconds, $UserAgent, $ProbeEt, [bool]$Quiet)

# --- Send ---------------------------------------------------------------------------------

$responses = [System.Collections.Generic.List[object]]::new()
$throttled = $false
if ($Concurrency -eq 1) {
    $first = $true
    foreach ($r in $requests) {
        if (-not $first) { Start-Sleep -Seconds $DelaySeconds }
        $first = $false
        $resp = & $Fetch $r.Url $r.BodyPath $UserAgent $TimeoutSeconds
        $responses.Add(@{ Request = $r; Response = $resp })
        if ($r.Kind -ne 'yahoo' -and (Test-Throttled $resp)) {
            $throttled = $true
            Write-Line ("STOP after request {0}: HTTP {1} {2}; no further requests" -f $responses.Count, $resp.StatusCode, $resp.Transport)
            break
        }
    }
}
else {
    $results = $requests | ForEach-Object -ThrottleLimit $Concurrency -Parallel {
        $f = [scriptblock]::Create($using:FetchText)
        @{ Request = $_; Response = (& $f $_.Url $_.BodyPath $using:UserAgent $using:TimeoutSeconds) }
    }
    foreach ($x in $results) {
        $responses.Add($x)
        if ($x.Request.Kind -ne 'yahoo' -and (Test-Throttled $x.Response)) { $throttled = $true }
    }
}

# --- Facts --------------------------------------------------------------------------------

$records = [System.Collections.Generic.List[object]]::new()
foreach ($x in $responses) {
    $r = $x.Request; $resp = $x.Response
    $record = [ordered]@{
        kind        = $r.Kind
        index       = $r.Index
        symbol      = $r.Symbol
        class       = $r.Class
        intended    = $r.Intended
        http_status = $resp.StatusCode
        millis      = $resp.Millis
        transport   = $resp.Transport
        body_file   = Split-Path -Leaf $r.BodyPath
    }
    if ($r.Kind -eq 'quote') {
        $facts = Get-QuoteFacts $resp.Body
        foreach ($k in $facts.Keys) { $record[$k] = $facts[$k] }
        $line = "{0} {1}: HTTP {2} {3}ms rCode {4}; status '{5}'; trade {6} ({7}); close {8}; fresh {9}; age {10} min" -f `
            $r.Symbol, $r.Class, $resp.StatusCode, $resp.Millis, $facts.r_code, $facts.market_status,
        $facts.primary_et, $facts.trade_session, $facts.secondary_et, $facts.fresh, $facts.age_minutes
        Write-Line $line -Detail
    }
    elseif ($r.Kind -eq 'batch') {
        try {
            $json = $resp.Body | ConvertFrom-Json -Depth 30
            $rows = @($json.data)
            $record.r_code = $json.status.rCode
            $record.batch_rows = $rows.Count
            $record.batch_row_keys = if ($rows.Count -gt 0) { @($rows[0].PSObject.Properties.Name) -join "," } else { "" }
        }
        catch { $record.error = "not JSON" }
        Write-Line ("batch: HTTP {0} {1}ms rCode {2}; rows {3}; keys {4}" -f $resp.StatusCode, $resp.Millis, $record.r_code, $record.batch_rows, $record.batch_row_keys)
    }
    else {
        try {
            $json = $resp.Body | ConvertFrom-Json -Depth 30
            $result = @($json.chart.result)[0]
            $closes = @(@($result.indicators.quote)[0].close)
            $stamps = @($result.timestamp)
            for ($i = $stamps.Count - 1; $i -ge 0; $i--) {
                if ($null -ne $closes[$i]) {
                    $utc = [DateTimeOffset]::FromUnixTimeSeconds([long]$stamps[$i]).UtcDateTime
                    $record.yahoo_last_price = [double]$closes[$i]
                    $record.yahoo_last_et = [TimeZoneInfo]::ConvertTimeFromUtc($utc, $Eastern).ToString("yyyy-MM-ddTHH:mm")
                    break
                }
            }
        }
        catch { $record.error = "not JSON" }
        Write-Line ("yahoo {0}: HTTP {1}; last 1m bar {2} at {3} ET" -f $r.Symbol, $resp.StatusCode, $record.yahoo_last_price, $record.yahoo_last_et) -Detail
    }
    $records.Add($record)
}

# Venue size (S6): Nasdaq's trade price against Yahoo's latest 1-minute bar for the same symbol.
if ($CompareYahoo) {
    foreach ($q in @($records | Where-Object { $_.kind -eq 'quote' -and $_.intended -and $_.primary_price })) {
        $y = $records | Where-Object { $_.kind -eq 'yahoo' -and $_.symbol -eq $q.symbol -and $_.yahoo_last_price } | Select-Object -First 1
        if ($y) {
            $q.yahoo_diff_percent = [Math]::Round(100 * ($q.primary_price - $y.yahoo_last_price) / $y.yahoo_last_price, 3)
            $q.yahoo_last_et = $y.yahoo_last_et
        }
    }
}

# --- Aggregates (no symbol, name or price) -------------------------------------------------

function Get-Median {
    param([double[]]$Values)
    if ($Values.Count -eq 0) { return $null }
    $s = @($Values | Sort-Object)
    if ($s.Count % 2 -eq 1) { return $s[[int](($s.Count - 1) / 2)] }
    return ($s[$s.Count / 2 - 1] + $s[$s.Count / 2]) / 2
}

function Get-GroupStats {
    param([object[]]$Rows)
    $n = $Rows.Count
    $stats = [ordered]@{ instruments = $n; committable = ($n -ge 3) }
    $withBoth = @($Rows | Where-Object { $null -ne $_.fresh })
    $fresh = @($withBoth | Where-Object { $_.fresh })
    $recent = @($withBoth | Where-Object { $_.overnight_last_hour })
    $stats.with_trade_and_close = $withBoth.Count
    $stats.fresh = $fresh.Count
    $stats.fresh_share = if ($n) { [Math]::Round($fresh.Count / $n, 3) } else { $null }
    $stats.overnight_last_hour = $recent.Count
    $stats.overnight_last_hour_share = if ($n) { [Math]::Round($recent.Count / $n, 3) } else { $null }
    $stats.median_trade_age_minutes = Get-Median @($withBoth | ForEach-Object { [double]$_.age_minutes })
    $stats.trade_sessions = [ordered]@{}
    foreach ($g in ($withBoth | Group-Object trade_session)) { $stats.trade_sessions[$g.Name] = $g.Count }
    return $stats
}

function Get-Counts {
    param([object[]]$Rows, [string]$Field)
    $out = [ordered]@{}
    foreach ($g in ($Rows | Group-Object { [string]$_.$Field } | Sort-Object Name)) { $out[$g.Name] = $g.Count }
    return $out
}

$quotes = @($records | Where-Object { $_.kind -eq 'quote' })
$intended = @($quotes | Where-Object { $_.intended })
$listingGroup = {
    if ($_.is_nasdaq_listed -eq $true -or [string]$_.exchange -match '(?i)nasdaq') { 'nasdaq_listed' }
    elseif ([string]$_.exchange -match '(?i)nyse|arca|amex|american') { 'nyse_listed' }
    else { 'other_or_unknown' }
}

$aggregate = [ordered]@{
    label                   = $Label
    probe_et                = $ProbeEt.ToString("yyyy-MM-ddTHH:mm")
    probe_utc               = $ProbeUtc.ToString("yyyy-MM-ddTHH:mm:ssZ")
    user_agent              = $UserAgent
    concurrency             = $Concurrency
    requests_sent           = $responses.Count
    throttled               = $throttled
    http_status             = Get-Counts $records 'http_status'
    millis_median           = Get-Median @($records | ForEach-Object { [double]$_.millis })
    millis_max              = (@($records | ForEach-Object { $_.millis }) | Measure-Object -Maximum).Maximum
    market_status           = Get-Counts $intended 'market_status'
    primary_timestamp_forms = Get-Counts $intended 'primary_timestamp_form'
    secondary_timestamp_forms = Get-Counts $intended 'secondary_timestamp_form'
    primary_is_real_time    = Get-Counts $intended 'primary_is_real_time'
    secondary_is_real_time  = Get-Counts $intended 'secondary_is_real_time'
    primary_present         = Get-Counts $intended 'primary_present'
    secondary_present       = Get-Counts $intended 'secondary_present'
    r_code                  = Get-Counts $quotes 'r_code'
    offset_or_epoch_hints   = Get-Counts $intended 'hints'
    notification_forms      = Get-Counts $intended 'notification_forms'
    all                     = Get-GroupStats $intended
    by_listing              = [ordered]@{}
}
foreach ($g in ($intended | Group-Object $listingGroup)) {
    $aggregate.by_listing[$g.Name] = Get-GroupStats @($g.Group)
}
if ($WrongClass) {
    $wrong = @($quotes | Where-Object { -not $_.intended })
    $aggregate.wrong_class_r_code = Get-Counts $wrong 'r_code'
    $aggregate.wrong_class_parsed = Get-Counts $wrong 'parsed'
    $aggregate.wrong_class_messages = Get-Counts $wrong 'status_messages'
}

$records | ConvertTo-Json -Depth 8 | Set-Content -Path (Join-Path $RunDir "facts.json") -Encoding utf8
$aggregate | ConvertTo-Json -Depth 8 | Set-Content -Path (Join-Path $RunDir "aggregate.json") -Encoding utf8

$a = $aggregate.all
Write-Line ("probe finished label={0} requests={1} throttled={2} instruments={3} fresh={4} ({5}) overnight_last_hour={6} median_age_min={7} market_status={8} run_dir={9}" -f `
        $Label, $responses.Count, $throttled, $a.instruments, $a.fresh, $a.fresh_share, $a.overnight_last_hour,
    $a.median_trade_age_minutes, (($aggregate.market_status.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ";"), $RunDir)
foreach ($k in $aggregate.by_listing.Keys) {
    $g = $aggregate.by_listing[$k]
    Write-Line ("  {0}: instruments={1} fresh={2} overnight_last_hour={3} median_age_min={4} committable={5}" -f `
            $k, $g.instruments, $g.fresh, $g.overnight_last_hour, $g.median_trade_age_minutes, $g.committable)
}
if ($throttled) { exit 2 }
