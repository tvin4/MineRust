# run-all.ps1 - one entry point for the MineRust test layers (РЁР°Рі 36e).
#
#   -Quick : no GUI. L0 (cargo fmt/clippy/test), scenario schema warnings,
#            offline schema:2 parity, golden hit/miss for the recorded
#            baselines, and a bot replay when a trace is available.
#   -Full  : the live suite. Runs every scenario through run-scenario.ps1 in
#            its own child process, continues after a failed step, and always
#            tears the project processes down.
#
# Writes <RunDir>\summary-all.json, summary-all.md and summary-all.junit.xml.
# SOURCE: docs/TESTING-PLAN.md F8, docs/TESTING.md В§6.

[CmdletBinding()]
param(
	[switch]$Quick,
	[switch]$Smoke,
	[switch]$Standard,
	[switch]$Full,
	[switch]$Resume,
	[switch]$DryRun,
	[string]$RunDir = '',
	[string[]]$Scenarios = @(),
	[string[]]$Tags = @(),
	[int]$TimeoutSec = 3600,
	[switch]$SkipCargo
)
# Step 42e levels: -Quick (no GUI), -Standard (fast live subset, ~25 min) and
# -Full (every scenario). Standard reuses the live path with a fixed scenario
# list, so L0/build/golden/replay still run. Шаг 62a adds -Smoke: L0 + hygiene +
# the three shortest live scenarios, no replay/vanilla traces (goal <= 5 min).
$standardIds = @('s1', 's12', 's17', 's21-time', 's27a', 's29', 's36', 's37', 's50', 's51', 's52', 's53', 's54', 's55', 's56', 's57', 's58', 's76')
$smokeIds = @('s36', 's56', 's58')
if ($Smoke) {
	$Full = $true
	if ($Scenarios.Count -eq 0) { $Scenarios = $smokeIds }
}
if ($Standard) {
	$Full = $true
	if ($Scenarios.Count -eq 0) { $Scenarios = $standardIds }
}
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

# Шаг 61b: leave the two foreground services (clients, the OS) some room. A
# full-core cargo build starves the paced timing tests and the live clients.
if (-not $env:CARGO_BUILD_JOBS) {
	$env:CARGO_BUILD_JOBS = [string]([Math]::Max(1, [Environment]::ProcessorCount - 2))
}
Write-Host ("cargo jobs: {0} of {1} cores" -f $env:CARGO_BUILD_JOBS, [Environment]::ProcessorCount)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = 'E:\projects\MineRust'
. (Join-Path $here 'scenario-lib.ps1')
. (Join-Path $here 'golden.ps1')
. (Join-Path $here 'unified.ps1')
$script:repoRoot = $repo

# -Tags: run the scenarios whose schema:2 `tags` contain any requested tag.
# -Tags auto (Шаг 62b): derive the tags from the working-tree/index diff.
if ($Tags.Count -eq 1 -and $Tags[0] -eq 'auto') {
	$selected = & (Join-Path $here 'select-tags.ps1')
	$Tags = @(([string]$selected) -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
	Write-Host ("tags (auto): {0}" -f ($(if ($Tags.Count) { $Tags -join ',' } else { '(none)' })))
}
if ($Tags.Count -gt 0 -and $Scenarios.Count -eq 0) {
	$Full = $true
	$Scenarios = @(Get-ScenarioObjects -ScenarioDir (Join-Path $here 'scenarios') |
		Where-Object { $_.Cfg } |
		Where-Object {
			$scenarioTags = @($_.Cfg.tags)
			@($scenarioTags | Where-Object { $Tags -contains [string]$_ }).Count -gt 0
		} | ForEach-Object { [string]$_.Cfg.id })
	if ($Scenarios.Count -eq 0) { Write-Host ("run-all: no scenario carries tag(s) {0}" -f ($Tags -join ',')) }
}

if (-not $Quick -and -not $Full) { $Quick = $true }
if (-not $RunDir) {
	# -Resume without an explicit -RunDir continues the newest run that has a
	# state file; otherwise start a fresh timestamped directory (РЁР°Рі 37f).
	if ($Resume) {
		$latest = Get-ChildItem "$env:MINERUST_DATA\autotests\run-all" -Directory -ErrorAction SilentlyContinue |
			Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'run-all-state.json') } |
			Sort-Object LastWriteTime -Descending | Select-Object -First 1
		if ($latest) { $RunDir = $latest.FullName }
	}
	if (-not $RunDir) { $RunDir = Join-Path "$env:MINERUST_DATA\autotests\run-all" (Get-Date -Format 'yyyy-MM-dd_HHmmss') }
}
New-Item -ItemType Directory -Path $RunDir -Force | Out-Null
$script:runStartedAt = Get-Date
$script:statePath = Join-Path $RunDir 'run-all-state.json'
$script:steps = [System.Collections.ArrayList]@()

# Resume state: step name -> status, loaded from the run directory so a failed
# -Full run can continue without repeating passed steps (РЁР°Рі 37f).
$script:done = @{}
if ($Resume -and (Test-Path -LiteralPath $script:statePath)) {
	$state = Get-Content -LiteralPath $script:statePath -Raw | ConvertFrom-Json
	foreach ($entry in $state.PSObject.Properties) { $script:done[$entry.Name] = [string]$entry.Value }
	Write-Host ("resume: {0} recorded step(s) from {1}" -f @($script:done.Keys).Count, $script:statePath)
}

# Loads a previous summary-all.json so a resumed run reports every step, not
# only the ones it reran.
if ($Resume -and (Test-Path -LiteralPath (Join-Path $RunDir 'summary-all.json'))) {
	$prev = Get-Content -LiteralPath (Join-Path $RunDir 'summary-all.json') -Raw | ConvertFrom-Json
	foreach ($s in @($prev.steps)) { $script:steps.Add($s) | Out-Null }
}

function Save-State {
	$script:done | ConvertTo-Json | Set-Content -LiteralPath $script:statePath -Encoding utf8
}

# True when a step is already PASS and this is a resume run.
function Test-StepDone {
	param([string]$Name)
	return ($Resume -and $script:done.ContainsKey($Name) -and $script:done[$Name] -eq 'PASS')
}

# Records one step result: status is PASS/FAIL/SKIP/FLAKY/INFO.
function Add-StepResult {
	param([string]$Name, [string]$Status, [string]$Reason, [int]$DurationMs)
	# A resumed run preloads the previous summary; replace a step by name so it
	# is not reported twice (РЁР°Рі 37f).
	foreach ($old in @($script:steps | Where-Object { $_.name -eq $Name })) { $script:steps.Remove($old) | Out-Null }
	$script:steps.Add([PSCustomObject]@{
			name = $Name; status = $Status; reason = $Reason; durationMs = $DurationMs
		}) | Out-Null
	$script:done[$Name] = $Status
	Save-State
	Write-Host ("[{0}] {1} ({2} ms) {3}" -f $Status, $Name, $DurationMs, $Reason)
}

# Runs a fixed command and turns its exit code into a step result.
function Invoke-Step {
	param([string]$Name, [string]$Exe, [string[]]$Arguments, [string]$WorkDir = $repo, [switch]$Required, [switch]$Always)
	if (-not $Always -and (Test-StepDone $Name)) { Write-Host "[SKIP] $Name (resume)"; return 'PASS' }
	$sw = [System.Diagnostics.Stopwatch]::StartNew()
	$log = Join-Path $RunDir ("step-" + ($Name -replace '[^A-Za-z0-9_.-]', '_') + '.log')
	$proc = Start-Process -FilePath $Exe -ArgumentList $Arguments -WorkingDirectory $WorkDir -NoNewWindow -Wait -PassThru -RedirectStandardOutput $log -RedirectStandardError ($log + '.err')
	$sw.Stop()
	$status = if ($proc.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
	Add-StepResult $Name $status ("exit=$($proc.ExitCode); log=$log") ([int]$sw.ElapsedMilliseconds)
	return $status
}

# Kills only project-owned processes (server, proxy, our java clients).
function Stop-ProjectProcesses {
	foreach ($name in @('server.exe', 'mcproxy.exe', 'trace-dump.exe', 'replay-bot.exe')) {
		Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($name)) -ErrorAction SilentlyContinue |
			Stop-Process -Force -ErrorAction SilentlyContinue
	}
	Get-CimInstance Win32_Process -Filter "Name='java.exe'" -ErrorAction SilentlyContinue |
		Where-Object { $_.CommandLine -match 'MineRust|minerust|testclient|world-template|mcproxy|\\clients\\' } |
		ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}

# Golden hit/miss for the recorded baselines (no client needed).
function Get-GoldenStatus {
	$goldenDir = "$env:MINERUST_DATA\golden"
	$out = [System.Collections.ArrayList]@()
	foreach ($entry in Get-ScenarioObjects -ScenarioDir (Join-Path $here 'scenarios')) {
		if ($entry.Error) { continue }
		$id = [string]$entry.Cfg.id
		if (-not (Test-GoldenCapable $id)) { continue }
		$key = Get-GoldenKey -ScenarioPath $entry.File -ServerJar "$env:MINERUST_DATA\server.jar" `
			-WorldDir "$env:MINERUST_DATA\world-template-v3" -ServerProperties "$env:MINERUST_DATA\vanilla\server.properties" `
			-GameRulesPath "$env:MINERUST_DATA\world-template-v3\data\minecraft\game_rules.dat"
		$path = Get-GoldenPath -GoldenDir $goldenDir -ScenarioId $id -Key $key.key
		$hit = Test-Path (Join-Path $path 'meta.json')
		$out.Add([PSCustomObject]@{ id = $id; key = $key.key; hit = $hit; path = $path }) | Out-Null
	}
	return @($out)
}

# Writes summary-all.json/md and a JUnit XML from the step list.
function Write-Summaries {
	$passed = @($script:steps | Where-Object { $_.status -eq 'PASS' }).Count
	$failed = @($script:steps | Where-Object { $_.status -eq 'FAIL' }).Count
	$skipped = @($script:steps | Where-Object { $_.status -eq 'SKIP' }).Count
	$info = @($script:steps | Where-Object { $_.status -eq 'INFO' }).Count
	$flaky = @($script:steps | Where-Object { $_.status -eq 'FLAKY' }).Count
	$chunkstore = $null
	$scenariosDir = Join-Path $RunDir 'scenarios'
	if (Test-Path -LiteralPath $scenariosDir) {
		$line = Get-ChildItem -LiteralPath $scenariosDir -Recurse -Filter 'ours-stdout-*.log' -File -ErrorAction SilentlyContinue |
			ForEach-Object { Select-String -LiteralPath $_.FullName -Pattern 'chunkstore stats' -ErrorAction SilentlyContinue | Select-Object -Last 1 } |
			Select-Object -Last 1
		if ($line) { $chunkstore = ($line.Line -replace '\x1b\[[0-9;]*m', '').Trim() }
	}
	$summary = [PSCustomObject]@{
		runDir = $RunDir; mode = if ($Full) { 'full' } else { 'quick' }
		generated = (Get-Date).ToString('s')
		durationSec = [Math]::Round(((Get-Date) - $script:runStartedAt).TotalSeconds, 1)
		counts = [PSCustomObject]@{ passed = $passed; failed = $failed; skipped = $skipped; info = $info; flaky = $flaky }
		chunkstore = $chunkstore
		steps = $script:steps
	}
	$summary | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $RunDir 'summary-all.json') -Encoding utf8

	$md = [System.Collections.ArrayList]@()
	$md.Add("# run-all ($($summary.mode))") | Out-Null
	$md.Add('') | Out-Null
	$md.Add("PASS=$passed FAIL=$failed SKIP=$skipped INFO=$info FLAKY=$flaky; $($summary.durationSec)s") | Out-Null
	$md.Add('') | Out-Null
	$md.Add('| status | step | ms | reason |') | Out-Null
	$md.Add('|---|---|---|---|') | Out-Null
	foreach ($s in $script:steps) {
		$md.Add("| $($s.status) | $($s.name) | $($s.durationMs) | $($s.reason -replace '\|', '/') |") | Out-Null
	}
	$md -join "`n" | Set-Content (Join-Path $RunDir 'summary-all.md') -Encoding utf8

	# JUnit XML from the same JSON step list (one testsuite, one case per step).
	$xml = [System.Collections.ArrayList]@()
	$xml.Add('<?xml version="1.0" encoding="UTF-8"?>') | Out-Null
	$xml.Add("<testsuites tests=""$($script:steps.Count)"" failures=""$failed"" skipped=""$skipped"">") | Out-Null
	$xml.Add("  <testsuite name=""minerust-run-all-$($summary.mode)"" tests=""$($script:steps.Count)"" failures=""$failed"" skipped=""$skipped"" time=""$($summary.durationSec)"">") | Out-Null
	foreach ($s in $script:steps) {
		$name = [System.Security.SecurityElement]::Escape($s.name)
		$time = [Math]::Round($s.durationMs / 1000.0, 3)
		$xml.Add("    <testcase name=""$name"" time=""$time"">") | Out-Null
		if ($s.status -eq 'FAIL') {
			$xml.Add("      <failure message=""$([System.Security.SecurityElement]::Escape($s.reason))""/>") | Out-Null
		} elseif ($s.status -eq 'SKIP') {
			$xml.Add("      <skipped message=""$([System.Security.SecurityElement]::Escape($s.reason))""/>") | Out-Null
		}
		$xml.Add('    </testcase>') | Out-Null
	}
	$xml.Add('  </testsuite>') | Out-Null
	$xml.Add('</testsuites>') | Out-Null
	$xml -join "`n" | Set-Content (Join-Path $RunDir 'summary-all.junit.xml') -Encoding utf8
	Write-Host "summary: $(Join-Path $RunDir 'summary-all.md')"
	return $failed
}

# Step 44.0.6: keep the last $Retention run-all directories (their summaries
# are copied to <base>\summaries), delete the raw proxy traces of scenarios
# that passed (failed ones keep theirs; golden copies live outside), and keep
# the two newest world.stale-* worlds. Always inside the data root.
function Invoke-RunAllRetention {
	param([int]$Retention = 3)
	$base = Join-Path $env:MINERUST_DATA 'autotests\run-all'
	if (-not (Test-Path -LiteralPath $base)) { return }
	$summaries = Join-Path $base 'summaries'
	New-Item -ItemType Directory -Path $summaries -Force | Out-Null
	$dirs = @(Get-ChildItem -LiteralPath $base -Directory -Force -ErrorAction SilentlyContinue |
		Where-Object { $_.Name -ne 'summaries' } | Sort-Object LastWriteTime -Descending)
	$removed = 0
	for ($i = $Retention; $i -lt $dirs.Count; $i++) {
		$dir = $dirs[$i]
		foreach ($name in 'summary-all.json', 'summary-all.md', 'summary-all.junit.xml') {
			$src = Join-Path $dir.FullName $name
			if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $summaries ($dir.Name + '-' + $name)) -Force }
		}
		Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction SilentlyContinue
		$removed++
	}
	# Raw traces of green scenarios in the run that just finished.
	$green = 0
	$scenariosDir = Join-Path $RunDir 'scenarios'
	if (Test-Path -LiteralPath $scenariosDir) {
		foreach ($child in Get-ChildItem -LiteralPath $scenariosDir -Directory -Force -ErrorAction SilentlyContinue) {
			$summaryPath = Join-Path $child.FullName 'summary.json'
			if (-not (Test-Path -LiteralPath $summaryPath)) { continue }
			$failed = $false
			try { $failed = [bool]((Get-Content -LiteralPath $summaryPath -Raw | ConvertFrom-Json).scenarios[0].failed) } catch { $failed = $true }
			if ($failed) { continue }
			$proxyDir = Join-Path $child.FullName 'mcproxy'
			if (Test-Path -LiteralPath $proxyDir) {
				Get-ChildItem -LiteralPath $proxyDir -Filter '*.jsonl' -File -ErrorAction SilentlyContinue |
					Remove-Item -Force -ErrorAction SilentlyContinue
				$green++
			}
		}
	}
	# Old stale worlds: keep the two newest.
	$stale = @(Get-ChildItem -LiteralPath $env:MINERUST_DATA -Directory -Filter 'world.stale-*' -Force -ErrorAction SilentlyContinue |
		Sort-Object Name -Descending)
	if ($stale.Count -gt 2) {
		foreach ($dir in $stale[2..($stale.Count - 1)]) { Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction SilentlyContinue }
	}
	Write-Host ("retention: removed {0} old run dir(s), cleaned traces of {1} green scenario(s)" -f $removed, $green)
}

$exit = 0
if ($DryRun) {
	# РЁР°Рі 37f: print the plan and the preconditions without running anything.
	$planned = if ($Smoke) {
		@('L0 cargo fmt/clippy/test', 'L0 timing tests', 'build release server/parity', 'golden hit audit') +
			($Scenarios | ForEach-Object { "scenario $_" })
	} elseif ($Full) {
		$ids = if ($Scenarios.Count -gt 0) { $Scenarios } else {
			@('s1', 's1b', 's2', 's3', 's5', 's7', 's9', 's10', 's11', 's12', 's14', 's19', 's20', 's13', 's15', 's16a', 's16b', 's17', 's18', 's21-l2', 's21-time', 's22', 's24-tab', 's26b', 's27a', 's27b', 's29', 's36')
		}
		@('L0 cargo fmt/clippy/test', 'L0 timing tests', 'build release server/parity', 'golden hit audit', 'bot replay', 'survival vanilla traces s30-s35') + ($ids | ForEach-Object { "scenario $_" })
	} else {
		@('L0 cargo fmt/clippy/test', 'scenario schema warnings', 'schema:2 parity s27b/s26b', 'golden hit audit')
	}
	Write-Host ("run-all -DryRun (mode={0}, runDir={1}, resume={2})" -f ($(if ($Full) { 'full' } else { 'quick' })), $RunDir, [bool]$Resume)
	foreach ($step in $planned) { Write-Host "  plan: $step" }
	$stray = Get-Process -ErrorAction SilentlyContinue |
		Where-Object { $_.ProcessName -match 'server|mcproxy|trace-dump|replay-bot' }
	if ($stray) {
		Write-Host ("precondition: stray project processes: {0}" -f (($stray | ForEach-Object { "$($_.ProcessName)#$($_.Id)" }) -join ', '))
	} else {
		Write-Host 'precondition: no stray project processes'
	}
	foreach ($bin in @("$repo\target\release\server.exe", "$repo\target\release\mcproxy.exe", "$repo\target\release\trace-dump.exe")) {
		if (Test-Path -LiteralPath $bin) { Write-Host "precondition: $([IO.Path]::GetFileName($bin)) present" }
		else { Write-Host "precondition: $([IO.Path]::GetFileName($bin)) MISSING (build with -Build)" }
	}
	foreach ($g in Get-GoldenStatus) {
		Write-Host ("golden {0}: {1}" -f $g.id, $(if ($g.hit) { 'hit' } else { 'miss' }))
	}
	exit 0
}
try {
	if ($Quick) {
		Invoke-Step 'repo hygiene' 'powershell' @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path (Split-Path -Parent $here) 'check-repo-hygiene.ps1')) | Out-Null
		Invoke-Step 'cleanup path protection' 'powershell' @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path (Split-Path -Parent $here) 'test-cleanup-data.ps1')) | Out-Null
		if (-not $SkipCargo) {
			Invoke-Step 'L0 cargo fmt' 'cargo' @('fmt', '--all', '--check') | Out-Null
			Invoke-Step 'L0 cargo clippy' 'cargo' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings') | Out-Null
			Invoke-Step 'L0 cargo test' 'cargo' @('test', '--workspace') | Out-Null
		}
		$warnings = Invoke-ScenarioWarnings -ScenarioDir (Join-Path $here 'scenarios')
		Add-StepResult 'scenario schema warnings' 'INFO' ("$(@($warnings).Count) warning(s)") 0
		# Шаг 62c: every scenario carries the GUI-client marking.
		$guiMapPath = Join-Path $here 'scenario-gui.json'
		if (Test-Path -LiteralPath $guiMapPath) {
			$guiMap = Get-Content -LiteralPath $guiMapPath -Raw | ConvertFrom-Json
			$guiIds = @($guiMap.scenarios.PSObject.Properties.Name)
			$scenarioIds = @(Get-ScenarioObjects -ScenarioDir (Join-Path $here 'scenarios') |
				Where-Object { $_.Cfg } | ForEach-Object { [string]$_.Cfg.id })
			$missingGui = @($scenarioIds | Where-Object { $guiIds -notcontains $_ })
			if ($missingGui.Count -eq 0) {
				Add-StepResult 'scenario gui marking' 'PASS' ("{0} scenario(s) marked" -f $scenarioIds.Count) 0
			} else {
				Add-StepResult 'scenario gui marking' 'FAIL' ("unmarked: " + ($missingGui -join ',')) 0
			}
		} else {
			Add-StepResult 'scenario gui marking' 'SKIP' 'scenario-gui.json missing' 0
		}
		$parityFailures = 0
		foreach ($id in @('s27b', 's26b')) {
			$file = Get-ChildItem (Join-Path $here 'scenarios') -Filter '*.json' |
				Where-Object { ((Get-Content $_.FullName -Raw | ConvertFrom-Json).id) -eq $id } | Select-Object -First 1
			$v2Path = Join-Path (Join-Path $here 'scenarios\v2') $file.Name
			if (-not (Test-Path $v2Path)) {
				Add-StepResult "schema:2 parity $id" 'SKIP' 'no v2 file' 0; continue
			}
			$legacy = Get-Content $file.FullName -Raw | ConvertFrom-Json
			$v2 = Get-Content $v2Path -Raw | ConvertFrom-Json
			$mism = Test-UnifiedParity -Legacy $legacy -V2 $v2
			if (@($mism).Count -eq 0) {
				Add-StepResult "schema:2 parity $id" 'PASS' 'timeline/assert match legacy names' 0
			} else {
				$parityFailures++; Add-StepResult "schema:2 parity $id" 'FAIL' ($mism -join '; ') 0
			}
		}
		foreach ($g in Get-GoldenStatus) {
			$status = if ($g.hit) { 'PASS' } else { 'SKIP' }
			$reason = if ($g.hit) { "golden hit $($g.key.Substring(0,12))" } else { "golden miss (needs a live run); key $($g.key.Substring(0,12))" }
			Add-StepResult "golden $($g.id)" $status $reason 0
		}
	}
	if ($Full) {
		Invoke-Step 'repo hygiene' 'powershell' @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path (Split-Path -Parent $here) 'check-repo-hygiene.ps1')) | Out-Null
		# Шаг 66c/66e: reference n-gram report against the local vanilla sources
		# (never a gate). One INFO line in the summary/digest. Not in -Smoke:
		# the scan of ~5 000 files costs ~70 s, which would break the <= 5 min
		# smoke budget; run it by hand or in -Standard/-Full.
		if (-not $Smoke) {
			$simOut = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path (Split-Path -Parent $here) 'similarity-check.ps1') 2>&1
			$simLine = [string](@($simOut | Where-Object { $_ } | Select-Object -Last 1))
			Add-StepResult 'vanilla similarity' 'INFO' $simLine 0
		}
		Invoke-Step 'cleanup path protection' 'powershell' @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path (Split-Path -Parent $here) 'test-cleanup-data.ps1')) | Out-Null
		if (-not $SkipCargo) {
			Invoke-Step 'L0 cargo fmt' 'cargo' @('fmt', '--all', '--check') | Out-Null
			Invoke-Step 'L0 cargo clippy' 'cargo' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings') | Out-Null
			Invoke-Step 'L0 cargo test' 'cargo' @('test', '--workspace') | Out-Null
			# Step 44a: the timing-sensitive tests run sequentially, after the
			# parallel suite, without retries; their result is not ignored.
			Invoke-Step 'L0 timing tests' 'cargo' @(
				'test', '--workspace', '--', '--test-threads=1', '--ignored',
				'the_first_flush', 'the_thread_stops', 'a_two_bot_smoke_paced',
				'a_final_flush_times_out') | Out-Null
			# The live scenarios refuse stale binaries (Assert-RunnerBinaries), so
			# build the release server and proxy once before any scenario. These
			# steps always run: a resume must not skip a rebuild after a source
			# change.
			Invoke-Step 'build release server' 'cargo' @('build', '--release', '-p', 'server') -Always | Out-Null
			Invoke-Step 'build release parity' 'cargo' @('build', '--release', '-p', 'parity', '--bin', 'mcproxy', '--bin', 'trace-dump') -Always | Out-Null
		}
		foreach ($g in Get-GoldenStatus) {
			$status = if ($g.hit) { 'PASS' } else { 'SKIP' }
			$reason = if ($g.hit) { "golden hit $($g.key.Substring(0,12))" } else { "golden miss (needs a live run); key $($g.key.Substring(0,12))" }
			Add-StepResult "golden $($g.id)" $status $reason 0
		}
		# Bot replay: find the recorded vanilla traces ourselves (РЁР°Рі 38a.3).
		$fastLive = $Smoke -or ($Tags.Count -gt 0)
		if ($fastLive) {
			Add-StepResult 'bot replay' 'SKIP' 'smoke/tags run skips the replay' 0
		} else {
		$replayRoot = "$env:MINERUST_DATA\autotests"
		$findTrace = {
			param([string]$Needle)
			$hit = Get-ChildItem $replayRoot -Recurse -Filter 'proxy-conn-1.jsonl' -ErrorAction SilentlyContinue |
				Where-Object { $_.FullName -match $Needle } |
				Sort-Object LastWriteTime -Descending | Select-Object -First 1
			if ($hit) { $hit.FullName } else { $null }
		}
		$s26bTrace = if ($env:MINERUST_REPLAY_S26B) { $env:MINERUST_REPLAY_S26B } else { & $findTrace 's26b.*vanilla' }
		$s22Trace = if ($env:MINERUST_REPLAY_S22) { $env:MINERUST_REPLAY_S22 } else { & $findTrace 'vanilla.*s22' }
		if ($s26bTrace) { $env:MINERUST_REPLAY_S26B = $s26bTrace } else { Remove-Item Env:MINERUST_REPLAY_S26B -ErrorAction SilentlyContinue }
		if ($s22Trace) { $env:MINERUST_REPLAY_S22 = $s22Trace } else { Remove-Item Env:MINERUST_REPLAY_S22 -ErrorAction SilentlyContinue }
		if ($s26bTrace -or $s22Trace) {
			Invoke-Step 'bot replay' 'cargo' @('test', '-p', 'parity', '--test', 'replay_bot', '--', '--ignored') | Out-Null
		} else {
			Add-StepResult 'bot replay' 'SKIP' 'no recorded vanilla s26b/s22 trace under $env:MINERUST_DATA\autotests' 0
		}
		}
		$ids = if ($Scenarios.Count -gt 0) { $Scenarios } else {
			@('s1', 's1b', 's2', 's3', 's5', 's7', 's9', 's10', 's11', 's12', 's14', 's19', 's20', 's13', 's15', 's16a', 's16b', 's17', 's18', 's21-l2', 's21-time', 's22', 's24-tab', 's26b', 's27a', 's27b', 's29', 's36')
		}
		# Step 40b: the survival core is collected on the vanilla stand, not on
		# ours (the implementation is the next step). This is the recording run
		# whose artifacts feed docs/STEP40-VANILLA-TRACES.md; it runs before the
		# ours scenarios and is skipped when a caller names explicit scenarios.
		$runner = Join-Path $here 'run-scenario.ps1'
		if ($Scenarios.Count -eq 0) {
			$vanillaRun = Join-Path $RunDir 'vanilla-survival'
			New-Item -ItemType Directory -Path $vanillaRun -Force | Out-Null
			Invoke-Step 'survival vanilla traces s30-s35' 'powershell' @(
				'-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $runner,
				'-Target', 'vanilla', '-Scenarios', 's30,s31,s32,s33,s34,s35,s46a,s46d,s47a,s47b,s47drop,s48phys,s48water,s48collide,s48throw-q,s48throw-all,s48throw-move,s48throw-death,s48pickup,s48quickcraft,s48pickup2,s48merge,s49vec,s49fluid,s49soul,s49window,s50vec,s51drop,s54move,s54tick,s59fall',
				'-RunDir', $vanillaRun) | Out-Null
		}
		$known = @(Get-ScenarioObjects -ScenarioDir (Join-Path $here 'scenarios') |
			Where-Object { $_.Cfg } | ForEach-Object { [string]$_.Cfg.id })
		$childRun = Join-Path $RunDir 'scenarios'
		New-Item -ItemType Directory -Path $childRun -Force | Out-Null
		foreach ($id in $ids) {
			$stepName = "scenario $id"
			if (Test-StepDone $stepName) { Write-Host "[SKIP] $stepName (resume)"; continue }
			if ($known -notcontains $id) {
				Add-StepResult $stepName 'SKIP' 'no scenario file (not implemented yet)' 0
				continue
			}
			$sw = [System.Diagnostics.Stopwatch]::StartNew()
			$childDir = Join-Path $childRun $id
			# A resumed run reuses this directory; a stale save_dir / world copy
			# from the previous attempt would change the starting blocks (S16
			# needs a clean save root). Start every (re)run from scratch.
			if (Test-Path -LiteralPath $childDir) {
				Remove-Item -LiteralPath $childDir -Recurse -Force -ErrorAction SilentlyContinue
			}
			$log = Join-Path $RunDir "scenario-$id.log"
			# Most scenarios run in creative; the survival dig scenarios s12/s14
			# need survival (the hardness timer, crack stages, action=3 finishes).
			$gameMode = 1
			$extra = switch ($id) {
				's21-l2' { @('-OursOps', 'CmdA', '-VanillaOpsLevel', '2', '-VanillaOpsPlayer', 'CmdA') }
				's21-time' { @('-OursOps', 'TimeA', '-VanillaOpsLevel', '2', '-VanillaOpsPlayer', 'TimeA') }
				's22' { @('-OursOps', 'TpA', '-VanillaOpsLevel', '2', '-VanillaOpsPlayer', 'TpA') }
				's24-tab' { @('-OursOps', 'TabA', '-VanillaOpsLevel', '2', '-VanillaOpsPlayer', 'TabA') }
				's29' { @('-OursOps', 'ClockA') }
				's36' {
					@('-OursOps', 'BagOurs',
						'-ItemsReport', "$env:MINERUST_DATA\reports\items.json",
						'-RecipesReport', "$env:MINERUST_DATA\reports\recipes.json")
				}
				's37' {
				@('-OursAutosaveTicks', '40', '-OursOps', 'SaveOurs',
					'-ItemsReport', "$env:MINERUST_DATA\reports\items.json",
					'-RecipesReport', "$env:MINERUST_DATA\reports\recipes.json")
			}
				's7' { $gameMode = 0; @() }
				's12' { $gameMode = 0; @('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json") }
				's14' { $gameMode = 0; @('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json") }
				's50' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json")
				}
				's51' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json")
				}
				's52' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json")
				}
				's53' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json")
				}
				's54' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json")
				}
				's55' {
					$gameMode = 0
					@('-HardnessReport', "$env:MINERUST_DATA\reports\hardness.json",
						'-LootReport', "$env:MINERUST_DATA\reports\loot_tables.json",
						'-ItemsReport', "$env:MINERUST_DATA\reports\items.json",
						'-BlockTagsReport', "$env:MINERUST_DATA\reports\block_tags.json",
						'-OursOps', 'ToolA')
				}
				's56' {
					$gameMode = 0
					@('-OursOps', 'DeathA')
				}
				's57' {
					$gameMode = 0
					@('-OursOps', 'RespA')
				}
				's58' {
					$gameMode = 0
					@('-OursOps', 'LavaA')
				}
				's67rt' { @('-OursRandomTickSpeed', '3') }
				's76' { @('-OursOps', 'OracleA', '-BlockTagsReport', "$env:MINERUST_DATA\reports\block_tags.json") }
				default { @() }
			}
			$base = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $runner,
				'-Target', 'ours', '-Scenarios', $id, '-Release',
				'-RunDir', $childDir, '-OursSaveDir', (Join-Path $childDir 'save'),
				'-OursGameMode', "$gameMode", '-OursLightRecalc',
				'-OursLightReport', "$env:MINERUST_DATA\reports\lightprops.json")
			$childArgs = $base + $extra
			# Run the child with the call operator so $LASTEXITCODE is reliable.
			# Start-Process -PassThru returns an *empty* ExitCode under Windows
			# PowerShell 5.1 when the output is redirected, which falsely marked
			# every passing scenario as FAIL. 'Continue' keeps a native stderr
			# line from aborting the step; *> captures every stream to the log.
			Stop-ProjectProcesses
			$prevEap = $ErrorActionPreference
			$ErrorActionPreference = 'Continue'
			& powershell.exe @childArgs *> $log
			$code = $LASTEXITCODE
			$ErrorActionPreference = $prevEap
			Stop-ProjectProcesses
			$sw.Stop()
			$status = if ($code -eq 0) { 'PASS' } else { 'FAIL' }
			Add-StepResult $stepName $status "exit=$code; log=$log" ([int]$sw.ElapsedMilliseconds)
		}
	}
} finally {
	Stop-ProjectProcesses
	$exit = Write-Summaries
	if (-not $DryRun) { Invoke-RunAllRetention }
}
exit $exit


