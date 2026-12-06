<#
.SYNOPSIS
    Records a vanilla 26.3 trace with client Tab completion (step 28b(ii)).

.DESCRIPTION
    The step-27f blocker was that no vanilla trace contains the
    `command_suggestion` (serverbound) / `command_suggestions` (clientbound)
    packets, so the server-side autocomplete could not be written without a
    guess. This script prepares exactly that recording:

      1. fresh copy of world template v3 into $env:MINERUST_DATA\vanilla\world;
      2. server.properties check (survival, force-gamemode, compression off,
         online-mode false, max-tick-time -1, port 25566);
      3. ops.json grants the recording player operator level 2 (survival
         commands such as /gamemode and /time need it);
      4. vanilla server on 25566 + mcproxy on 25565 with --out into a fresh
         $env:MINERUST_DATA\autotests\<date>_s24-tab-vanilla-step28-r1\mcproxy;
      5. launches the mod-free client through tools\testclient\client.bat;
      6. prints the exact Tab sequence and waits for Enter;
      7. save-all flush + stop the vanilla, stop the proxy;
      8. runs trace-dump over the recording and writes the
         command_suggestion / command_suggestions table (request id, text,
         start, length, variants) to s24-tab-table.txt and the raw dump to
         s24-tab-dump.txt.

    The owner runs this once; the resulting proxy-conn-1.jsonl is the trace
    the server-side autocomplete (28b implementation) is written against.

.PARAMETER Nick
    Offline player name for the recording client. Also its ops.json entry.

.PARAMETER OutDir
    Trace folder. Defaults to a fresh timestamped folder under
    $env:MINERUST_DATA\autotests.

.PARAMETER DryRun
    Checks paths and server.properties, prints the Tab sequence, starts nothing
    and leaves the world untouched.

.NOTES
    IMPORTANT: disable QuickEdit mode in the console window (Properties ->
    Options -> uncheck "QuickEdit Mode"). A click in the console pauses java
    and corrupts the trace timing.
#>
[CmdletBinding()]
param(
    [string]$Nick = 'Tabby',
    [string]$OutDir = '',
    [switch]$DryRun
)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }


$ErrorActionPreference = 'Stop'

# --- paths ------------------------------------------------------------------
$repo             = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$testclient       = Join-Path $repo 'tools\testclient'
$vanillaDir       = "$env:MINERUST_DATA\vanilla"
$worldDir         = Join-Path $vanillaDir 'world'
$templateDir      = "$env:MINERUST_DATA\world-template-v3"
$serverJar        = "$env:MINERUST_DATA\server.jar"
$propsPath        = Join-Path $vanillaDir 'server.properties'
$opsPath          = Join-Path $vanillaDir 'ops.json'
if (-not $OutDir) {
    $stamp = (Get-Date).ToString('yyyy-MM-dd')
    $OutDir = "$env:MINERUST_DATA\autotests\${stamp}_s24-tab-vanilla-step28-r1"
}
$proxyOut         = Join-Path $OutDir 'mcproxy'
$clientBat        = Join-Path $testclient 'client.bat'
$libPath          = Join-Path $testclient 'scenario-lib.ps1'
$tablePath        = Join-Path $OutDir 's24-tab-table.txt'
$dumpPath         = Join-Path $OutDir 's24-tab-dump.txt'

function Say([string]$msg) { Write-Host $msg }
function Step([string]$msg) { Write-Host ("== " + $msg) -ForegroundColor Cyan }
function Warn([string]$msg) { Write-Host ("!! " + $msg) -ForegroundColor Yellow }
function Fail([string]$msg) {
    Write-Host ("ERROR: " + $msg) -ForegroundColor Red
    exit 1
}

Say ''
Say 'MineRust S24 Tab-completion recorder - vanilla 26.3'
Say ('=' * 60)
Warn 'QuickEdit mode must be OFF in this console (Properties -> Options).'
Warn 'A stray click pauses java and corrupts the trace timing.'
Say ''

# --- 0. paths ---------------------------------------------------------------
Step 'Checking paths'
foreach ($p in @($templateDir, $serverJar, $propsPath, $clientBat, $libPath)) {
    if (-not (Test-Path $p)) { Fail ('missing: ' + $p) }
    Say ('ok: ' + $p)
}

# The offline UUID that ops.json must carry comes from the shared helper.
. $libPath

$port = (Select-String -Path $propsPath -Pattern '^server-port=(\d+)' |
    ForEach-Object { $_.Matches[0].Groups[1].Value })
if ($port -ne '25566') {
    Fail ('server.properties has server-port=' + $port + ', expected 25566 (mcproxy listens on 25565)')
}
Say 'ok: server-port=25566'

# --- 1. server.properties check --------------------------------------------
Step 'Checking server.properties'
$required = @{
    'gamemode'                      = 'survival'
    'force-gamemode'                = 'true'
    'network-compression-threshold' = '-1'
    'online-mode'                   = 'false'
    'max-tick-time'                 = '-1'
}
$propsText = Get-Content $propsPath
$bad = @()
foreach ($key in $required.Keys) {
    $want = $required[$key]
    $line = $propsText | Select-String -Pattern ('^' + [regex]::Escape($key) + '=(.*)$')
    $have = if ($line) { $line.Matches[0].Groups[1].Value.Trim() } else { '<absent>' }
    if ($have -ne $want) {
        $bad += ('  ' + $key + '=' + $have + '   expected ' + $key + '=' + $want)
    } else {
        Say ('ok: ' + $key + '=' + $have)
    }
}
if ($bad.Count -gt 0) {
    Warn 'server.properties does not match the runbook:'
    $bad | ForEach-Object { Warn $_ }
    Warn 'fix the values by hand and re-run (this script does not edit them).'
    Fail 'server.properties check failed'
}

# --- 2. fresh world copy ----------------------------------------------------
if ($DryRun) {
    Step 'DryRun: world copy NOT made, nothing started'
} else {
    Step 'Preparing a fresh world copy (template v3)'
    if (Test-Path $worldDir) { Remove-Item -Recurse -Force $worldDir }
    Copy-Item -Recurse $templateDir $worldDir
    Say ('ok: ' + $templateDir + ' -> ' + $worldDir)
    if (-not (Test-Path $proxyOut)) { New-Item -ItemType Directory -Path $proxyOut -Force | Out-Null }
    Say ('ok: trace folder ' + $proxyOut)
}

# --- 3. operator entry ------------------------------------------------------
# A survival player needs operator level 2 for /gamemode and /time in a
# vanilla server. ops.json is read once at start, so it is written before the
# server process is launched.
$opsEntries = @([PSCustomObject]@{
        uuid               = Get-OfflineUuid $Nick
        name               = $Nick
        level              = 2
        bypassesPlayerLimit = $false
    })
$opsJson = ConvertTo-Json -InputObject @($opsEntries) -Depth 3 -Compress
Step ('Preparing ops.json (level 2 for ' + $Nick + ')')
if ($DryRun) {
    Say ('dry run: would write ' + $opsPath + ' = ' + $opsJson)
} else {
    [IO.File]::WriteAllText($opsPath, $opsJson, (New-Object Text.UTF8Encoding($false)))
    Say ('ok: ' + $opsPath + ' = ' + $opsJson)
}

# --- 4. Tab sequence --------------------------------------------------------
Step 'Tab sequence to record'
Say ('Player "' + $Nick + '" connects through the proxy. Do exactly this:')
Say '  1. Press /            (opens the chat command line, one command_suggestions request)'
Say '  2. Type /g then press Tab a couple of times   (gamemode / give prefixes)'
Say '  3. Type /gamemode  then press Tab a couple of times   (creative/survival/...)'
Say '  4. Type /tp  then press Tab a couple of times          (player names)'
Say ('  5. Type /tp ' + $Nick + '  then press Tab a couple of times   (second argument)')
Say '  6. Type /time set  then press Tab a couple of times    (day/noon/night/midnight)'
Say '  7. Wait 2-3 s after the last Tab so the response is written.'
Say '  8. Quit to the title screen (Escape -> Save and Quit To Title).'
Say ''
Say 'Each Tab press is a serverbound command_suggestion; every answer is a'
Say 'clientbound command_suggestions packet. Press Enter in THIS window only'
Say 'after the client has quit.'

if ($DryRun) {
    Step 'DryRun: stopping here (nothing started, world untouched)'
    Say ''
    Say ('dry run OK - paths, settings and the Tab sequence are ready; trace folder would be ' + $proxyOut)
    exit 0
}

Read-Host 'Press Enter to start the recording (the client will be launched for you)'

# --- 5. start vanilla + proxy ----------------------------------------------
Step 'Starting vanilla server on 25566'
$java = New-Object System.Diagnostics.Process
$java.StartInfo.FileName = 'java'
$java.StartInfo.Arguments = '-Xmx1G -jar ' + $serverJar + ' --nogui'
$java.StartInfo.WorkingDirectory = $vanillaDir
$java.StartInfo.UseShellExecute = $false
$java.StartInfo.RedirectStandardInput = $true
$java.StartInfo.RedirectStandardOutput = $true
$java.StartInfo.RedirectStandardError = $true
if (-not $java.Start()) { Fail 'could not start java' }
$javaPid = $java.Id
Say ('ok: java pid ' + $javaPid)

$ready = $false
$deadline = (Get-Date).AddSeconds(120)
$logPath = Join-Path $vanillaDir 'logs\latest.log'
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 500
    if (Test-Path $logPath) {
        $tail = Get-Content $logPath -Tail 200 -ErrorAction SilentlyContinue
        if ($tail -match 'Done \(') { $ready = $true; break }
    }
    if ($java.HasExited) { Fail ('java exited during startup (code ' + $java.ExitCode + ')') }
}
if (-not $ready) { Fail 'vanilla did not report "Done (" within 120 s' }
Say 'ok: vanilla is up'

Step 'Starting mcproxy on 25565 (writing into ' + $proxyOut + ')'
$proxy = New-Object System.Diagnostics.Process
$proxy.StartInfo.FileName = 'cargo'
$proxy.StartInfo.Arguments = 'run -p parity --bin mcproxy -- --listen 127.0.0.1:25565 --out "' + $proxyOut + '"'
$proxy.StartInfo.WorkingDirectory = $repo
$proxy.StartInfo.UseShellExecute = $false
$proxy.StartInfo.RedirectStandardOutput = $true
$proxy.StartInfo.RedirectStandardError = $true
if (-not $proxy.Start()) { Fail 'could not start mcproxy' }
$proxyPid = $proxy.Id
Say ('ok: mcproxy pid ' + $proxyPid)
Start-Sleep -Seconds 2
if ($proxy.HasExited) { Fail 'mcproxy exited at once (compression on or online-mode true?)' }

Step 'Launching the mod-free client (' + $Nick + ')'
# client.bat runs the vanilla launcher wrapper and returns; the client process
# stays up on its own. It connects to the proxy through quickPlay.
$client = Start-Process -FilePath 'cmd.exe' -ArgumentList ('/c "' + $clientBat + '" ' + $Nick + ' 127.0.0.1:25565') -PassThru
Say ('ok: client launcher pid ' + $client.Id)

Say ''
Say 'READY. The client is starting; once it is in the world, run the Tab sequence above.'
Say 'Come back to THIS window and press Enter after the client has quit.'

# --- 6. stop ----------------------------------------------------------------
Read-Host 'Press Enter to stop the recording'

Step 'Stopping vanilla (save-all flush, then stop)'
$java.StandardInput.WriteLine('save-all flush')
Start-Sleep -Seconds 2
$java.StandardInput.WriteLine('stop')
$java.StandardInput.Close()
$exited = $java.WaitForExit(30000)
if (-not $exited) {
    Warn 'vanilla did not stop in 30 s, killing it'
    $java.Kill()
} else {
    Say ('ok: vanilla stopped (exit code ' + $java.ExitCode + ')')
}

Step 'Stopping mcproxy'
if (-not $proxy.HasExited) {
    $proxy.Kill()
    $proxy.WaitForExit(5000) | Out-Null
}
Say 'ok: mcproxy stopped'

$trace = Join-Path $proxyOut 'proxy-conn-1.jsonl'
if (-not (Test-Path $trace)) {
    Fail ('missing ' + $trace + ' - did the client connect through the proxy?')
}
Say ('ok: trace ' + $trace)

# --- 7. trace-dump ----------------------------------------------------------
Step 'Decoding command_suggestion / command_suggestions'
$dumpArgs = @(
    'run', '-q', '-p', 'parity', '--bin', 'trace-dump', '--',
    $trace,
    '--packet', 'minecraft:command_suggestion,minecraft:command_suggestions',
    '--fields'
)
$dump = & cargo @dumpArgs 2>&1
$dump | Set-Content -LiteralPath $dumpPath -Encoding utf8
Say ('ok: raw dump -> ' + $dumpPath)

# A compact table: request id, text, start, length, variants. The trace-dump
# text layout is `seq/ms dir name len ... request= text= start= length=
# matches=[a|b]`, so the table is assembled from those tokens instead of a
# second decoder.
$rows = @()
foreach ($line in @($dump)) {
    if ($line -notmatch 'command_suggestion') { continue }
    $get = {
        param($pattern)
        if ($line -match $pattern) { $Matches[1] } else { '' }
    }
    $rows += [PSCustomObject]@{
        packet  = if ($line -match 'command_suggestions') { 'suggestions' } else { 'request' }
        request = & $get 'request=(-?\d+)'
        text    = & $get 'text="([^"]*)"'
        start   = & $get 'start=(-?\d+)'
        length  = & $get 'length=(-?\d+)'
        matches = & $get 'matches=\[([^\]]*)\]'
    }
}
$header = '{0,-12} {1,8} {2,-24} {3,6} {4,7}  {5}' -f 'packet', 'request', 'text', 'start', 'length', 'variants'
$rows | ForEach-Object {
    '{0,-12} {1,8} {2,-24} {3,6} {4,7}  {5}' -f $_.packet, $_.request, $_.text, $_.start, $_.length, $_.matches
} | Set-Content -LiteralPath $tablePath -Encoding utf8
Say ('ok: table -> ' + $tablePath)

if ($rows.Count -eq 0) {
    Warn 'no command_suggestion(s) packet was recorded.'
    Warn 'Check that the client was a vanilla 26.3 client, that Tab was pressed'
    Warn 'inside the chat line, and that the proxy was in front (no compression).'
} else {
    Say ''
    Say $header
    $rows | ForEach-Object {
        Say ('{0,-12} {1,8} {2,-24} {3,6} {4,7}  {5}' -f $_.packet, $_.request, $_.text, $_.start, $_.length, $_.matches)
    }
}

Say ''
Say ('DONE. Recording folder: ' + $OutDir)
Say 'Next: hand proxy-conn-1.jsonl (and s24-tab-table.txt) to the 28b implementation step.'