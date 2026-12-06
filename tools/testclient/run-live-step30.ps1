# tools/testclient/run-live-step30.ps1 - the step-30a live check, one command.
#
# Owner-run, non-interactive. It refuses to start on a bad environment, then
# runs every live check with a per-step timeout, records a Markdown and a JSON
# summary in the run directory, and kills the project's processes at the end.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\testclient\run-live-step30.ps1
#   ... -DryRun          # check the environment and print the plan, no GUI/stand
#   ... -Build           # rebuild server/mcproxy/trace-dump/replay-bot and the mod
#
# Steps (each one continues after a failure, per step 30a.6):
#   1  preconditions (30a.1)
#   2  golden S22/S26b/S17: miss (the vanilla producer writes the baseline)
#      -> hit (ours against it), with a time/hit-miss/diffs table (30a.2)
#   3  light by client at the seven cells, vanilla vs ours, tolerance 0 (30a.3)
#   4  lightprops export: size, state count, emitter count (30a.4)
#   5  replay-bot S22 and S26b, slow vs --speed/--max-gap-ticks (30a.5)
#   6  resilience: per-step timeout, FAIL with the last 50 log lines, kill the
#      project's processes at the end (30a.6)
#   7  GUI diagnostics with the exact error text, exit code and conditions (30a.7)
#
# Exit codes: 0 all steps passed, 1 at least one step failed (details in the
# summary), 2 the environment is not ready (nothing was run), 3 the GUI is not
# available for the client steps (the exact reason is in the summary).
[CmdletBinding()]
param(
	# Rebuild the Rust binaries and the Fabric test-client mod first.
	[switch]$Build,
	# Check the environment and print the plan without starting a stand or a client.
	[switch]$DryRun,
	[string]$RunDir = '',
	[string]$GoldenDir = "$(if ($env:MINERUST_DATA) { $env:MINERUST_DATA } else { 'E:\MineRust-data' })\golden",
	# The light-probe cells (seven named points). Defaults to the committed file.
	[string]$LightPoints = '',
	# The block-state light-property report written by the in-world client.
	[string]$LightPropsPath = "$(if ($env:MINERUST_DATA) { $env:MINERUST_DATA } else { 'E:\MineRust-data' })\reports\lightprops.json",
	# Per-step timeout. The full ours run (with the golden producer) is the
	# longest step, so the default leaves room for two vanilla runs.
	[int]$StepTimeoutSec = 3600,
	# Replay timing: the recorded pace and the compressed one. Шаг 31e: the
	# owner asked for one compressed run at --speed 4 --max-gap-ticks 1.
	[double]$SlowSpeed = 1.0,
	[double]$FastSpeed = 4.0,
	[int]$FastMaxGapTicks = 1,
	# Optional partial runs (the full run does all four).
	[switch]$SkipGolden,
	[switch]$SkipLight,
	[switch]$SkipReplay
)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = Split-Path -Parent (Split-Path -Parent $here)
$runner = Join-Path $here 'run-scenario.ps1'
. (Join-Path $here 'scenario-lib.ps1')
. (Join-Path $here 'golden.ps1')

# --- paths -----------------------------------------------------------------
$vanillaDir = "$env:MINERUST_DATA\vanilla"
$templateWorldDir = "$env:MINERUST_DATA\world-template-v3"
$serverJar = "$env:MINERUST_DATA\server.jar"
$reportsDir = "$env:MINERUST_DATA\reports"
$buildProfile = 'debug'
$serverExe = Join-Path $repo "target\$buildProfile\server.exe"
$mcproxyExe = Join-Path $repo "target\$buildProfile\mcproxy.exe"
$traceDumpExe = Join-Path $repo "target\$buildProfile\trace-dump.exe"
$replayBotExe = Join-Path $repo "target\$buildProfile\replay-bot.exe"
$modJar = Join-Path $here 'mod\build\libs\testclient-mod-0.1.0.jar'
$gradleBat = "$env:MINERUST_DATA\gradle-dist\gradle-9.9.1\bin\gradle.bat"
$vanillaProps = Join-Path $vanillaDir 'server.properties'
$controlPorts = @(25571, 25572, 25573, 25574, 25575, 25576, 25577, 25578, 25579, 25580, 25581)
$standPorts = @(25565, 25566, 25575)
# Recordings the replay step reads (the owner's files, never committed).
$replayTraces = [ordered]@{
	s22  = "$env:MINERUST_DATA\autotests\step26a-vanilla-s22-r4\mcproxy\proxy-conn-1.jsonl"
	s26b = "$env:MINERUST_DATA\autotests\2026-11-30_s26b-vanilla-r5\mcproxy\proxy-conn-1.jsonl"
}
$replayMaxUses = @{ s22 = 15; s26b = 10 }
$lightPointNames = @(
	'open_sky', 'under_overhang', 'pit', 'cave_near_spawn', 'pond', 'shadowed_slope',
	'surface_above_cave'
)

if (-not $RunDir) {
	$RunDir = Join-Path "$env:MINERUST_DATA\autotests" ((Get-Date -Format 'yyyy-MM-dd_HHmm') + '_step30-live')
}
New-Item -ItemType Directory -Path $RunDir -Force | Out-Null
if (-not $LightPoints) { $LightPoints = Join-Path $here 'step30-light-points.json' }
$script:startedAt = Get-Date
$script:steps = New-Object System.Collections.ArrayList
$script:facts = New-Object System.Collections.Generic.List[string]

# --- small helpers ---------------------------------------------------------

function Quote-Arg([string]$value) {
	if ($value -match '\s') { return '"' + $value + '"' }
	return $value
}

# Runs a child process with a timeout, logs stdout/stderr to the run directory
# and returns { ok, timedOut, exitCode, seconds, stdout, stderr, tail, command }.
function Invoke-Child {
	param(
		[string]$Label,
		[string]$Exe,
		[string[]]$Arguments,
		[int]$TimeoutSec,
		[string]$WorkDir = $repo
	)
	$stdout = Join-Path $RunDir ("{0}-stdout.log" -f $Label)
	$stderr = Join-Path $RunDir ("{0}-stderr.log" -f $Label)
	$command = ("{0} {1}" -f $Exe, ($Arguments -join ' '))
	$start = Get-Date
	# System.Diagnostics.Process, not `Start-Process -PassThru`: with redirected
	# output the latter never exposes ExitCode after the process exits (the
	# same finding the scenario runner records for its own server launch).
	$startInfo = New-Object System.Diagnostics.ProcessStartInfo
	$startInfo.FileName = $Exe
	$startInfo.Arguments = ($Arguments -join ' ')
	$startInfo.WorkingDirectory = $WorkDir
	$startInfo.UseShellExecute = $false
	$startInfo.RedirectStandardOutput = $true
	$startInfo.RedirectStandardError = $true
	$process = New-Object System.Diagnostics.Process
	$process.StartInfo = $startInfo
	if (-not $process.Start()) { throw "could not start $Exe" }
	$stdoutTask = $process.StandardOutput.ReadToEndAsync()
	$stderrTask = $process.StandardError.ReadToEndAsync()
	$timedOut = -not $process.WaitForExit($TimeoutSec * 1000)
	if ($timedOut) {
		try { $process.Kill() } catch { }
		$null = $process.WaitForExit(15000)
		$exitCode = $null
	} else {
		$exitCode = $process.ExitCode
	}
	$stdoutText = $stdoutTask.Result
	$stderrText = $stderrTask.Result
	Set-Content -LiteralPath $stdout -Value $stdoutText -Encoding utf8
	Set-Content -LiteralPath $stderr -Value $stderrText -Encoding utf8
	$seconds = [Math]::Round(((Get-Date) - $start).TotalSeconds, 1)
	$tail = @()
	foreach ($text in @($stdoutText, $stderrText)) {
		if ($text) { $tail += @($text -split "`r?`n" | Where-Object { $_ -ne '' }) }
	}
	$tail = @($tail | Select-Object -Last 50)
	return [PSCustomObject]@{
		label    = $Label
		ok       = (-not $timedOut -and $exitCode -eq 0)
		timedOut = $timedOut
		exitCode = $exitCode
		seconds  = $seconds
		stdout   = $stdout
		stderr   = $stderr
		tail     = $tail
		command  = $command
	}
}

# Records one step. `Facts` is a list of strings, `Tail` the log excerpt a
# failure report keeps (step 30a.6).
function Add-Step {
	param(
		[string]$Name,
		[bool]$Ok,
		[double]$Seconds,
		[string[]]$Facts = @(),
		[object[]]$Rows = @(),
		[string[]]$Tail = @(),
		[string]$Error = ''
	)
	$entry = [PSCustomObject]@{
		name    = $Name
		ok      = $Ok
		seconds = $Seconds
		facts   = @($Facts)
		rows    = @($Rows)
		error   = $Error
		tail    = @($Tail | Select-Object -Last 50)
	}
	$script:steps.Add($entry) | Out-Null
	$mark = if ($Ok) { 'PASS' } else { 'FAIL' }
	Write-Host ("[{0}] {1} ({2}s)" -f $mark, $Name, $Seconds)
	foreach ($fact in $Facts) { Write-Host ("      {0}" -f $fact) }
	if (-not $Ok -and $Error) { Write-Host ("      error: {0}" -f $Error) }
	return $entry
}

# True when the process command line belongs to this project or its test stand.
function Test-ProjectJava {
	param($Process)
	$line = [string]$Process.CommandLine
	return ($line -match 'MineRust|minerust|testclient|world-template|mcproxy|\\clients\\')
}

# Kills the project's servers, proxies and clients (step 30a.6). It never
# touches the outer script's own process and never a java that is not ours.
function Stop-ProjectProcesses {
	foreach ($name in @('server.exe', 'mcproxy.exe', 'trace-dump.exe', 'replay-bot.exe')) {
		Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($name)) -ErrorAction SilentlyContinue |
			Stop-Process -Force -ErrorAction SilentlyContinue
	}
	$java = @(Get-CimInstance Win32_Process -Filter "Name='java.exe'" -ErrorAction SilentlyContinue |
		Where-Object { Test-ProjectJava $_ })
	foreach ($process in $java) {
		Stop-Process -Id $process.ProcessId -Force -ErrorAction SilentlyContinue
	}
	if ($java.Count -gt 0) {
		Write-Host ("  cleaned up {0} project java process(es)" -f $java.Count)
	}
}

# Reads `key=value` pairs of a properties file, ignoring comments.
function Read-Properties([string]$Path) {
	$map = @{}
	foreach ($line in @(Get-Content -LiteralPath $Path -ErrorAction Stop)) {
		$trim = $line.Trim()
		if (-not $trim -or $trim.StartsWith('#')) { continue }
		$eq = $trim.IndexOf('=')
		if ($eq -lt 1) { continue }
		$map[$trim.Substring(0, $eq)] = $trim.Substring($eq + 1)
	}
	return $map
}

# The GUI conditions step 30a.7 reports. `available` is false when the process
# has no interactive desktop; the exact reason is kept for the summary.
function Get-GuiStatus {
	$sessionId = $null
	$interactive = [Environment]::UserInteractive
	try { $sessionId = (Get-Process -Id $PID).SessionId } catch { }
	$screen = $null
	$screenError = $null
	try {
		Add-Type -AssemblyName System.Windows.Forms
		$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
		$screen = ("{0}x{1}" -f $bounds.Width, $bounds.Height)
	} catch {
		$screenError = $_.Exception.Message
	}
	$available = $interactive -and ($null -ne $sessionId) -and ($sessionId -ne 0) -and ($null -ne $screen)
	return [PSCustomObject]@{
		available     = $available
		userInteractive = $interactive
		sessionId     = $sessionId
		screen        = $screen
		screenError   = $screenError
		pid           = $PID
	}
}

# --- step 1: preconditions (30a.1) ----------------------------------------

function Test-Preconditions {
	$errors = New-Object System.Collections.Generic.List[string]
	$facts = New-Object System.Collections.Generic.List[string]

	$java = Get-Command java -ErrorAction SilentlyContinue
	if (-not $java) {
		$errors.Add('java is not on PATH; install a JDK 25 (the 26.3 client needs it) or add it to PATH')
	} else {
		# `java -version` writes to stderr; with $ErrorActionPreference = 'Stop'
		# Windows PowerShell treats that redirect as a terminating error.
		$previous = $ErrorActionPreference
		$ErrorActionPreference = 'Continue'
		try { $version = (& java -version 2>&1 | Select-Object -First 1) }
		finally { $ErrorActionPreference = $previous }
		$facts.Add(("java: {0} ({1})" -f $java.Source, $version))
	}

	if ($Build) {
		Write-Host 'building the Rust binaries ...'
		Push-Location $repo
		try {
			& cargo build -p server
			if ($LASTEXITCODE -ne 0) { $errors.Add('cargo build -p server failed') }
			& cargo build -p parity --bins
			if ($LASTEXITCODE -ne 0) { $errors.Add('cargo build -p parity --bins failed') }
		} finally { Pop-Location }
		Write-Host 'building the test-client mod ...'
		if (-not (Test-Path -LiteralPath $gradleBat)) {
			$errors.Add("gradle not found at $gradleBat; the mod cannot be rebuilt")
		} else {
			Push-Location (Join-Path $here 'mod')
			try {
				$previousHome = $env:GRADLE_USER_HOME
				$env:GRADLE_USER_HOME = "$env:MINERUST_DATA\gradle-home"
				& $gradleBat --offline build
				if ($LASTEXITCODE -ne 0) { $errors.Add('mod gradle build failed') }
			} finally {
				$env:GRADLE_USER_HOME = $previousHome
				Pop-Location
			}
		}
	}

	foreach ($exe in @($serverExe, $mcproxyExe, $traceDumpExe, $replayBotExe)) {
		if (-not (Test-Path -LiteralPath $exe)) {
			$errors.Add("missing $exe; run with -Build")
		}
	}
	if (-not $Build -and (Test-Path -LiteralPath $repo)) {
		# Examples/tests/benches are separate cargo targets and do not make the
		# binaries stale; only library/bin sources count.
		$newest = Get-ChildItem -LiteralPath (Join-Path $repo 'crates') -Recurse -File -Filter '*.rs' |
			Where-Object { $_.FullName -notmatch '\\(examples|tests|benches)\\' } |
			Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
		foreach ($exe in @($serverExe, $mcproxyExe, $traceDumpExe, $replayBotExe)) {
			if ((Test-Path -LiteralPath $exe) -and $newest -and
				(Get-Item -LiteralPath $exe).LastWriteTimeUtc -lt $newest.LastWriteTimeUtc) {
				$errors.Add(("{0} is older than {1}; run with -Build" -f [IO.Path]::GetFileName($exe), $newest.Name))
			}
		}
	}
	if (-not (Test-Path -LiteralPath $modJar)) {
		$errors.Add("missing the mod jar at $modJar; run with -Build")
	} else {
		$facts.Add(("mod jar: {0} ({1} bytes)" -f $modJar, (Get-Item -LiteralPath $modJar).Length))
	}
	foreach ($path in @($vanillaProps, $serverJar, $templateWorldDir)) {
		if (-not (Test-Path -LiteralPath $path)) { $errors.Add("missing $path") }
	}
	if (Test-Path -LiteralPath $vanillaProps) {
		$props = Read-Properties $vanillaProps
		$mode = [string]$props['gamemode']
		if ($mode -ne 'survival') {
			$errors.Add(("vanilla gamemode is '{0}', the live run requires 'survival' (set gamemode=survival in {1})" -f $mode, $vanillaProps))
		} else {
			$facts.Add(("vanilla gamemode: survival (difficulty '{0}')" -f $props['difficulty']))
		}
	}
	# Ports and foreign project java are checked in the dry run too: it is the
	# mode that is supposed to answer "can a live run start right now?". A dry
	# run reports them as facts prefixed `would block`, so it does not need the
	# machine to be free; the live run treats them as hard errors.
	$portBlocks = New-Object System.Collections.Generic.List[string]
	foreach ($port in ($standPorts + $controlPorts | Sort-Object -Unique)) {
		$listeners = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
		if ($listeners.Count -gt 0) {
			$owners = @($listeners | ForEach-Object { $_.OwningProcess } | Sort-Object -Unique)
			$portBlocks.Add(("port {0} is already listening (pid {1}); stop it with: Stop-Process -Id {1} -Force" -f $port, ($owners -join ',')))
		}
	}
	$foreign = @(Get-CimInstance Win32_Process -Filter "Name='java.exe'" -ErrorAction SilentlyContinue |
		Where-Object { Test-ProjectJava $_ })
	if ($foreign.Count -gt 0) {
		$list = ($foreign | ForEach-Object { "{0}: {1}" -f $_.ProcessId, ([string]$_.CommandLine).Substring(0, [Math]::Min(120, ([string]$_.CommandLine).Length)) }) -join ' | '
		$portBlocks.Add(("a project java process is already running: {0}; kill it with: {1}" -f $list,
				(($foreign | ForEach-Object { "Stop-Process -Id $($_.ProcessId) -Force" }) -join '; ')))
	}
	if ($DryRun) {
		foreach ($block in $portBlocks) { $facts.Add(("would block: {0}" -f $block)) }
	} else {
		foreach ($block in $portBlocks) { $errors.Add($block) }
	}
	if (-not (Test-Path -LiteralPath $LightPoints)) {
		$errors.Add("missing the light points file $LightPoints; regenerate it with: cargo run -p parity --example light_points -- <vanilla.jsonl> $LightPoints")
	} else {
		$document = Get-Content -LiteralPath $LightPoints -Raw | ConvertFrom-Json
		$names = @($document.points | ForEach-Object { [string]$_.name })
		$missing = @($lightPointNames | Where-Object { $_ -notin $names })
		if ($missing.Count -gt 0) {
			$errors.Add(("the light points file is missing: {0}" -f ($missing -join ', ')))
		} else {
			$facts.Add(("light points: {0} cell(s), all seven categories" -f @($document.points).Count))
		}
	}
	foreach ($id in $replayTraces.Keys) {
		if (-not (Test-Path -LiteralPath $replayTraces[$id])) {
			$errors.Add("missing the vanilla replay trace for ${id}: $($replayTraces[$id])")
		}
	}
	if (-not (Test-Path -LiteralPath $reportsDir)) {
		$errors.Add("missing the reports directory $reportsDir (generate it with tools\generate-reports.ps1)")
	}
	$gui = Get-GuiStatus
	if (-not $gui.available) {
		$facts.Add(("GUI: unavailable (userInteractive={0}, session={1}, screen={2}, screenError={3})" -f
					$gui.userInteractive, $gui.sessionId, $gui.screen, $gui.screenError))
	} else {
		$facts.Add(("GUI: interactive session {0}, screen {1}" -f $gui.sessionId, $gui.screen))
	}

	$ok = ($errors.Count -eq 0)
	return [PSCustomObject]@{
		ok      = $ok
		errors  = @($errors)
		facts   = @($facts)
		gui     = $gui
	}
}

# --- step 2: golden (30a.2) ------------------------------------------------

function Get-GoldenParts([string]$ScenarioId) {
	$file = Get-ChildItem (Join-Path $here 'scenarios') -Filter '*.json' |
		Where-Object { ((Get-Content $_.FullName -Raw | ConvertFrom-Json).id) -eq $ScenarioId } |
		Select-Object -First 1
	if (-not $file) { throw "no scenario file for '$ScenarioId'" }
	$config = Get-Content $file.FullName -Raw | ConvertFrom-Json
	$key = Get-GoldenKey -ScenarioPath $file.FullName -ServerJar $serverJar `
		-WorldDir $templateWorldDir -ServerProperties $vanillaProps
	return [PSCustomObject]@{ key = $key.key; config = $config }
}

function Invoke-GoldenStep {
	$ids = @('s22', 's26b', 's17')
	$rows = New-Object System.Collections.ArrayList
	$tails = New-Object System.Collections.Generic.List[string]
	$errors = New-Object System.Collections.Generic.List[string]
	$seconds = 0.0
	$allOk = $true
	foreach ($id in $ids) {
		$parts = Get-GoldenParts $id
		$key = $parts.key
		$before = if (Read-Golden $GoldenDir $id $key) { 'hit' } else { 'miss' }
		# One scenario per child process: `powershell.exe -File` binds a
		# comma-joined `-Scenarios` argument as one string, which the runner
		# then treats as a single unknown scenario id.
		$runSub = Join-Path $RunDir ("golden-ours-$id")
		$arguments = @(
			'-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Quote-Arg $runner),
			'-Scenarios', $id, '-Target', 'ours',
			'-RunDir', (Quote-Arg $runSub), '-GoldenDir', (Quote-Arg $GoldenDir),
			'-VanillaGamerules'
		)
		# s22 declares an operator; the vanilla producer needs the same
		# opLevel/playerA to teleport the client, otherwise its check fails.
		$opLevel = if ($parts.config.PSObject.Properties.Name -contains 'opLevel') { [int]$parts.config.opLevel } else { 0 }
		if ($opLevel -gt 0) {
			$arguments += @('-VanillaOpsLevel', ([string]$opLevel), '-VanillaOpsPlayer', ([string]$parts.config.playerA))
		}
		# s26b and s17 place through the real creative use path (the vanilla
		# producer grants creative over its console). Our server has no
		# console, so the generated config has to carry game_mode = 1;
		# otherwise it starts in survival and every placement is rejected.
		if ($id -in @('s26b', 's17')) {
			$arguments += @('-OursGameMode', '1')
		}
		$child = Invoke-Child -Label ("golden-{0}" -f $id) -Exe 'powershell.exe' -Arguments $arguments -TimeoutSec $StepTimeoutSec
		$seconds += $child.seconds
		foreach ($line in @($child.tail)) { $tails.Add($line) | Out-Null }
		$facts = @()
		if (Test-Path -LiteralPath (Join-Path $runSub 'summary.txt')) {
			$facts = @(Get-Content -LiteralPath (Join-Path $runSub 'summary.txt'))
		}
		$row = [PSCustomObject]@{ scenario = $id; before = $before; key = $key; after = ''; diffs = $null; status = '' }
		$row.after = if (Read-Golden $GoldenDir $id $key) { 'hit' } else { 'miss' }
		$line = @($facts | Where-Object { $_ -match ("^golden {0}: (hit|miss)" -f [regex]::Escape($id)) } |
			Select-Object -Last 1)
		if ($line.Count -gt 0) {
			$match = [regex]::Match($line[0], '^golden \S+: (hit|miss).*diffs=(\d+)')
			if ($match.Success) {
				$row.status = $match.Groups[1].Value
				$row.diffs = [int]$match.Groups[2].Value
			}
		}
		$rows.Add($row) | Out-Null
		if ($child.timedOut) {
			$allOk = $false
			$errors.Add(("{0}: timed out after {1}s" -f $id, $StepTimeoutSec)) | Out-Null
		} elseif (-not $child.ok) {
			$allOk = $false
			$errors.Add(("{0}: the ours run exited {1}" -f $id, $child.exitCode)) | Out-Null
		}
		if ($row.after -ne 'hit' -or ($null -ne $row.diffs -and $row.diffs -gt 0)) { $allOk = $false }
	}
	$factsOut = @($rows | ForEach-Object {
			("{0}: {1} -> {2} compare={3} diffs={4}" -f $_.scenario, $_.before, $_.after, $_.status, $_.diffs)
		})
	return [PSCustomObject]@{
		ok      = $allOk
		seconds = [Math]::Round($seconds, 1)
		rows    = @($rows)
		facts   = $factsOut
		tail    = @($tails | Select-Object -Last 50)
		error   = if ($errors.Count -gt 0) { $errors -join '; ' } else { '' }
	}
}

# --- step 3: light by client (30a.3) --------------------------------------

function Invoke-LightStep {
	$vanillaRun = Join-Path $RunDir 'light-vanilla'
	$oursRun = Join-Path $RunDir 'light-ours'
	$common = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Quote-Arg $runner),
		'-Scenarios', 'step30-light', '-LightPoints', (Quote-Arg $LightPoints))
	$vanilla = Invoke-Child -Label 'light-vanilla' -Exe 'powershell.exe' `
		-Arguments ($common + @('-Target', 'vanilla', '-RunDir', (Quote-Arg $vanillaRun), '-VanillaGamerules')) `
		-TimeoutSec $StepTimeoutSec
	$ours = Invoke-Child -Label 'light-ours' -Exe 'powershell.exe' `
		-Arguments ($common + @('-Target', 'ours', '-RunDir', (Quote-Arg $oursRun),
			'-LightPropsPath', (Quote-Arg $LightPropsPath))) `
		-TimeoutSec $StepTimeoutSec

	$vanillaJson = Join-Path $vanillaRun 'step30-light.json'
	$oursJson = Join-Path $oursRun 'step30-light.json'
	$rows = New-Object System.Collections.ArrayList
	$difficulty = 0
	# The client returns coordinates and light only; the reason each cell was
	# chosen lives in the points file, so the table repeats it from there.
	$whyByName = @{}
	foreach ($point in @((Get-Content -LiteralPath $LightPoints -Raw | ConvertFrom-Json).points)) {
		$whyByName[[string]$point.name] = [string]$point.why
	}
	if ((Test-Path -LiteralPath $vanillaJson) -and (Test-Path -LiteralPath $oursJson)) {
		$vanillaReadings = @((Get-Content -LiteralPath $vanillaJson -Raw | ConvertFrom-Json).readings)
		$oursReadings = @((Get-Content -LiteralPath $oursJson -Raw | ConvertFrom-Json).readings)
		$oursByName = @{}
		foreach ($reading in $oursReadings) { $oursByName[[string]$reading.name] = $reading }
		foreach ($reading in $vanillaReadings) {
			$name = [string]$reading.name
			$mine = $oursByName[$name]
			$same = ($null -ne $mine) -and ($mine.sky -eq $reading.sky) -and ($mine.block -eq $reading.block)
			if (-not $same) { $difficulty++ }
			$rows.Add([PSCustomObject]@{
					point  = $name
					x      = [int]$reading.x
					y      = [int]$reading.y
					z      = [int]$reading.z
					vanillaSky   = $reading.sky
					vanillaBlock = $reading.block
					oursSky      = if ($mine) { $mine.sky } else { $null }
					oursBlock    = if ($mine) { $mine.block } else { $null }
					same   = [bool]$same
					why    = [string]$whyByName[$name]
				}) | Out-Null
		}
	}
	$ok = ($vanilla.ok -and $ours.ok -and $rows.Count -ge 7 -and $difficulty -eq 0)
	$facts = @($rows | ForEach-Object {
			("{0} ({1},{2},{3}): vanilla sky/block {4}/{5}, ours {6}/{7}{8}" -f
				$_.point, $_.x, $_.y, $_.z, $_.vanillaSky, $_.vanillaBlock, $_.oursSky, $_.oursBlock,
				$(if ($_.same) { '' } else { ' DIFF' }))
		})
	return [PSCustomObject]@{
		ok         = $ok
		seconds    = [Math]::Round($vanilla.seconds + $ours.seconds, 1)
		rows       = @($rows)
		difficulty = $difficulty
		facts      = $facts
		tail       = @($vanilla.tail + $ours.tail)
		error      = if (-not $vanilla.ok) { "the vanilla light run failed (exit $($vanilla.exitCode))" } elseif (-not $ours.ok) { "the ours light run failed (exit $($ours.exitCode))" } elseif ($rows.Count -lt 7) { 'fewer than seven readings' } elseif ($difficulty -gt 0) { "$difficulty point(s) differ at tolerance 0" } else { '' }
		command    = ($vanilla.command + ' ; ' + $ours.command)
	}
}

# --- step 4: lightprops (30a.4) -------------------------------------------

function Get-LightPropsSummary {
	if (-not (Test-Path -LiteralPath $LightPropsPath)) {
		return [PSCustomObject]@{ ok = $false; size = 0; states = 0; emitters = 0; error = "lightprops report not written: $LightPropsPath" }
	}
	$size = (Get-Item -LiteralPath $LightPropsPath).Length
	$document = Get-Content -LiteralPath $LightPropsPath -Raw | ConvertFrom-Json
	$states = [int]$document.states
	$entries = @($document.statesById.PSObject.Properties)
	$emitters = @($entries | Where-Object { [int]$_.Value.emission -gt 0 }).Count
	$ok = ($states -gt 0 -and $entries.Count -eq $states -and $emitters -gt 0)
	return [PSCustomObject]@{
		ok       = $ok
		size     = $size
		states   = $states
		emitters = $emitters
		error    = if ($states -le 0) { 'the report has no states' } elseif ($emitters -le 0) { 'the report has no emitting state' } else { '' }
	}
}

# --- step 5: replay-bot (30a.5) -------------------------------------------

# Writes a replay server config over a fresh copy of the template world with
# the S22/S26b fixture geometry, so the replayed serverbound stream lands the
# same way it did on the vanilla stand.
function New-ReplayStand([string]$worldDir, [string]$configPath, [string]$geometryPath) {
	if (Test-Path -LiteralPath $worldDir) { Remove-Item -LiteralPath $worldDir -Recurse -Force }
	New-Item -ItemType Directory -Path $worldDir | Out-Null
	Get-ChildItem -LiteralPath $templateWorldDir -Force | Copy-Item -Destination $worldDir -Recurse -Force

	$lines = New-Object System.Collections.Generic.List[string]
	foreach ($id in @('s22', 's26b')) {
		$file = Get-ChildItem (Join-Path $here 'scenarios') -Filter "$id-*.json" | Select-Object -First 1
		if (-not $file) { throw "no scenario file for $id" }
		$cfg = Get-Content $file.FullName -Raw | ConvertFrom-Json
		foreach ($command in @($cfg.geometry)) { $lines.Add([string]$command) }
	}
	if ($lines.Count -eq 0) { throw 'no replay geometry' }
	$lines | Set-Content -LiteralPath $geometryPath -Encoding utf8

	$config = Get-Content -LiteralPath (Join-Path $repo 'server.toml') -Raw
	$config = $config -replace 'listen\s*=\s*"[^"]*"', 'listen = "127.0.0.1:25566"'
	$config = $config -replace "world_dir\s*=\s*'[^']*'", ("world_dir = '{0}'" -f ($worldDir -replace '\\', '/'))
	$saveDir = Join-Path $RunDir 'replay-save'
	if (Test-Path -LiteralPath $saveDir) { Remove-Item -LiteralPath $saveDir -Recurse -Force }
	$config = $config -replace "save_dir\s*=\s*'[^']*'", ("save_dir = '{0}'" -f ($saveDir -replace '\\', '/'))
	$geometry = $geometryPath -replace '\\', '/'
	if ($config -match '(?m)^dev_geometry\s*=') {
		$config = $config -replace '(?m)^dev_geometry\s*=.*$', ("dev_geometry = `"{0}`"" -f $geometry)
	} else {
		$config = $config.TrimEnd() + "`r`ndev_geometry = `"$geometry`"`r`n"
	}
	$config | Set-Content -LiteralPath $configPath -Encoding utf8
}

function Invoke-ReplayPass([string]$id, [double]$speed, [int]$maxGapTicks) {
	$trace = $replayTraces[$id]
	$tag = if ($speed -eq $SlowSpeed -and $maxGapTicks -eq 0) { 'slow' } else { 'fast' }
	$out = Join-Path $RunDir ("replay-{0}-{1}.jsonl" -f $id, $tag)
	$arguments = @(
		'--trace', (Quote-Arg $trace), '--port', '25566', '--out', (Quote-Arg $out),
		'--compare', (Quote-Arg $trace), '--max-uses', ([string]$replayMaxUses[$id]), '--json',
		'--speed', ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0}', $speed))
	)
	if ($maxGapTicks -gt 0) { $arguments += @('--max-gap-ticks', ([string]$maxGapTicks)) }
	return Invoke-Child -Label ("replay-{0}-{1}" -f $id, $tag) -Exe $replayBotExe -Arguments $arguments -TimeoutSec $StepTimeoutSec
}

function Invoke-ReplayStep {
	$worldDir = Join-Path $RunDir 'replay-world'
	$configPath = Join-Path $RunDir 'server-replay.toml'
	$geometryPath = Join-Path $RunDir 'replay-geometry.txt'
	New-ReplayStand $worldDir $configPath $geometryPath

	$serverOut = Join-Path $RunDir 'replay-server-stdout.log'
	$serverErr = Join-Path $RunDir 'replay-server-stderr.log'
	$server = Start-Process -FilePath $serverExe -ArgumentList @('--config', (Quote-Arg $configPath)) `
		-PassThru -NoNewWindow -WorkingDirectory $repo `
		-RedirectStandardOutput $serverOut -RedirectStandardError $serverErr
	try {
		$deadline = (Get-Date).AddSeconds(180)
		$listening = $false
		while ((Get-Date) -lt $deadline) {
			if ($server.HasExited) { throw "the replay server exited during startup (code $($server.ExitCode)); see $serverOut / $serverErr" }
			if (Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue) { $listening = $true; break }
			Start-Sleep -Milliseconds 500
		}
		if (-not $listening) { throw 'the replay server did not open 25566 within 180s' }

		$rows = New-Object System.Collections.ArrayList
		$allOk = $true
		foreach ($id in $replayTraces.Keys) {
			$slow = Invoke-ReplayPass $id $SlowSpeed 0
			$fast = Invoke-ReplayPass $id $FastSpeed $FastMaxGapTicks
			$slowJson = $null
			$fastJson = $null
			try { $slowJson = (Get-Content -LiteralPath $slow.stdout -Raw | ConvertFrom-Json) } catch { }
			try { $fastJson = (Get-Content -LiteralPath $fast.stdout -Raw | ConvertFrom-Json) } catch { }
			$identical = ($null -ne $slowJson) -and ($slowJson.identical -eq $true)
			$ok = ($slow.ok -and $fast.ok -and $identical)
			if (-not $ok) { $allOk = $false }
			$rows.Add([PSCustomObject]@{
					scenario = $id
					slowSeconds = $slow.seconds
					fastSeconds = $fast.seconds
					slowIdentical = if ($slowJson) { [bool]$slowJson.identical } else { $null }
					fastIdentical = if ($fastJson) { [bool]$fastJson.identical } else { $null }
					slowSent = if ($slowJson) { $slowJson.sent } else { $null }
					fastSent = if ($fastJson) { $fastJson.sent } else { $null }
					countRows = if ($slowJson) { $slowJson.count_rows } else { $null }
					payloadRows = if ($slowJson) { $slowJson.payload_rows } else { $null }
					ok = $ok
				}) | Out-Null
		}
		$facts = @($rows | ForEach-Object {
				("{0}: slow {1}s identical={2} sent={3}; fast {4}s identical={5} sent={6}; countRows={7} payloadRows={8}" -f
					$_.scenario, $_.slowSeconds, $_.slowIdentical, $_.slowSent,
					$_.fastSeconds, $_.fastIdentical, $_.fastSent, $_.countRows, $_.payloadRows)
			})
		$seconds = [Math]::Round((($rows | ForEach-Object { $_.slowSeconds + $_.fastSeconds }) | Measure-Object -Sum).Sum, 1)
		return [PSCustomObject]@{
			ok      = $allOk
			seconds = $seconds
			rows    = @($rows)
			facts   = $facts
			tail    = @(Get-Content -LiteralPath $serverOut -Tail 50 -ErrorAction SilentlyContinue)
			error   = if ($allOk) { '' } else { 'at least one replay pass was not identical (see the row facts; entities/batching are the known causes from step 29a.3)' }
		}
	} finally {
		if (-not $server.HasExited) {
			try { $server.Kill() } catch { }
			$null = $server.WaitForExit(15000)
		}
	}
}

# --- summary ---------------------------------------------------------------

function Write-Summary([bool]$DryRun, $Preconditions) {
	$finished = Get-Date
	$duration = [Math]::Round(($finished - $script:startedAt).TotalSeconds, 1)
	$failed = @($script:steps | Where-Object { -not $_.ok })
	$summary = [PSCustomObject]@{
		step        = '30a'
		runDir      = $RunDir
		dryRun      = $DryRun
		startedAt   = $script:startedAt.ToString('o')
		finishedAt  = $finished.ToString('o')
		durationSec = $duration
		preconditions = $Preconditions
		steps       = @($script:steps)
	}
	$jsonPath = Join-Path $RunDir 'summary-step30.json'
	$summary | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $jsonPath -Encoding utf8

	$md = New-Object System.Collections.Generic.List[string]
	$md.Add('# Step 30a live run')
	$md.Add('')
	$md.Add(('- Run directory: `{0}`' -f $RunDir))
	$md.Add(('- Started: {0}' -f $script:startedAt.ToString('s')))
	$md.Add(('- Duration: {0} s' -f $duration))
	$md.Add(('- Mode: {0}' -f $(if ($DryRun) { 'dry run' } else { 'live' })))
	$md.Add(('- Result: {0} step(s) failed' -f $failed.Count))
	$md.Add('')
	$md.Add('## Preconditions (30a.1)')
	$md.Add('')
	foreach ($fact in $Preconditions.facts) { $md.Add(('- {0}' -f $fact)) }
	foreach ($error in $Preconditions.errors) { $md.Add(('- **ERROR:** {0}' -f $error)) }
	$md.Add('')
	$md.Add('## Steps')
	$md.Add('')
	$md.Add('| step | result | seconds | note |')
	$md.Add('| --- | --- | ---: | --- |')
	foreach ($step in $script:steps) {
		$md.Add(('| {0} | {1} | {2} | {3} |' -f $step.name, $(if ($step.ok) { 'PASS' } else { 'FAIL' }), $step.seconds, $step.error))
	}
	$md.Add('')

	$golden = @($script:steps | Where-Object { $_.name -eq 'golden' } | Select-Object -First 1)
	$light = @($script:steps | Where-Object { $_.name -eq 'light' } | Select-Object -First 1)
	$props = @($script:steps | Where-Object { $_.name -eq 'lightprops' } | Select-Object -First 1)
	$replay = @($script:steps | Where-Object { $_.name -eq 'replay' } | Select-Object -First 1)

	if ($golden.Count -gt 0) {
		$md.Add('## Golden S22/S26b/S17 (30a.2)')
		$md.Add('')
		$md.Add('| scenario | before | after | compare | diffs |')
		$md.Add('| --- | --- | --- | --- | ---: |')
		foreach ($row in $golden[0].rows) {
			$md.Add(('| {0} | {1} | {2} | {3} | {4} |' -f $row.scenario, $row.before, $row.after, $row.status, $row.diffs))
		}
		$md.Add('')
	}
	if ($light.Count -gt 0) {
		$md.Add('## Light by client (30a.3, tolerance 0)')
		$md.Add('')
		$md.Add('| point | cell | vanilla sky/block | ours sky/block | why |')
		$md.Add('| --- | --- | --- | --- | --- |')
		foreach ($row in $light[0].rows) {
			$md.Add(('| {0} | ({1},{2},{3}) | {4}/{5} | {6}/{7} | {8} |' -f
					$row.point, $row.x, $row.y, $row.z, $row.vanillaSky, $row.vanillaBlock,
					$row.oursSky, $row.oursBlock, $row.why))
		}
		$md.Add('')
	}
	if ($props.Count -gt 0) {
		$md.Add('## lightprops (30a.4)')
		$md.Add('')
		foreach ($fact in $props[0].facts) { $md.Add(('- {0}' -f $fact)) }
		$md.Add('')
	}
	if ($replay.Count -gt 0) {
		$md.Add('## Replay-bot (30a.5)')
		$md.Add('')
		$md.Add('| scenario | slow s | fast s | slow identical | fast identical | sent slow/fast | counts |')
		$md.Add('| --- | ---: | ---: | --- | --- | --- | --- |')
		foreach ($row in $replay[0].rows) {
			$md.Add(('| {0} | {1} | {2} | {3} | {4} | {5}/{6} | {7}/{8} |' -f
					$row.scenario, $row.slowSeconds, $row.fastSeconds, $row.slowIdentical,
					$row.fastIdentical, $row.slowSent, $row.fastSent, $row.countRows, $row.payloadRows))
		}
		$md.Add('')
	}

	$md.Add('## Failures')
	$md.Add('')
	if ($failed.Count -eq 0) {
		$md.Add('- none')
	} else {
		foreach ($step in $failed) {
			$md.Add(('### {0}' -f $step.name))
			$md.Add('')
			$md.Add(('- error: {0}' -f $step.error))
			$md.Add('- last 50 log lines:')
			$md.Add('')
			$md.Add('```')
			foreach ($line in $step.tail) { $md.Add($line) }
			$md.Add('```')
			$md.Add('')
		}
	}
	$mdPath = Join-Path $RunDir 'summary-step30.md'
	$md | Set-Content -LiteralPath $mdPath -Encoding utf8
	Write-Host ("summary: {0}" -f $mdPath)
	Write-Host ("summary: {0}" -f $jsonPath)
	return [PSCustomObject]@{ md = $mdPath; json = $jsonPath; failed = $failed.Count }
}

# --- main ------------------------------------------------------------------

$preconditions = Test-Preconditions
$gui = $preconditions.gui
try {
	if ($DryRun) {
		Add-Step 'preconditions' $preconditions.ok 0 $preconditions.facts -Tail @() `
			-Error ($preconditions.errors -join '; ')
		Add-Step 'dry-run plan' $true 0 @(
			("1. golden: one run per scenario (s22, s26b, s17): powershell -File {0} -Scenarios <id> -Target ours -RunDir {1}\golden-ours-<id> -GoldenDir {2} -VanillaGamerules -OursGameMode 1 (s26b/s17, creative use path)" -f $runner, $RunDir, $GoldenDir),
			("2. light vanilla: powershell -File {0} -Scenarios step30-light -Target vanilla -RunDir {1}\light-vanilla -LightPoints {2} -VanillaGamerules" -f $runner, $RunDir, $LightPoints),
			("3. light ours:    powershell -File {0} -Scenarios step30-light -Target ours -RunDir {1}\light-ours -LightPoints {2} -LightPropsPath {3}" -f $runner, $RunDir, $LightPoints, $LightPropsPath),
			("4. replay: {0} --trace <s22/s26b vanilla jsonl> --port 25566 --compare <same> --max-uses 15/10 --speed 1 and --speed {1} --max-gap-ticks {2}" -f $replayBotExe, $FastSpeed, $FastMaxGapTicks)
		)
		if (-not $preconditions.ok) {
			Write-Host ''
			Write-Host 'Environment is not ready (see the ERROR lines above). Nothing was started.'
			$result = Write-Summary $true $preconditions
			exit 2
		}
		$result = Write-Summary $true $preconditions
		exit 0
	}

	Add-Step 'preconditions' $preconditions.ok 0 $preconditions.facts -Tail @() `
		-Error ($preconditions.errors -join '; ')
	if (-not $preconditions.ok) {
		Write-Host ''
		Write-Host 'Environment is not ready; nothing was started. Fix the ERROR lines and rerun.'
		$result = Write-Summary $false $preconditions
		exit 2
	}
	if (-not $gui.available) {
		$message = ("GUI unavailable: userInteractive={0}, session={1}, screen={2}, screenError={3}. " +
			"The client steps need an interactive desktop session with a screen; run the script from " +
			"that session with: powershell -NoProfile -ExecutionPolicy Bypass -File {4}") -f
			$gui.userInteractive, $gui.sessionId, $gui.screen, $gui.screenError, $runner
		Add-Step 'gui' $false 0 @() -Error $message
		$result = Write-Summary $false $preconditions
		exit 3
	}

	if (-not $SkipGolden) {
		$step = Invoke-GoldenStep
		Add-Step 'golden' $step.ok $step.seconds -Facts $step.facts -Rows $step.rows -Tail $step.tail -Error $step.error
	}
	if (-not $SkipLight) {
		$step = Invoke-LightStep
		Add-Step 'light' $step.ok $step.seconds -Facts $step.facts -Rows $step.rows -Tail $step.tail -Error $step.error
		$props = Get-LightPropsSummary
		Add-Step 'lightprops' $props.ok 0 -Facts @(
			("path: {0}" -f $LightPropsPath),
			("size: {0} bytes" -f $props.size),
			("states: {0}" -f $props.states),
			("emitting states: {0}" -f $props.emitters)
		) -Error $props.error
	}
	if (-not $SkipReplay) {
		$step = Invoke-ReplayStep
		Add-Step 'replay' $step.ok $step.seconds -Facts $step.facts -Rows $step.rows -Tail $step.tail -Error $step.error
	}
} finally {
	Stop-ProjectProcesses
}

$result = Write-Summary $false $preconditions
if ($result.failed -gt 0) { exit 1 }
exit 0