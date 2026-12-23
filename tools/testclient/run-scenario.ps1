# tools/testclient - scenario orchestrator (stage V).
#
# Runs the visibility scenarios S1-S7 against the vanilla test stand:
# vanilla server ($env:MINERUST_DATA\vanilla; RCON 25575 for existing scenarios) behind mcproxy
# (127.0.0.1:25565 -> 25566, traces in <runDir>\mcproxy) with Fabric test
# clients launched already connected (quickPlay; the mod's `connect` is
# blocked, see README). Scenarios never reconnect inside one client
# session: relaunching a client = kill process + quickPlay again.
#
# Usage:
#   .\run-scenario.ps1                    # all scenarios, fresh runDir
#   .\run-scenario.ps1 -Scenarios s3      # one scenario
#   .\run-scenario.ps1 -Target ours       # stage G: our Rust server behind
#                                         # the same mcproxy instead of vanilla
#   .\run-scenario.ps1 -KeepStand         # leave stand+mcproxy running
#
# Results: <runDir>\summary.json, S7 facts in <runDir>\summary.txt, traces under <runDir>\mcproxy.
# The stand is always torn down in finally (own vanilla/mcproxy/clients).
[CmdletBinding()]
param(
	[string[]]$Scenarios = @('s1', 's1b', 's2', 's3', 's4', 's5', 's7'),
	[string]$RunDir = '',
	[ValidateSet('vanilla', 'ours')]
	[string]$Target = 'vanilla',
	# Game mode new players join in on our server (Шаг 14c). -1 (the default)
	# leaves the generated server-ours.toml untouched (survival). The S9
	# creative run uses 1: our server has no RCON to switch modes in game.
	[int]$OursGameMode = -1,
	# Development-only spawn override for our server (Шаг 14d): "x,y,z" is
	# written into the generated server-ours.toml as spawn_override. Empty
	# (the default) leaves the config untouched (the save's spawn). S8 uses it
	# to place the joining player above open water, since our server has no
	# RCON to teleport the player in game.
	[string]$OursSpawnOverride = '',
	# Development-only geometry file for our server (Шаг 15 п.2): setblock/fill
	# commands applied to the in-memory store at startup. Empty leaves the
	# generated config untouched. For S10 the runner writes the file from the
	# scenario definition before the stand starts (-OursDevGeometry is the path).
	[string]$OursDevGeometry = '',
	# Data-generation hook (Шаг 15 п.5): when set, the S11 vanilla run asks the
	# connected test client to dump every block state's collision-shape bottom
	# (public BlockState API) to this file. The server's collision_report reads
	# that file; it stays outside the repository.
	[string]$CollisionReport = '',
	# Hardness report for our server (Шаг 16a.4 п.4): the path is written into
	# the generated server-ours.toml as hardness_report, which switches the
	# survival dig timer on. It is never committed (E:\MineRust-data).
	[string]$HardnessReport = '',
	# Шаг 41: item stats and 2x2 recipes for the container clicks. Both are
	# written into the generated server config when set; without them the game
	# thread ignores container clicks (items) and leaves the crafting result
	# empty (recipes).
	[string]$ItemsReport = '',
	[string]$RecipesReport = '',
	# Шаг 52a/53: block -> primary drop item (reports/loot_tables.json). Written
	# into the generated config as loot_report; the break then spawns the block's
	# drop (Шаг 52c), which the item visibility streams (Шаг 53a). The item id is
	# resolved through registries_report, which the server.toml template already
	# carries; without this report a broken block leaves no item.
	[string]$LootReport = '',
	# Шаг 63a: which tool a block wants (reports/block_tags.json). Written into
	# the generated config as block_tags_report; the mining speed then takes the
	# tool kind from the block tags instead of a name heuristic.
	[string]$BlockTagsReport = '',
	# Шаг 32c: stage-1 block light. The report path is written into the
	# generated config as light_report; the switch turns light_recalc on (our
	# server recomputes the chunk-light arrays). Both stay optional.
	[string]$OursLightReport = '',
	[switch]$OursLightRecalc,
	[int]$OursLightBudget = -1,
	# Шаг 19a: the S13 checks run the release build (same sources, same
	# recipe as S12) instead of target\debug.
	[switch]$Release,
	# Шаг 19a: player saves. The save root is written into the generated
	# config; an empty value keeps the server's persistence off. The autosave
	# period is in ticks (-1 leaves the config value).
	[string]$OursSaveDir = '',
	[int]$OursAutosaveTicks = -1,
	# Шаг 23b: world autosave is independent from playerdata. A small value is
	# used by S16b so the runner can prove a durable diff before a hard kill.
	[int]$OursWorldAutosaveTicks = -1,
	[ValidateSet('', 'true', 'false')]
	[string]$OursSaveIgnoreWorldMismatch = '',
	# Шаг 19a: force_gamemode for the generated config ('' leaves it).
	[ValidateSet('', 'true', 'false')]
	[string]$OursForceGamemode = '',
	# Шаг 25: operator rights for the vanilla stand. ops.json is read only at
	# server start, so the level is a run-level parameter, not a per-scenario
	# one; -1 leaves the file untouched. Level 0 writes the empty list (the
	# non-operator baseline). -OursOps mirrors it on our server: a comma
	# separated list of names/UUIDs written into the generated config.
	[int]$VanillaOpsLevel = -1,
	[string]$VanillaOpsPlayer = '',
	[string]$OursOps = '',
	# Шаг 67.0: `random_tick_speed` written into our generated config. The
	# server's own default is 3 (vanilla); the runner injects 0 for every
	# scenario so a live run stays deterministic, and 3 only for the
	# random-tick scenario (s67rt) through run-all's `$extra`.
	[int]$OursRandomTickSpeed = 0,
	[switch]$KeepStand,
	# Step 27b: golden baselines. The vanilla run stores its per-case sample
	# artifact under <GoldenDir>\<scenario>\<key>; the ours run compares against
	# it instead of needing a second vanilla stand. -RefreshGolden overwrites an
	# existing baseline (on an ours run it first produces one with a vanilla
	# sub-run). -OursOnly skips the golden step entirely for a fast ours loop.
	[string]$GoldenDir = "$(if ($env:MINERUST_DATA) { $env:MINERUST_DATA } else { 'E:\MineRust-data' })\golden",
	[switch]$RefreshGolden,
	[switch]$OursOnly,
	# Restrict the golden comparison to these case names (empty = all).
	[string[]]$Cases = @(),
	# Rebuild server/mcproxy/trace-dump before running; without it the runner
	# refuses binaries older than the newest crates\**\*.rs source file.
	[switch]$Build,
	# Шаг 37e: run the schema:2 wrapper for s27b/s26b (validates the v2 document
	# and its plan, then the legacy logic on the same golden).
	[switch]$Unified,
	# Step 30a.3/30a.4: the live light probe. `-LightPoints` is the JSON file
	# of cells the `light` command reads (tools/testclient/step30-light-points.json);
	# `-LightPropsPath` makes the same in-world client export the block-state
	# light properties there (the stage-1 block-light input, outside git).
	[string]$LightPoints = '',
	[string]$LightPropsPath = '',
	# Step 30a.1: apply the golden gamerules to the vanilla stand right after
	# it reports Done (random ticks off, no mob spawning, immediate respawn).
	[switch]$VanillaGamerules
)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

# `powershell -File` binds one value per named switch, so a space-separated
# scenario list lands on the positional parameters after the first id. Callers
# (and run-all) pass a comma list instead; split it back into ids here.
$Scenarios = @($Scenarios | ForEach-Object { [string]$_ -split ',' } | Where-Object { $_ -ne '' })

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
. (Join-Path $here 'scenario-lib.ps1')
. (Join-Path $here 'golden.ps1')
. (Join-Path $here 'unified.ps1')
$script:repoRoot = 'E:\projects\MineRust'

# --- paths -----------------------------------------------------------------
$vanillaDir = "$env:MINERUST_DATA\vanilla"
$templateWorldDir = "$env:MINERUST_DATA\world-template-v3"
$script:activeWorldDir = $null
$serverJar = "$env:MINERUST_DATA\server.jar"
# Step 24c: name + properties -> state id for the expected placement results.
$blocksReportPath = "$env:MINERUST_DATA\reports\blocks.json"
$buildProfile = if ($Release) { 'release' } else { 'debug' }
$mcproxyExe = "E:\projects\MineRust\target\$buildProfile\mcproxy.exe"
# Шаг 27a: packet field decoder used instead of hand-decoding trace bytes.
$traceDumpExe = "E:\projects\MineRust\target\$buildProfile\trace-dump.exe"
$script:traceDumpExe = $traceDumpExe
# Stage G target: our own Rust server (workspace server.toml, listen patched
# to 25566 because mcproxy reads its upstream port from the vanilla
# server.properties).
$serverExe = "E:\projects\MineRust\target\$buildProfile\server.exe"
$repoServerToml = 'E:\projects\MineRust\server.toml'
$isVanilla = ($Target -eq 'vanilla')
if (-not $RunDir) { $RunDir = Join-Path "$env:MINERUST_DATA\autotests" (Get-Date -Format 'yyyy-MM-dd_HHmm') }
# Шаг 36a.3: test output must not land inside the repository.
Assert-WriteOutsideRepo $RunDir 'RunDir'
if ($GoldenDir) { Assert-WriteOutsideRepo $GoldenDir 'GoldenDir' }
if ($OursSaveDir) { Assert-WriteOutsideRepo $OursSaveDir 'OursSaveDir' }
foreach ($report in @(
		@{ Path = $CollisionReport; Label = 'CollisionReport' },
		@{ Path = $HardnessReport; Label = 'HardnessReport' },
		@{ Path = $LootReport; Label = 'LootReport' },
		@{ Path = $BlockTagsReport; Label = 'BlockTagsReport' },
		@{ Path = $OursLightReport; Label = 'LightReport' },
		@{ Path = $LightPropsPath; Label = 'LightPropsPath' })) {
	if ($report.Path) {
		$full = [System.IO.Path]::GetFullPath($report.Path)
		if ($full.StartsWith([System.IO.Path]::GetFullPath($script:repoRoot), [System.StringComparison]::OrdinalIgnoreCase)) {
			Write-Warning "$($report.Label) '$($report.Path)' is inside the repository; reports should stay outside it"
		}
	}
}
New-Item -ItemType Directory -Path $RunDir -Force | Out-Null
$traceDir = Join-Path $RunDir 'mcproxy'
New-Item -ItemType Directory -Path $traceDir -Force | Out-Null
$script:runStartedAt = Get-Date
$script:consoleReady = $false
$script:repoRoot = 'E:\projects\MineRust'

# Finds the scenario JSON for an id. The id in the file is authoritative:
# `s13-stop` must not be picked by a prefix filter for `s13`.
function Get-ScenarioFile {
	param([string]$Id)
	return (Get-ChildItem (Join-Path $here 'scenarios') -Filter '*.json' |
		Where-Object { ((Get-Content $_.FullName -Raw | ConvertFrom-Json).id) -eq $Id } |
		Select-Object -First 1)
}

# Step 27b: the golden key for one scenario. The inputs are shared by both
# targets: the scenario JSON, the same server.jar, the template level.dat and
# the vanilla server.properties profile.
function Get-GoldenKeyForScenario {
	param([string]$ScenarioId)
	$file = Get-ScenarioFile $ScenarioId
	if (-not $file) { throw "no scenario file for '$ScenarioId'" }
	return Get-GoldenKey -ScenarioPath $file.FullName -ServerJar $serverJar `
		-WorldDir $templateWorldDir -ServerProperties (Join-Path $vanillaDir 'server.properties') `
		-GameRulesPath (Join-Path $templateWorldDir 'data\minecraft\game_rules.dat')
}

# Step 27b: refuses stale binaries instead of silently testing an old build,
# unless -Build rebuilds them first. Only crates\**\*.rs sources count: editing
# a PowerShell script or docs must not invalidate the binaries.
#
# The check is dependency-aware (Шаг 37): server.exe is compared against the
# server crate and its path dependencies, and parity's binaries against parity
# and its dependencies. Editing parity/dump.rs must not flag server.exe, which
# does not depend on parity.
function Get-CratePathDeps {
	param([string]$CrateDir)
	$toml = Join-Path $CrateDir 'Cargo.toml'
	if (-not (Test-Path -LiteralPath $toml)) { return @() }
	$deps = @()
	foreach ($line in Get-Content -LiteralPath $toml) {
		if ($line -match 'path\s*=\s*"\.\./([A-Za-z0-9_\-]+)"') { $deps += $Matches[1] }
	}
	return $deps
}

# Newest mtime among one crate's `src/**/*.rs`, its Cargo.toml and every
# transitive path dependency's sources.
function Get-CrateSourceStamp {
	param([string]$Crate)
	$seen = @{}
	$stack = @($Crate)
	$newest = $null
	while ($stack.Count -gt 0) {
		$current = $stack[$stack.Count - 1]
		$stack = if ($stack.Count -gt 1) { @($stack[0..($stack.Count - 2)]) } else { @() }
		if ($seen.ContainsKey($current)) { continue }
		$seen[$current] = $true
		$dir = Join-Path $script:repoRoot "crates\$current"
		$files = @(Get-ChildItem -LiteralPath (Join-Path $dir 'src') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue)
		$toml = Join-Path $dir 'Cargo.toml'
		if (Test-Path -LiteralPath $toml) { $files += Get-Item -LiteralPath $toml }
		foreach ($file in $files) {
			if ($null -eq $newest -or $file.LastWriteTimeUtc -gt $newest.LastWriteTimeUtc) { $newest = $file }
		}
		foreach ($dep in Get-CratePathDeps $dir) { $stack += $dep }
	}
	return $newest
}

function Assert-RunnerBinaries {
	param([string[]]$Exes, [switch]$Release, [switch]$Build)
	if ($Build) {
		# PowerShell 5.1 unrolls `$x = if (...) { @('--release') }` into a string,
		# and splatting a string spreads its characters (`- - r e l ...`), which
		# cargo rejects as "unexpected argument '-'". Build the array explicitly.
		$releaseArg = @()
		if ($Release) { $releaseArg = @('--release') }
		& cargo build -p server @releaseArg
		if ($LASTEXITCODE -ne 0) { throw 'cargo build -p server failed' }
		& cargo build -p parity --bin mcproxy --bin trace-dump @releaseArg
		if ($LASTEXITCODE -ne 0) { throw 'cargo build -p parity (mcproxy, trace-dump) failed' }
		return
	}
	# Examples, tests and benches are separate targets: editing them does not
	# make server/mcproxy/trace-dump stale, so they must not trigger -Build.
	foreach ($exe in $Exes) {
		if (-not (Test-Path -LiteralPath $exe)) { throw "missing $exe; run with -Build" }
		$crate = switch ([IO.Path]::GetFileName($exe)) {
			'server.exe' { 'server' }
			'mcproxy.exe' { 'parity' }
			'trace-dump.exe' { 'parity' }
			default { $null }
		}
		if (-not $crate) { continue }
		$stamp = Get-CrateSourceStamp $crate
		if ($stamp -and (Get-Item -LiteralPath $exe).LastWriteTimeUtc -lt $stamp.LastWriteTimeUtc) {
			throw ("{0} is older than {1}; run with -Build" -f [IO.Path]::GetFileName($exe), $stamp.Name)
		}
	}
}

function Find-EntitySpawn {
	param($Rows, [byte[]]$UuidBytes)
	foreach ($row in $Rows) {
		if ($row.dir -ne 'clientbound' -or $row.state -ne 'play' -or $row.name -ne 'minecraft:add_entity') { continue }
		$payload = ConvertFrom-TraceB64 $row.b64
		$entityId = 0
		$offset = 0
		$valid = $false
		for ($part = 0; $part -lt 5 -and $offset -lt $payload.Length; $part++) {
			$byte = [int]$payload[$offset]
			$entityId = $entityId -bor (($byte -band 0x7f) -shl (7 * $part))
			$offset++
			if (($byte -band 0x80) -eq 0) { $valid = $true; break }
		}
		if (-not $valid -or $payload.Length -lt ($offset + 16)) { continue }
		$matches = $true
		for ($i = 0; $i -lt 16; $i++) {
			if ($payload[$offset + $i] -ne $UuidBytes[$i]) { $matches = $false; break }
		}
		if ($matches) {
			return [PSCustomObject]@{ row = $row; entityId = $entityId }
		}
	}
	return $null
}
$vanillaLog = Join-Path $RunDir 'vanilla-stdout.log'
$oursLog = Join-Path $RunDir 'ours-stdout.log'
$rconScript = Join-Path $here 'Invoke-Rcon.ps1'
$launchScript = Join-Path $here 'launch-fabric-client.ps1'
$summaryPath = Join-Path $RunDir 'summary.json'
$summaryTextPath = Join-Path $RunDir 'summary.txt'
$script:s7Facts = New-Object System.Collections.Generic.List[string]
$script:vanillaProcess = $null

# Stand PIDs, cleaned in finally.
$script:vanillaPid = $null
$script:oursPid = $null
$script:oursProcess = $null
$script:oursConfig = $null
$script:oursGeneration = 0
$script:oursEvents = @()
$script:mcproxyPid = $null

# Starts one generation of our server from the config written by Start-Stand.
# mcproxy deliberately stays alive across generations: every upstream failure
# ends only that proxied connection, not its listener.
function Start-OursServer {
	if (-not $script:oursConfig -or -not (Test-Path -LiteralPath $script:oursConfig)) {
		throw 'ours config is not ready'
	}
	if ($script:oursProcess -and -not $script:oursProcess.HasExited) {
		throw "ours server generation $($script:oursGeneration) is already running"
	}
	$script:oursGeneration++
	$generation = $script:oursGeneration
	$oursLog = Join-Path $RunDir ("ours-stdout-{0:d2}.log" -f $generation)
	$oursErr = Join-Path $RunDir ("ours-stderr-{0:d2}.log" -f $generation)
	$script:oursLog = $oursLog
	# System.Diagnostics.Process, not Start-Process -PassThru: with redirected
	# output the latter never exposes ExitCode after the process exits
	# (measured 18.11.2026 with an isolated `cmd /c exit 7` probe), and S16
	# needs the real shutdown exit code. The async pumps mirror the vanilla
	# branch because the runner tails these logs while the server runs.
	$startInfo = New-Object System.Diagnostics.ProcessStartInfo
	$startInfo.FileName = $serverExe
	$startInfo.Arguments = "--config `"$($script:oursConfig)`""
	$startInfo.WorkingDirectory = Split-Path -Parent $repoServerToml
	$startInfo.UseShellExecute = $false
	$startInfo.RedirectStandardInput = $true
	$startInfo.RedirectStandardOutput = $true
	$startInfo.RedirectStandardError = $true
	if ($Scenarios -contains 's22') {
		$script:s22DiagnosticTrace = Join-Path $RunDir ("ours-session-{0:d2}.json" -f $generation)
		$startInfo.EnvironmentVariables['MINECRAFT_SESSION_TRACE'] = $script:s22DiagnosticTrace
		$startInfo.EnvironmentVariables['RUST_LOG'] = 'net=debug'
	} else {
		$startInfo.EnvironmentVariables.Remove('MINECRAFT_SESSION_TRACE')
		# Keep a RUST_LOG the caller set (e.g. `net::store=debug` for the 32c
		# light measurements); without it the server keeps its `info` default.
		if (-not $env:RUST_LOG) {
			$startInfo.EnvironmentVariables.Remove('RUST_LOG')
		}
	}
	$process = New-Object System.Diagnostics.Process
	$process.StartInfo = $startInfo
	if (-not $process.Start()) { throw "could not start ours generation $generation" }
	$script:oursProcess = $process
	$script:oursPid = $process.Id
	$script:oursEvents += Register-ObjectEvent -InputObject $process -EventName OutputDataReceived -MessageData $oursLog -Action {
		if ($EventArgs.Data) { Add-Content -LiteralPath $Event.MessageData -Value $EventArgs.Data }
	}
	$script:oursEvents += Register-ObjectEvent -InputObject $process -EventName ErrorDataReceived -MessageData $oursErr -Action {
		if ($EventArgs.Data) { Add-Content -LiteralPath $Event.MessageData -Value $EventArgs.Data }
	}
	$process.BeginOutputReadLine()
	$process.BeginErrorReadLine()
	$deadline = (Get-Date).AddSeconds(120)
	while ((Get-Date) -lt $deadline) {
		if ($process.HasExited) {
			throw "ours generation $generation exited during startup (code $($process.ExitCode)); see $oursLog / $oursErr"
		}
		if (Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue) {
			Write-Host ("ours generation {0} ready (pid {1}, log {2})" -f $generation, $script:oursPid, $oursLog)
			return $oursLog
		}
		Start-Sleep -Milliseconds 300
	}
	throw "ours generation $generation did not open 25566"
}

# Stops only our upstream server. Graceful mode writes the vanilla console
# `stop` command to the server's stdin (it flushes and exits 0); hard mode
# terminates the exact process. Returns the stopped generation and its log.
function Stop-OursServer {
	param(
		[ValidateSet('graceful', 'hard')][string]$Mode,
		[int]$TimeoutSec = 30
	)
	if (-not $script:oursProcess -or $script:oursProcess.HasExited) {
		return [PSCustomObject]@{ mode = $Mode; generation = $script:oursGeneration; log = $script:oursLog; exited = $true; exitCode = $null }
	}
	$process = $script:oursProcess
	$serverPid = $process.Id
	$generation = $script:oursGeneration
	$log = $script:oursLog
	if ($Mode -eq 'graceful') {
		# Vanilla parity: our server accepts the console `stop` command on
		# stdin and flushes on shutdown. `taskkill` (WM_CLOSE) cannot be used
		# here: the System.Diagnostics.Process launcher gives the child no
		# console window, so the window-close signal can never be delivered.
		$process.StandardInput.WriteLine('stop')
		$process.StandardInput.Flush()
	} else {
		Stop-Process -Id $serverPid -Force -ErrorAction Stop
	}
	if (-not $process.WaitForExit($TimeoutSec * 1000)) {
		throw "ours generation $generation did not stop in ${TimeoutSec}s ($Mode)"
	}
	# The parameterless overload waits for the async output pumps to drain, so
	# the generation log is complete before its flush lines are read.
	$process.WaitForExit()
	$exitCode = $process.ExitCode
	foreach ($job in $script:oursEvents) {
		Unregister-Event -SourceIdentifier $job.Name -ErrorAction SilentlyContinue
		Remove-Job -Id $job.Id -Force -ErrorAction SilentlyContinue
	}
	$script:oursEvents = @()
	$portDeadline = (Get-Date).AddSeconds(10)
	while ((Get-Date) -lt $portDeadline -and
		(Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue)) {
		Start-Sleep -Milliseconds 200
	}
	if (Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue) {
		throw "ours generation $generation stopped but port 25566 is still listening"
	}
	$script:oursProcess = $null
	$script:oursPid = $null
	return [PSCustomObject]@{ mode = $Mode; generation = $generation; log = $log; exited = $true; exitCode = $exitCode }
}

function Restart-OursServer {
	return Start-OursServer
}

function Get-WorldSnapshot {
	param([string]$WorldDir)
	$files = @(Get-ChildItem -LiteralPath $WorldDir -File -Recurse -Force | ForEach-Object {
		$relative = $_.FullName.Substring($WorldDir.Length).TrimStart('\')
		[PSCustomObject]@{
			path = $relative
			length = $_.Length
			lastWriteTime = $_.LastWriteTime.ToString('o')
			sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
		}
	})
	$playerDataDir = Join-Path $WorldDir 'players\data'
	$playerData = @()
	if (Test-Path -LiteralPath $playerDataDir) {
		$playerData = @(Get-ChildItem -LiteralPath $playerDataDir -File -Filter '*.dat' -Force |
			ForEach-Object { $_.Name } | Sort-Object)
	}
	return [PSCustomObject]@{ files = $files; playerData = $playerData }
}

function Assert-WorldPlayerData {
	param([string[]]$WorldPlayerData, [string[]]$TemplatePlayerData)
	$unexpected = @($WorldPlayerData | Where-Object { $_ -notin $TemplatePlayerData })
	if ($unexpected.Count -gt 0) {
		throw ("world contains playerdata absent from template; refusing client launch: {0}" -f ($unexpected -join ', '))
	}
	return $true
}

# Removes old world.stale-<timestamp> siblings of the active world, keeping
# the newest $Keep. Path check before every delete: the leaf must match
# '<active leaf>.stale-<yyyyMMdd-HHmmss-fff>', the resolved parent must be the
# active world's parent, and the target must be neither the template nor the
# active world itself.
function Prune-StaleWorlds {
	param([string]$ActiveWorldDir, [int]$Keep = 2)
	$leaf = Split-Path -Leaf $ActiveWorldDir
	$parent = (Resolve-Path -LiteralPath (Split-Path -Parent $ActiveWorldDir)).Path
	$pattern = '^' + [regex]::Escape($leaf) + '\.stale-\d{8}-\d{6}-\d{3}$'
	$stampPrefix = $leaf + '.stale-'
	$stale = @(Get-ChildItem -LiteralPath $parent -Directory | Where-Object { $_.Name -match $pattern })
	if ($stale.Count -le $Keep) { return }
	$inv = [System.Globalization.CultureInfo]::InvariantCulture
	$ordered = $stale | Sort-Object -Property @{ Expression = {
		[datetime]::ParseExact($_.Name.Substring($stampPrefix.Length), 'yyyyMMdd-HHmmss-fff', $inv)
	} } -Descending
	foreach ($dir in ($ordered | Select-Object -Skip $Keep)) {
		$full = (Resolve-Path -LiteralPath $dir.FullName).Path
		if ((Split-Path -Leaf $full) -notmatch $pattern) {
			throw "refusing to prune: stale world name does not match the pattern: $full"
		}
		if (-not $full.StartsWith($parent + [System.IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
			throw "refusing to prune: stale world escaped the world parent: $full"
		}
		Remove-Item -LiteralPath $full -Recurse -Force
	}
}

function Prepare-RunWorld {
	if (-not (Test-Path -LiteralPath $templateWorldDir -PathType Container)) {
		throw "world template does not exist: $templateWorldDir"
	}
	if (-not $isVanilla) {
		# Шаг 61c: our server opens the template read-only and writes every
		# change (chunks, players) to save_dir — open_playerdata/open_worldsave
		# refuse a save_dir inside the world, so the per-run copy of the 61 MB
		# template is not needed. The template also carries no run state.
		$script:activeWorldDir = $templateWorldDir
		return
	}
	$script:activeWorldDir = Join-Path $vanillaDir 'world'
	if ([string]::Equals($script:activeWorldDir, $templateWorldDir, [StringComparison]::OrdinalIgnoreCase)) {
		throw 'refusing to replace the source world template'
	}
	# Шаг 61c: mirror the template over the previous vanilla world (robocopy
	# copies changed files and deletes the run's extra ones), instead of
	# renaming the old world away and copying all 61 MB again. Robocopy codes
	# below 8 are success (0 = nothing to do); 8+ is a real error.
	New-Item -ItemType Directory -Path $script:activeWorldDir -Force | Out-Null
	& robocopy $templateWorldDir $script:activeWorldDir /MIR /NFL /NDL /NJH /NJS /NP | Out-Null
	if ($LASTEXITCODE -ge 8) {
		throw "robocopy mirror of the world template failed (code $LASTEXITCODE)"
	}

	$snapshot = Get-WorldSnapshot $script:activeWorldDir
	$templatePlayerDataDir = Join-Path $templateWorldDir 'players\data'
	$templatePlayerData = @()
	if (Test-Path -LiteralPath $templatePlayerDataDir) {
		$templatePlayerData = @(Get-ChildItem -LiteralPath $templatePlayerDataDir -File -Filter '*.dat' -Force |
			ForEach-Object { $_.Name } | Sort-Object)
	}
	$unexpected = @($snapshot.playerData | Where-Object { $_ -notin $templatePlayerData })
	$audit = [PSCustomObject]@{
		capturedAt = (Get-Date).ToString('o')
		target = $Target
		worldPath = $script:activeWorldDir
		templatePath = $templateWorldDir
		files = $snapshot.files
		playerData = $snapshot.playerData
		templatePlayerData = $templatePlayerData
		unexpectedPlayerData = $unexpected
	}
	$auditPath = Join-Path $RunDir 'world-audit.json'
	$audit | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $auditPath -Encoding utf8
	Write-Host "world audit: $auditPath"
	Assert-WorldPlayerData $snapshot.playerData $templatePlayerData | Out-Null
}

function Start-Stand {
	if ($isVanilla) {
		# Шаг 25: ops.json is read once at start, so S21 gets its operator level
		# from here. A level of 0 (or the empty player) writes the vanilla empty
		# list, which keeps every other scenario a non-operator run.
		if ($VanillaOpsLevel -ge 0) {
			$opsPath = Join-Path $vanillaDir 'ops.json'
			$opsEntries = @()
			if ($VanillaOpsLevel -gt 0) {
				if (-not $VanillaOpsPlayer) { throw '-VanillaOpsPlayer is required with -VanillaOpsLevel' }
				$opsEntries = @([PSCustomObject]@{
						uuid = Get-OfflineUuid $VanillaOpsPlayer
						name = $VanillaOpsPlayer
						level = $VanillaOpsLevel
						bypassesPlayerLimit = $false
					})
			}
			$opsJson = ConvertTo-Json -InputObject @($opsEntries) -Depth 3 -Compress
			# No BOM: the server's JSON reader rejects a leading U+FEFF.
			[IO.File]::WriteAllText($opsPath, $opsJson, (New-Object Text.UTF8Encoding($false)))
			Write-Host ("vanilla ops.json: level {0} for '{1}'" -f $VanillaOpsLevel, $VanillaOpsPlayer)
		}
		$startInfo = New-Object System.Diagnostics.ProcessStartInfo
		$startInfo.FileName = 'java'
		$startInfo.Arguments = "-Xmx1G -jar `"$serverJar`" nogui"
		$startInfo.WorkingDirectory = $vanillaDir
		$startInfo.UseShellExecute = $false
		$startInfo.RedirectStandardInput = $true
		$startInfo.RedirectStandardOutput = $true
		$startInfo.RedirectStandardError = $true
		$script:vanillaProcess = New-Object System.Diagnostics.Process
		$script:vanillaProcess.StartInfo = $startInfo
		# Step 40: read the server's own logs/latest.log instead of pumping
		# redirected stdout through a PowerShell event action. The action could
		# stop delivering lines under file contention while the console still
		# accepted input (the gamerule replies vanished mid-scenario three
		# times), while log4j's file appender is part of the server. The old
		# file is removed before start so a stale "Done (" cannot satisfy the
		# readiness wait; stdout/stderr stay redirected and are drained so the
		# pipes never fill.
		$serverLog = Join-Path (Join-Path $vanillaDir 'logs') 'latest.log'
		if (Test-Path -LiteralPath $serverLog) { Remove-Item -LiteralPath $serverLog -Force -ErrorAction SilentlyContinue }
		if (-not $script:vanillaProcess.Start()) { throw 'could not start vanilla server' }
		$script:vanillaPid = $script:vanillaProcess.Id
		$script:vanillaLog = $serverLog
		$script:vanillaProcess.BeginOutputReadLine()
		$script:vanillaProcess.BeginErrorReadLine()
		$script:consoleReady = $false
		$serverReady = $false
		$readyDeadline = (Get-Date).AddSeconds(120)
		while ((Get-Date) -lt $readyDeadline) {
			if ((Test-Path $vanillaLog) -and
				(Select-String -Path $vanillaLog -Pattern 'Done \(' -Quiet -ErrorAction SilentlyContinue)) {
				$serverReady = $true
				break
			}
			if ($script:vanillaProcess.HasExited) { throw "vanilla exited during startup (code $($script:vanillaProcess.ExitCode))" }
			Start-Sleep -Milliseconds 300
		}
		if (-not $serverReady) { throw 'vanilla did not report Done within 120 seconds' }
		$script:consoleReady = $true
	} else {
		# Our server takes 25566 directly (mcproxy's upstream port comes
		# from the vanilla server.properties). The config is generated from
		# the workspace server.toml with only the listen address changed:
		# real values (client jar, protocol version) never enter the repo.
		$oursConfig = Join-Path $RunDir 'server-ours.toml'
		$script:oursConfig = $oursConfig
		$config = (Get-Content $repoServerToml -Raw) -replace 'listen\s*=\s*"[^"]*"', 'listen = "127.0.0.1:25566"'
		$config = $config -replace "world_dir\s*=\s*'[^']*'", "world_dir = '$($script:activeWorldDir)'"
		if ($OursGameMode -ge 0) {
			if ($config -match '(?m)^game_mode\s*=') {
				$config = $config -replace '(?m)^game_mode\s*=\s*\d+', "game_mode = $OursGameMode"
			} else {
				$config = $config.TrimEnd() + "`r`ngame_mode = $OursGameMode`r`n"
			}
		}
		if ($OursSpawnOverride) {
			if ($config -match '(?m)^spawn_override\s*=') {
				$config = $config -replace '(?m)^spawn_override\s*=\s*"[^"]*"', "spawn_override = `"$OursSpawnOverride`""
			} else {
				$config = $config.TrimEnd() + "`r`nspawn_override = `"$OursSpawnOverride`"`r`n"
			}
		}
		if ($OursDevGeometry) {
			# TOML basic string: forward slashes avoid escape processing, and
			# Windows accepts them as a path separator.
			$geomPath = $OursDevGeometry -replace '\\', '/'
			if ($config -match '(?m)^dev_geometry\s*=') {
				$config = $config -replace '(?m)^dev_geometry\s*=.*$', "dev_geometry = `"$geomPath`""
			} else {
				$config = $config.TrimEnd() + "`r`ndev_geometry = `"$geomPath`"`r`n"
			}
		}
		if ($CollisionReport) {
			# The forced crouch/crawl rule reads the collision report; point
			# the generated config at it (forward slashes, see above).
			$collisionPath = $CollisionReport -replace '\\', '/'
			if ($config -match '(?m)^collision_report\s*=') {
				$config = $config -replace '(?m)^collision_report\s*=.*$', "collision_report = `"$collisionPath`""
			} else {
				$config = $config.TrimEnd() + "`r`ncollision_report = `"$collisionPath`"`r`n"
			}
		}
		if ($HardnessReport) {
			# Шаг 16a.4 п.4: the survival dig timer needs the exported hardness
			# scale. The path stays outside the repository, like the collision
			# report above.
			$hardnessPath = $HardnessReport -replace '\\', '/'
			if ($config -match '(?m)^hardness_report\s*=') {
				$config = $config -replace '(?m)^hardness_report\s*=.*$', "hardness_report = `"$hardnessPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nhardness_report = `"$hardnessPath`"`r`n"
			}
		}
		if ($ItemsReport) {
			# Шаг 41: max stack size and durability for the container clicks.
			$itemsPath = $ItemsReport -replace '\\', '/'
			if ($config -match '(?m)^items_report\s*=') {
				$config = $config -replace '(?m)^items_report\s*=.*$', "items_report = `"$itemsPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nitems_report = `"$itemsPath`"`r`n"
			}
		}
		if ($RecipesReport) {
			# Шаг 41: the 2x2 crafting recipes (vanilla data pack report).
			$recipesPath = $RecipesReport -replace '\\', '/'
			if ($config -match '(?m)^recipes_report\s*=') {
				$config = $config -replace '(?m)^recipes_report\s*=.*$', "recipes_report = `"$recipesPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nrecipes_report = `"$recipesPath`"`r`n"
			}
		}
		if ($LootReport) {
			# Шаг 52a/53: block -> drop item, so a survival break spawns one.
			$lootPath = $LootReport -replace '\\', '/'
			if ($config -match '(?m)^loot_report\s*=') {
				$config = $config -replace '(?m)^loot_report\s*=.*$', "loot_report = `"$lootPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nloot_report = `"$lootPath`"`r`n"
			}
		}
		if ($BlockTagsReport) {
			# Шаг 63a: block -> wanted tool (data-pack block tags).
			$toolsPath = $BlockTagsReport -replace '\\', '/'
			if ($config -match '(?m)^block_tags_report\s*=') {
				$config = $config -replace '(?m)^block_tags_report\s*=.*$', "block_tags_report = `"$toolsPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nblock_tags_report = `"$toolsPath`"`r`n"
			}
		}
		if ($OursLightReport) {
			# Шаг 32c: the block-light rules and (with the switch) the store's
			# recalculation. Path outside the repository, forward slashes.
			$lightPath = $OursLightReport -replace '\\', '/'
			if ($config -match '(?m)^light_report\s*=') {
				$config = $config -replace '(?m)^light_report\s*=.*$', "light_report = `"$lightPath`""
			} else {
				$config = $config.TrimEnd() + "`r`nlight_report = `"$lightPath`"`r`n"
			}
		}
		if ($OursLightRecalc) {
			if ($config -match '(?m)^light_recalc\s*=') {
				$config = $config -replace '(?m)^light_recalc\s*=.*$', 'light_recalc = true'
			} else {
				$config = $config.TrimEnd() + "`r`nlight_recalc = true`r`n"
			}
		}
		if ($OursLightBudget -ge 0) {
			if ($config -match '(?m)^light_budget_cells\s*=') {
				$config = $config -replace '(?m)^light_budget_cells\s*=.*$', "light_budget_cells = $OursLightBudget"
			} else {
				$config = $config.TrimEnd() + "`r`nlight_budget_cells = $OursLightBudget`r`n"
			}
		}
		# Шаг 67.0: the runner owns the random-tick rule of a live run. The
		# server defaults to 3 (vanilla); every scenario gets 0 so its world
		# stands still, and only the random-tick scenario asks for 3.
		if ($config -match '(?m)^random_tick_speed\s*=') {
			$config = $config -replace '(?m)^random_tick_speed\s*=.*$', "random_tick_speed = $OursRandomTickSpeed"
		} else {
			$config = $config.TrimEnd() + "`r`nrandom_tick_speed = $OursRandomTickSpeed`r`n"
		}
		if ($OursSaveDir) {
			# Player saves (Шаг 19a): the root is generated per run, never the
			# template and never vanilla\world. Forward slashes, as above.
			$savePath = $OursSaveDir -replace '\\', '/'
			if ($config -match '(?m)^save_dir\s*=') {
				$config = $config -replace '(?m)^save_dir\s*=.*$', "save_dir = `"$savePath`""
			} else {
				$config = $config.TrimEnd() + "`r`nsave_dir = `"$savePath`"`r`n"
			}
		}
		if ($OursAutosaveTicks -ge 0) {
			if ($config -match '(?m)^autosave_interval_ticks\s*=') {
				$config = $config -replace '(?m)^autosave_interval_ticks\s*=.*$', "autosave_interval_ticks = $OursAutosaveTicks"
			} else {
				$config = $config.TrimEnd() + "`r`nautosave_interval_ticks = $OursAutosaveTicks`r`n"
			}
		}
		if ($OursWorldAutosaveTicks -ge 0) {
			if ($config -match '(?m)^world_autosave_ticks\s*=') {
				$config = $config -replace '(?m)^world_autosave_ticks\s*=.*$', "world_autosave_ticks = $OursWorldAutosaveTicks"
			} else {
				$config = $config.TrimEnd() + "`r`nworld_autosave_ticks = $OursWorldAutosaveTicks`r`n"
			}
		}
		if ($OursSaveIgnoreWorldMismatch) {
			if ($config -match '(?m)^save_ignore_world_mismatch\s*=') {
				$config = $config -replace '(?m)^save_ignore_world_mismatch\s*=.*$', "save_ignore_world_mismatch = $OursSaveIgnoreWorldMismatch"
			} else {
				$config = $config.TrimEnd() + "`r`nsave_ignore_world_mismatch = $OursSaveIgnoreWorldMismatch`r`n"
			}
		}
		if ($OursForceGamemode) {
			if ($config -match '(?m)^force_gamemode\s*=') {
				$config = $config -replace '(?m)^force_gamemode\s*=.*$', "force_gamemode = $OursForceGamemode"
			} else {
				$config = $config.TrimEnd() + "`r`nforce_gamemode = $OursForceGamemode`r`n"
			}
		}
		if ($OursOps) {
			# Шаг 25b: the operator list our server reads at join.
			$items = ($OursOps.Split(',') | ForEach-Object { '"' + $_.Trim() + '"' }) -join ', '
			if ($config -match '(?m)^ops\s*=') {
				$config = $config -replace '(?m)^ops\s*=.*$', "ops = [$items]"
			} else {
				$config = $config.TrimEnd() + "`r`nops = [$items]`r`n"
			}
		}
		if ($Scenarios -contains 's22') {
			$s22Scenario = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's22-*.json' | Select-Object -First 1
			if (-not $s22Scenario) { throw 'S22 scenario file is missing' }
			$s22Nick = [string](Get-Content $s22Scenario.FullName -Raw | ConvertFrom-Json).playerA
			$opsMatch = [regex]::Match($config, '(?m)^ops\s*=\s*\[([^\]]*)\]')
			$opsNames = @()
			if ($opsMatch.Success -and $opsMatch.Groups[1].Value.Trim()) {
				$opsNames = @([regex]::Matches($opsMatch.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
			}
			if ($s22Nick -notin $opsNames) { $opsNames += $s22Nick }
			$opsItems = ($opsNames | ForEach-Object { '"' + $_ + '"' }) -join ', '
			if ($config -match '(?m)^ops\s*=') {
				$config = $config -replace '(?m)^ops\s*=.*$', "ops = [$opsItems]"
			} else {
				$config = $config.TrimEnd() + "`r`nops = [$opsItems]`r`n"
			}
		}
		$config | Set-Content $oursConfig -Encoding utf8
		$script:oursConfigViewDistance = 10
		if ($config -match '(?m)^view_distance\s*=\s*(\d+)') {
			$script:oursConfigViewDistance = [int]$Matches[1]
		}
		$null = Start-OursServer
	}
	for ($i = 0; $i -lt 120; $i++) {
		if (Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue) { break }
		if ($isVanilla -and $script:vanillaProcess.HasExited) { throw "vanilla exited during startup (code $($script:vanillaProcess.ExitCode))" }
		Start-Sleep -Seconds 1
	}
	if (-not (Get-NetTCPConnection -LocalPort 25566 -State Listen -ErrorAction SilentlyContinue)) {
		throw 'the stand server did not open 25566'
	}
	if ($isVanilla) {
		for ($i = 0; $i -lt 30; $i++) {
			if (Get-NetTCPConnection -LocalPort 25575 -State Listen -ErrorAction SilentlyContinue) { break }
			Start-Sleep -Seconds 1
		}
	}
	if (-not (Test-Path -LiteralPath $repoServerToml)) {
		throw "mcproxy requires the full server config at '$repoServerToml'"
	}
	$previousServerToml = $env:MINECRAFT_SERVER_TOML
	try {
		$env:MINECRAFT_SERVER_TOML = $repoServerToml
		Start-Process -FilePath $mcproxyExe -ArgumentList '--listen', '127.0.0.1:25565', '--out', $traceDir `
			-RedirectStandardOutput (Join-Path $RunDir 'mcproxy-live.log') `
			-RedirectStandardError (Join-Path $RunDir 'mcproxy-err.log') -PassThru |
			ForEach-Object { $script:mcproxyPid = $_.Id }
	} finally {
		$env:MINECRAFT_SERVER_TOML = $previousServerToml
	}
	Start-Sleep -Seconds 2
}

function Stop-Stand {
	Stop-ClientByName 'Alice'
	Stop-ClientByName 'Bob'
	Start-Sleep -Seconds 2
	if ($script:vanillaProcess -and -not $script:vanillaProcess.HasExited) {
		try {
			$script:vanillaProcess.StandardInput.WriteLine('stop')
			$script:vanillaProcess.StandardInput.Close()
			if (-not $script:vanillaProcess.WaitForExit(30000)) { $script:vanillaProcess.Kill() }
		} catch { $script:vanillaProcess.Kill() }
	}
	if ($isVanilla -and $script:vanillaLog -and (Test-Path -LiteralPath $script:vanillaLog)) {
		# Keep a per-run copy of the server log for the artifacts; the live
		# file lives in the vanilla install and is reused by the next run.
		try { Copy-Item -LiteralPath $script:vanillaLog -Destination (Join-Path $RunDir 'vanilla-stdout.log') -Force } catch { }
	}
	if ($script:mcproxyPid) { Stop-Process -Id $script:mcproxyPid -Force -ErrorAction SilentlyContinue }
	if ($script:vanillaOutputEvent) { Unregister-Event -SourceIdentifier $script:vanillaOutputEvent.Name -ErrorAction SilentlyContinue }
	if ($script:vanillaErrorEvent) { Unregister-Event -SourceIdentifier $script:vanillaErrorEvent.Name -ErrorAction SilentlyContinue }
	if ($script:oursProcess -and -not $script:oursProcess.HasExited) {
		try { $null = Stop-OursServer -Mode hard -TimeoutSec 15 }
		catch { Stop-Process -Id $script:oursProcess.Id -Force -ErrorAction SilentlyContinue }
	}
}

function Invoke-VanillaConsole {
	param([string]$Command)
	if (-not $isVanilla) { throw 'S7 vanilla stdin is unavailable for the selected target' }
	if (-not $script:consoleReady) { throw 'S7 vanilla stdin console is not ready' }
	if ($script:vanillaProcess -and -not $script:vanillaProcess.HasExited) {
		$script:vanillaProcess.StandardInput.WriteLine($Command)
		return $true
	}
	throw 'vanilla stdin is not available; no fallback was used without explicit per-run confirmation'
}

# Waits for a regex to appear in a log file after the byte offset `From`.
# Returns the Match or $null (Шаг 37a).
function Wait-LogMatch {
	param([string]$Path, [long]$From, [string]$Pattern, [int]$TimeoutSec = 5)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	while ((Get-Date) -lt $deadline) {
		if (Test-Path -LiteralPath $Path) {
			try {
				$stream = [System.IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite')
				try {
					$stream.Seek($From, 'Begin') | Out-Null
					$reader = New-Object System.IO.StreamReader($stream)
					$text = $reader.ReadToEnd()
					$reader.Dispose()
				} finally { $stream.Dispose() }
				$match = [regex]::Match($text, $Pattern)
				if ($match.Success) { return $match }
			} catch {
				# The file is being rewritten; retry until the deadline.
			}
		}
		Start-Sleep -Milliseconds 150
	}
	return $null
}

# Sets one vanilla gamerule and verifies it (Шаг 37a). 26.3 rejects the old
# names (doMobSpawning, randomTickSpeed, ...); a command whose reply is not read
# silently does nothing, so this reads both the set reply and the value back and
# throws on any mismatch.
function Set-VanillaGamerule {
	param([string]$Name, [string]$Value)
	if (-not $script:consoleReady) { throw 'Set-VanillaGamerule: the vanilla console is not ready' }
	$log = if ($vanillaLog) { $vanillaLog } else { Join-Path $RunDir 'vanilla-stdout.log' }
	# Step 40: the world template already carries some rules (random_tick_speed
	# 0), and 26.3 answers "is already set to" instead of "is now set to" when
	# the value does not change. Both replies are an acceptance, so the wait
	# matches either. A missing reply is retried once: the console reader can
	# still be starting when the first commands are written right after Done
	# (seen once on the vanilla stand), and a lost rule must not fail a live run.
	$set = $null
	$pattern = "Game rule {0} is (?:now|already) set to" -f [regex]::Escape($Name)
	for ($attempt = 0; $attempt -lt 2 -and -not $set; $attempt++) {
		if ($attempt -gt 0) { Start-Sleep -Seconds 1 }
		$from = if (Test-Path -LiteralPath $log) { (Get-Item -LiteralPath $log).Length } else { 0 }
		Invoke-VanillaConsole ("gamerule {0} {1}" -f $Name, $Value) | Out-Null
		$set = Wait-LogMatch $log $from $pattern 6
	}
	if (-not $set) {
		throw "gamerule $Name $Value was not accepted (no 'now/already set to' reply after 2 attempts); 26.3 rejects unknown rules"
	}
	$read = $null
	for ($attempt = 0; $attempt -lt 2 -and -not $read; $attempt++) {
		if ($attempt -gt 0) { Start-Sleep -Seconds 1 }
		$mark = (Get-Item -LiteralPath $log).Length
		Invoke-VanillaConsole ("gamerule {0}" -f $Name) | Out-Null
		$read = Wait-LogMatch $log $mark ("Game rule {0} is currently set to (\S+)" -f [regex]::Escape($Name)) 6
	}
	if (-not $read) { throw "gamerule $Name did not read back after 2 attempts" }
	$actual = $read.Groups[1].Value
	if ($actual -ne $Value) {
		throw "gamerule $Name read back '$actual', expected '$Value'"
	}
	return $actual
}

# RCON is retained for existing non-S7 scenarios only; S7 prefers stdin.
function Invoke-StandRcon {
	param([string]$Command)
	if ($isVanilla) { return (& $rconScript -Command $Command -ServerHost '127.0.0.1' -Password 'test') }
}

# --- Step 48: one persistent RCON connection for per-tick sampling -----------
#
# Step 48 reads Pos/Motion after every `/tick step 1`, and spawning one
# PowerShell process per command (Invoke-Rcon.ps1) costs ~0.4 s per call: tens
# of thousands of calls would take hours. This keeps one Source RCON socket
# open for a scenario and reuses the same wire protocol as the helper above.
$script:rconClient = $null
$script:rconStream = $null

function Send-RconPacket {
	param($Stream, [int]$Id, [int]$Type, [string]$Payload)
	$body = [byte[]](@([BitConverter]::GetBytes($Id)) + [BitConverter]::GetBytes($Type) +
		[Text.Encoding]::UTF8.GetBytes($Payload) + [byte]0 + [byte]0)
	$packet = [byte[]]([BitConverter]::GetBytes($body.Length) + $body)
	$Stream.Write($packet, 0, $packet.Length)
	$Stream.Flush()
}

function Read-RconPacket {
	param($Stream)
	$lenBytes = New-Object byte[] 4
	$read = $Stream.Read($lenBytes, 0, 4)
	if ($read -lt 4) { throw 'rcon connection closed' }
	$len = [BitConverter]::ToInt32($lenBytes, 0)
	$buf = New-Object byte[] $len
	$offset = 0
	while ($offset -lt $len) {
		$read = $Stream.Read($buf, $offset, $len - $offset)
		if ($read -le 0) { throw 'rcon connection closed' }
		$offset += $read
	}
	return [PSCustomObject]@{
		id      = [BitConverter]::ToInt32($buf, 0)
		type    = [BitConverter]::ToInt32($buf, 4)
		payload = [Text.Encoding]::UTF8.GetString($buf, 8, [Math]::Max(0, $buf.Length - 10))
	}
}

function Connect-StandRcon {
	if ($script:rconClient) { return }
	$client = New-Object System.Net.Sockets.TcpClient
	$client.Connect('127.0.0.1', 25575)
	$stream = $client.GetStream()
	Send-RconPacket $stream 1 3 'test'
	$reply = Read-RconPacket $stream
	if ($reply.id -eq -1) { $client.Close(); throw 'rcon auth failed' }
	$script:rconClient = $client
	$script:rconStream = $stream
}

function Send-StandRcon {
	param([string]$Command)
	if (-not $script:rconStream) { throw 'Send-StandRcon: not connected' }
	Send-RconPacket $script:rconStream 2 2 $Command
	$result = ''
	while ($true) {
		$reply = Read-RconPacket $script:rconStream
		if ($reply.payload -eq '') { break }
		$result += $reply.payload
		if ($script:rconStream.DataAvailable -eq $false) {
			Start-Sleep -Milliseconds 60
			if ($script:rconStream.DataAvailable -eq $false) { break }
		}
	}
	return $result
}

function Close-StandRcon {
	if ($script:rconClient) {
		try { $script:rconClient.Close() } catch { }
		$script:rconClient = $null
		$script:rconStream = $null
	}
}

# Reads the world clock through the persistent RCON connection.
function Get-StandGameTime {
	$text = Send-StandRcon 'time query gametime'
	if ($text -match 'game time is (\d+)') { return [int64]$Matches[1] }
	return [int64]-1
}

# Steps exactly one frozen tick and waits until the world clock advanced, so a
# following /data get reads post-tick state. A bare `tick step 1` answers
# before the tick runs often enough that per-tick reads raced (measured in
# probe 2026-12-09: the resting item's 4-tick cadence was plain race there).
function Step-StandTick {
	$before = Get-StandGameTime
	Send-StandRcon 'tick step 1' | Out-Null
	for ($i = 0; $i -lt 100; $i++) {
		Start-Sleep -Milliseconds 15
		$now = Get-StandGameTime
		if ($now -gt $before) { return }
	}
	throw 'tick step 1 did not advance the world clock'
}

# Splits one `data get entity` answer (one or many entities) into rows. Each
# entity's SNBT blob follows "<name> has the following entity data: "; the
# interesting paths are read with a regex because the Item component strings
# make a full SNBT parse unnecessary for physics.
function ConvertFrom-EntityDump {
	param([string]$Text)
	$rows = New-Object System.Collections.ArrayList
	if (-not $Text) { return $rows }
	$parts = [regex]::Split($Text, ' has the following entity data: ')
	if ($parts.Count -le 1) { return $rows }
	$inv = [Globalization.CultureInfo]::InvariantCulture
	for ($i = 1; $i -lt $parts.Count; $i++) {
		$t = $parts[$i]
		$posText = if ($t -match 'Pos:\s*\[([^\]]+)\]') { $Matches[1] } else { '' }
		$motionText = if ($t -match 'Motion:\s*\[([^\]]+)\]') { $Matches[1] } else { '' }
		if (-not $posText) { continue }
		$pos = $posText.Split(',') | ForEach-Object { [double]::Parse($_.Trim().TrimEnd('d'), $inv) }
		$motion = @(0.0, 0.0, 0.0)
		if ($motionText) {
			$motion = $motionText.Split(',') | ForEach-Object { [double]::Parse($_.Trim().TrimEnd('d'), $inv) }
		}
		$onGround = if ($t -match 'OnGround:\s*(\d)b') { [int]$Matches[1] } else { -1 }
		$age = if ($t -match 'Age:\s*(-?\d+)s') { [int]$Matches[1] } else { -1 }
		$health = if ($t -match 'Health:\s*(-?\d+)s') { [int]$Matches[1] } else { -1 }
		$fire = if ($t -match 'Fire:\s*(-?\d+)s') { [int]$Matches[1] } else { -1 }
		$pickup = if ($t -match 'PickupDelay:\s*(-?\d+)s') { [int]$Matches[1] } else { -1 }
		$uuid = ''
		if ($t -match 'UUID:\s*\[I;\s*(-?\d+),\s*(-?\d+),\s*(-?\d+),\s*(-?\d+)\]') {
			$uuid = (@([int64]$Matches[1], [int64]$Matches[2], [int64]$Matches[3], [int64]$Matches[4]) |
				ForEach-Object { '{0:x8}' -f ($_ -band 0xffffffffL) }) -join ''
		}
		$rows.Add([PSCustomObject]@{
				pos = $pos; motion = $motion; onGround = $onGround; age = $age
				health = $health; fire = $fire
				pickupDelay = $pickup; uuid = $uuid; snbt = $t
			}) | Out-Null
	}
	return $rows
}

# Summon command for one item entity with an exact double Motion and a
# PickupDelay (32767 for physics probes that must never be picked up).
function New-S48ItemSummon {
	param([double]$X, [double]$Y, [double]$Z, [double]$Mx, [double]$My, [double]$Mz, [string]$Item = 'minecraft:stone', [int]$PickupDelay = 32767, [int]$Count = 1, [int]$Age = 0, [double]$Yaw = 0.0, [double]$Pitch = 0.0)
	$inv = [Globalization.CultureInfo]::InvariantCulture
	return ('summon minecraft:item {0} {1} {2} {{Item:{{id:"{3}",count:{8}}},Motion:[{4}d,{5}d,{6}d],Rotation:[{10}f,{11}f],PickupDelay:{7}s,Age:{9}s,Tags:["s48"]}}' -f
		([string]::Format($inv, '{0}', $X)), ([string]::Format($inv, '{0}', $Y)), ([string]::Format($inv, '{0}', $Z)),
		$Item, ([string]::Format($inv, '{0}', $Mx)), ([string]::Format($inv, '{0}', $My)), ([string]::Format($inv, '{0}', $Mz)),
		([string]::Format($inv, '{0}', $PickupDelay)), ([string]::Format($inv, '{0}', $Count)),
		([string]::Format($inv, '{0}', $Age)), ([string]::Format($inv, '{0}', $Yaw)), ([string]::Format($inv, '{0}', $Pitch)))
}

# Launches one test client and waits for its fresh join line in the log,
# then gives the client time to finish world load (the "joined" server line
# races the client's own player_loaded: commands sent right after the join
# line were silently not sent on the wire - measured on trace, player_loaded
# lands ~3.5 s after connect, so 5 s of margin closes the race).
# Returns { pid, uuid }. $Since guards against stale "joined" lines.
function Start-Client {
	param([string]$Nick, [int]$ControlPort, [datetime]$Since, [int]$TimeoutSec = 120, [string]$Instance = '')
	# A previous client of the same nick may still be alive after `disconnect`
	# (the game returns to the main menu instead of exiting) and holds its log
	# files and natives DLLs. The server-side quit has already been waited for
	# by the caller, so stopping the leftover process here is safe and makes
	# the relaunch deterministic (S13 re-entry). With -Instance only that
	# instance is stopped, so a second connection of the same nick (S15) can
	# start while the first one still plays.
	Stop-ClientByName ($Nick + $Instance)
	$out = & $launchScript -Nick $Nick -Address '127.0.0.1:25565' -ControlPort $ControlPort -Instance $Instance
	$pidOut = [int]($out | Select-Object -Last 1)
	$uuid = $null
	foreach ($line in $out) {
		if ($line -match 'offline uuid ([0-9a-f-]+)') { $uuid = $Matches[1] }
	}
	if ($isVanilla) {
		if (-not (Wait-FreshJoin -Log $vanillaLog -Nick $Nick -Since $Since -TimeoutSec $TimeoutSec)) {
			throw "$Nick did not join in ${TimeoutSec}s"
		}
	} else {
		# Our server logs its join differently and has no RCON: the join
		# gate is the mod's own self-observe (inGame=true), the same gate
		# the vanilla stand uses its log for.
		$deadline = (Get-Date).AddSeconds($TimeoutSec)
		$inGame = $false
		while ((Get-Date) -lt $deadline) {
			try {
				$resp = Invoke-TestCmd $ControlPort (New-ObserveCmd 'join-gate') 3000
				if ($resp.ok -and $resp.result.inGame) { $inGame = $true; break }
			} catch { }
			Start-Sleep -Milliseconds 300
		}
		if (-not $inGame) { throw "$Nick did not reach inGame in ${TimeoutSec}s" }
	}
	Start-Sleep -Seconds 5
	return [PSCustomObject]@{ pid = $pidOut; uuid = $uuid }
}

# Stops a client and returns the moment to use as a fresh-line watermark.
function Stop-Client {
	param([string]$Nick)
	Stop-ClientByName $Nick
	Start-Sleep -Seconds 2
	return Get-Date
}

# Launches one test client without waiting for the join gate (S15 V4 starts
# two connections back to back, so the first may still be in configuration
# when the second logs in). Returns { pid, uuid } like Start-Client.
function Start-ClientNoWait {
	param([string]$Nick, [int]$ControlPort, [string]$Instance = '')
	Stop-ClientByName ($Nick + $Instance)
	$out = & $launchScript -Nick $Nick -Address '127.0.0.1:25565' -ControlPort $ControlPort -Instance $Instance
	$pidOut = [int]($out | Select-Object -Last 1)
	$uuid = $null
	foreach ($line in $out) {
		if ($line -match 'offline uuid ([0-9a-f-]+)') { $uuid = $Matches[1] }
	}
	return [PSCustomObject]@{ pid = $pidOut; uuid = $uuid }
}

# Waits until one client reports that it is in the game. Used by the ordered
# S15 runs: the first client is followed by the second, so only its own state
# matters, and a duplicate login of the first leaves the second in play. The
# trace-based Wait-S15Outcome below cannot tell the two same-name clients
# apart (the kick of the first lands in both traces' poll window), so the
# ordered path must not use it.
function Wait-S15Play {
	param([int]$ControlPort, [int]$TimeoutSec = 120)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	while ((Get-Date) -lt $deadline) {
		try {
			$resp = Invoke-TestCmd $ControlPort (New-ObserveCmd 's15-play') 3000
			if ($resp.ok -and $resp.result.inGame) { return 'play' }
		} catch { }
		Start-Sleep -Milliseconds 300
	}
	return 'timeout'
}

# Waits until one S15 connection either reaches play or receives a disconnect.
# `observe` answers at the main menu too, so a rejected connection is told
# apart by its fresh trace rather than by a timeout. Returns 'play',
# 'disconnect' or 'timeout'.
function Wait-S15Outcome {
	param([int]$ControlPort, [datetime]$Since, [int]$TimeoutSec = 90)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$tracePollAt = Get-Date
	while ((Get-Date) -lt $deadline) {
		try {
			$resp = Invoke-TestCmd $ControlPort (New-ObserveCmd 's15-wait') 3000
			if ($resp.ok -and $resp.result.inGame) { return 'play' }
		} catch { }
		if ((Get-Date) -ge $tracePollAt) {
			foreach ($file in @(Get-NewTraceFiles $traceDir $Since)) {
				if (Test-TraceHasDisconnect $file.FullName) { return 'disconnect' }
			}
			$tracePollAt = (Get-Date).AddSeconds(2)
		}
		Start-Sleep -Milliseconds 300
	}
	return 'timeout'
}

# --- S1: pose persistence across relaunch (owner flow) ---------------------
function Invoke-S1 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$tol = [float]$Cfg.rotationToleranceDeg

	# A joins, turns (a movement tap makes the client flush the angles to
	# the server - the wire carries them in move_player_rot / player_input),
	# disconnects; the turn must land in playerdata.
	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	$null = Invoke-TestCmd $portA (New-LookCmd 's1-turn' $Cfg.turn.dx $Cfg.turn.dy)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's1-tap' 'up' 'tap')
	Start-Sleep -Milliseconds 500
	$saved = (Invoke-TestCmd $portA (New-ObserveCmd 's1-saved')).result.rot
	$null = Invoke-TestCmd $portA (New-SessionCmd 's1-leave' 'disconnect')
	Start-Sleep -Seconds 2
	# The owner flow saves through RCON; our server has no RCON (stage G),
	# so the save step is a recorded gap there - the world state is simply
	# whatever the server keeps in memory at disconnect.
	Invoke-StandRcon 'save-all flush'
	$watermark = Stop-Client $nickA

	# A relaunches (fresh process, quickPlay) and only then B launches.
	$relaunchAt = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $relaunchAt

	# Check 1: within 500 ms of B's entry B sees A with non-zero yaw/pitch.
	$limit = [int]$Cfg.bCheckLimitMs
	$poll = [int]$Cfg.bCheckPollMs
	$seen = $null
	$deadline = (Get-Date).AddMilliseconds($limit)
	while ((Get-Date) -lt $deadline) {
		$seen = (Invoke-TestCmd $portB (New-ObserveCmd 's1-obs' $nickA)).result
		if ($seen.found -and $seen.rot.yaw -ne 0 -and $seen.rot.pitch -ne 0) { break }
		Start-Sleep -Milliseconds $poll
	}
	$nonZero = ($seen -and $seen.found -and $seen.rot.yaw -ne 0 -and $seen.rot.pitch -ne 0)
	Add-Check $Result 'B sees non-zero yaw/pitch of A within 500 ms of entry' $nonZero `
		("observed yaw={0} pitch={1} found={2} (saved was yaw={3} pitch={4})" -f `
			$seen.rot.yaw, $seen.rot.pitch, $seen.found, $saved.yaw, $saved.pitch)

	# Check 2: the turn survived into playerdata (owner: NBT of the world
	# copy OR the relaunch trace). Primary: the playerdata NBT - the
	# authoritative saved state. Secondary: the relaunch trace carries a
	# clientbound rotation packet with the saved angles.
	$null = Invoke-TestCmd $portA (New-SessionCmd 's1-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's1-offb' 'disconnect')
	Start-Sleep -Seconds 3
	Invoke-StandRcon 'save-all flush'
	Start-Sleep -Seconds 1
	$nbtPath = if ($isVanilla) { Get-PlayerDataPath (Join-Path $vanillaDir 'world') $launchA.uuid } else { $null }
	$rot = $null
	if ($nbtPath -and (Test-Path $nbtPath)) { $rot = Get-PlayerRotationFromNbt $nbtPath }
	$nbtHit = ($rot -and [Math]::Abs($rot.yaw - [float]$saved.yaw) -le $tol -and [Math]::Abs($rot.pitch - [float]$saved.pitch) -le $tol)
	$newTraces = Get-NewTraceFiles $traceDir $relaunchAt
	$traceHit = $false
	foreach ($trace in $newTraces) {
		if (Find-RotationInTrace (Read-Trace $trace.FullName) ([float]$saved.yaw) ([float]$saved.pitch) $tol) { $traceHit = $true }
	}
	# The owner condition is "NBT OR the relaunch trace": either is enough.
	# On our server there is no playerdata at all (it never writes one), so
	# the fact says so explicitly rather than looking like a parse miss.
	$nbtFact = if ($rot) {
		"yaw=$($rot.yaw) pitch=$($rot.pitch)"
	} elseif ($isVanilla) {
		'no NBT file'
	} else {
		'no playerdata (our server does not write one)'
	}
	Add-Check $Result 'saved rotation present in playerdata (NBT or relaunch trace)' ($nbtHit -or $traceHit) `
		("NBT {0}: {1} -> {2}; relaunch trace -> {3} (saved yaw={4} pitch={5})" -f `
			$nbtPath, $nbtFact, $(if ($nbtHit) { 'hit' } else { 'miss' }), `
			$(if ($traceHit) { 'hit' } else { 'miss' }), $saved.yaw, $saved.pitch)
}

# --- S1b: observer joins while A is already turned (stage 10, encoder A) ----
# A enters, turns (west, down), taps movement and stands still; only then B
# enters. Check: B sees A with non-zero yaw/pitch within 500 ms of B's entry.
# The vanilla reference gives the join-packet bytes (add_entity angles, head
# yaw, packet order); our run is expected red until encoder A lands.
function Invoke-S1b {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Invoke-TestCmd $portA (New-LookCmd 's1b-turn' $Cfg.turn.dx $Cfg.turn.dy)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's1b-tap' 'up' 'tap')
	Start-Sleep -Milliseconds 500
	$posed = (Invoke-TestCmd $portA (New-ObserveCmd 's1b-posed')).result.rot
	# A stands still from here on; B joins and looks at A at once.
	$null = Start-Client $nickB $portB (Get-Date).AddSeconds(-5)
	$limit = [int]$Cfg.bCheckLimitMs
	$poll = [int]$Cfg.bCheckPollMs
	$seen = $null
	$deadline = (Get-Date).AddMilliseconds($limit)
	while ((Get-Date) -lt $deadline) {
		$seen = (Invoke-TestCmd $portB (New-ObserveCmd 's1b-obs' $nickA)).result
		if ($seen.found -and $seen.rot.yaw -ne 0 -and $seen.rot.pitch -ne 0) { break }
		Start-Sleep -Milliseconds $poll
	}
	$nonZero = ($seen -and $seen.found -and $seen.rot.yaw -ne 0 -and $seen.rot.pitch -ne 0)
	Add-Check $Result 'B sees non-zero yaw/pitch of A within 500 ms of entry' $nonZero `
		("observed yaw={0} pitch={1} found={2} (A posed yaw={3} pitch={4})" -f `
			$seen.rot.yaw, $seen.rot.pitch, $seen.found, $posed.yaw, $posed.pitch)
	$null = Invoke-TestCmd $portA (New-SessionCmd 's1b-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's1b-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S2: angle deltas reach the server and the other client ----------------
function Invoke-S2 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$degPerDelta = [float]$Cfg.degPerDelta
	$dTol = [float]$Cfg.deltaToleranceDeg

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark

	# Reset pitch to ~0 first: the persisted pose may look straight down and
	# a dy delta would then clamp at +-90 deg, breaking the expected value.
	$reset = (Invoke-TestCmd $portA (New-ObserveCmd 's2-reset')).result.rot
	$resetDy = -[double]$reset.pitch / $degPerDelta
	if ([Math]::Abs($resetDy) -gt 0.5) {
		$null = Invoke-TestCmd $portA (New-LookCmd 's2-reset-look' 0 ([Math]::Round($resetDy)))
		Start-Sleep -Milliseconds 300
	}
	foreach ($turn in $Cfg.turns) {
		$before = (Invoke-TestCmd $portB (New-ObserveCmd 's2-pre' $nickA)).result.rot
		$null = Invoke-TestCmd $portA (New-LookCmd 's2-turn' $turn.dx $turn.dy)
		# Rotation alone never reaches the server; a movement tap makes the
		# client send the new angles inside player_input.
		$null = Invoke-TestCmd $portA (New-KeyCmd 's2-tap' 'up' 'tap')
		Start-Sleep -Milliseconds 800
		$after = (Invoke-TestCmd $portB (New-ObserveCmd 's2-post' $nickA)).result.rot
		$expYaw = [float]$before.yaw + [float]$turn.dx * $degPerDelta
		$expPitch = [float]$before.pitch + [float]$turn.dy * $degPerDelta
		$dYaw = [Math]::Abs([float]$after.yaw - $expYaw)
		$dPitch = [Math]::Abs([float]$after.pitch - $expPitch)
		Add-Check $Result ("turn dx={0} dy={1}: yaw delta seen by B" -f $turn.dx, $turn.dy) ($dYaw -le $dTol) `
			("yaw before={0} after={1} expected={2} (delta {3} deg)" -f $before.yaw, $after.yaw, $expYaw, $dYaw)
		Add-Check $Result ("turn dx={0} dy={1}: pitch delta seen by B" -f $turn.dx, $turn.dy) ($dPitch -le $dTol) `
			("pitch before={0} after={1} expected={2} (delta {3} deg)" -f $before.pitch, $after.pitch, $expPitch, $dPitch)
	}
	$null = Invoke-TestCmd $portA (New-SessionCmd 's2-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's2-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S3: air swing vs hold-on-block (fact and order by seq) ----------------
function Invoke-S3 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$airTaps = [int]$Cfg.airTaps
	$gapMs = [int]$Cfg.airGapMs
	$digMs = [int]$Cfg.digHoldMs

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark

	# Wait for the observer's initial chunk stream before generating events.
	# Otherwise the test may disconnect B while it is still receiving chunks,
	# truncating the proxy trace before the swing broadcasts are recorded.
	$expectedChunks = 473
	$loadedChunks = 0
	$chunkDeadline = (Get-Date).AddSeconds(120)
	while ((Get-Date) -lt $chunkDeadline) {
		$observation = Invoke-TestCmd $portB (New-ObserveCmd 's3-chunk-load' $nickA)
		if ($observation.ok -and $observation.result.loadedChunks) {
			$loadedChunks = [int]$observation.result.loadedChunks
			if ($loadedChunks -ge $expectedChunks) { break }
		}
		Start-Sleep -Milliseconds 500
	}
	Add-Check $Result 'B finishes initial chunk loading before S3' ($loadedChunks -ge $expectedChunks) `
		("loaded chunks={0}; expected at least {1}" -f $loadedChunks, $expectedChunks)

	# Air phase: look straight up (crosshair can only hit sky) and tap
	# attack - a swing in air must be punch (46) without player_action (41).
	$null = Invoke-TestCmd $portA (New-LookCmd 's3-up' 0 -4000)
	for ($i = 0; $i -lt $airTaps; $i++) {
		$null = Invoke-TestCmd $portA (New-KeyCmd 's3-air' 'attack')
		Start-Sleep -Milliseconds $gapMs
	}

	# Dig phase: look straight down (at the block underfoot) and hold
	# attack - holding on a block keeps punching and adds player_action.
	# Stage 11: on our server the client does not see blocks yet (S6), so
	# the dig phase is not run there - recorded as a fact, never red.
	if ($isVanilla) {
		$null = Invoke-TestCmd $portA (New-LookCmd 's3-down' 0 4000)
		Start-Sleep -Milliseconds 300
		$null = Invoke-TestCmd $portA (New-KeyCmd 's3-dig-on' 'attack' 'down')
		Start-Sleep -Milliseconds $digMs
		$null = Invoke-TestCmd $portA (New-KeyCmd 's3-dig-off' 'attack' 'up')
		Start-Sleep -Milliseconds 500
	} else {
		Add-Info $Result 'dig phase: skipped on ours (client does not see blocks, S6)' `
			'not run; only the air segment is the S3 acceptance for ours'
	}

	$null = Invoke-TestCmd $portA (New-SessionCmd 's3-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's3-offb' 'disconnect')
	Start-Sleep -Seconds 3

	# Parse A's trace: punch (46) and player_action (41) seq numbers.
	# seq is per connection, so serverbound order is read from A's trace
	# only (first new file) and the swing broadcast from B's (second).
	# Air segment = everything before the first player_action; dig segment =
	# the rest. Counts are never asserted - only presence and order.
	$traces = Get-NewTraceFiles $traceDir $watermark
	$aTrace = $traces | Select-Object -First 1
	$bTrace = $traces | Select-Object -Skip 1 | Select-Object -First 1
	$punchSeqs = @()
	$actionSeqs = @()
	if ($aTrace) {
		$rows = Read-Trace $aTrace.FullName
		$punchSeqs = Get-TraceSeqs $rows 'punch'
		$actionSeqs = Get-TraceSeqs $rows 'player_action'
	}
	$firstAction = if ($actionSeqs.Count) { ($actionSeqs | Measure-Object -Minimum).Minimum } else { [int]::MaxValue }
	$airPunches = @($punchSeqs | Where-Object { $_ -lt $firstAction })
	Add-Check $Result 'air swings: punch packets with no player_action before them' `
		($airPunches.Count -ge 1) `
		("punch seqs before first action: [{0}]; action seqs: [{1}]" -f ($airPunches -join ','), ($actionSeqs -join ','))
	if ($isVanilla) {
		$digPunches = @($punchSeqs | Where-Object { $_ -gt $firstAction })
		Add-Check $Result 'hold on block: player_action present and punch continues after it' `
			($actionSeqs.Count -ge 1 -and $digPunches.Count -ge 1) `
			("action seqs: [{0}]; punch seqs after first action: [{1}]" -f ($actionSeqs -join ','), ($digPunches -join ','))
	}

	# A->B visibility: the swing broadcast (clientbound swing_animation)
	# reaches B; A's own trace never carries it (broadcast excludes self).
	# Stage 11: the air segment must carry exactly one swing per tap, and
	# every payload must be the traced bytes: VarInt entity id + 00 01 06.
	# The air segment of B ends at the first block_destruction (dig phase
	# output); a trace without destructions is all air.
	$bSwingRows = @()
	$firstDestructionSeq = [int]::MaxValue
	$payloadOk = $true
	$payloadFact = ''
	if ($bTrace) {
		$bRows = Read-Trace $bTrace.FullName
		foreach ($row in $bRows) {
			if ($row.dir -ne 'clientbound') { continue }
			if ($row.name -eq 'minecraft:block_destruction') {
				if ([int]$row.seq -lt $firstDestructionSeq) { $firstDestructionSeq = [int]$row.seq }
				continue
			}
			if ($row.name -match 'swing_animation|animate') {
				$bSwingRows += $row
				$payload = ConvertFrom-TraceB64 $row.b64
				# Decode the leading VarInt entity id, then expect 00 01 06.
				$varInt = ConvertFrom-TraceVarInt $payload 0
				$offset = $varInt.next
				$tail = if ($payload.Length -eq $offset + 3) {
					@($payload[$offset], $payload[$offset + 1], $payload[$offset + 2])
				} else { @() }
				$rowHex = [BitConverter]::ToString($payload).Replace('-', ' ').ToLowerInvariant()
				if (-not ($tail.Count -eq 3 -and $tail[0] -eq 0 -and $tail[1] -eq 1 -and $tail[2] -eq 6)) {
					$payloadOk = $false
					$payloadFact = "$payloadFact ; seq $($row.seq): $rowHex"
				}
			}
		}
	}
	$airSwingRows = @($bSwingRows | Where-Object { [int]$_.seq -lt $firstDestructionSeq })
	Add-Check $Result 'B receives swing broadcast while A swings' ($airSwingRows.Count -ge 1) `
		("clientbound swing_animation/animate rows in B's trace ({0}): {1}" -f $bTrace.Name, $airSwingRows.Count)
	Add-Check $Result 'air swings reach B exactly once per tap' `
		($airSwingRows.Count -eq $airTaps) `
		("air swing rows before first block_destruction (seq {0}): {1}, taps {2}" -f `
			$(if ($firstDestructionSeq -ne [int]::MaxValue) { $firstDestructionSeq } else { 'none' }), `
			$airSwingRows.Count, $airTaps)
	Add-Check $Result 'every swing payload is VarInt id + 00 01 06' $payloadOk `
		$(if ($payloadFact) { "mismatching payloads:$payloadFact" } else { "all $($bSwingRows.Count) payloads match the traced bytes" })
}

# Reads the observer's actual remote-player pose. Retry one time so a snapshot
# taken during the entity's initial client-side load does not become a false negative.
function Invoke-RemotePoseObservation {
	param($Port, $Player, $ExpectedPose, [bool]$ExpectedCrouching, [object]$ExpectedSprinting)
	$response = $null
	$observed = $null
	$pass = $false
	$attempts = 0
	for ($attempt = 1; $attempt -le 2; $attempt++) {
		$attempts = $attempt
		$script:s5ObservationIndex++
		$observeId = "pose-observe-$($script:s5ObservationIndex)-$attempt"
		$response = Invoke-TestCmd $Port (New-ObserveCmd $observeId $Player)
		$observed = if ($response.ok) { $response.result } else { $null }
		$pass = $observed -and $observed.found -eq $true -and $observed.pose -eq $ExpectedPose -and $observed.isCrouching -eq $ExpectedCrouching
		# The sprint bit is only asserted when the caller passes a value;
		# older traces carry no isSprinting field at all.
		if ($null -ne $ExpectedSprinting) {
			$pass = $pass -and $observed.isSprinting -eq [bool]$ExpectedSprinting
		}
		if ($pass -or $attempt -eq 2) { break }
		Start-Sleep -Milliseconds 250
	}
	$fact = 'attempts={0}; found={1} pose={2} isCrouching={3} isSprinting={4}; expected pose={5} isCrouching={6} isSprinting={7}' -f `
		$attempts, `
		$(if ($observed) { $observed.found } else { $false }), `
		$(if ($observed) { $observed.pose } else { 'unavailable' }), `
		$(if ($observed) { $observed.isCrouching } else { 'unavailable' }), `
		$(if ($observed -and $observed.PSObject.Properties['isSprinting']) { $observed.isSprinting } else { 'unavailable' }), `
		$ExpectedPose, $ExpectedCrouching, `
		$(if ($null -ne $ExpectedSprinting) { $ExpectedSprinting } else { 'unasserted' })
	return [PSCustomObject]@{ pass=[bool]$pass; fact=$fact }
}

# Picks the sprint attribute record that follows a given metadata flag row.
#
# The two S5 attribute checks are independent facts: a missing release flag must
# not hide a sprint-on payload that is present in the trace. Run
# 2026-11-15_1908 carried `01 01 1a ... minecraft:sprinting ...` at seq 849 and
# still reported "missing" because the selection was gated on the full four-flag
# sequence matching. `AfterSeq` is the anchor flag row; `$null` means the anchor
# was never captured, which is reported as such instead of as a missing payload.
function Select-SprintAttribute {
	param($Attributes, [object]$AfterSeq, [bool]$Sprint)
	if ($null -eq $AfterSeq) {
		return [PSCustomObject]@{ found = $false; seq = $null; hex = $null; reason = 'anchor metadata flag was not captured' }
	}
	$hit = $Attributes | Where-Object {
		$_.seq -gt [int]$AfterSeq -and ([bool]$_.sprint -eq $Sprint)
	} | Select-Object -First 1
	if (-not $hit) {
		$kind = if ($Sprint) { 'sprint-on' } else { 'sprint-off' }
		return [PSCustomObject]@{ found = $false; seq = $null; hex = $null; reason = "no $kind attribute record after seq $AfterSeq" }
	}
	return [PSCustomObject]@{ found = $true; seq = $hit.seq; hex = $hit.hex; reason = 'ok' }
}

# Summarizes the observer timeline captured after the sprint release.
#
# The sample at +0 ms is a timeline fact, not a deadline: the server applies the
# release on its next tick and the packet needs one more hop, so the observer
# may legitimately still report isSprinting=true there (run
# 2026-11-15_s5-live-clean: true at +8 ms, false at +159 ms). The check passes
# when a later sample reports the sprint-off; the whole timeline is kept as the
# fact so a slow transition stays visible in the report.
function Get-SprintOffObservation {
	param($Observations)
	$timeline = @()
	$observed = $false
	foreach ($observation in $Observations) {
		$timeline += ("+{0}/{1}ms={2}/{3}" -f $observation.targetAfterReleaseMs, $observation.actualAfterReleaseMs, $observation.found, $observation.isSprinting)
		if ($observation.found -and $observation.isSprinting -eq $false) { $observed = $true }
	}
	return [PSCustomObject]@{ observed = $observed; timeline = ($timeline -join '; ') }
}

# Waits until the observer's loaded-chunk count stops changing. The client keeps
# draining the join batch for seconds after `inGame`, and entity packets for A
# are queued behind that drain on the same connection (run 2026-11-15_1908:
# 473 chunks still pending when the scenario disconnected). Facts sampled before
# the drain settles describe the drain, not the pose transition.
# Falls back to `StableSamples` reads with a bounded wait so a client that never
# settles still produces a fact instead of hanging the scenario.
function Wait-ObserverChunksStable {
	param([int]$Port, [int]$TimeoutSec = 30)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$previous = -1
	$stable = 0
	$reads = 0
	$last = -1
	while ((Get-Date) -lt $deadline) {
		$reads++
		try {
			$response = Invoke-TestCmd $Port (New-ObserveCmd 'chunk-gate') 5000
			if ($response.ok -and $response.result.PSObject.Properties['loadedChunks']) {
				$last = [int]$response.result.loadedChunks
			}
		} catch { }
		if ($last -eq $previous) { $stable++ } else { $stable = 0 }
		$previous = $last
		if ($stable -ge 2) { break }
		Start-Sleep -Milliseconds 120
	}
	return [PSCustomObject]@{
		settled = ($stable -ge 2)
		loadedChunks = $last
		reads = $reads
	}
}

# Step 30a: a freshly joined client keeps the "Loading terrain" screen up for
# a while after the chunk count settles. Key bindings are ignored while a
# screen is open (`Minecraft.tick` only runs `handleKeybinds` with no screen),
# so the first placement cases silently did nothing (observed in
# step30-live-r1: the first six S17 cases placed air, later ones worked).
# `mouseGrabbed` is the observable "no screen" signal the mod reports.
function Wait-ClientPlayable {
	param([int]$Port, [int]$TimeoutSec = 60)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$last = $null
	$reads = 0
	while ((Get-Date) -lt $deadline) {
		$reads++
		try {
			$response = Invoke-TestCmd $Port (New-ObserveCmd 'playable-gate') 5000
			if ($response.ok -and $response.result.PSObject.Properties['mouseGrabbed']) {
				$last = $response.result
				if ($last.inGame -and $last.mouseGrabbed -eq $true) {
					return [PSCustomObject]@{ playable = $true; reads = $reads; last = $last }
				}
			}
		} catch { }
		Start-Sleep -Milliseconds 200
	}
	return [PSCustomObject]@{ playable = $false; reads = $reads; last = $last }
}

# --- S22: teleport and client-observed chunk streaming diagnostics ---------
# The server-side command path is used on both servers. Client cache counts are
# read only through the mod's public observe API; mcproxy traces supply packet
# order and payloads after both connections are closed.
function Get-S22Observe {
	param([int]$Port, [string]$Id)
	$response = Invoke-TestCmd $Port (New-ObserveCmd $Id) 8000
	if (-not $response.ok -or -not $response.result.inGame) {
		throw "S22 observe failed on port ${Port}: $($response.error)"
	}
	return $response.result
}

function Wait-S22ChunksStable {
	param([int]$Port, [string]$Label, [int]$TimeoutSec, [int]$PollMs, $Samples)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$previous = -1
	$stable = 0
	$last = $null
	while ((Get-Date) -lt $deadline) {
		$last = Get-S22Observe $Port ("s22-{0}-poll-{1}" -f $Label, $Samples.Count)
		$Samples.Add([PSCustomObject]@{
			phase = $Label; at = (Get-Date).ToString('o'); x = [double]$last.pos.x
			y = [double]$last.pos.y; z = [double]$last.pos.z; loadedChunks = [int]$last.loadedChunks
		}) | Out-Null
		if ([int]$last.loadedChunks -eq $previous) { $stable++ } else { $stable = 0 }
		$previous = [int]$last.loadedChunks
		if ($stable -ge 3) {
			$last | Add-Member -NotePropertyName chunkCountStable -NotePropertyValue $true -Force
			return $last
		}
		Start-Sleep -Milliseconds $PollMs
	}
	if ($last) { $last | Add-Member -NotePropertyName chunkCountStable -NotePropertyValue $false -Force }
	return $last
}

function Wait-S22Position {
	param([int]$Port, [string]$Label, [double]$X, [double]$Y, [double]$Z,
		[int]$TimeoutSec, [int]$PollMs, $Samples)
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$last = $null
	while ((Get-Date) -lt $deadline) {
		$last = Get-S22Observe $Port ("s22-{0}-poll-{1}" -f $Label, $Samples.Count)
		$Samples.Add([PSCustomObject]@{
			phase = $Label; at = (Get-Date).ToString('o'); x = [double]$last.pos.x
			y = [double]$last.pos.y; z = [double]$last.pos.z; loadedChunks = [int]$last.loadedChunks
		}) | Out-Null
		if ([Math]::Abs([double]$last.pos.x - $X) -le 0.1 -and
			[Math]::Abs([double]$last.pos.y - $Y) -le 0.1 -and
			[Math]::Abs([double]$last.pos.z - $Z) -le 0.1) {
			$last | Add-Member -NotePropertyName positionReached -NotePropertyValue $true -Force
			return $last
		}
		Start-Sleep -Milliseconds $PollMs
	}
	if ($last) { $last | Add-Member -NotePropertyName positionReached -NotePropertyValue $false -Force }
	return $last
}

function Send-S22Teleport {
	param([string]$Id, [string]$Command)
	$before = Get-Date
	# Both targets take the same wire path: TpA's own chat command through the
	# mod's control port (S21's New-CommandCmd). Vanilla's console cannot run
	# a coordinate `/tp` at all — run 2026-11-29 vanilla r2 got seven
	# "An entity is required to run this command here" and zero teleports —
	# while a player source works on both servers and keeps the serverbound
	# side of the trace identical for the comparison.
	$reply = Invoke-TestCmd $script:s22ControlPort (New-CommandCmd $Id $Command)
	$sent = $reply.ok -and $reply.result.sent
	$errorText = [string]$reply.error
	$serverSide = $false
	Add-Check $script:s22Result ("S22 /{0} command sent" -f $Command) ([bool]$sent) `
		("serverSide={0} sent={1} error={2}" -f $serverSide, $sent, $errorText)
	$script:s22Marks.Add([PSCustomObject]@{ command = $Command; at = $before; phase = $Id; serverSide = $serverSide }) | Out-Null
	$script:s22ServerMarks.Add([PSCustomObject]@{ command = $Command; at = $before.ToString('o'); phase = $Id; serverSide = $serverSide }) | Out-Null
	return [bool]$sent
}

function Invoke-S22 {
	param($Cfg, $Result)
	$script:s22Result = $Result
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$pollMs = [int]$Cfg.pollMs
	$timeout = [int]$Cfg.settleTimeoutSec
	$script:s22Samples = New-Object System.Collections.ArrayList
	$script:s22Marks = New-Object System.Collections.ArrayList
	if ($isVanilla) { $script:s22DiagnosticTrace = $null }
	$script:s22ServerMarks = New-Object System.Collections.ArrayList
	$script:s22ControlPort = $portA

	if ($isVanilla) {
		$runnerLevel = [Math]::Max(0, $VanillaOpsLevel)
		if ([int]$Cfg.opLevel -ne $runnerLevel -or $VanillaOpsPlayer -ne $nickA) {
			Add-Check $Result 'S22 vanilla operator configuration matches the scenario' $false `
				("scenario={0} runner={1} player='{2}' expected='{3}'" -f $Cfg.opLevel, $runnerLevel, $VanillaOpsPlayer, $nickA)
			return
		}
	}
	$start = Get-Date
	$null = Start-Client $nickA $portA $start
	$aTrace = Get-FreshTrace $start
	$null = Start-Client $nickB $portB (Get-Date)
	$bTrace = Get-FreshTrace $start
	if (-not $aTrace -or -not $bTrace) {
		Add-Check $Result 'S22 both client traces exist' $false ("A={0} B={1}" -f $aTrace, $bTrace)
		return
	}
	if ($isVanilla) {
		Invoke-VanillaConsole ("say S22_START target=$Target traces=$($aTrace.Name),$($bTrace.Name)") | Out-Null
	}
	$initial = Wait-S22ChunksStable $portA 'initial' $timeout $pollMs $script:s22Samples
	$observerInitial = Wait-S22ChunksStable $portB 'observer-initial' $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 initial client chunk windows settle' `
		($initial.loadedChunks -gt 0 -and $observerInitial.loadedChunks -gt 0 -and
		 $initial.chunkCountStable -and $observerInitial.chunkCountStable) `
		("A loadedChunks={0} stable={1}; B loadedChunks={2} stable={3}" -f `
			$initial.loadedChunks, $initial.chunkCountStable, $observerInitial.loadedChunks, $observerInitial.chunkCountStable)
	$startX = [double]$initial.pos.x
	$startY = [double]$initial.pos.y
	$startZ = [double]$initial.pos.z
	$startChunkX = [int][Math]::Floor($startX / 16.0)
	$startChunkZ = [int][Math]::Floor($startZ / 16.0)
	# Step 26a: build the stone pad (geometry from the scenario file) before any
	# teleport uses it. The pad chunks are outside the initial window, so this
	# does not disturb the settle counts above. Ours receives the same commands
	# at startup through -OursDevGeometry; vanilla has no pre-start hook and
	# builds over its console now that a client is connected (S10 pattern:
	# forceload first, /fill needs the chunks loaded).
	$geometry = @($Cfg.geometry)
	if ($isVanilla) {
		# Vanilla's `/forceload add` takes BLOCK positions (run r2 sent chunk
		# coordinates and the server force-loaded [1,-1]..[1,0] instead of
		# chunks 17..21, so both fills failed with "not loaded").
		$fl = @($Cfg.forceloadBlocks)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
			Start-Sleep -Milliseconds 1500
		}
		foreach ($cmd in $geometry) {
			Invoke-VanillaConsole $cmd | Out-Null
			$script:s22ServerMarks.Add([PSCustomObject]@{ command = $cmd; at = (Get-Date).ToString('o'); phase = 'geometry'; serverSide = $true }) | Out-Null
		}
		Start-Sleep -Seconds 2
		$script:s7Facts.Add("S22 vanilla geometry built: $($geometry -join '; ')")
	} elseif ($OursDevGeometry) {
		$script:s7Facts.Add("S22 dev geometry applied at startup: $OursDevGeometry ($($geometry.Count) commands: $($geometry -join '; '))")
	} else {
		Add-Check $Result 'S22 dev geometry is available on our server' $false `
			'the runner defaults -OursDevGeometry into the run directory for s22; pass it explicitly to override'
		try { $null = Invoke-TestCmd $portA (New-SessionCmd 's22-geometry-off' 'disconnect') } catch { }
		try { $null = Invoke-TestCmd $portB (New-SessionCmd 's22-geometry-offb' 'disconnect') } catch { }
		Start-Sleep -Seconds 3
		return
	}
	# The far target must be outside the initial chunk window; otherwise the
	# scenario would not exercise streaming at all (template-only worlds made
	# "far" targets void in earlier runs, so the pad is built explicitly).
	$farCfg = $Cfg.farTarget
	$farChunkX = [int][Math]::Floor([double]$farCfg.x / 16.0)
	$farChunkZ = [int][Math]::Floor([double]$farCfg.z / 16.0)
	$viewDistance = [int]$Cfg.viewDistance
	$farOutside = ([Math]::Abs($farChunkX - $startChunkX) -gt $viewDistance) -or
		([Math]::Abs($farChunkZ - $startChunkZ) -gt $viewDistance)
	Add-Check $Result 'S22 far target lies outside the initial chunk window' $farOutside `
		("far chunk=({0},{1}); start chunk=({2},{3}); viewDistance={4}" -f `
			$farChunkX, $farChunkZ, $startChunkX, $startChunkZ, $viewDistance)
	# Coordinate teleport inside the current chunk, followed by polling. The
	# target stands on the oak crown next to the spawn (leaves top y=144),
	# which a read-only block probe confirmed as a stable, clear pose.
	$insideCfg = $Cfg.insideTarget
	$insideX = [double]$insideCfg.x
	$insideY = [double]$insideCfg.y
	$insideZ = [double]$insideCfg.z
	$inside = 'tp ' + ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $insideX)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $insideY)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $insideZ))
	$insideSent = Send-S22Teleport 's22-tp-inside' $inside
	$insideObs = Wait-S22Position $portA 'inside-coordinate' $insideX $insideY $insideZ $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 coordinate teleport inside same chunk window settles' `
		($insideSent -and $insideObs.positionReached -and $insideObs.loadedChunks -gt 0) `
		("sent={0}; position=({1:0.00},{2:0.00},{3:0.00}) loadedChunks={4}" -f `
			$insideSent, $insideObs.pos.x, $insideObs.pos.y, $insideObs.pos.z, $insideObs.loadedChunks)
	# Player-target teleport must use the server command, not client-local tp.
	$nearCommand = 'tp ' + $nickB
	$playerSent = Send-S22Teleport 's22-tp-player' $nearCommand
	$playerObs = Wait-S22Position $portA 'player-target' ([double]$observerInitial.pos.x) ([double]$observerInitial.pos.y) ([double]$observerInitial.pos.z) $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 /tp <player> settles to target position' `
		($playerSent -and $playerObs.positionReached -and [Math]::Abs([double]$playerObs.pos.x - [double]$observerInitial.pos.x) -le 2.0 -and
		 [Math]::Abs([double]$playerObs.pos.z - [double]$observerInitial.pos.z) -le 2.0) `
		("sent={0}; A=({1:0.00},{2:0.00},{3:0.00}) B=({4:0.00},{5:0.00},{6:0.00}) loadedChunks={7}" -f `
			$playerSent, $playerObs.pos.x, $playerObs.pos.y, $playerObs.pos.z, $observerInitial.pos.x, $observerInitial.pos.y, $observerInitial.pos.z, $playerObs.loadedChunks)
	# Two immediate far teleports probe command/ack ordering and cache progress.
	# Both land on the built pad outside the initial window (chunk 19,-4 and
	# 19,0 vs the start window around chunk 6,-2 at viewDistance 10).
	$farX = [double]$Cfg.farTarget.x
	$farY = [double]$Cfg.farTarget.y
	$farZ = [double]$Cfg.farTarget.z
	$farCommand = 'tp ' + ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $farX)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $farY)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $farZ))
	$farSent1 = Send-S22Teleport 's22-tp-far-1' $farCommand
	Start-Sleep -Milliseconds 100
	$secondFarX = [double]$Cfg.farTarget2.x
	$secondFarY = [double]$Cfg.farTarget2.y
	$secondFarZ = [double]$Cfg.farTarget2.z
	$secondFarCommand = 'tp ' + ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $secondFarX)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $secondFarY)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $secondFarZ))
	$farSent2 = Send-S22Teleport 's22-tp-far-2' $secondFarCommand
	$farX = $secondFarX
	$farY = $secondFarY
	$farZ = $secondFarZ
	$farObs = Wait-S22Position $portA 'far-coordinate' $farX $farY $farZ $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 repeated coordinate teleports leave client at target position' `
		($farSent1 -and $farSent2 -and $farObs.positionReached -and $farObs.loadedChunks -gt 0) `
		("sent1={0} sent2={1}; target=({2:0.0},{3:0.0}) observed=({4:0.00},{5:0.00},{6:0.00}) loadedChunks={7}" -f `
			$farSent1, $farSent2, $farX, $farZ, $farObs.pos.x, $farObs.pos.y, $farObs.pos.z, $farObs.loadedChunks)
	# Return to the known generated spawn area, then teleport onto the pad for
	# the movement test: walking at the spawn would cross the oak crown (run
	# 2026-11-21_1253 recorded distance=0 there), while the pad is flat stone.
	$spawnCommand = 'tp ' + ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $startX)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $startY)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $startZ))
	$backSent = Send-S22Teleport 's22-tp-back-to-spawn' $spawnCommand
	$backObs = Wait-S22Position $portA 'back-to-spawn' $startX $startY $startZ $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 teleport back to initial area acknowledged' `
		($backSent -and $backObs.positionReached -and [Math]::Abs([double]$backObs.pos.x - $startX) -le 0.1) `
		("sent={0}; initialX={1:0.00}; observedX={2:0.00}; loadedChunks={3}" -f `
			$backSent, $startX, $backObs.pos.x, $backObs.loadedChunks)
	$walkCfg = $Cfg.walkTarget
	$walkTx = [double]$walkCfg.x
	$walkTy = [double]$walkCfg.y
	$walkTz = [double]$walkCfg.z
	$walkTpCommand = 'tp ' + ([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $walkTx)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $walkTy)) + ' ' + `
		([string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0:0.0}', $walkTz))
	$walkTpSent = Send-S22Teleport 's22-tp-walk-start' $walkTpCommand
	$walkStart = Wait-S22Position $portA 'walk-start' $walkTx $walkTy $walkTz $timeout $pollMs $script:s22Samples
	Add-Check $Result 'S22 teleport to the walk start on the pad acknowledged' `
		($walkTpSent -and $walkStart.positionReached -and $walkStart.loadedChunks -gt 0) `
		("sent={0}; target=({1:0.00},{2:0.00},{3:0.00}); observed=({4:0.00},{5:0.00},{6:0.00}); loadedChunks={7}" -f `
			$walkTpSent, $walkTx, $walkTy, $walkTz, $walkStart.pos.x, $walkStart.pos.y, $walkStart.pos.z, $walkStart.loadedChunks)
	# Then exercise the real client input path for 6.5 seconds.
	$null = Invoke-TestCmd $portA (New-KeyCmd 's22-walk-down' 'up' 'down')
	Start-Sleep -Milliseconds 6500
	$walkEnd = Get-S22Observe $portA 's22-walk-end'
	$null = Invoke-TestCmd $portA (New-KeyCmd 's22-walk-release' 'up' 'up')
	$dx = [double]$walkEnd.pos.x - [double]$walkStart.pos.x
	$dz = [double]$walkEnd.pos.z - [double]$walkStart.pos.z
	$walkDistance = [Math]::Sqrt(($dx * $dx) + ($dz * $dz))
	$walkObs = $walkEnd
	Add-Check $Result 'S22 walk 20-30 blocks after teleport advances client position' `
		($walkDistance -ge 20.0 -and $walkDistance -le 30.0 -and $walkObs.loadedChunks -gt 0) `
		("distance={0:0.00} blocks; before=({1:0.00},{2:0.00},{3:0.00}) after=({4:0.00},{5:0.00},{6:0.00}) loadedChunks={7}" -f `
			$walkDistance, $walkStart.pos.x, $walkStart.pos.y, $walkStart.pos.z, $walkEnd.pos.x, $walkEnd.pos.y, $walkEnd.pos.z, $walkObs.loadedChunks)
	$script:s22ServerMarks.Add([PSCustomObject]@{ command = 'walk 20-30 blocks after teleport'; at = (Get-Date).ToString('o'); phase = 'walk-after-teleport'; distance = $walkDistance }) | Out-Null
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's22-disconnect-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's22-disconnect-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	$aRows = @(Read-TraceMatches $aTrace.FullName @('minecraft:player_position','minecraft:set_chunk_cache_center','minecraft:forget_level_chunk','minecraft:chunk_batch_start','minecraft:level_chunk_with_light','minecraft:chunk_batch_finished','minecraft:chunk_batch_received','minecraft:chat_command','minecraft:chat_command_signed','minecraft:move_player_pos','minecraft:move_player_pos_rot','minecraft:accept_teleportation'))
	$bRows = @(Read-TraceMatches $bTrace.FullName @('minecraft:set_chunk_cache_center','minecraft:forget_level_chunk','minecraft:chunk_batch_start','minecraft:level_chunk_with_light','minecraft:chunk_batch_finished'))
	$script:s22Samples | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $RunDir 's22-client-chunks.json') -Encoding utf8
	$script:s22ServerMarks | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $RunDir 's22-server-commands.json') -Encoding utf8
	if ($isVanilla) { Invoke-VanillaConsole 'say S22_REPORT complete' | Out-Null }
	$script:s7Facts.Add(("S22 target={0} traces A={1} B={2} serverDiagnostic={3}" -f $Target, $aTrace.Name, $bTrace.Name, $script:s22DiagnosticTrace)) | Out-Null
	foreach ($label in @('minecraft:player_position','minecraft:set_chunk_cache_center','minecraft:forget_level_chunk','minecraft:chunk_batch_start','minecraft:level_chunk_with_light','minecraft:chunk_batch_finished')) {
		$countA = @($aRows | Where-Object { $_.name -eq $label -and $_.dir -eq 'clientbound' }).Count
		$countB = @($bRows | Where-Object { $_.name -eq $label -and $_.dir -eq 'clientbound' }).Count
		$script:s7Facts.Add(("S22 packets {0}: A={1} B={2}" -f $label, $countA, $countB)) | Out-Null
	}
	$tpRows = @($aRows | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:player_position' })
	$centers = @($aRows | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:set_chunk_cache_center' })
	$forgets = @($aRows | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:forget_level_chunk' })
	Add-Check $Result 'S22 trace has server teleports and cache-center updates' `
		($tpRows.Count -ge 4 -and $centers.Count -ge 2) `
		("player_position={0}; set_center={1}; forget={2}; chunk_packets={3}; serverDiagnostic={4}" -f `
			$tpRows.Count, $centers.Count, $forgets.Count, @($aRows | Where-Object { $_.name -eq 'minecraft:level_chunk_with_light' }).Count, $script:s22DiagnosticTrace)
	$Result | Add-Member -NotePropertyName clientSamples -NotePropertyValue @($script:s22Samples) -Force
	$Result | Add-Member -NotePropertyName serverCommands -NotePropertyValue @($script:s22ServerMarks) -Force
	$Result | Add-Member -NotePropertyName serverDiagnosticTrace -NotePropertyValue $script:s22DiagnosticTrace -Force
}

# --- S5: sneak and sprint flags seen by B (stage 10, encoder B reference) ---
# A holds shift / sprint, then releases. Facts come from the traces: the
# serverbound player_input flags in A's trace vs the clientbound
# set_entity_data rows for A's entity id in B's trace (index, type, value).
# S5 also checks the actual remote-player pose on B via observe.
function Invoke-S7 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB

	foreach ($pose in $Cfg.poses) {
		$watermark = Get-Date
		$existingTraceNames = @(Get-ChildItem $traceDir -Filter 'proxy-conn-*.jsonl' -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
		$joinBAt = $null
		$launchA = Start-Client $nickA $portA $watermark
		if (-not $launchA.uuid) { throw "$($pose.name): could not resolve Alice's offline UUID" }
		$spawnX = [double]$Cfg.safeSpawn.x
		$spawnY = [double]$Cfg.safeSpawn.y
		$spawnZ = [double]$Cfg.safeSpawn.z
		$tpCommand = "tp $nickA $spawnX $spawnY $spawnZ"
		if ($isVanilla) {
			Invoke-VanillaConsole $tpCommand | Out-Null
			$script:s7Facts.Add("$($pose.name): teleport command sent via vanilla stdin: $tpCommand")
		} else {
			$script:s7Facts.Add("$($pose.name): ours target uses configured spawn; no teleport command is available")
		}
		# A fixed delay is not proof of teleport application: keep observing until
		# the client reports the exact destination, then enforce at least 2 s there.
		# If stdin was accepted but the client never moves, retry once over loopback
		# RCON; this stand's stdin command was logged without a matching teleport packet.
		$ready = $null
		$readyError = $null
		$positionError = [double]::PositiveInfinity
		$rconFallbackAt = (Get-Date).AddSeconds(2)
		$rconFallbackUsed = $false
		$tpDeadline = (Get-Date).AddSeconds(15)
		while ((Get-Date) -lt $tpDeadline) {
			$readyResponse = Invoke-TestCmd $portA (New-ObserveCmd ('s7-' + $pose.name + '-safe-spawn'))
			if (-not $readyResponse.ok -or -not $readyResponse.result.inGame) { throw "$($pose.name): Alice observe unavailable after teleport" }
			$ready = $readyResponse.result
			$targetPos = $ready.pos
			$positionError = [Math]::Sqrt([Math]::Pow($targetPos.x - $spawnX, 2) + [Math]::Pow($targetPos.y - $spawnY, 2) + [Math]::Pow($targetPos.z - $spawnZ, 2))
			if ($positionError -le 0.1) { break }
			$readyError = "client has not reached target; pos=($($targetPos.x),$($targetPos.y),$($targetPos.z)) error=$positionError"
			if (-not $isVanilla) { break }
			if (-not $rconFallbackUsed -and (Get-Date) -ge $rconFallbackAt) {
				$rconResult = Invoke-StandRcon $tpCommand
				$rconFallbackUsed = $true
				$script:s7Facts.Add("$($pose.name): stdin did not move Alice; loopback RCON fallback sent '$tpCommand'; response='$rconResult'")
			}
			Start-Sleep -Milliseconds 250
		}
		$atTarget = $ready -and $positionError -le 0.1
		if ($atTarget) {
			Start-Sleep -Seconds 2
			$readyResponse = Invoke-TestCmd $portA (New-ObserveCmd ('s7-' + $pose.name + '-safe-spawn-confirm'))
			if (-not $readyResponse.ok -or -not $readyResponse.result.inGame) { throw "$($pose.name): Alice observe unavailable after teleport wait" }
			$ready = $readyResponse.result
			$targetPos = $ready.pos
			$positionError = [Math]::Sqrt([Math]::Pow($targetPos.x - $spawnX, 2) + [Math]::Pow($targetPos.y - $spawnY, 2) + [Math]::Pow($targetPos.z - $spawnZ, 2))
			$atTarget = $positionError -le 0.1
			if (-not $atTarget) { $readyError = "client left target during 2 s wait; pos=($($targetPos.x),$($targetPos.y),$($targetPos.z)) error=$positionError" }
		} elseif (-not $isVanilla) {
			$atTarget = $true
			$readyError = "using actual server spawn pos=($($ready.pos.x),$($ready.pos.y),$($ready.pos.z)); distance from vanilla safeSpawn=$positionError"
		}
		if (-not $atTarget) {
			$script:s7Facts.Add("$($pose.name): teleport fact: stdin command='$tpCommand'; client did not confirm target and 2 s stable wait; $readyError")
			Add-Check $Result ("$($pose.name): teleport target confirmed by Alice") $false $readyError
			Add-Check $Result ("$($pose.name): held-input and observer phases skipped") $false 'teleport was not confirmed; no inputs were sent and B was not launched'
			Stop-ClientByName $nickA
			Start-Sleep -Seconds 2
			continue
		}
		$feetSafe = $ready.feetBlock.air -or $ready.feetBlock.collisionShapeEmpty
		$headSafe = $ready.headBlock.air -or $ready.headBlock.collisionShapeEmpty
		$supportSafe = $ready.supportBlock.collisionShapeFullBlock
		$grounded = ($ready.onGround -eq $true) -and $supportSafe -and $feetSafe -and $headSafe
		$spawnFact = "stdin command='$tpCommand'; observe pos=($($targetPos.x),$($targetPos.y),$($targetPos.z)) onGround=$($ready.onGround); feet=$($ready.feetBlock.id) head=$($ready.headBlock.id) support=$($ready.supportBlock.id); safe=$grounded"
		if ($ready.horizontalCollision) { $script:s7Facts.Add("$($pose.name): post-tp horizontalCollision=true before input") }
		$script:s7Facts.Add("$($pose.name): teleport fact: $spawnFact; waited at least 2 s after client position confirmation")
		Add-Check $Result ("$($pose.name): Alice reached safe spawn and is on ground") $grounded $spawnFact
		if (-not $grounded) {
			$script:s7Facts.Add("$($pose.name): skipped held input and B join because the runtime spawn check failed")
			Add-Check $Result ("$($pose.name): held-input and observer phases skipped") $false 'unsafe spawn; no inputs were sent and B was not launched'
			Stop-ClientByName $nickA
			Start-Sleep -Seconds 2
			continue
		}

		$null = Invoke-TestCmd $portA (New-KeyCmd ('s7-' + $pose.name + '-on') $pose.key 'down')
		if ($pose.alsoKey) {
			$null = Invoke-TestCmd $portA (New-KeyCmd ('s7-' + $pose.name + '-also-on') $pose.alsoKey 'down')
		}
		Start-Sleep -Milliseconds ([int]$pose.holdMs)
		$heldResponse = Invoke-TestCmd $portA (New-ObserveCmd ('s7-' + $pose.name + '-held'))
		if (-not $heldResponse.ok -or -not $heldResponse.result.inGame) { throw "$($pose.name): held-state observe unavailable" }
		$held = $heldResponse.result
		$heldInput = if ($pose.key -eq 'shift') { $held.keyShiftDown } else { $held.keySprintDown -and $held.keyUpDown -and $held.sprinting }
		$notBlocked = if ($pose.key -eq 'sprint') { -not $held.horizontalCollision } else { $true }
		Add-Check $Result ("$($pose.name): held keys confirmed before B entry") ($heldInput -and $notBlocked) `
			("shift={0} up={1} sprintKey={2} sprinting={3} horizontalCollision={4}" -f $held.keyShiftDown, $held.keyUpDown, $held.keySprintDown, $held.sprinting, $held.horizontalCollision)
		if (-not ($heldInput -and $notBlocked)) {
			$script:s7Facts.Add("$($pose.name): skipped B join because held input or clear sprint path was not confirmed")
			Add-Check $Result ("$($pose.name): observer phase skipped") $false 'held-state runtime check failed; B was not launched'
			Stop-ClientByName $nickA
			Start-Sleep -Seconds 2
			continue
		}

		$joinBAt = Get-Date
		$null = Start-Client $nickB $portB $joinBAt
		# Restrict B facts to its post-login play stream; earlier config packets are irrelevant.
		$expectedPose = if ($pose.key -eq 'shift') { 'CROUCHING' } else { 'STANDING' }
		$expectedCrouching = ($pose.key -eq 'shift')
		$poseObservation = Invoke-RemotePoseObservation $portB $nickA $expectedPose $expectedCrouching
		$script:s7Facts.Add("$($pose.name): B client observe: $($poseObservation.fact)")
		Add-Check $Result ("$($pose.name): B client observes expected pose") $poseObservation.pass $poseObservation.fact
		Start-Sleep -Milliseconds 500
		$null = Invoke-TestCmd $portA (New-SessionCmd ('s7-' + $pose.name + '-off') 'disconnect')
		$null = Invoke-TestCmd $portB (New-SessionCmd ('s7-' + $pose.name + '-offb') 'disconnect')
		Start-Sleep -Seconds 3

		$traces = @(Get-ChildItem $traceDir -Filter 'proxy-conn-*.jsonl' -ErrorAction SilentlyContinue |
			Where-Object { $existingTraceNames -notcontains $_.Name } | Sort-Object CreationTime)
		$aTrace = $null
		$bTrace = $null
		if ($traces.Count -ge 1) { $aTrace = $traces[0] }
		if ($traces.Count -ge 2) { $bTrace = $traces[1] }
		if (-not $aTrace -or -not $bTrace) {
			Add-Check $Result ("$($pose.name): A/B traces captured") $false ("A={0}; B={1}; B watermark={2:o}" -f $aTrace, $bTrace, $joinBAt)
			continue
		}
		$aRows = Read-Trace $aTrace.FullName
		$bAllRows = Read-Trace $bTrace.FullName
		$bLogin = $bAllRows | Where-Object { $_.state -eq 'play' -and $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:login' } | Select-Object -First 1
		if (-not $bLogin) {
			Add-Check $Result ("$($pose.name): B login/play boundary found") $false 'minecraft:login not found in B trace'
			continue
		}
		$bRows = @($bAllRows | Where-Object { $_.seq -gt $bLogin.seq -and $_.state -eq 'play' -and $_.dir -eq 'clientbound' })
		$inputRows = @($aRows | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:player_input' } |
			ForEach-Object { $payload = ConvertFrom-TraceB64 $_.b64; if ($payload.Length) { '{0:x2}' -f $payload[0] } })
		$inputSeen = if ($pose.key -eq 'shift') { $inputRows -contains '20' } else { $inputRows -contains '41' }
		Add-Check $Result ("$($pose.name): A trace contains held player_input flag") $inputSeen `
			("player_input flags: {0}" -f ($inputRows -join ' '))

		$uuidBytes = ConvertTo-NetworkUuidBytes ([guid]::Parse($launchA.uuid))
		$spawnMatch = Find-EntitySpawn $bRows $uuidBytes
		if (-not $spawnMatch) {
			Add-Check $Result ("$($pose.name): B add_entity for A captured") $false 'spawn UUID not found in B post-login play trace'
			continue
		}
		$spawn = $spawnMatch.row
		$entityId = [int]$spawnMatch.entityId

		$stateRows = @($bRows | Where-Object {
			if ($_.dir -ne 'clientbound' -or $_.state -ne 'play' -or $_.seq -le $bLogin.seq -or $_.name -ne 'minecraft:set_entity_data') { return $false }
			$p = ConvertFrom-TraceB64 $_.b64
			if ($p.Length -lt 2) { return $false }
			(ConvertFrom-TraceVarInt $p 0).value -eq $entityId
		} | ForEach-Object { $p = ConvertFrom-TraceB64 $_.b64; '{0}:{1}' -f $_.seq, ([BitConverter]::ToString($p).Replace('-', ' ').ToLowerInvariant()) })
		$attributeRows = @($bRows | Where-Object {
			if ($_.dir -ne 'clientbound' -or $_.state -ne 'play' -or $_.seq -le $bLogin.seq -or $_.name -ne 'minecraft:update_attributes') { return $false }
			$p = ConvertFrom-TraceB64 $_.b64
			if ($p.Length -lt 2) { return $false }
			$entity = ConvertFrom-TraceVarInt $p 0
			$count = ConvertFrom-TraceVarInt $p $entity.next
			$entity.value -eq $entityId -and $count.value -gt 0 -and [Text.Encoding]::ASCII.GetString($p).Contains('minecraft:sprinting')
		} | ForEach-Object { $p = ConvertFrom-TraceB64 $_.b64; '{0}:{1}' -f $_.seq, ([BitConverter]::ToString($p).Replace('-', ' ').ToLowerInvariant()) })
		$spawnBytes = [BitConverter]::ToString((ConvertFrom-TraceB64 $spawn.b64)).Replace('-', ' ').ToLowerInvariant()
		Add-Info $Result ("$($pose.name): B add_entity spawn payload recorded") "entity=$entityId seq=$($spawn.seq) $spawnBytes"
		$fact = "B connection=$($bTrace.Name), login play records=$($bRows.Count), A spawn seq=$($spawn.seq) bytes=$spawnBytes; metadata seq/hex=[$($stateRows -join '; ')]; attribute seq/hex=[$($attributeRows -join '; ')]"
		$script:s7Facts.Add("$($pose.name): $fact")
		Add-Info $Result ("$($pose.name): B state packets recorded without inference") $fact
		Stop-ClientByName $nickA
		Stop-ClientByName $nickB
		Start-Sleep -Seconds 2
	}
}

function Invoke-S5 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB

	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark
	$script:s5ObservationIndex = 0
	$script:s5PoseChecks = [System.Collections.ArrayList]::new()
	$script:s5ReleaseObservations = [System.Collections.ArrayList]::new()
	# Stage 11: B keeps receiving the join chunk batch for several seconds after
	# it reports inGame, and the server's entity stream to B competes with that
	# drain (run 2026-11-15_1908: 473 chunks still in flight when the scenario
	# disconnected). Pose facts sampled during the drain describe the drain, not
	# the transition. Wait until B's loaded-chunk count stops moving.
	$script:s5ObserverReadiness = Wait-ObserverChunksStable $portB 30
	foreach ($pose in $Cfg.poses) {
		if ($pose.alsoKey) {
			$null = Invoke-TestCmd $portA (New-KeyCmd ('s5-' + $pose.name + '-also-on') $pose.alsoKey 'down')
		}
		$null = Invoke-TestCmd $portA (New-KeyCmd ('s5-' + $pose.name + '-on') $pose.key 'down')
		Start-Sleep -Milliseconds ([int]$pose.holdMs)
		$expectedPose = if ($pose.key -eq 'shift') { 'CROUCHING' } else { 'STANDING' }
		$expectedCrouching = ($pose.key -eq 'shift')
		# Stage 11: the observer's sprint bit is asserted as well - the
		# sprint pose must report isSprinting=true, the sneak one false.
		$expectedSprinting = if ($pose.key -eq 'shift') { $false } else { $true }
		$poseObservation = Invoke-RemotePoseObservation $portB $nickA $expectedPose $expectedCrouching $expectedSprinting
		$script:s5PoseChecks.Add([PSCustomObject]@{ name=$pose.name; pass=$poseObservation.pass; fact=$poseObservation.fact }) | Out-Null
		$null = Invoke-TestCmd $portA (New-KeyCmd ('s5-' + $pose.name + '-off') $pose.key 'up')
		if ($pose.alsoKey) {
			$null = Invoke-TestCmd $portA (New-KeyCmd ('s5-' + $pose.name + '-also-off') $pose.alsoKey 'up')
		}
		if ($pose.key -eq 'sprint') {
			$releaseAt = Get-Date
			$previousSampleMs = 0
			# Stage 11: the sprint-off transition needs the server tick plus the
			# delivery slot, and run 2026-11-15_1908 showed ~0.5 s of tick
			# lateness on top of that. Sampling stops as soon as the observer
			# reports sprinting=false, so a healthy run still ends within ~0 ms;
			# the later samples only bound a slow one.
			foreach ($sampleAfterReleaseMs in @(0, 100, 300, 700, 1500, 3000, 5000)) {
				$waitMs = $sampleAfterReleaseMs - $previousSampleMs
				if ($waitMs -gt 0) { Start-Sleep -Milliseconds $waitMs }
				$releaseResponse = Invoke-TestCmd $portB (New-ObserveCmd "s5-sprint-release-$sampleAfterReleaseMs" $nickA)
				$releaseObservation = if ($releaseResponse.ok) { $releaseResponse.result } else { $null }
				$observedAt = Get-Date
				$foundRelease = [bool]($releaseObservation -and $releaseObservation.found)
				$sprintingAfterRelease = if ($releaseObservation -and $releaseObservation.PSObject.Properties['isSprinting']) { $releaseObservation.isSprinting } else { $null }
				$script:s5ReleaseObservations.Add([PSCustomObject]@{
					targetAfterReleaseMs = $sampleAfterReleaseMs
					actualAfterReleaseMs = [Math]::Round(($observedAt - $releaseAt).TotalMilliseconds, 1)
					observedAt = $observedAt.ToString('o')
					found = $foundRelease
					isSprinting = $sprintingAfterRelease
					pose = if ($releaseObservation) { $releaseObservation.pose } else { $null }
					isCrouching = if ($releaseObservation) { $releaseObservation.isCrouching } else { $null }
				}) | Out-Null
				$previousSampleMs = $sampleAfterReleaseMs
				if ($foundRelease -and $sprintingAfterRelease -eq $false) { break }
			}
		}
		Start-Sleep -Milliseconds 800
	}
	$null = Invoke-TestCmd $portA (New-SessionCmd 's5-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's5-offb' 'disconnect')
	Start-Sleep -Seconds 3

	$traces = Get-NewTraceFiles $traceDir $watermark
	$aTrace = $traces | Select-Object -First 1
	$bTrace = $traces | Select-Object -Skip 1 | Select-Object -First 1
	if (-not $aTrace -or -not $bTrace) {
		Add-Check $Result 'S5 has A and B traces' $false ("A={0}; B={1}" -f $aTrace, $bTrace)
		foreach ($poseCheck in $script:s5PoseChecks) {
			Add-Check $Result ("S5 $($poseCheck.name): B observe reports expected pose") $poseCheck.pass $poseCheck.fact
		}
		Add-Check $Result 'S5 observer chunk drain settled before pose sampling' $script:s5ObserverReadiness.settled `
			("loadedChunks={0}; reads={1}; settled={2}" -f $script:s5ObserverReadiness.loadedChunks, $script:s5ObserverReadiness.reads, $script:s5ObserverReadiness.settled)
		return
	}
	$aRows = Read-Trace $aTrace.FullName
	$bRows = Read-Trace $bTrace.FullName
	$inputFlags = @($aRows | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:player_input' } |
		ForEach-Object { $payload = ConvertFrom-TraceB64 $_.b64; if ($payload.Length) { [int]$payload[0] } })
	$expectedInputs = @(0x20, 0x00, 0x01, 0x41, 0x01, 0x00)
	$inputMatch = $inputFlags.Count -ge $expectedInputs.Count
	if ($inputMatch) {
		for ($i = 0; $i -lt $expectedInputs.Count; $i++) {
			if ($inputFlags[$i] -ne $expectedInputs[$i]) { $inputMatch = $false; break }
		}
	}
	Add-Check $Result 'A sends trace-confirmed player_input flags 20 00 01 41 01 00' $inputMatch `
		("player_input flags: {0}" -f (($inputFlags | ForEach-Object { '{0:x2}' -f $_ }) -join ' '))

	# Resolve A's entity id from the AddEntity UUID in B's own trace so the
	# scenario also works against our server, whose runtime ids differ.
	$uuidBytes = ConvertTo-NetworkUuidBytes ([guid]::Parse($launchA.uuid))
	$spawnMatch = Find-EntitySpawn $bRows $uuidBytes
	if (-not $spawnMatch) {
		Add-Check $Result 'S5 resolves A entity id from B add_entity' $false 'spawn UUID not found in B trace'
		return
	}
	$spawn = $spawnMatch.row
	$entityId = [int]$spawnMatch.entityId

	$metadata = @($bRows | Where-Object {
		if ($_.dir -ne 'clientbound' -or $_.name -ne 'minecraft:set_entity_data') { return $false }
		$p = ConvertFrom-TraceB64 $_.b64
		$p.Length -eq 5 -and $p[0] -eq $entityId -and $p[1] -eq 0 -and $p[2] -eq 0 -and $p[4] -eq 0xff
	} | ForEach-Object { $p = ConvertFrom-TraceB64 $_.b64; [PSCustomObject]@{ seq=[int]$_.seq; flags=[int]$p[3]; hex=[BitConverter]::ToString($p).Replace('-', ' ').ToLowerInvariant() } })
	$expectedFlags = @(0x02, 0x00, 0x08, 0x00)
	$found = @()
	$cursor = 0
	foreach ($expected in $expectedFlags) {
		$match = $null
		for ($i = $cursor; $i -lt $metadata.Count; $i++) {
			if ($metadata[$i].flags -eq $expected) { $match = $metadata[$i]; $cursor = $i + 1; break }
		}
		$found += ,$match
	}
	$stateMatch = $found.Count -eq 4 -and @($found | Where-Object { $null -eq $_ }).Count -eq 0
	Add-Check $Result 'B receives exact metadata flags 02 00 08 00 in order' $stateMatch `
		("entity={0}; seq/hex: {1}" -f $entityId, (($found | ForEach-Object { if ($_){ "$($_.seq)/$($_.hex)" } }) -join ', '))
	$releaseRow = if ($found.Count -ge 4) { $found[3] } else { $null }
	if ($null -ne $releaseRow) {
		$windowStart = [Math]::Max(0, $releaseRow.seq - 30)
		$windowEnd = [Math]::Min($bRows.Count - 1, $releaseRow.seq + 30)
		$releaseWindow = @($bRows | Where-Object { [int]$_.seq -ge $windowStart -and [int]$_.seq -le $windowEnd })
		$entityWindowRows = @($releaseWindow | Where-Object {
			if ($_.dir -ne 'clientbound' -or $_.name -notin @('minecraft:set_entity_data', 'minecraft:update_attributes')) { return $false }
			$p = ConvertFrom-TraceB64 $_.b64
			$p.Length -gt 0 -and [int]$p[0] -eq $entityId
		}) | ForEach-Object {
			$payload = ConvertFrom-TraceB64 $_.b64
			[PSCustomObject]@{ seq=[int]$_.seq; read_ms=$_.read_ms; name=$_.name; hex=[BitConverter]::ToString($payload).Replace('-', ' ').ToLowerInvariant() }
		}
		$windowFact = ($entityWindowRows | ForEach-Object { "{0}@{1} {2} {3}" -f $_.seq, $_.read_ms, $_.name, $_.hex }) -join '; '
		$Result | Add-Member -NotePropertyName sprintOffTrace -NotePropertyValue ([PSCustomObject]@{
			entityId = $entityId; releaseSeq = $releaseRow.seq; windowStart = $windowStart; windowEnd = $windowEnd; packets = $entityWindowRows
		}) -Force
		Add-Check $Result 'S5 sprint-off B trace window (+/-30 packets around release)' ($entityWindowRows.Count -gt 0) `
			("entity={0}; window={1}..{2}; {3}" -f $entityId, $windowStart, $windowEnd, $windowFact)
	} else {
		Add-Check $Result 'S5 sprint-off B trace window (+/-30 packets around release)' $false 'sprint-off metadata was absent; no release anchor to center the requested trace window'
	}

	$poseRows = @($bRows | Where-Object {
		if ($_.dir -ne 'clientbound' -or $_.name -ne 'minecraft:set_entity_data') { return $false }
		$p = ConvertFrom-TraceB64 $_.b64
		$p.Length -eq 5 -and $p[0] -eq $entityId -and $p[1] -eq 0x06 -and $p[2] -eq 0x14 -and $p[4] -eq 0xff
	} | ForEach-Object { $p = ConvertFrom-TraceB64 $_.b64; [PSCustomObject]@{seq=[int]$_.seq; pose=[int]$p[3]; hex=[BitConverter]::ToString($p).Replace('-', ' ').ToLowerInvariant()} })
	$expectedPoses = @(0x05, 0x00)
	$poseFound = @()
	$poseCursor = 0
	foreach ($expected in $expectedPoses) {
		$match = $null
		for ($i = $poseCursor; $i -lt $poseRows.Count; $i++) {
			if ($poseRows[$i].pose -eq $expected) { $match = $poseRows[$i]; $poseCursor = $i + 1; break }
		}
		$poseFound += ,$match
	}
	$poseMatch = $poseFound.Count -eq 2 -and @($poseFound | Where-Object { $null -eq $_ }).Count -eq 0
	Add-Check $Result 'B receives separate sneak poses 05 then 00' $poseMatch `
		("entity={0}; seq/hex: {1}" -f $entityId, (($poseFound | ForEach-Object { if ($_){ "$($_.seq)/$($_.hex)" } }) -join ', '))

	foreach ($poseCheck in $script:s5PoseChecks) {
		Add-Check $Result ("S5 $($poseCheck.name): B observe reports expected pose") $poseCheck.pass $poseCheck.fact
	}
	Add-Check $Result 'S5 observer chunk drain settled before pose sampling' $script:s5ObserverReadiness.settled `
		("loadedChunks={0}; reads={1}; settled={2}" -f $script:s5ObserverReadiness.loadedChunks, $script:s5ObserverReadiness.reads, $script:s5ObserverReadiness.settled)
	$sprintOffObservation = Get-SprintOffObservation $script:s5ReleaseObservations
	$Result | Add-Member -NotePropertyName sprintOffObservations -NotePropertyValue $script:s5ReleaseObservations -Force
	Add-Check $Result 'S5 B observe sees sprint-off after release (the +0 ms sample is a timeline fact, not a deadline)' `
		$sprintOffObservation.observed ("timeline: {0}" -f $sprintOffObservation.timeline)

	$attributes = @($bRows | Where-Object {
		if ($_.dir -ne 'clientbound' -or $_.name -ne 'minecraft:update_attributes') { return $false }
		$p = ConvertFrom-TraceB64 $_.b64
		$p.Length -ge 3 -and $p[0] -eq $entityId -and $p[1] -eq 1 -and $p[2] -eq 0x1a
	} | ForEach-Object { $p = ConvertFrom-TraceB64 $_.b64; [PSCustomObject]@{seq=[int]$_.seq; hex=[BitConverter]::ToString($p).Replace('-', ' ').ToLowerInvariant(); sprint=([Text.Encoding]::ASCII.GetString($p).Contains('minecraft:sprinting'))} })
	$onSelection = Select-SprintAttribute $attributes $(if ($found[2]) { $found[2].seq } else { $null }) $true
	$offSelection = Select-SprintAttribute $attributes $(if ($found[3]) { $found[3].seq } else { $null }) $false
	$attributeSuffix = if ($entityId -lt 0x80) { '{0:x2}' -f $entityId } else { $null }
	$onHex = $attributeSuffix + ' 01 1a 3f b9 99 99 a0 00 00 00 01 13 6d 69 6e 65 63 72 61 66 74 3a 73 70 72 69 6e 74 69 6e 67 3f d3 33 33 40 00 00 00 02'
	$offHex = $attributeSuffix + ' 01 1a 3f b9 99 99 a0 00 00 00 00'
	$onPass = $onSelection.found -and $onSelection.hex -eq $onHex
	$offPass = $offSelection.found -and $offSelection.hex -eq $offHex
	$onDetail = if ($onSelection.found) { "seq=$($onSelection.seq) hex=$($onSelection.hex)" } else { "missing: $($onSelection.reason)" }
	$offDetail = if ($offSelection.found) { "seq=$($offSelection.seq) hex=$($offSelection.hex)" } else { "missing: $($offSelection.reason)" }
	Add-Check $Result 'Sprint-on attribute payload follows flags 08' $onPass $onDetail
	Add-Check $Result 'Sprint-off attribute payload follows flags 00' $offPass $offDetail
}

# --- S6: dig probe (stage 10, subtask 0d, facts only) ----------------------
# A looks down, snapshots observe (hitType, gameMode, block under crosshair),
# holds attack, snapshots again. The facts explain why no player_action (41)
# is sent on our server: crosshair miss, wrong game mode or cooldown. No check
# asserts a dig outcome.
function Invoke-S6 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Invoke-TestCmd $portA (New-LookCmd 's6-look' $Cfg.lookDown.dx $Cfg.lookDown.dy)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's6-tap' 'up' 'tap')
	Start-Sleep -Milliseconds 500
	$before = (Invoke-TestCmd $portA (New-ObserveCmd 's6-before')).result
	$null = Invoke-TestCmd $portA (New-KeyCmd 's6-attack-on' 'attack' 'down')
	Start-Sleep -Milliseconds ([int]$Cfg.attackHoldMs)
	$during = (Invoke-TestCmd $portA (New-ObserveCmd 's6-during')).result
	$null = Invoke-TestCmd $portA (New-KeyCmd 's6-attack-off' 'attack' 'up')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's6-off' 'disconnect')
	Start-Sleep -Seconds 3

	$fmt = {
		param($o)
		'hitType={0} gameMode={1} block=({2},{3},{4}) crosshairEntity={5}' -f `
			$o.hitType, $o.gameMode, $o.block.x, $o.block.y, $o.block.z, $o.crosshairEntity
	}
	Add-Check $Result 'dig probe facts captured (before attack)' ($null -ne $before) (& $fmt $before)
	Add-Check $Result 'dig probe facts captured (during attack)' ($null -ne $during) (& $fmt $during)
}

# --- S4: game mode changes are visible to the other client -----------------
function Invoke-S4 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark

	$initial = (Invoke-TestCmd $portB (New-ObserveCmd 's4-pre' $nickA)).result
	Add-Check $Result 'B sees A in survival before changes' ($initial.gameMode -eq 'survival') `
		("gameMode seen by B: {0}" -f $initial.gameMode)
	foreach ($mode in $Cfg.modes) {
		# Game mode changes reach A through the console command; our server
		# has no RCON (stage G), so the change is skipped there and the
		# check records "no RCON" as the fact instead of a fake pass.
		if ($isVanilla) {
			Invoke-StandRcon ("gamemode {0} {1}" -f $mode, $nickA)
			Start-Sleep -Milliseconds $settle
			$seen = (Invoke-TestCmd $portB (New-ObserveCmd 's4-obs' $nickA)).result
			Add-Check $Result ("B sees A in {0} after RCON gamemode" -f $mode) ($seen.gameMode -eq $mode) `
				("gameMode seen by B: {0} (expected {1})" -f $seen.gameMode, $mode)
		} else {
			Add-Check $Result ("B sees A in {0} after gamemode change" -f $mode) $false `
				'no RCON on our server - the gamemode change path is not wired (owner: S4 vs ours is a recorded gap)'
		}
	}
	$null = Invoke-TestCmd $portA (New-SessionCmd 's4-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's4-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S8: water (runbook: water y 37..41 at x 105..107, z -32..-28) ----------
# A sprints on land, is teleported by RCON into the water column, swims,
# releases and is teleported back to the start. B is the observer; its
# clientbound trace is the data for docs/SWIMMING.md: flags/pose metadata for
# A, update_attributes (water_movement_efficiency?), level_event/sound around
# the entry. Vanilla only (the teleport is an RCON command).
function Invoke-S8 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [System.Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark
	# Stage 11: B keeps draining the join chunk batch for seconds; pose facts
	# sampled during the drain describe the drain, not the player (S5 note).
	$observer = Wait-ObserverChunksStable $portB 30
	Write-Host ("  [info] B chunk drain settled={0} loadedChunks={1} reads={2}" -f `
			$observer.settled, $observer.loadedChunks, $observer.reads)
	$script:s7Facts.Add(("S8 B chunk drain: settled={0} loadedChunks={1}" -f `
			$observer.settled, $observer.loadedChunks))

	if (-not $isVanilla) {
		# Ours (Шаг 14d): no RCON, so the water run uses the dev-only spawn
		# override. -OursSpawnOverride puts the joining player above open water
		# (config only, the save and the template stay untouched); A falls in
		# and B observes the swimming metadata our server computes from the
		# shared ChunkStore.
		if (-not $OursSpawnOverride) {
			Add-Check $Result 'water entry needs -OursSpawnOverride on our server' $false `
				'no RCON on our server and no -OursSpawnOverride was set - the water run is a vanilla-trace fact'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's8-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's8-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		# Let A (and B, both spawned at the override) fall from the air into
		# the water column before sampling.
		Start-Sleep -Milliseconds ([int]$Cfg.fallMs)
		$wet = (Invoke-TestCmd $portA (New-ObserveCmd 's8-wet')).result
		Add-Check $Result 'A is in water after falling from the spawn override' `
			($null -ne $wet -and ($wet.feetBlock.id -eq 'minecraft:water' -or $wet.headBlock.id -eq 'minecraft:water')) `
			("feet={0} head={1} pose={2} onGround={3} y={4}" -f `
				$wet.feetBlock.id, $wet.headBlock.id, $wet.pose, $wet.onGround, $wet.pos.y)

		# At rest in water the Шаг 14e rule says A is NOT swimming: the bit
		# follows `feet_in_water && sprint`, so a still player reports the
		# standing pose with no 0x10 bit. This is the check the old 14d run
		# got wrong (it expected SWIMMING at rest).
		$rest = (Invoke-TestCmd $portB (New-ObserveCmd 's8-rest' $nickA)).result
		Add-Check $Result 'B sees A NOT swimming at rest in water (sprint required)' `
			($null -ne $rest -and $rest.pose -ne 'SWIMMING' -and -not $rest.isSwimming) `
			("pose={0} isSwimming={1} isSprinting={2} pos=({3},{4},{5})" -f `
				$rest.pose, $rest.isSwimming, $rest.isSprinting, $rest.pos.x, $rest.pos.y, $rest.pos.z)

		# Now A holds forward + sprint through KeyMapping; B must see A swimming.
		$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-forward' 'up' 'down')
		$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-sprint' 'sprint' 'down')
		Start-Sleep -Milliseconds ([int]$Cfg.swimMs)
		$swim = (Invoke-TestCmd $portB (New-ObserveCmd 's8-swim' $nickA)).result
		Add-Check $Result 'B sees A swimming (pose SWIMMING) when sprinting in water' `
			($swim.pose -eq 'SWIMMING' -and $swim.isSwimming) `
			("pose={0} isSwimming={1} isSprinting={2} pos=({3},{4},{5})" -f `
				$swim.pose, $swim.isSwimming, $swim.isSprinting, $swim.pos.x, $swim.pos.y, $swim.pos.z)
		$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-forward-off' 'up' 'up')
		$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-sprint-off' 'sprint' 'up')

		$script:s7Facts.Add(("S8 ours in water: feet={0} head={1} pose={2} y={3}" -f `
				$wet.feetBlock.id, $wet.headBlock.id, $wet.pose, $wet.pos.y))
		$script:s7Facts.Add(("S8 ours observed by B at rest: pose={0} isSwimming={1}" -f $rest.pose, $rest.isSwimming))
		$script:s7Facts.Add(("S8 ours observed by B sprinting: pose={0} isSwimming={1}" -f $swim.pose, $swim.isSwimming))

		$null = Invoke-TestCmd $portA (New-SessionCmd 's8-off' 'disconnect')
		$null = Invoke-TestCmd $portB (New-SessionCmd 's8-offb' 'disconnect')
		Start-Sleep -Seconds 3
		return
	}

	$start = (Invoke-TestCmd $portA (New-ObserveCmd 's8-start')).result
	Add-Check $Result 'A is on dry land before the water run' `
		($null -ne $start -and $start.inGame -and $start.onGround) `
		("pos=({0},{1},{2}) feet={3}" -f $start.pos.x, $start.pos.y, $start.pos.z, $start.feetBlock.id)

	# 1) Sprint on land: the known S5 baseline, kept in the same trace so the
	# water packets can be read against it.
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-forward-on' 'up' 'down')
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-sprint-on' 'sprint' 'down')
	Start-Sleep -Milliseconds ([int]$Cfg.sprintMs)
	$land = (Invoke-TestCmd $portB (New-ObserveCmd 's8-land' $nickA)).result
	Add-Check $Result 'B sees A sprinting on land' ($land.isSprinting -eq $true) `
		("pose={0} isSprinting={1} pos=({2},{3},{4})" -f `
			$land.pose, $land.isSprinting, $land.pos.x, $land.pos.y, $land.pos.z)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-forward-off' 'up' 'up')
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-sprint-off' 'sprint' 'up')

	# 2) Into the water column, at rest first (the entry observation).
	$wx = ([double]$Cfg.water.x).ToString($inv)
	$wy = ([double]$Cfg.water.y).ToString($inv)
	$wz = ([double]$Cfg.water.z).ToString($inv)
	Invoke-StandRcon ("tp {0} {1} {2} {3}" -f $nickA, $wx, $wy, $wz) | Out-Null
	Start-Sleep -Milliseconds $settle
	$wet = (Invoke-TestCmd $portA (New-ObserveCmd 's8-wet')).result
	Add-Check $Result 'A is in water after the teleport' `
		($wet.feetBlock.id -eq 'minecraft:water' -or $wet.headBlock.id -eq 'minecraft:water') `
		("feet={0} head={1} pose={2} onGround={3}" -f `
			$wet.feetBlock.id, $wet.headBlock.id, $wet.pose, $wet.onGround)

	# 3) Swim: forward + sprint held, the pose the swimmer reports.
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-forward' 'up' 'down')
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-sprint' 'sprint' 'down')
	Start-Sleep -Milliseconds ([int]$Cfg.swimMs)
	$swim = (Invoke-TestCmd $portB (New-ObserveCmd 's8-swim' $nickA)).result
	Add-Check $Result 'B sees A swimming (pose SWIMMING)' ($swim.pose -eq 'SWIMMING') `
		("pose={0} isSprinting={1} pos=({2},{3},{4})" -f `
			$swim.pose, $swim.isSprinting, $swim.pos.x, $swim.pos.y, $swim.pos.z)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-forward-off' 'up' 'up')
	$null = Invoke-TestCmd $portA (New-KeyCmd 's8-swim-sprint-off' 'sprint' 'up')
	Start-Sleep -Milliseconds $settle

	# 4) Out of the water: back to the recorded start position.
	$sx = ([double]$start.pos.x).ToString($inv)
	$sy = ([double]$start.pos.y).ToString($inv)
	$sz = ([double]$start.pos.z).ToString($inv)
	Invoke-StandRcon ("tp {0} {1} {2} {3}" -f $nickA, $sx, $sy, $sz) | Out-Null
	Start-Sleep -Milliseconds $settle
	$dry = (Invoke-TestCmd $portB (New-ObserveCmd 's8-dry' $nickA)).result
	Add-Check $Result 'B sees A out of the water after the exit teleport' ($dry.pose -ne 'SWIMMING') `
		("pose={0} pos=({1},{2},{3})" -f $dry.pose, $dry.pos.x, $dry.pos.y, $dry.pos.z)

	$script:s7Facts.Add(("S8 land baseline: pose={0} isSprinting={1}" -f $land.pose, $land.isSprinting))
	$script:s7Facts.Add(("S8 in water (at rest): feet={0} head={1} pose={2}" -f `
			$wet.feetBlock.id, $wet.headBlock.id, $wet.pose))
	$script:s7Facts.Add(("S8 swimming: pose={0} isSprinting={1} pos=({2},{3},{4})" -f `
			$swim.pose, $swim.isSprinting, $swim.pos.x, $swim.pos.y, $swim.pos.z))
	$script:s7Facts.Add(("S8 after exit: pose={0}" -f $dry.pose))

	$null = Invoke-TestCmd $portA (New-SessionCmd 's8-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's8-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S9: creative instant block break (both traces kept) --------------------
# A is put into creative by RCON, looks down so the crosshair sits on a block,
# taps a movement key to flush the angles, then attacks. Vanilla facts from
# the 2026-11-16 runs: a tap (setDown true then false) sends no packets at
# all, a held click sends player_action(start) + punch per targeted block and
# the server answers each with block_update(air) + block_changed_ack - no
# abort/stop action while the hold lasts. At the spawn pad the crosshair
# reaches a dark-oak-leaf dip beside the pad (the ray is not vertical), so A
# does not fall; the check is that the crosshair lost its target, not a y
# drop. The A trace carries the serverbound side, the B trace the observer
# side: level_event(2001) with the destroyed state id, swing_animation, and
# block_update - no block_destruction and no sound in creative.
function Invoke-S9 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB $watermark
	$observer = Wait-ObserverChunksStable $portB 30
	Write-Host ("  [info] B chunk drain settled={0} loadedChunks={1} reads={2}" -f `
			$observer.settled, $observer.loadedChunks, $observer.reads)
	$script:s7Facts.Add(("S9 B chunk drain: settled={0} loadedChunks={1}" -f `
			$observer.settled, $observer.loadedChunks))

	if (-not $isVanilla) {
		# Ours (Шаг 14c): creative comes from the generated config
		# (-OursGameMode 1 patches game_mode into server-ours.toml); there is
		# no RCON to switch modes in game. Without it the scenario stays the
		# recorded vanilla-trace gap.
		if ($OursGameMode -lt 0) {
			Add-Check $Result 'creative mode is a vanilla RCON command' $false `
				'no RCON on our server and no -OursGameMode was set - the creative break is a vanilla-trace fact'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's9-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's9-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
	} else {
		Invoke-StandRcon ("gamemode creative {0}" -f $nickA) | Out-Null
		Start-Sleep -Milliseconds $settle
	}
	$mode = (Invoke-TestCmd $portB (New-ObserveCmd 's9-mode' $nickA)).result
	Add-Check $Result 'B sees A in creative' ($mode.gameMode -eq 'creative') `
		("gameMode seen by B: {0}" -f $mode.gameMode)

	# A downward look (S6 with 150 deltas was a MISS: ~22 degrees never
	# reaches a block) plus a movement tap to flush the angles.
	$look = $Cfg.lookDown
	$null = Invoke-TestCmd $portA (New-LookCmd 's9-look' $look.dx $look.dy)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's9-flush' 'up' 'tap')
	Start-Sleep -Milliseconds $settle
	$before = (Invoke-TestCmd $portA (New-ObserveCmd 's9-before')).result
	Add-Check $Result 'crosshair is on a block before the click' `
		($before.hitType -eq 'BLOCK' -and $null -ne $before.hitBlock) `
		("hitType={0} block=({1},{2},{3}) face={4}" -f `
			$before.hitType, $before.hitBlock.x, $before.hitBlock.y, $before.hitBlock.z, $before.hitBlock.face)

	# Attempt 1: one click tap. Recorded as a fact only - two vanilla runs
	# (2026-11-16_0918, _0932) show the tap sends nothing (no punch, no
	# player_action), so it cannot be asserted per run.
	$null = Invoke-TestCmd $portA (New-KeyCmd 's9-attack-tap' 'attack' 'tap')
	Start-Sleep -Milliseconds $settle
	$afterTap = (Invoke-TestCmd $portA (New-ObserveCmd 's9-after-tap')).result
	$script:s7Facts.Add(("S9 tap: y {0} -> {1} onGround={2}" -f `
			$before.pos.y, $afterTap.pos.y, $afterTap.onGround))

	# Attempt 2: the held click (the proven B3 path). Vanilla destroys each
	# targeted block instantly; afterwards the crosshair must have lost the
	# block it pointed at (a different target or a miss).
	$null = Invoke-TestCmd $portA (New-KeyCmd 's9-attack-down' 'attack' 'down')
	Start-Sleep -Milliseconds ([int]$Cfg.attackHoldMs)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's9-attack-up' 'attack' 'up')
	Start-Sleep -Milliseconds $settle
	$afterHold = (Invoke-TestCmd $portA (New-ObserveCmd 's9-after-hold')).result
	$targetGone = ($afterHold.hitType -ne $before.hitType) -or `
		($null -ne $afterHold.hitBlock -and $null -ne $before.hitBlock -and `
			([int]$afterHold.hitBlock.x -ne [int]$before.hitBlock.x -or `
				[int]$afterHold.hitBlock.y -ne [int]$before.hitBlock.y -or `
				[int]$afterHold.hitBlock.z -ne [int]$before.hitBlock.z))
	Add-Check $Result 'the held attack destroyed the targeted blocks (crosshair target changed)' $targetGone `
		("hitType {0} -> {1}, y {2} -> {3} onGround={4}" -f `
			$before.hitType, $afterHold.hitType, $before.pos.y, $afterHold.pos.y, $afterHold.onGround)
	$witness = (Invoke-TestCmd $portB (New-ObserveCmd 's9-witness' $nickA)).result
	Add-Check $Result 'B observed A after the break' ($witness.found -eq $true) `
		("pose={0} pos=({1},{2},{3})" -f $witness.pose, $witness.pos.x, $witness.pos.y, $witness.pos.z)

	if (-not $isVanilla) {
		# Ours (Шаг 14c): the wire facts of "B sees the block gone" — the
		# break level_event (event 2001, data = the destroyed state id)
		# reaches B before the air block_update, the S3/S9 observer order.
		$bFiles = Get-NewTraceFiles $traceDir $watermark
		$bTrace = $bFiles | Select-Object -Skip 1 | Select-Object -First 1
		$breakOk = $false
		$breakFacts = 'no B trace'
		if ($bTrace) {
			# The traces are tens of megabytes: prefilter the raw lines with
			# Select-String and parse only the block-break rows (a full
			# Read-Trace of 57 MB takes tens of minutes in PowerShell).
			$bRows = @(Select-String -LiteralPath $bTrace.FullName -Pattern 'minecraft:(level_event|block_update)' |
					ForEach-Object { $_.Line | ConvertFrom-Json } |
					Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' })
			$breakLevels = @($bRows | Where-Object {
					if ($_.name -ne 'minecraft:level_event') { return $false }
					$p = ConvertFrom-TraceB64 $_.b64
					$p.Length -ge 4 -and $p[0] -eq 0x00 -and $p[1] -eq 0x00 -and $p[2] -eq 0x07 -and $p[3] -eq 0xd1
				})
			$airUpdates = @($bRows | Where-Object {
					if ($_.name -ne 'minecraft:block_update') { return $false }
					$p = ConvertFrom-TraceB64 $_.b64
					$p.Length -eq 9 -and $p[8] -eq 0
				})
			$levelSeqs = @($breakLevels | ForEach-Object { [int]$_.seq })
			$airSeqs = @($airUpdates | ForEach-Object { [int]$_.seq })
			# One level_event per broken block, each followed by its air
			# update: check the pairs (max<min fails on an interleaved pair).
			$breakOk = ($levelSeqs.Count -ge 1) -and ($levelSeqs.Count -eq $airSeqs.Count)
			if ($breakOk) {
				for ($i = 0; $i -lt $levelSeqs.Count; $i++) {
					if ($levelSeqs[$i] -ge $airSeqs[$i]) { $breakOk = $false; break }
				}
			}
			$breakFacts = "level_event(2001)={0} block_update(air)={1} ordered={2}" -f `
				$breakLevels.Count, $airUpdates.Count, $breakOk
		}
		Add-Check $Result 'B receives the break level_event 2001 before the air block_update' $breakOk $breakFacts
	}

	$script:s7Facts.Add(("S9 creative crosshair: hitType={0} block=({1},{2},{3})" -f `
			$before.hitType, $before.hitBlock.x, $before.hitBlock.y, $before.hitBlock.z))
	$script:s7Facts.Add(("S9 after the hold: hitType={0} y {1} -> {2}" -f `
			$afterHold.hitType, $before.pos.y, $afterHold.pos.y))

	$null = Invoke-TestCmd $portA (New-SessionCmd 's9-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's9-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S10: swimming/crawling decision data (Шаг 14e) -------------------------
# Builds small geometries in the air above spawn and replays a fixed input
# program in each, sampling A (self labels) and B (remote labels) as reference
# facts. The byte-level truth stays in the mcproxy traces; the samples and the
# exact build commands go to <runDir>\s10-samples.json. This function only
# contributes facts: the decision table is derived from the traces, not here.

# Builds the console commands for one geometry and the A stand point.
function Get-S10Build {
	param($Geo, [int]$BaseY, [int]$X, [int]$Z)
	$cx = $X
	$cz = $Z
	$commands = New-Object System.Collections.Generic.List[string]
	$standX = [double]$cx + 0.5
	$standY = [double]($BaseY + 1)
	$standZ = [double]$cz + 0.5
	$yaw = 0.0
	# The y of the "enter from above" teleport: above the water surface, never
	# inside it (a 4-deep pool otherwise starts the fall already submerged).
	$dropY = $standY
	switch ([string]$Geo.kind) {
		'pool' {
			$d = [int]$Geo.depth
			# 9x9 stone platform, one-block stone walls, 7x7 water interior.
			$commands.Add("fill $($cx - 4) $BaseY $($cz - 4) $($cx + 4) $BaseY $($cz + 4) minecraft:stone")
			$commands.Add("fill $($cx - 4) $($BaseY + 1) $($cz - 4) $($cx + 4) $($BaseY + $d) $($cz + 4) minecraft:stone")
			$commands.Add("fill $($cx - 3) $($BaseY + 1) $($cz - 3) $($cx + 3) $($BaseY + $d) $($cz + 3) minecraft:water")
			$dropY = [double]($BaseY + $d + 2)
		}
		'waterlogged' {
			$commands.Add("fill $($cx - 3) $BaseY $($cz - 3) $($cx + 3) $BaseY $($cz + 3) minecraft:stone")
			$level = $BaseY
			if ($Geo.at -eq 'feet') { $level = $BaseY + 1 }
			$commands.Add("fill $($cx - 1) $level $($cz - 1) $($cx + 1) $level $($cz + 1) $([string]$Geo.block)")
		}
		'plant' {
			$commands.Add("fill $($cx - 2) $BaseY $($cz - 2) $($cx + 2) $BaseY $($cz + 2) minecraft:sand")
			$commands.Add("fill $($cx - 2) $($BaseY + 1) $($cz - 2) $($cx + 2) $($BaseY + 2) $($cz + 2) minecraft:stone")
			$commands.Add("fill $($cx - 1) $($BaseY + 1) $($cz - 1) $($cx + 1) $($BaseY + 2) $($cz + 1) minecraft:water")
			$commands.Add("setblock $cx $($BaseY + 1) $cz $([string]$Geo.block)")
			if ($Geo.block2) { $commands.Add("setblock $cx $($BaseY + 2) $cz $([string]$Geo.block2)") }
		}
		'tunnel' {
			# A long walkway with side walls, an open approach (no roof) and a
			# roofed corridor the player walks into: x >= cx-2 is covered, so the
			# player must lower the pose on the way in. The roof block decides
			# the clearance: full stone = 1 block, top slab = 1.5 blocks.
			$commands.Add("fill $($cx - 5) $BaseY $($cz - 1) $($cx + 3) $BaseY $($cz + 1) minecraft:stone")
			$commands.Add("fill $($cx - 5) $($BaseY + 1) $($cz - 1) $($cx + 3) $($BaseY + 1) $($cz - 1) minecraft:stone")
			$commands.Add("fill $($cx - 5) $($BaseY + 1) $($cz + 1) $($cx + 3) $($BaseY + 1) $($cz + 1) minecraft:stone")
			$commands.Add("fill $($cx - 2) $($BaseY + 2) $($cz - 1) $($cx + 3) $($BaseY + 2) $($cz + 1) $([string]$Geo.roof)")
			$commands.Add("fill $($cx + 3) $($BaseY + 1) $($cz - 1) $($cx + 3) $($BaseY + 2) $($cz + 1) minecraft:stone")
			$standX = [double]($cx - 4) + 0.5
			$yaw = -90.0
		}
		default { throw "unknown S10 geometry kind '$($Geo.kind)'" }
	}
	return [PSCustomObject]@{
		name         = [string]$Geo.name
		kind         = [string]$Geo.kind
		program      = [string]$Geo.program
		enterFromTop = [bool]$Geo.enterFromTop
		dropY        = [double]$dropY
		commands     = $commands
		stand        = [PSCustomObject]@{ x = $standX; y = $standY; z = $standZ; yaw = $yaw; pitch = 0.0 }
	}
}

# Writes the dev-only geometry of the selected scenarios to a file our server
# applies to its in-memory store at startup (dev_geometry, Шаг 15 п.2). Must run
# before Start-Stand: our server has no /fill, so the geometry has to be in the
# store before the port opens. S10 and S11 share the format and the file.
# The S17/S18 fixture commands (step 24c): the same setblock/fill lines the
# vanilla branch of Invoke-S17 sends through its console, emitted for our
# server, which has no console and reads them from -OursDevGeometry at start.
function Get-PlacementGeometry {
	param($Cfg, [switch]$PlatformOnly)
	$lines = New-Object System.Collections.Generic.List[string]
	$entries = if ($null -ne $Cfg.cases) { @($Cfg.cases) } else { @($Cfg.placements) }
	foreach ($case in $entries) {
		$support = @($case.support)
		$dest = @($case.dest)
		$stand = @($case.stand)
		# -PlatformOnly keeps the stand floor and drops the fixture itself.
		# S18 restarts the server on the same save_dir: the dev geometry is
		# in-memory only and is applied again on every start, so re-applying
		# the fixture would reset the destinations to `initial` and hide what
		# the save holds (generation 1 of 2026-11-18_s18-ours-step24-r1 read
		# air for all three cells for exactly that reason).
		if (-not $PlatformOnly) {
			if ($null -ne $case.source) {
				$source = @($case.source)
				$lines.Add(("setblock {0} {1} {2} {3}" -f $source[0], $source[1], $source[2], [string]$case.sourceBlock))
			}
			$lines.Add(("setblock {0} {1} {2} minecraft:stone" -f $support[0], $support[1], $support[2]))
			$lines.Add(("setblock {0} {1} {2} {3}" -f $dest[0], $dest[1], $dest[2], [string]$case.initial))
			$lines.Add(("setblock {0} {1} {2} minecraft:stone" -f $dest[0], ([int]$dest[1] - 1), $dest[2]))
			if ($case.surface) {
				$lines.Add(("setblock {0} {1} {2} {3}" -f $dest[0], ([int]$dest[1] - 1), $dest[2], [string]$case.surface))
				$lines.Add(("setblock {0} {1} {2} {3}" -f $dest[0], $dest[1], $dest[2], [string]$case.initial))
			}
		}
		$lines.Add(("fill {0} 200 {1} {2} 200 {3} minecraft:stone" -f `
			([int][Math]::Floor([double]$stand[0]) - 1), ([int][Math]::Floor([double]$stand[2]) - 1), `
			([int][Math]::Floor([double]$stand[0]) + 1), ([int][Math]::Floor([double]$stand[2]) + 1)))
	}
	return $lines
}

function Write-DevGeometryFile {
	param([string]$Path)
	$lines = New-Object System.Collections.Generic.List[string]
	if ($Scenarios -contains 's10') {
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's10-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s10 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		$baseY = [int]$cfg.baseY
		$xs = @($cfg.geometryRow.xs)
		$zs = @($cfg.geometryRow.zs)
		foreach ($cmd in @($cfg.platform)) { $lines.Add([string]$cmd) }
		foreach ($geo in $cfg.geometries) {
			$slot = [int]$geo.slot
			$col = $slot % $xs.Count
			$row = [int][Math]::Floor($slot / $xs.Count)
			$build = Get-S10Build $geo $baseY $xs[$col] $zs[$row]
			foreach ($cmd in $build.commands) { $lines.Add([string]$cmd) }
		}
	}
	if ($Scenarios -contains 's11') {
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's11-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s11 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.platform)) { $lines.Add([string]$cmd) }
		$roofY = [int]$cfg.roofY
		$from = [int]$cfg.roofFromZ
		$to = [int]$cfg.roofToZ
		$probeZ = [int]$cfg.probeZ
		foreach ($case in @($cfg.cases)) {
			$lines.Add(("fill {0} {1} {2} {0} {1} {3} {4}" -f [int]$case.x, $roofY, $from, $to, [string]$case.roof))
			# The isolated block over the probe cell: one full cell at head
			# level, the literal "block placed above the standing player" case.
			$lines.Add(("setblock {0} {1} {2} {3}" -f [int]$case.x, $roofY, $probeZ, [string]$case.roof))
		}
	}
	if ($Scenarios -contains 's12') {
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's12-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s12 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in (Get-S12Commands $cfg)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's14') {
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's14-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s14 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in (Get-S14Commands $cfg)) { $lines.Add([string]$cmd) }
	}
	foreach ($id in @('s17', 's18')) {
		if (-not ($Scenarios -contains $id)) { continue }
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter "$id-*.json" | Select-Object -First 1
		if (-not $scenarioFile) { throw "no $id scenario file to build the geometry from" }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in (Get-PlacementGeometry $cfg)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's22') {
		# Step 26a: the walk pad sits outside the initial chunk window, and the
		# template world has no walkable land corridor (read-only scan:
		# 0 corridors over 1224 chunks), so both targets build the same stone
		# pad - ours from this file at startup, vanilla over its console.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's22-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s22 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's26b') {
		# Step 26b: one static fixture shared by all 37 cases; both targets
		# build the same command list (vanilla in Invoke-S26b over console).
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's26b-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s26b scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's27a') {
		# Step 32b: the light experiment platform; the source cell is left to
		# the edits, so re-applying the fixture after a restart cannot erase it.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's27a-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s27a scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's27b') {
		# Step 34a: the sky-light fixture. Like s27a it never fills the cells
		# the edits use, so re-applying it after a restart cannot erase them.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's27b-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s27b scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's50') {
		# Шаг 53c: the stone floor, the cleared pocket and the single target
		# stone A breaks; the drop is what both players must see.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's50-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s50 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's51') {
		# Шаг 54f: the same fixture as s50; A breaks the target stone and the
		# drop's fall/slide/rest is read from the wire.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's51-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s51 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's52') {
		# Шаг 55e: the same fixture as s50/s51; A breaks the target and picks the
		# drop up.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's52-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s52 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's53') {
		# Шаг 56c: two adjacent target stones; the drops must stay apart.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's53-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s53 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's54') {
		# Шаг 57c: the target stone over a lava cell; the drop dies in the lava.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's54-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s54 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's55') {
		# Шаг 58d: the glass + stone targets; the tools come from /give.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's55-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s55 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's56') {
		# Шаг 59e: the fall platform; the item comes from /give.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's56-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s56 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's57') {
		# Шаг 60e: the same fall platform as s56.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's57-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s57 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's58') {
		# Шаг 64d: the lava column and the void drop.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's58-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s58 scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($Scenarios -contains 's67rt') {
		# Шаг 67.0: the 16x16 cactus field of the random-tick oracle.
		$scenarioFile = Get-ChildItem (Join-Path $here 'scenarios') -Filter 's67rt-*.json' | Select-Object -First 1
		if (-not $scenarioFile) { throw 'no s67rt scenario file to build the geometry from' }
		$cfg = Get-Content $scenarioFile.FullName -Raw | ConvertFrom-Json
		foreach ($cmd in @($cfg.geometry)) { $lines.Add([string]$cmd) }
	}
	if ($lines.Count -eq 0) { throw 'no dev geometry for the selected scenarios' }
	$lines | Set-Content -LiteralPath $Path -Encoding utf8
	Write-Host ("  [info] dev geometry: {0} commands written to {1}" -f $lines.Count, $Path)
}

function Invoke-S10 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$baseY = [int]$Cfg.baseY
	$xs = @($Cfg.geometryRow.xs)
	$zs = @($Cfg.geometryRow.zs)
	$sampleEvery = [int]$Cfg.sampleEveryMs
	$inv = [System.Globalization.CultureInfo]::InvariantCulture
	$script:s10Samples = New-Object System.Collections.ArrayList
	$script:s10SampleIndex = 0

	# Commands are generated once and kept in the artifact so the world edit is
	# reproducible without reading this function.
	$geometries = New-Object System.Collections.ArrayList
	foreach ($geo in $Cfg.geometries) {
		$slot = [int]$geo.slot
		$col = $slot % $xs.Count
		$row = [int][Math]::Floor($slot / $xs.Count)
		$build = Get-S10Build $geo $baseY $xs[$col] $zs[$row]
		$geometries.Add($build) | Out-Null
	}
	$allCommands = New-Object System.Collections.ArrayList
	foreach ($cmd in @($Cfg.platform)) { $allCommands.Add([string]$cmd) | Out-Null }
	foreach ($geo in $geometries) { foreach ($cmd in $geo.commands) { $allCommands.Add([string]$cmd) | Out-Null } }

	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	if (-not $launchA.uuid) { throw 'S10: could not resolve Alice offline UUID' }
	$null = Start-Client $nickB $portB (Get-Date)
	$observer = Wait-ObserverChunksStable $portB 30
	$script:s7Facts.Add(("S10 B chunk drain: settled={0} loadedChunks={1}" -f $observer.settled, $observer.loadedChunks))

	if (-not $isVanilla) {
		# Our server has no /fill and no console: the geometry was applied to
		# the in-memory store at startup through -OursDevGeometry (written by
		# Write-S10GeometryFile before Start-Stand). Drowning is not
		# implemented on our server, so the water_breathing effect is not
		# needed either.
		if (-not $OursDevGeometry) {
			Add-Check $Result 'S10 geometry is available on our server' $false `
				'pass -OursDevGeometry <file>: the runner writes the s10 commands there before start'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's10-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's10-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		$script:s7Facts.Add("S10 dev geometry applied at startup: $OursDevGeometry")
	} else {
		# The build runs only after a client is connected: before that the server
		# answers every /fill with "That position is not loaded" (first s10 run,
		# 2026-11-16_1500) and the geometry never exists. forceload keeps the
		# build area loaded while the commands run.
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
			Start-Sleep -Milliseconds 1000
		}
		foreach ($cmd in $allCommands) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2

		# Alice must survive the deep pools: in run r2 (2026-11-16_1526) she
		# drowned in the 4-deep pool and the death screen froze every later
		# teleport, so the second half of the run recorded no geometry at all.
		# water_breathing takes drowning out of the picture and immediate respawn
		# keeps a straggler death from stalling the loop. Neither changes the
		# pose/flag behaviour under test.
		Invoke-VanillaConsole ("effect give {0} minecraft:water_breathing infinite 0 true" -f $nickA) | Out-Null
		Set-VanillaGamerule 'immediate_respawn' 'true'
		# The observer must survive: on a fresh world at night a zombie killed Bob
		# mid-run (r4, 2026-11-16) and his death screen stopped every later
		# observation. Peaceful removes hostile mobs; it does not touch the
		# pose/flag behaviour under test.
		Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		Start-Sleep -Milliseconds 500
	}

	foreach ($geo in $geometries) {
		$stand = $geo.stand
		if ($geo.enterFromTop) {
			# Entry from above: drop through the water surface before the stand
			# teleport, so the first samples are the fall-in, not a placement.
			# dropY stays above the surface: a 4-deep pool otherwise starts the
			# fall already submerged (run r2, 2026-11-16_1526).
			if ($isVanilla) {
				$drop = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", `
						$nickA, $stand.x, $geo.dropY, $stand.z, $stand.yaw, $stand.pitch)
				Invoke-StandRcon $drop | Out-Null
			} else {
				# Client-side teleport: our server has no /tp. The client's own
				# movement path reports the new position and our server applies
				# it, then the client falls the rest of the way itself.
				$null = Invoke-TestCmd $portA (New-TpCmd "s10-$($geo.name)-drop" `
						$stand.x $geo.dropY $stand.z $stand.yaw $stand.pitch)
			}
			Start-Sleep -Milliseconds 1200
		}
		$tp = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", `
				$nickA, $stand.x, $stand.y, $stand.z, $stand.yaw, $stand.pitch)
		# Vanilla: the vanilla console teleports (the path S8 proved). Ours: the
		# client teleports itself (no RCON/command on our server). The client is
		# then probed until it reports the stand point (a geometry with no floor
		# makes the player fall, and that must be visible as a failed check).
		if ($isVanilla) {
			Invoke-StandRcon $tp | Out-Null
		} else {
			$null = Invoke-TestCmd $portA (New-TpCmd "s10-$($geo.name)-tp" `
					$stand.x $stand.y $stand.z $stand.yaw $stand.pitch)
		}
		$tpOk = $false
		$probe = $null
		$tpDeadline = (Get-Date).AddSeconds(6)
		while ((Get-Date) -lt $tpDeadline) {
			Start-Sleep -Milliseconds 200
			$probe = (Invoke-TestCmd $portA (New-ObserveCmd "s10-$($geo.name)-tp-probe")).result
			if ($null -eq $probe -or $null -eq $probe.pos) { continue }
			$dxz = [Math]::Sqrt([Math]::Pow($probe.pos.x - $stand.x, 2) + [Math]::Pow($probe.pos.z - $stand.z, 2))
			$dy = [Math]::Abs($probe.pos.y - $stand.y)
			if ($dxz -le 1.0 -and $dy -le 2.0) { $tpOk = $true; break }
		}
		if (-not $tpOk) {
			$probeFact = if ($probe) { "({0},{1},{2})" -f $probe.pos.x, $probe.pos.y, $probe.pos.z } else { 'no observe' }
			Add-Check $Result ("S10 {0}: A reached the stand point" -f $geo.name) $false `
				("tp '$tp' did not apply; probe pos=$probeFact")
			continue
		}
		Start-Sleep -Milliseconds ([int]$Cfg.settleMs)
		$before = (Invoke-TestCmd $portA (New-ObserveCmd "s10-$($geo.name)-pre")).result
		$script:s7Facts.Add(("S10 {0} stand: pos=({1},{2},{3}) feet={4} head={5} eye={6} inWater={7} pose={8}" -f `
				$geo.name, $before.pos.x, $before.pos.y, $before.pos.z, `
				$before.feetBlock.id, $before.headBlock.id, $before.eyeBlock.id, `
				$before.isInWater, $before.pose))

		foreach ($action in @($Cfg.programs.$($geo.program))) {
			$id = "$($geo.name)-$($action.phase)"
			if ($action.key) {
				$null = Invoke-TestCmd $portA (New-KeyCmd $id ([string]$action.key) ([string]$action.action))
			}
			$remaining = [int]$action.ms
			while ($remaining -gt 0) {
				$slice = [Math]::Min($sampleEvery, $remaining)
				Start-Sleep -Milliseconds $slice
				$remaining -= $slice
				$elapsed = [int]$action.ms - $remaining
				$aResp = Invoke-TestCmd $portA (New-ObserveCmd "s10-a-$($script:s10SampleIndex)")
				$bResp = Invoke-TestCmd $portB (New-ObserveCmd "s10-b-$($script:s10SampleIndex)" $nickA)
				$script:s10SampleIndex++
				$script:s10Samples.Add([PSCustomObject]@{
						geometry  = [string]$geo.name
						phase     = [string]$action.phase
						elapsedMs = $elapsed
						a         = $(if ($aResp.ok) { $aResp.result } else { $null })
						b         = $(if ($bResp.ok) { $bResp.result } else { $null })
					}) | Out-Null
			}
		}

		# Per-geometry fact: the labels A and B reported across the program.
		$rows = @($script:s10Samples | Where-Object { $_.geometry -eq $geo.name })
		$aPoses = @($rows | ForEach-Object { $_.a.pose } | Sort-Object -Unique) -join ','
		$aInWater = @($rows | Where-Object { $_.a.isInWater -eq $true }).Count
		$bPoses = @($rows | ForEach-Object { $_.b.pose } | Sort-Object -Unique) -join ','
		$bSwim = @($rows | Where-Object { $_.b.isSwimming -eq $true }).Count
		Add-Check $Result ("S10 {0}: samples recorded" -f $geo.name) ($rows.Count -gt 0) `
			("samples={0}; A poses=[{1}] A isInWater samples={2}; B poses=[{3}] B isSwimming samples={4}" -f `
				$rows.Count, $aPoses, $aInWater, $bPoses, $bSwim)
		# Release every key so the next geometry starts from a clean input state.
		foreach ($key in @('up', 'down', 'left', 'right', 'jump', 'shift', 'sprint')) {
			$null = Invoke-TestCmd $portA (New-KeyCmd "$($geo.name)-release-$key" $key 'up')
		}
	}

	$artifact = [PSCustomObject]@{
		target        = $Target
		generated     = (Get-Date).ToString('s')
		baseY         = $baseY
		uuidA         = $launchA.uuid
		nickA         = $nickA
		nickB         = $nickB
		platform      = @($Cfg.platform)
		buildCommands = @($allCommands)
		geometries    = @($geometries | ForEach-Object { [PSCustomObject]@{ name = $_.name; kind = $_.kind; program = $_.program; enterFromTop = $_.enterFromTop; dropY = $_.dropY; stand = $_.stand; commands = @($_.commands) } })
		samples       = @($script:s10Samples)
	}
	$artifactPath = Join-Path $RunDir 's10-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S10 artifact: $artifactPath ($($script:s10Samples.Count) samples)")
	Write-Host ("  [info] S10 artifact written: $artifactPath")

	$null = Invoke-TestCmd $portA (New-SessionCmd 's10-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's10-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S11: forced crouch/crawl under a low ceiling (Шаг 15 п.5) --------------
# Static geometry, the same procedure on both targets: a roof strip at y=202
# (head level for feet at y=201) and one isolated block at the same height over
# a probe cell. A stands in the open, is moved under the isolated block, back to
# the open, walks under the roof, holds sneak and comes back out. On vanilla the
# literal hypothesis probe also runs: /setblock places the block at head level
# over the standing player, then removes it. Ours cannot place blocks at
# runtime, so that extra phase runs on vanilla only. The runner only records
# facts (A and B observations, including the client-measured hitbox); the rule
# is derived from the vanilla timeline.
function Invoke-S11 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$sampleEvery = [int]$Cfg.sampleEveryMs
	$standY = [double]$Cfg.standY
	$yaw = [double]$Cfg.yaw
	$roofY = [int]$Cfg.roofY
	$inv = [System.Globalization.CultureInfo]::InvariantCulture
	$script:s11Samples = New-Object System.Collections.ArrayList
	$script:s11SampleIndex = 0

	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	if (-not $launchA.uuid) { throw 'S11: could not resolve Alice offline UUID' }
	$null = Start-Client $nickB $portB (Get-Date)
	$observer = Wait-ObserverChunksStable $portB 30
	$script:s7Facts.Add(("S11 B chunk drain: settled={0} loadedChunks={1}" -f $observer.settled, $observer.loadedChunks))

	if ($isVanilla -and $CollisionReport) {
		# Data generation for the server's headroom query: the connected client
		# reads every state's collision-shape bottom through the game's own
		# public API and writes the report. The file stays outside the repo.
		$shapesCmd = [PSCustomObject]@{
			id   = 's11-shapes'
			cmd  = 'shapes'
			args = [PSCustomObject]@{ path = $CollisionReport }
		} | ConvertTo-Json -Compress
		$shapes = Invoke-TestCmd $portA $shapesCmd 30000
		$fact = if ($shapes.ok) {
			"states={0} nonEmpty={1} path={2}" -f $shapes.result.states, $shapes.result.nonEmpty, $shapes.result.path
		} else {
			"error: $($shapes.error)"
		}
		Add-Check $Result 'S11 collision report written' ([bool]$shapes.ok) $fact
	}

	$cases = New-Object System.Collections.ArrayList
	foreach ($case in @($Cfg.cases)) {
		$commands = New-Object System.Collections.Generic.List[string]
		$commands.Add(("fill {0} {1} {2} {0} {1} {3} {4}" -f [int]$case.x, $roofY, `
					[int]$Cfg.roofFromZ, [int]$Cfg.roofToZ, [string]$case.roof))
		$commands.Add(("setblock {0} {1} {2} {3}" -f [int]$case.x, $roofY, [int]$Cfg.probeZ, [string]$case.roof))
		$cases.Add([PSCustomObject]@{ name = [string]$case.name; x = [int]$case.x; roof = [string]$case.roof; commands = $commands }) | Out-Null
	}

	if (-not $isVanilla) {
		if (-not $OursDevGeometry) {
			Add-Check $Result 'S11 geometry is available on our server' $false `
				'pass -OursDevGeometry <file>: the runner writes the s11 commands there before start'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's11-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's11-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		$script:s7Facts.Add("S11 dev geometry applied at startup: $OursDevGeometry")
	} else {
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
			Start-Sleep -Milliseconds 1000
		}
		foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
		foreach ($case in $cases) { foreach ($cmd in $case.commands) { Invoke-VanillaConsole $cmd | Out-Null } }
		Start-Sleep -Seconds 2
		# Same survival measures as S10: a fresh night world must not kill B.
		Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		Start-Sleep -Milliseconds 500
	}

	foreach ($case in $cases) {
		$standX = [double]$case.x + 0.5
		$spots = @{
			open  = [PSCustomObject]@{ x = $standX; y = $standY; z = [double]$Cfg.openZ + 0.5 }
			probe = [PSCustomObject]@{ x = $standX; y = $standY; z = [double]$Cfg.probeZ + 0.5 }
		}
		$tpOk = $true
		$tpFact = ''
		foreach ($action in @($Cfg.program)) {
			$id = "$($case.name)-$($action.phase)"
			if ($action.tp) {
				$spot = $spots[[string]$action.tp]
				if ($null -eq $spot) { throw "S11: unknown spot '$($action.tp)'" }
				if ($isVanilla) {
					$line = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", `
							$nickA, $spot.x, $spot.y, $spot.z, $yaw, 0.0)
					Invoke-StandRcon $line | Out-Null
					Start-Sleep -Milliseconds 200
				} else {
					# Client-side teleport; our server has no /tp. The client then
					# reports its own position, which the server applies.
					$null = Invoke-TestCmd $portA (New-TpCmd "$id-tp" $spot.x $spot.y $spot.z $yaw 0.0)
				}
				# Probe until A reports the spot: a geometry without a floor would
				# make it fall, and that has to surface as a fact, not silence.
				$probe = $null
				$deadline = (Get-Date).AddSeconds(5)
				while ((Get-Date) -lt $deadline) {
					Start-Sleep -Milliseconds 150
					$probe = (Invoke-TestCmd $portA (New-ObserveCmd "$id-tp-probe")).result
					if ($null -eq $probe -or $null -eq $probe.pos) { continue }
					$dxz = [Math]::Sqrt([Math]::Pow($probe.pos.x - $spot.x, 2) + [Math]::Pow($probe.pos.z - $spot.z, 2))
					$dy = [Math]::Abs($probe.pos.y - $spot.y)
					if ($dxz -le 1.0 -and $dy -le 2.0) { break }
				}
				if ($null -eq $probe -or $null -eq $probe.pos) {
					$tpOk = $false
					$tpFact = "phase $($action.phase): no observe"
				} elseif ([Math]::Abs($probe.pos.y - $spot.y) -gt 2.0) {
					$tpOk = $false
					$tpFact = "phase $($action.phase): y=$($probe.pos.y) expected $($spot.y)"
				}
				Start-Sleep -Milliseconds ([int]$Cfg.settleMs)
			}
			if ($action.key) {
				$null = Invoke-TestCmd $portA (New-KeyCmd $id ([string]$action.key) ([string]$action.action))
			}
			$remaining = [int]$action.ms
			while ($remaining -gt 0) {
				$slice = [Math]::Min($sampleEvery, $remaining)
				Start-Sleep -Milliseconds $slice
				$remaining -= $slice
				$elapsed = [int]$action.ms - $remaining
				$aResp = Invoke-TestCmd $portA (New-ObserveCmd "s11-a-$($script:s11SampleIndex)")
				$bResp = Invoke-TestCmd $portB (New-ObserveCmd "s11-b-$($script:s11SampleIndex)" $nickA)
				$script:s11SampleIndex++
				$script:s11Samples.Add([PSCustomObject]@{
						caseName  = [string]$case.name
						phase     = [string]$action.phase
						elapsedMs = $elapsed
						a         = $(if ($aResp.ok) { $aResp.result } else { $null })
						b         = $(if ($bResp.ok) { $bResp.result } else { $null })
					}) | Out-Null
			}
		}

		if ($isVanilla -and $Cfg.dynamicProbe) {
			# The literal hypothesis probe: the player stands in the open and one
			# block is placed at head level (feet y+1) over its own column, then
			# removed. Ours cannot place blocks at runtime (no console), so this
			# phase is vanilla-only and is not part of the aligned sample set.
			$dp = $Cfg.dynamicProbe
			$spot = $spots['open']
			$line = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", `
					$nickA, $spot.x, $spot.y, $spot.z, $yaw, 0.0)
			Invoke-StandRcon $line | Out-Null
			Start-Sleep -Milliseconds ([int]$Cfg.settleMs)
			$place = ("setblock {0} {1} {2} {3}" -f [int]$case.x, $roofY, [int]$Cfg.openZ, [string]$case.roof)
			Invoke-VanillaConsole $place | Out-Null
			$remaining = [int]$dp.placeMs
			while ($remaining -gt 0) {
				$slice = [Math]::Min($sampleEvery, $remaining)
				Start-Sleep -Milliseconds $slice
				$remaining -= $slice
				$aResp = Invoke-TestCmd $portA (New-ObserveCmd "s11-a-$($script:s11SampleIndex)")
				$bResp = Invoke-TestCmd $portB (New-ObserveCmd "s11-b-$($script:s11SampleIndex)" $nickA)
				$script:s11SampleIndex++
				$script:s11Samples.Add([PSCustomObject]@{
						caseName  = [string]$case.name
						phase     = [string]$dp.phase
						elapsedMs = [int]$dp.placeMs - $remaining
						a         = $(if ($aResp.ok) { $aResp.result } else { $null })
						b         = $(if ($bResp.ok) { $bResp.result } else { $null })
						placed    = $place
					}) | Out-Null
			}
			$clear = ("setblock {0} {1} {2} air" -f [int]$case.x, $roofY, [int]$Cfg.openZ)
			Invoke-VanillaConsole $clear | Out-Null
			$remaining = [int]$dp.clearMs
			while ($remaining -gt 0) {
				$slice = [Math]::Min($sampleEvery, $remaining)
				Start-Sleep -Milliseconds $slice
				$remaining -= $slice
				$aResp = Invoke-TestCmd $portA (New-ObserveCmd "s11-a-$($script:s11SampleIndex)")
				$bResp = Invoke-TestCmd $portB (New-ObserveCmd "s11-b-$($script:s11SampleIndex)" $nickA)
				$script:s11SampleIndex++
				$script:s11Samples.Add([PSCustomObject]@{
						caseName  = [string]$case.name
						phase     = "$($dp.phase)-cleared"
						elapsedMs = [int]$dp.clearMs - $remaining
						a         = $(if ($aResp.ok) { $aResp.result } else { $null })
						b         = $(if ($bResp.ok) { $bResp.result } else { $null })
					}) | Out-Null
			}
		}

		$rows = @($script:s11Samples | Where-Object { $_.caseName -eq $case.name })
		$aPoses = @($rows | ForEach-Object { $_.a.pose } | Sort-Object -Unique) -join ','
		$aHeights = @($rows | ForEach-Object { $_.a.bbHeight } | Sort-Object -Unique) -join ','
		$aHead = @($rows | Where-Object { $_.phase -eq 'block-above' } | ForEach-Object { $_.a.headBlock.id } | Sort-Object -Unique) -join ','
		$bPoses = @($rows | ForEach-Object { $_.b.pose } | Sort-Object -Unique) -join ','
		Add-Check $Result ("S11 {0}: samples recorded" -f $case.name) ($rows.Count -gt 0 -and $tpOk) `
			("samples={0}; roof={1}; A poses=[{2}] bbHeight=[{3}] head@probe=[{4}]; B poses=[{5}]; tp={6}" -f `
				$rows.Count, $case.roof, $aPoses, $aHeights, $aHead, $bPoses, $(if ($tpOk) { 'ok' } else { $tpFact }))
		foreach ($key in @('up', 'down', 'left', 'right', 'jump', 'shift', 'sprint')) {
			$null = Invoke-TestCmd $portA (New-KeyCmd "$($case.name)-release-$key" $key 'up')
		}
	}

	$artifact = [PSCustomObject]@{
		target        = $Target
		generated     = (Get-Date).ToString('s')
		baseY         = [int]$Cfg.baseY
		uuidA         = $launchA.uuid
		nickA         = $nickA
		nickB         = $nickB
		platform      = @($Cfg.platform)
		roofY         = $roofY
		roofFromZ     = [int]$Cfg.roofFromZ
		roofToZ       = [int]$Cfg.roofToZ
		probeZ        = [int]$Cfg.probeZ
		openZ         = [int]$Cfg.openZ
		standY        = $standY
		cases         = @($cases)
		samples       = @($script:s11Samples)
	}
	$artifactPath = Join-Path $RunDir 's11-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S11 artifact: $artifactPath ($($script:s11Samples.Count) samples)")
	Write-Host ("  [info] S11 artifact written: $artifactPath")

	$null = Invoke-TestCmd $portA (New-SessionCmd 's11-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's11-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# --- S12: survival dig states, live (Шаг 16a.4 п.2/п.3b/п.4) ----------------
# Four stands on the S10 platform, all dug straight down (pitch 90) by holding
# attack: a 4-block ground column (grass, dirt, stone, leaves), the same column
# sneaking, a block under water at the feet, and a block under an air stand (the
# player is teleported 2.5 blocks above it; the aim check takes longer than the
# fall, so the dig starts from the ground - see docs/BLOCK-BREAKING.md 4.3.2).
# Vanilla feeds the geometry to its console after a join; our server gets the
# same list through -OursDevGeometry at startup and needs -HardnessReport for
# the dig timer. Facts recorded: A's player_action timings per block, B's
# block_destruction stages, break level_events and air block_updates, all in
# s12-samples.json for the tick comparison against the vanilla traces.
function Get-S12Commands {
	param($Cfg)
	$lines = New-Object System.Collections.Generic.List[string]
	foreach ($cmd in @($Cfg.platform)) { $lines.Add([string]$cmd) }
	$z = [int]$Cfg.columnZ
	$base = [int]$Cfg.baseY
	foreach ($case in @($Cfg.cases)) {
		$x = [int]$case.x
		if ($case.kind -eq 'column' -or $case.kind -eq 'sneak') {
			$y = $base
			foreach ($block in @($case.blocks)) {
				$lines.Add(("setblock {0} {1} {2} {3}" -f $x, $y, $z, [string]$block))
				$y--
			}
			# Landing pad under the column: the four one-block falls together
			# are four blocks, one damage point, and the pad keeps the player
			# from dropping through the platform afterwards.
			$lines.Add(("setblock {0} {1} {2} minecraft:stone" -f $x, $y, $z))
		}
		elseif ($case.kind -eq 'water') {
			# A 1x1, one-deep walled pool: feet at base+1 are inside the water
			# while the eyes (base+2.62) stay dry, and the dug block is the
			# floor at base. The walls keep a vanilla source from spreading.
			# The floor must be set explicitly: without it the dug block was
			# the platform's stone (150 bare-hand ticks, not dirt's 15).
			$lines.Add(("setblock {0} {1} {2} {3}" -f $x, $base, $z, [string]$case.block))
			$lines.Add(("fill {0} {1} {2} {3} {1} {4} minecraft:stone" -f `
						($x - 1), ($base + 1), ($z - 1), ($x + 1), ($z + 1)))
			$lines.Add(("fill {0} {1} {2} {0} {1} {2} minecraft:water" -f $x, ($base + 1), $z))
		}
		elseif ($case.kind -eq 'air') {
			# One isolated block on the platform top; the stand is base+3.5,
			# so the block top is 4.1 blocks from the eyes (reach 4.5). The
			# fall there lasts ~50 ms of proxy time while the aim check takes
			# ~250 ms, so the dig starts from the ground in practice. Bedrock
			# replaces the platform block below: a long hold must not start a
			# second dig (the leaves break in ~0.3 s, the key stays down).
			$lines.Add(("setblock {0} {1} {2} {3}" -f $x, $base, $z, [string]$case.block))
			$lines.Add(("setblock {0} {1} {2} minecraft:bedrock" -f $x, ($base - 1), $z))
		}
		else {
			throw "S12: unknown case kind '$($case.kind)'"
		}
	}
	return $lines
}

# S14: one command list per cell kind, built once for both the vanilla console
# and our dev-geometry file, so the two stands always carry the same world.
function Get-S14Commands {
	param($Cfg)
	$lines = New-Object System.Collections.Generic.List[string]
	foreach ($cmd in @($Cfg.platform)) { $lines.Add([string]$cmd) }
	$base = [int]$Cfg.baseY
	$feet = $base + 1
	foreach ($row in @($Cfg.rows)) {
		$z = [int]$row.z
		foreach ($kind in @($Cfg.kinds)) {
			$x = [int]$kind.x
			switch ([string]$kind.kind) {
				'plant' {
					# A land plant needs a dirt-like support; the platform is stone.
					$lines.Add(("setblock {0} {1} {2} minecraft:dirt" -f $x, $base, $z))
					$lines.Add(("setblock {0} {1} {2} {3}" -f $x, $feet, $z, [string]$kind.block))
				}
				'pool1' {
					$lines.Add(("fill {0} {1} {2} {3} {4} {5} minecraft:stone" -f ($x - 1), $feet, ($z - 1), ($x + 1), $feet, ($z + 1)))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, $feet, $z))
					$lines.Add(("setblock {0} {1} {2} {3}" -f $x, $feet, $z, [string]$kind.block))
				}
				'pool2' {
					$lines.Add(("fill {0} {1} {2} {3} {4} {5} minecraft:stone" -f ($x - 1), $feet, ($z - 1), ($x + 1), ($feet + 1), ($z + 1)))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, $feet, $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, ($feet + 1), $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:tall_seagrass[half=lower]" -f $x, $feet, $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:tall_seagrass[half=upper]" -f $x, ($feet + 1), $z))
				}
				'pool3' {
					$lines.Add(("fill {0} {1} {2} {3} {4} {5} minecraft:stone" -f ($x - 1), $feet, ($z - 1), ($x + 1), ($feet + 2), ($z + 1)))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, $feet, $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, ($feet + 1), $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, ($feet + 2), $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:kelp_plant" -f $x, $feet, $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:kelp_plant" -f $x, ($feet + 1), $z))
					$lines.Add(("setblock {0} {1} {2} minecraft:kelp[age=5]" -f $x, ($feet + 2), $z))
				}
				'slab' {
					$lines.Add(("setblock {0} {1} {2} minecraft:oak_slab[type=bottom,waterlogged=true]" -f $x, $feet, $z))
				}
				'stairs' {
					$lines.Add(("setblock {0} {1} {2} minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=true]" -f $x, $feet, $z))
				}
				'water' {
					$lines.Add(("fill {0} {1} {2} {3} {4} {5} minecraft:stone" -f ($x - 1), $feet, ($z - 1), ($x + 1), $feet, ($z + 1)))
					$lines.Add(("setblock {0} {1} {2} minecraft:water" -f $x, $feet, $z))
				}
				default { throw "S14: unknown kind '$($kind.kind)'" }
			}
		}
	}
	return $lines
}

# Standing height of A for one S14 cell: on the platform for the plants and the
# pools, on top of the half-slab and on the stair step for the waterlogged
# building blocks.
function Get-S14StandY {
	param($Kind, [int]$Base)
	switch ([string]$Kind.kind) {
		'slab' { return $Base + 1.5 }
		'stairs' { return $Base + 2.0 }
		default { return $Base + 1.0 }
	}
}

# Whether the crosshair hit is one of the cells the kind may be aimed at: the
# plant/tip cell of a pool can be any part of the water column, because a
# two- or three-deep pool lifts the feet and the ray reaches the highest part.
function Test-S14Aim {
	param($Kind, [int]$Base, [int]$Z, $Hit)
	if ($null -eq $Hit) { return $false }
	if ([int]$Hit.x -ne [int]$Kind.x -or [int]$Hit.z -ne $Z) { return $false }
	$y = [int]$Hit.y
	switch ([string]$Kind.kind) {
		'pool2' { return ($y -ge ($Base + 1) -and $y -le ($Base + 2)) }
		'pool3' { return ($y -ge ($Base + 1) -and $y -le ($Base + 3)) }
		default { return ($y -eq ($Base + 1)) }
	}
}

# S14 (Шаг 18) — instant-break and fluid blocks.
#
# Two rows (hold and tap) over nine one-cell kinds, every cell unique, so the
# trace rows are attributed by position. A is teleported into the cell, the
# crosshair is confirmed on it, A holds or taps attack, and both A's observe
# and the proxy traces are read back: serverbound player_action per cell,
# clientbound block_changed_ack to A, and B's crack stages, level_event 2001,
# replacement block_update and neighbour updates.
function Invoke-S14 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$base = [int]$Cfg.baseY
	$feet = $base + 1
	$holdMs = [int]$Cfg.holdMs
	$tapMs = [int]$Cfg.tapMs
	$inv = [System.Globalization.CultureInfo]::InvariantCulture
	$commands = Get-S14Commands $Cfg

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$observer = Wait-ObserverChunksStable $portB 30
	$script:s7Facts.Add(("S14 B chunk drain: settled={0} loadedChunks={1}" -f `
				$observer.settled, $observer.loadedChunks))

	if (-not $isVanilla) {
		if (-not $OursDevGeometry) {
			Add-Check $Result 'S14 geometry is available on our server' $false `
				'pass -OursDevGeometry <file>: the runner writes the s14 commands there before start'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's14-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's14-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		if (-not $HardnessReport) {
			Add-Check $Result 'the survival dig timer is on' $false `
				'pass -HardnessReport <hardness.json>: without it our server trusts every finish and times nothing'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's14-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's14-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		$script:s7Facts.Add("S14 dev geometry applied at startup: $OursDevGeometry")
		$script:s7Facts.Add("S14 hardness report: $HardnessReport")
	} else {
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
			Start-Sleep -Milliseconds 1000
		}
		foreach ($cmd in $commands) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2
		Set-VanillaGamerule 'immediate_respawn' 'true'
		Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		Start-Sleep -Milliseconds 500
	}

	$runs = New-Object System.Collections.ArrayList
	foreach ($row in @($Cfg.rows)) {
		$z = [int]$row.z
		$mode = [string]$row.mode
		foreach ($kind in @($Cfg.kinds)) {
			# A kind may be restricted to some rows: a waterlogged slab/stairs
			# (hardness 2.0) is not broken by a 500 ms tap, and the dandelion tap
			# read the support block below in the first run (a harness raycast
			# flake; the rule is already covered by short grass and leaf litter).
			if ($null -ne $kind.rows -and (@($kind.rows) -notcontains [string]$row.name)) { continue }
			$x = [int]$kind.x
			$name = ("{0}-{1}" -f $row.name, $kind.name)
			$standY = Get-S14StandY $kind $base
			$observeOnly = $false
			if ($null -ne $kind.observeOnly) { $observeOnly = [bool]$kind.observeOnly }

			# Wait until the crosshair is on the expected cell: the chunk and the
			# teleport (and, in a pool, the float) must settle before the click.
			# A second teleport re-snaps the client if the first ray read is
			# stale, so one flaky read cannot fail the cell.
			$aim = $null
			$aimed = $false
			for ($attempt = 1; $attempt -le 2 -and -not $aimed; $attempt++) {
				if ($isVanilla) {
					$line = [string]::Format($inv, "tp {0} {1} {2} {3} 0 90", `
							$nickA, ($x + 0.5), $standY, ($z + 0.5))
					Invoke-StandRcon $line | Out-Null
				} else {
					$null = Invoke-TestCmd $portA (New-TpCmd "$name-tp$attempt" ($x + 0.5) $standY ($z + 0.5) 0 90)
				}
				$aimDeadline = (Get-Date).AddSeconds(6)
				while ((Get-Date) -lt $aimDeadline) {
					Start-Sleep -Milliseconds 250
					$aim = (Invoke-TestCmd $portA (New-ObserveCmd "$name-aim$attempt")).result
					if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
					if ($aim.hitType -eq 'BLOCK' -and (Test-S14Aim $kind $base $z $aim.hitBlock)) {
						$aimed = $true
						break
					}
				}
			}
			$aimFact = 'no observe result'
			if ($null -ne $aim -and $null -ne $aim.hitBlock) {
				$aimFact = ("hitType={0} block=({1},{2},{3})" -f $aim.hitType, `
						$aim.hitBlock.x, $aim.hitBlock.y, $aim.hitBlock.z)
			} elseif ($null -ne $aim) {
				$aimFact = ("hitType={0}" -f $aim.hitType)
			}
			if (-not $observeOnly) {
				Add-Check $Result ("{0}: A aims at the block" -f $name) $aimed $aimFact
			}

			$caseSettle = if ($null -ne $kind.digSettleMs) { [int]$kind.digSettleMs } else { [int]$Cfg.digSettleMs }
			if ($aimed -and $caseSettle -gt 0) { Start-Sleep -Milliseconds $caseSettle }

			$caseHold = if ($null -ne $kind.holdMs) { [int]$kind.holdMs } else { $holdMs }
			$attacked = $false
			if ($aimed -and -not $observeOnly) {
				if ($mode -eq 'tap') {
					$null = Invoke-TestCmd $portA (New-KeyCmd "$name-tap" 'attack' 'tap' $tapMs)
				} else {
					$null = Invoke-TestCmd $portA (New-KeyCmd "$name-down" 'attack' 'down')
					Start-Sleep -Milliseconds $caseHold
					$null = Invoke-TestCmd $portA (New-KeyCmd "$name-up" 'attack' 'up')
				}
				$attacked = $true
			}
			Start-Sleep -Milliseconds $settle
			$after = (Invoke-TestCmd $portA (New-ObserveCmd "$name-after")).result

			# The block at the dug cell, read from the observe that owns it: the
			# feet cell in every case but a pool whose float lifts the feet past
			# it (there the support or head block carries the cell).
			$cellBlock = $null
			$where = 'unknown'
			if ($null -ne $after -and $null -ne $after.pos) {
				$feetY = [int][Math]::Floor([double]$after.pos.y)
				if ($feetY -eq $feet) { $cellBlock = $after.feetBlock; $where = 'feet' }
				elseif (($feetY - 1) -eq $feet) { $cellBlock = $after.supportBlock; $where = 'support' }
				elseif (($feetY + 1) -eq $feet) { $cellBlock = $after.headBlock; $where = 'head' }
			}
			$cellId = 'unknown'
			$cellFluid = 'unknown'
			if ($null -ne $cellBlock) {
				$cellId = [string]$cellBlock.id
				$cellFluid = [string]$cellBlock.fluid
			}
			$afterPos = 'no observe result'
			if ($null -ne $after -and $null -ne $after.pos) {
				$afterPos = [string]::Format($inv, "{0:0.00},{1:0.00},{2:0.00}", `
						[double]$after.pos.x, [double]$after.pos.y, [double]$after.pos.z)
			}
			if ($aimed -or $observeOnly) {
				$expectId = if ([string]$kind.expect -eq 'water') { 'minecraft:water' } else { 'minecraft:air' }
				Add-Check $Result ("{0}: the cell is {1} after the dig" -f $name, $expectId) `
				($cellId -eq $expectId) ("{0}Block id={1} fluid={2} pos={3}" -f $where, $cellId, $cellFluid, $afterPos)
			}

			$runs.Add([PSCustomObject]@{
					name = $name; row = [string]$row.name; mode = $mode
					kind = [string]$kind.kind; x = $x; y = $feet; z = $z
					aimed = $aimed; attacked = $attacked; observeOnly = $observeOnly
					aim = $aimFact; afterPos = $afterPos
					replacement = $cellId; fluid = $cellFluid; where = $where
				}) | Out-Null
		}
	}

	# --- traces ------------------------------------------------------------
	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:player_action'
	$bTrace = $null
	if ($null -ne $aTrace) {
		$bTrace = Select-TraceByPattern $files 'minecraft:(block_destruction|level_event)' @($aTrace.FullName)
	}
	if ($null -ne $aTrace -and $null -ne $bTrace) {
		$kindNames = @('minecraft:player_action', 'minecraft:punch', 'minecraft:block_update', `
				'minecraft:block_changed_ack', 'minecraft:block_destruction', 'minecraft:level_event')
		$aRows = @(Get-TraceBlockRows $aTrace.FullName $kindNames)
		$bRows = @(Get-TraceBlockRows $bTrace.FullName $kindNames)

		$report = New-Object System.Collections.ArrayList
		foreach ($run in $runs) {
			$x = [int]$run.x
			$z = [int]$run.z
			$aActions = @($aRows | Where-Object { $_.name -eq 'minecraft:player_action' -and $_.dir -eq 'serverbound' -and $_.x -eq $x -and $_.z -eq $z -and $_.y -ge $feet -and $_.y -le ($feet + 3) })
			$cellSeqs = @($aActions | ForEach-Object { [int]$_.seq })
			$aAcks = @($aRows | Where-Object { $_.name -eq 'minecraft:block_changed_ack' -and $_.dir -eq 'clientbound' -and ($cellSeqs -contains [int]$_.seq) })
			$aUpdates = @($aRows | Where-Object { $_.name -eq 'minecraft:block_update' -and $_.dir -eq 'clientbound' -and $_.x -eq $x -and $_.z -eq $z -and $_.y -ge $feet -and $_.y -le ($feet + 3) })
			$bStages = @($bRows | Where-Object { $_.name -eq 'minecraft:block_destruction' -and $_.dir -eq 'clientbound' -and $_.x -eq $x -and $_.z -eq $z -and $_.y -ge $feet -and $_.y -le ($feet + 3) })
			$bEvents = @($bRows | Where-Object { $_.name -eq 'minecraft:level_event' -and $_.dir -eq 'clientbound' -and $_.x -eq $x -and $_.z -eq $z -and $_.y -ge $feet -and $_.y -le ($feet + 3) })
			$bUpdates = @($bRows | Where-Object { $_.name -eq 'minecraft:block_update' -and $_.dir -eq 'clientbound' -and $_.x -eq $x -and $_.z -eq $z -and $_.y -ge $feet -and $_.y -le ($feet + 3) })
			$starts = @($aActions | Where-Object { $_.action -eq 0 })
			$finishes = @($aActions | Where-Object { $_.action -eq 3 })
			$aborts = @($aActions | Where-Object { $_.action -eq 2 })
			if ($run.attacked) {
				Add-Check $Result ("{0}: A sent a start for the cell" -f $run.name) ($starts.Count -ge 1) `
					("starts={0} finishes={1} aborts={2}" -f $starts.Count, $finishes.Count, $aborts.Count)
			}
			$bStates = @($bUpdates | ForEach-Object { $_.state })
			$report.Add([PSCustomObject]@{
					name = $run.name; row = $run.row; mode = $run.mode; kind = $run.kind
					x = $x; y = $run.y; z = $z; aimed = $run.aimed; attacked = $run.attacked
					observeOnly = $run.observeOnly; replacement = $run.replacement
					fluid = $run.fluid; afterPos = $run.afterPos
					starts = @($starts | ForEach-Object { [int]$_.action })
					startSeq = @($starts | ForEach-Object { [int]$_.seq })
					finishSeq = @($finishes | ForEach-Object { [int]$_.seq })
					abortSeq = @($aborts | ForEach-Object { [int]$_.seq })
					aAckSeqs = @($aAcks | ForEach-Object { [int]$_.seq })
					aUpdateStates = @($aUpdates | ForEach-Object { [int]$_.state })
					bStages = @($bStages | ForEach-Object { [int]$_.stage })
					bEvents = @($bEvents | ForEach-Object { ("{0}/{1}" -f [int]$_.event, [int]$_.data) })
					bUpdateStates = @($bUpdates | ForEach-Object { ("y{0}={1}" -f [int]$_.y, [int]$_.state) })
				}) | Out-Null
			Write-Host ("  [info] S14 {0}: starts={1} finishes={2} aborts={3} ack={4} aUpdates=[{5}] bUpdates=[{6}] bEvents=[{7}] bStages={8}" -f `
					$run.name, $starts.Count, $finishes.Count, $aborts.Count, $aAcks.Count, `
					($report[-1].aUpdateStates -join ','), ($report[-1].bUpdateStates -join ','), `
					($report[-1].bEvents -join ','), $report[-1].bStages.Count)
		}

		$artifact = [PSCustomObject]@{
			rows = @($report)
		}
		$artifactPath = Join-Path $traceDir 's14-samples.json'
		$artifact | ConvertTo-Json -Depth 6 | Set-Content $artifactPath -Encoding utf8
		$script:s7Facts.Add("S14 artifact: $artifactPath")
		Write-Host ("  [info] S14 artifact written: {0}" -f $artifactPath)
	} else {
		Add-Check $Result 'S14 traces are available' $false `
			("trace files={0}; digger={1}; observer={2}" -f $files.Count, `
				$(if ($null -ne $aTrace) { $aTrace.Name } else { 'none' }), `
				$(if ($null -ne $bTrace) { $bTrace.Name } else { 'none' }))
	}

	$null = Invoke-TestCmd $portA (New-SessionCmd 's14-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's14-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

function Invoke-S12 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$base = [int]$Cfg.baseY
	$z = [int]$Cfg.columnZ
	$inv = [System.Globalization.CultureInfo]::InvariantCulture
	$commands = Get-S12Commands $Cfg

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$observer = Wait-ObserverChunksStable $portB 30
	$script:s7Facts.Add(("S12 B chunk drain: settled={0} loadedChunks={1}" -f `
				$observer.settled, $observer.loadedChunks))

	if (-not $isVanilla) {
		if (-not $OursDevGeometry) {
			Add-Check $Result 'S12 geometry is available on our server' $false `
				'pass -OursDevGeometry <file>: the runner writes the s12 commands there before start'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's12-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's12-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		if (-not $HardnessReport) {
			Add-Check $Result 'the survival dig timer is on' $false `
				'pass -HardnessReport <hardness.json>: without it our server trusts every finish and times nothing'
			$null = Invoke-TestCmd $portA (New-SessionCmd 's12-off' 'disconnect')
			$null = Invoke-TestCmd $portB (New-SessionCmd 's12-offb' 'disconnect')
			Start-Sleep -Seconds 3
			return
		}
		$script:s7Facts.Add("S12 dev geometry applied at startup: $OursDevGeometry")
		$script:s7Facts.Add("S12 hardness report: $HardnessReport")
	} else {
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
			Start-Sleep -Milliseconds 1000
		}
		foreach ($cmd in $commands) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2
		Set-VanillaGamerule 'immediate_respawn' 'true'
		Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		Start-Sleep -Milliseconds 500
	}

	$casesRun = New-Object System.Collections.ArrayList
	foreach ($case in @($Cfg.cases)) {
		$x = [int]$case.x
		$standY = if ($case.kind -eq 'air') { $base + 3.5 } else { $base + 1.0 }
		$standX = $x + 0.5
		$standZ = $z + 0.5
		$yaw = 0.0
		$pitch = 90.0
		if ($isVanilla) {
			$line = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", `
					$nickA, $standX, $standY, $standZ, $yaw, $pitch)
			Invoke-StandRcon $line | Out-Null
		} else {
			$null = Invoke-TestCmd $portA (New-TpCmd "s12-$($case.name)-tp" $standX $standY $standZ $yaw $pitch)
		}

		# Wait until the crosshair is on the expected cell: the client needs
		# the chunk and the teleport to settle before a click reaches a block.
		$aim = $null
		$aimed = $false
		$aimDeadline = (Get-Date).AddSeconds(8)
		while ((Get-Date) -lt $aimDeadline) {
			Start-Sleep -Milliseconds 250
			$aim = (Invoke-TestCmd $portA (New-ObserveCmd "s12-$($case.name)-aim")).result
			if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
			if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq $x -and `
					[int]$aim.hitBlock.y -eq $base -and [int]$aim.hitBlock.z -eq $z) {
				$aimed = $true
				break
			}
		}
		$aimFact = 'no observe result'
		if ($null -ne $aim) {
			$aimFact = ("hitType={0} block=({1},{2},{3})" -f $aim.hitType, `
					$aim.hitBlock.x, $aim.hitBlock.y, $aim.hitBlock.z)
		}
		Add-Check $Result ("{0}: A aims at the block under it" -f $case.name) $aimed $aimFact
		if (-not $aimed) { continue }

		# Settle after the aim: the first dig of a run can lose ticks to the
		# client stalling and catching up its ticks (11 `client_tick_end`
		# packets arrived within 1.4 ms in the 2026-11-17_0131 run), which
		# makes the server's wall-time dig look short. The wait does not
		# change the client's dig time, but the first case of the scenario is
		# the one that carries join/tp stutter; it is also the case whose
		# finish the server trusts (water/airborne), so a compressed finish
		# there cannot roll back a legitimate dig.
		$caseSettle = if ($null -ne $case.digSettleMs) { [int]$case.digSettleMs } else { [int]$Cfg.digSettleMs }
		if ($caseSettle -gt 0) { Start-Sleep -Milliseconds $caseSettle }

		if ($case.kind -eq 'sneak') {
			$null = Invoke-TestCmd $portA (New-KeyCmd "s12-$($case.name)-shift" 'shift' 'down')
		}
		$null = Invoke-TestCmd $portA (New-KeyCmd "s12-$($case.name)-attack-on" 'attack' 'down')
		Start-Sleep -Milliseconds ([int]$case.holdMs)
		$null = Invoke-TestCmd $portA (New-KeyCmd "s12-$($case.name)-attack-up" 'attack' 'up')
		if ($case.kind -eq 'sneak') {
			$null = Invoke-TestCmd $portA (New-KeyCmd "s12-$($case.name)-shift-up" 'shift' 'up')
		}
		Start-Sleep -Milliseconds $settle
		$after = (Invoke-TestCmd $portA (New-ObserveCmd "s12-$($case.name)-after")).result
		$firstGone = $true
		if ($null -ne $after -and $null -ne $after.hitBlock) {
			$firstGone = -not ([int]$after.hitBlock.x -eq $x -and [int]$after.hitBlock.y -eq $base -and `
					[int]$after.hitBlock.z -eq $z)
		}
		$afterFact = 'no observe result'
		if ($null -ne $after) {
			$afterFact = ("hitType={0} block=({1},{2},{3})" -f $after.hitType, `
					$after.hitBlock.x, $after.hitBlock.y, $after.hitBlock.z)
		}
		Add-Check $Result ("{0}: the first block is gone" -f $case.name) $firstGone $afterFact
		$casesRun.Add([PSCustomObject]@{ name = [string]$case.name; kind = [string]$case.kind; x = $x; z = $z }) | Out-Null
	}

	# The wire facts come from the proxy traces: A's serverbound actions (start
	# and finish per block) and B's clientbound cracks, break effects and air
	# updates. Positions are decoded from the packet bytes, so each fact is
	# attributed to its stand, not just counted.
	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	# The connect order is A then B, but the runner must not rely on the file
	# index: mcproxy also writes one short file per rejected/duplicate
	# connection, and a file picked by position was already the wrong one.
	# The digger's file has serverbound player_action, the observer's has the
	# clientbound destruction; A receives those too, so it is excluded there.
	$aTrace = Select-TraceByPattern $files 'minecraft:player_action'
	$bTrace = $null
	if ($null -ne $aTrace) {
		$bTrace = Select-TraceByPattern $files 'minecraft:(block_destruction|level_event)' @($aTrace.FullName)
	}
	if ($null -ne $aTrace -and $null -ne $bTrace) {
		$aSeen = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:player_action' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'serverbound' } |
				ForEach-Object {
					$p = ConvertFrom-TraceB64 $_.b64
					$action = ConvertFrom-TraceVarInt $p 0
					$pos = ConvertFrom-PackedPosition $p $action.next
					[PSCustomObject]@{
						ms = [double]$_.read_ms; action = [int]$action.value
						x = $pos.x; y = $pos.y; z = $pos.z
					}
				})
		$bRows = @(Select-String -LiteralPath $bTrace.FullName -Pattern 'minecraft:(block_destruction|level_event|block_update)' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' })
		$bStages = @($bRows | Where-Object { $_.name -eq 'minecraft:block_destruction' } | ForEach-Object {
				$p = ConvertFrom-TraceB64 $_.b64
				$eid = ConvertFrom-TraceVarInt $p 0
				$pos = ConvertFrom-PackedPosition $p $eid.next
				[PSCustomObject]@{
					ms = [double]$_.read_ms; eid = [int]$eid.value
					x = $pos.x; y = $pos.y; z = $pos.z; stage = [int]$p[$eid.next + 8]
				}
			})
		$bBreaks = @($bRows | Where-Object { $_.name -eq 'minecraft:level_event' } | ForEach-Object {
				$p = ConvertFrom-TraceB64 $_.b64
				# [int] casts matter: PowerShell shifts a [byte] in byte
				# width, so [byte]7 -shl 8 is 0 and 2001 decoded as 209.
				$event = ([int]$p[0] -shl 24) -bor ([int]$p[1] -shl 16) -bor ([int]$p[2] -shl 8) -bor [int]$p[3]
				$pos = ConvertFrom-PackedPosition $p 4
				$data = ([int]$p[12] -shl 24) -bor ([int]$p[13] -shl 16) -bor ([int]$p[14] -shl 8) -bor [int]$p[15]
				[PSCustomObject]@{ ms = [double]$_.read_ms; event = $event; x = $pos.x; y = $pos.y; z = $pos.z; data = $data }
			})
		$bUpdates = @($bRows | Where-Object { $_.name -eq 'minecraft:block_update' } | ForEach-Object {
				$p = ConvertFrom-TraceB64 $_.b64
				$pos = ConvertFrom-PackedPosition $p 0
				$state = ConvertFrom-TraceVarInt $p 8
				[PSCustomObject]@{ ms = [double]$_.read_ms; x = $pos.x; y = $pos.y; z = $pos.z; state = [int]$state.value }
			})

		foreach ($case in $casesRun) {
			$x = [int]$case.x
			$zCase = [int]$case.z
			$starts = @($aSeen | Where-Object { $_.x -eq $x -and $_.z -eq $zCase -and $_.action -eq 0 })
			$finishes = @($aSeen | Where-Object { $_.x -eq $x -and $_.z -eq $zCase -and $_.action -eq 3 })
			$needFinishes = if ($case.kind -eq 'column' -or $case.kind -eq 'sneak') { 4 } else { 1 }
			Add-Check $Result ("{0}: A sent the start and {1} finish(es)" -f $case.name, $needFinishes) `
			($starts.Count -ge 1 -and $finishes.Count -ge $needFinishes) `
			("starts={0} finishes={1}" -f $starts.Count, $finishes.Count)
			$stages = @($bStages | Where-Object { $_.x -eq $x -and $_.z -eq $zCase })
			$reset = @($stages | Where-Object { $_.stage -eq 0xFF })
			Add-Check $Result ("{0}: B received the crack stages and their reset" -f $case.name) `
			($stages.Count -ge 2 -and $reset.Count -ge 1) `
			("stages={0} resets={1}" -f $stages.Count, $reset.Count)
			$breaks = @($bBreaks | Where-Object { $_.event -eq 2001 -and $_.x -eq $x -and $_.z -eq $zCase })
			$airs = @($bUpdates | Where-Object { $_.x -eq $x -and $_.z -eq $zCase -and $_.state -eq 0 })
			Add-Check $Result ("{0}: B saw the break effect and the air update" -f $case.name) `
			($breaks.Count -ge 1 -and $airs.Count -ge 1) `
			("level_events={0} air_updates={1}" -f $breaks.Count, $airs.Count)
		}

		$artifact = [PSCustomObject]@{
			cases   = @($casesRun)
			actions = @($aSeen)
			stages  = @($bStages)
			breaks  = @($bBreaks)
			updates = @($bUpdates)
		}
		$artifactPath = Join-Path $traceDir 's12-samples.json'
		$artifact | ConvertTo-Json -Depth 5 | Set-Content $artifactPath -Encoding utf8
		$script:s7Facts.Add("S12 artifact: $artifactPath")
		Write-Host ("  [info] S12 artifact written: {0}" -f $artifactPath)
	} else {
		Add-Check $Result 'S12 traces are available' $false `
			("trace files={0}; digger={1}; observer={2}" -f $files.Count, `
				$(if ($null -ne $aTrace) { $aTrace.Name } else { 'none' }), `
				$(if ($null -ne $bTrace) { $bTrace.Name } else { 'none' }))
	}

	$null = Invoke-TestCmd $portA (New-SessionCmd 's12-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's12-offb' 'disconnect')
	Start-Sleep -Seconds 3
}

# Шаг 19a: the effective game mode of the generated config.
function Get-OursConfigMode {
	$mode = 0
	$path = Join-Path $RunDir 'server-ours.toml'
	if (Test-Path -LiteralPath $path) {
		$hit = Select-String -LiteralPath $path -Pattern '^\s*game_mode\s*=\s*(\d+)' | Select-Object -First 1
		if ($hit) { $mode = [int]$hit.Matches[0].Groups[1].Value }
	}
	if ($OursGameMode -ge 0) { $mode = $OursGameMode }
	return $mode
}

# Vanilla game mode id -> the name the test client's observe reports.
function ConvertTo-GameModeName {
	param([int]$Mode)
	switch ($Mode) {
		0 { return 'survival' }
		1 { return 'creative' }
		2 { return 'adventure' }
		3 { return 'spectator' }
		default { return "unknown($Mode)" }
	}
}

# Waits until the file exists and its mtime is newer than $Since.
function Wait-FileNewer {
	param([string]$Path, [datetime]$Since, [int]$Seconds = 15)
	$deadline = (Get-Date).AddSeconds($Seconds)
	while ((Get-Date) -lt $deadline) {
		if (Test-Path -LiteralPath $Path) {
			if ((Get-Item -LiteralPath $Path).LastWriteTime -gt $Since) { return $true }
		}
		Start-Sleep -Milliseconds 250
	}
	return $false
}

# Waits until the client reports that it left the world. `disconnectFromWorld`
# runs the client's own save screen first, so the server sees the quit a few
# seconds after the command; a dead control server also counts as left.
function Wait-ClientLeft {
	param([int]$Port, [int]$Seconds = 25)
	$deadline = (Get-Date).AddSeconds($Seconds)
	while ((Get-Date) -lt $deadline) {
		try {
			$obs = Invoke-TestCmd $Port (New-ObserveCmd 'left-check') 2000
			if ($obs.ok -and $obs.result.inGame -ne $true) { return $true }
		} catch {
			return $true
		}
		Start-Sleep -Milliseconds 500
	}
	return $false
}

# Horizontal distance between two traced/observed poses.
function Get-XzDistance {
	param($A, $B)
	return [Math]::Sqrt([Math]::Pow($A.x - $B.x, 2) + [Math]::Pow($A.z - $B.z, 2))
}

# The trace of the one connection opened after $Since (the newest when more
# than one exists); callers snapshot before a launch so exactly one is new.
function Get-FreshTrace {
	param([datetime]$Since)
	$files = @(Get-NewTraceFiles $traceDir $Since)
	if ($files.Count -eq 0) { return $null }
	return $files[$files.Count - 1]
}

# S13 (Шаг 19a): playerdata on the live stand.
function Invoke-S13 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$poseTol = [double]$Cfg.poseTolerance
	$rotTol = [double]$Cfg.rotationTolerance
	$saveDir = $OursSaveDir
	$configMode = Get-OursConfigMode

	$templateBefore = Get-TreeFingerprint $templateWorldDir
	$vanillaWorld = Join-Path $vanillaDir 'world'
	$vanillaBefore = Get-TreeFingerprint $vanillaWorld
	$script:s7Facts.Add("S13 save_dir: $saveDir")
	$script:s7Facts.Add("S13 config game_mode: $configMode; force_gamemode: '$OursForceGamemode'; autosave: $OursAutosaveTicks ticks")

	# --- first session: join, walk, turn, autosave while connected ----------
	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	if (-not $launchA.uuid) { throw 'S13: could not resolve Alice offline UUID' }
	$uuidBytes = ConvertTo-NetworkUuidBytes ([guid]::Parse($launchA.uuid))
	$playerFile = Get-PlayerDataPath $saveDir $launchA.uuid
	$entry1 = (Invoke-TestCmd $portA (New-ObserveCmd 's13-entry')).result
	$script:s7Facts.Add(("S13 entry: pos=({0},{1},{2}) yaw={3} pitch={4}" -f $entry1.pos.x, $entry1.pos.y, $entry1.pos.z, $entry1.rot.yaw, $entry1.rot.pitch))

	$null = Invoke-TestCmd $portA (New-KeyCmd 's13-walk-on' 'up' 'down')
	Start-Sleep -Milliseconds ([int]$Cfg.walkMs)
	$null = Invoke-TestCmd $portA (New-KeyCmd 's13-walk-off' 'up' 'up')
	$null = Invoke-TestCmd $portA (New-LookCmd 's13-look' ([int]$Cfg.lookDx) ([int]$Cfg.lookDy))
	Start-Sleep -Milliseconds 500
	$moved = (Invoke-TestCmd $portA (New-ObserveCmd 's13-moved')).result
	$walked = Get-XzDistance $moved.pos $entry1.pos
	Add-Check $Result 'S13: Alice moved and turned before the save' ($walked -gt 0.5 -and [Math]::Abs($moved.rot.yaw) -gt 1.0 -and [Math]::Abs($moved.rot.pitch) -gt 1.0) `
		("walked={0:N2} pos=({1},{2},{3}) yaw={4} pitch={5}" -f $walked, $moved.pos.x, $moved.pos.y, $moved.pos.z, $moved.rot.yaw, $moved.rot.pitch)
	$script:s7Facts.Add(("S13 moved: pos=({0},{1},{2}) yaw={3} pitch={4} walked={5:N2}" -f $moved.pos.x, $moved.pos.y, $moved.pos.z, $moved.rot.yaw, $moved.rot.pitch, $walked))

	# Autosave (interval 200 ticks): the file must appear while A is still
	# connected, and the server must still answer. The autosave of a shared
	# tick counter may fire while the walk is still going on, so the check
	# waits for a write strictly newer than the observation: by then Alice
	# stands still and the file has to carry the observed pose.
	$movedAt = Get-Date
	$autoSeen = Wait-FileNewer $playerFile $movedAt 30
	$alive = $false
	try { $alive = ((Invoke-TestCmd $portA (New-ObserveCmd 's13-autosave-alive') 3000).result.inGame -eq $true) } catch { }
	$autoFacts = $null
	if ($autoSeen) {
		$autoFacts = Get-PlayerNbtFacts $playerFile
	}
	$autoMatches = $false
	if ($autoFacts -and $autoFacts.pos) {
		$autoPose = [PSCustomObject]@{ x = $autoFacts.pos[0]; y = $autoFacts.pos[1]; z = $autoFacts.pos[2] }
		$autoMatches = ((Get-XzDistance $autoPose $moved.pos) -le $poseTol)
	}
	$autoText = ("file={0} exists, server alive={1}, pose matches the moved pose={2}" -f $playerFile, $alive, $autoMatches)
	if ($autoFacts) { $autoText += '; Pos=(' + ($autoFacts.pos -join ',') + ')' } else { $autoText += '; no facts' }
	Add-Check $Result 'S13 (3): autosave wrote the file while Alice was connected' ($autoSeen -and $alive -and $autoMatches) $autoText
	if ($autoFacts) { $script:s7Facts.Add(("S13 autosave: Pos=({0}) Rotation=({1}) Health={2} foodLevel={3} DataVersion={4} playerGameType={5}" -f ($autoFacts.pos -join ','), ($autoFacts.rotation -join ','), $autoFacts.health, $autoFacts.foodLevel, $autoFacts.dataVersion, $autoFacts.gameType)) }

	# --- quit: the same pose is left in the file ---------------------------
	$beforeQuit = (Invoke-TestCmd $portA (New-ObserveCmd 's13-before-quit')).result
	$quitAt = Get-Date
	$null = Invoke-TestCmd $portA (New-SessionCmd 's13-off' 'disconnect')
	$left = Wait-ClientLeft $portA 25
	$written = Wait-FileNewer $playerFile $quitAt 20
	Add-Check $Result 'S13: the quit wrote the player file' $written `
		("{0} (client left={1}, autosave {2} ticks)" -f $playerFile, $left, $OursAutosaveTicks)
	if (-not $written) { return }
	$saved = Get-PlayerNbtFacts $playerFile
	if (-not $saved.pos) { Add-Check $Result 'S13: the file carries Pos' $false 'no Pos tag'; return }
	$savedPose = [PSCustomObject]@{ x = $saved.pos[0]; y = $saved.pos[1]; z = $saved.pos[2] }
	$quitPose = [PSCustomObject]@{ x = $beforeQuit.pos.x; y = $beforeQuit.pos.y; z = $beforeQuit.pos.z }
	$posError = Get-XzDistance $savedPose $quitPose
	$yawError = [Math]::Abs([double]$saved.rotation[0] - [double]$beforeQuit.rot.yaw)
	$pitchError = [Math]::Abs([double]$saved.rotation[1] - [double]$beforeQuit.rot.pitch)
	Add-Check $Result 'S13: the saved pose and rotation match the session' ($posError -le $poseTol -and $yawError -le $rotTol -and $pitchError -le $rotTol) `
		("Pos file=({0},{1},{2}) observed=({3},{4},{5}) dxz={6:N3}; yaw file={7} observed={8} d={9:N3}; pitch file={10} observed={11} d={12:N3}; tolerances pose={13} rot={14}" -f `
			$saved.pos[0], $saved.pos[1], $saved.pos[2], $beforeQuit.pos.x, $beforeQuit.pos.y, $beforeQuit.pos.z, $posError, `
			$saved.rotation[0], $beforeQuit.rot.yaw, $yawError, $saved.rotation[1], $beforeQuit.rot.pitch, $pitchError, $poseTol, $rotTol)
	$fields = ("Pos=({0}) Rotation=({1}) Health={2} foodLevel={3} foodSaturationLevel={4} DataVersion={5} playerGameType={6} Dimension={7} OnGround={8}" -f `
		($saved.pos -join ','), ($saved.rotation -join ','), $saved.health, $saved.foodLevel, $saved.saturation, $saved.dataVersion, $saved.gameType, $saved.dimension, $saved.onGround)
	$script:s7Facts.Add("S13 saved file: $fields")
	Add-Check $Result 'S13: the file has the expected schema fields' ($saved.dataVersion -ne $null -and $saved.gameType -ne $null -and $saved.health -ne $null -and $saved.foodLevel -ne $null) $fields

	# (1) force_gamemode=true: make the file disagree, then check the join
	# takes the configured mode.
	Set-PlayerNbtInt $playerFile 'playerGameType' 2
	$patched = Get-PlayerNbtFacts $playerFile
	$script:s7Facts.Add("S13 force check: playerGameType patched to $($patched.gameType), configured mode $configMode")
	Start-Sleep -Seconds 2

	$rejoinAt = Get-Date
	$launchA2 = Start-Client $nickA $portA $rejoinAt
	Start-Sleep -Seconds 2
	$aTrace = Get-FreshTrace $rejoinAt
	if (-not $aTrace) { Add-Check $Result 'S13: the re-entry trace was captured' $false 'no fresh proxy trace'; return }
	$entry = Get-TracePlayerPosition $aTrace.FullName
	$rejoin = (Invoke-TestCmd $portA (New-ObserveCmd 's13-rejoin')).result
	$modeName = [string]$rejoin.gameMode
	$entryPos = if ($entry) { [PSCustomObject]@{ x = $entry.x; y = $entry.y; z = $entry.z } } else { $null }
	$entryError = if ($entryPos) { Get-XzDistance $entryPos $savedPose } else { [double]::PositiveInfinity }
	$entryYaw = if ($entry) { [Math]::Abs([double]$entry.yaw - [double]$saved.rotation[0]) } else { [double]::PositiveInfinity }
	$entryPitch = if ($entry) { [Math]::Abs([double]$entry.pitch - [double]$saved.rotation[1]) } else { [double]::PositiveInfinity }
	Add-Check $Result 'S13: the re-entry teleports to the saved pose and rotation' ($entry -ne $null -and $entryError -le 0.01 -and $entryYaw -le 0.01 -and $entryPitch -le 0.01) `
		("player_position=({0},{1},{2}) yaw={3} pitch={4}; saved=({5},{6},{7}) yaw={8} pitch={9}; dxz={10:N4}" -f `
			$(if ($entry) { $entry.x } else { 'none' }), $(if ($entry) { $entry.y } else { 'none' }), $(if ($entry) { $entry.z } else { 'none' }), `
			$(if ($entry) { $entry.yaw } else { 'none' }), $(if ($entry) { $entry.pitch } else { 'none' }), `
			$saved.pos[0], $saved.pos[1], $saved.pos[2], $saved.rotation[0], $saved.rotation[1], $entryError)
	$script:s7Facts.Add(("S13 re-entry: player_position=({0}) yaw={1} pitch={2}, client gameMode={3}" -f $(if ($entry) { "$($entry.x),$($entry.y),$($entry.z)" } else { 'none' }), $(if ($entry) { $entry.yaw } else { 'none' }), $(if ($entry) { $entry.pitch } else { 'none' }), $modeName))
	Add-Check $Result 'S13 (1, force_gamemode=true): the configured mode wins over the file' ($modeName -eq (ConvertTo-GameModeName $configMode)) `
		("client gameMode={0}, configured={1}, file playerGameType={2}" -f $modeName, (ConvertTo-GameModeName $configMode), $patched.gameType)

	# --- B joins later and sees A in the saved pose -------------------------
	$bWatermark = Get-Date
	$launchB = Start-Client $nickB $portB $bWatermark
	Start-Sleep -Seconds 2
	$bTrace = Get-FreshTrace $bWatermark
	if (-not $bTrace) { Add-Check $Result 'S13: the B trace was captured' $false 'no fresh proxy trace'; return }
	$bRows = Read-Trace $bTrace.FullName
	$spawn = Get-TraceAddEntityPos $bRows $uuidBytes
	$spawnError = if ($spawn) { Get-XzDistance ([PSCustomObject]@{ x = $spawn.x; y = $spawn.y; z = $spawn.z }) $savedPose } else { [double]::PositiveInfinity }
	Add-Check $Result 'S13: B sees A at the saved pose' ($spawn -ne $null -and $spawnError -le 0.05) `
		("add_entity seq={0} pos=({1},{2},{3}); saved=({4},{5},{6}); dxz={7:N3}" -f $spawn.seq, $(if ($spawn) { $spawn.x } else { 'none' }), $(if ($spawn) { $spawn.y } else { 'none' }), $(if ($spawn) { $spawn.z } else { 'none' }), $saved.pos[0], $saved.pos[1], $saved.pos[2], $spawnError)
	$script:s7Facts.Add(("S13 B add_entity: seq={0} pos=({1},{2},{3})" -f $(if ($spawn) { $spawn.seq } else { 'none' }), $(if ($spawn) { $spawn.x } else { 'none' }), $(if ($spawn) { $spawn.y } else { 'none' }), $(if ($spawn) { $spawn.z } else { 'none' })))

	# (5) autosave cost while two players are online. The tick only snapshots
	# and enqueues (`autosave queued`: save_us + players); the disk write is on
	# the writer thread. The tick phase lines are reported as context only:
	# `late_ms` is dominated by the OS wake-up delay and by chunk/entity batch
	# delivery when the clients join, not by the save.
	Start-Sleep -Seconds 12
	$autosaveLines = @(Select-String -LiteralPath $oursLog -Pattern 'autosave queued' -ErrorAction SilentlyContinue)
	$plainAutosave = @($autosaveLines | ForEach-Object { $_.Line -replace '\x1b\[[0-9;]*m', '' })
	$autosaves = @($plainAutosave | ForEach-Object {
		$u = [regex]::Match($_, 'save_us=(\d+)')
		$p = [regex]::Match($_, 'players=(\d+)')
		if ($u.Success -and $p.Success) {
			[pscustomobject]@{ us = [int]$u.Groups[1].Value; players = [int]$p.Groups[1].Value }
		}
	})
	$twoPlayer = @($autosaves | Where-Object { $_.players -ge 2 })
	$maxSaveUs = if ($autosaves.Count -gt 0) { [int](($autosaves | Measure-Object us -Maximum).Maximum) } else { -1 }
	$maxTwoUs = if ($twoPlayer.Count -gt 0) { [int](($twoPlayer | Measure-Object us -Maximum).Maximum) } else { -1 }
	# The measurement is wall clock, so the OS preempting the tick thread (the
	# runner shares the machine with two Java clients and the proxy) shows up
	# as a spike; the median is the honest typical cost, the max is reported.
	$medianTwoUs = if ($twoPlayer.Count -gt 0) { @($twoPlayer | Sort-Object us)[[int]($twoPlayer.Count / 2)].us } else { -1 }
	$queueFull = Select-String -LiteralPath $oursLog -Pattern 'player save queue is full' -Quiet -ErrorAction SilentlyContinue
	$phaseLines = @(Select-String -LiteralPath $oursLog -Pattern 'tick phases|tick woke late' -ErrorAction SilentlyContinue)
	# The tracing writer colours the field names (`late_ms\e[0m\e[2m=\e[0m80.1`),
	# so the SGR sequences are stripped before matching. The escape byte itself
	# must go too: `\[[0-9;]*m` alone leaves `\e` between the name and `=`, and
	# every value parsed as 0 (S13 r4/r5).
	$plainLines = @($phaseLines | ForEach-Object { $_.Line -replace '\x1b\[[0-9;]*m', '' })
	$lateValues = @($plainLines | ForEach-Object {
		$m = [regex]::Match($_, 'late_ms=([0-9.]+)')
		if ($m.Success) { [double]$m.Groups[1].Value }
	})
	$phaseTotals = @($plainLines | ForEach-Object {
		$m = [regex]::Match($_, 'phases_total_us=(\d+)')
		if ($m.Success) { [int]$m.Groups[1].Value }
	})
	$maxLate = if ($lateValues.Count -gt 0) { ($lateValues | Measure-Object -Maximum).Maximum } else { 0.0 }
	$maxPhase = if ($phaseTotals.Count -gt 0) { [int](($phaseTotals | Measure-Object -Maximum).Maximum) } else { 0 }
	$script:s7Facts.Add(("S13 (5) autosave: {0} queued, {1} with two players, tick-side save_us median={2}, max={3}, max over all={4} (budget 5000 us); phase/late lines={5}, max late_ms={6:N3}, max phases_total_us={7} (context)" -f $autosaveLines.Count, $twoPlayer.Count, $medianTwoUs, $maxTwoUs, $maxSaveUs, $phaseLines.Count, $maxLate, $maxPhase))
	Add-Check $Result 'S13 (5): the autosave only enqueues, the tick does no disk work' ($twoPlayer.Count -gt 0 -and $maxTwoUs -le 5000 -and -not $queueFull) `
		("autosave lines={0}, with two players={1}, tick-side save_us median={2}, max={3}, max over all={4} (budget 5000 us), queue full={5}; phase/late lines={6}, max phases_total_us={7} (context)" -f $autosaveLines.Count, $twoPlayer.Count, $medianTwoUs, $maxTwoUs, $maxSaveUs, $queueFull, $phaseLines.Count, $maxPhase)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's13-off2' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's13-offb' 'disconnect')
	Start-Sleep -Seconds 3

	# (2) corrupt file: the join falls back to the spawn with a warning.
	[IO.File]::WriteAllBytes($playerFile, [byte[]](1..16))
	$corruptAt = Get-Date
	$launchA3 = Start-Client $nickA $portA $corruptAt
	Start-Sleep -Seconds 2
	$corrupt = (Invoke-TestCmd $portA (New-ObserveCmd 's13-corrupt-entry')).result
	$spawnPose = [PSCustomObject]@{ x = $entry1.pos.x; y = $entry1.pos.y; z = $entry1.pos.z }
	$toSpawn = Get-XzDistance $corrupt.pos $spawnPose
	$toSaved = Get-XzDistance $corrupt.pos $savedPose
	$warned = Select-String -LiteralPath $oursLog -Pattern 'could not read the player file' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S13 (2): a corrupt file joins at the spawn with a warning' ($toSpawn -le 1.0 -and $toSaved -gt 3.0 -and $warned) `
		("entry=({0},{1},{2}) spawn=({3},{4},{5}) dxz_spawn={6:N2} dxz_saved={7:N2} warn={8}" -f `
			$corrupt.pos.x, $corrupt.pos.y, $corrupt.pos.z, $entry1.pos.x, $entry1.pos.y, $entry1.pos.z, $toSpawn, $toSaved, $warned)
	$script:s7Facts.Add(("S13 corrupt: entry=({0},{1},{2}) dxz_spawn={3:N2} dxz_saved={4:N2} warn={5}" -f $corrupt.pos.x, $corrupt.pos.y, $corrupt.pos.z, $toSpawn, $toSaved, $warned))
	$null = Invoke-TestCmd $portA (New-SessionCmd 's13-off3' 'disconnect')
	Start-Sleep -Seconds 3

	# --- template and vanilla world untouched ------------------------------
	$templateAfter = Get-TreeFingerprint $templateWorldDir
	$vanillaAfter = Get-TreeFingerprint $vanillaWorld
	$templateDiff = @(Compare-Object $templateBefore $templateAfter)
	$vanillaDiff = @(Compare-Object $vanillaBefore $vanillaAfter)
	Add-Check $Result 'S13: the world template is unchanged (SHA-256)' ($templateDiff.Count -eq 0) `
		("files={0}, changed={1}" -f $templateAfter.Count, $templateDiff.Count)
	Add-Check $Result 'S13: vanilla\world is unchanged (SHA-256)' ($vanillaDiff.Count -eq 0) `
		("files={0}, changed={1}" -f $vanillaAfter.Count, $vanillaDiff.Count)
	$script:s7Facts.Add(("S13 hashes: template files={0} changed={1}; vanilla world files={2} changed={3}" -f $templateAfter.Count, $templateDiff.Count, $vanillaAfter.Count, $vanillaDiff.Count))
}

# S13-stop (Шаг 19a): a graceful stop flushes the last snapshot.
function Invoke-S13Stop {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$poseTol = [double]$Cfg.poseTolerance
	$saveDir = $OursSaveDir

	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	if (-not $launchA.uuid) { throw 'S13 stop: could not resolve Alice offline UUID' }
	$playerFile = Get-PlayerDataPath $saveDir $launchA.uuid
	$null = Invoke-TestCmd $portA (New-KeyCmd 's13s-walk-on' 'up' 'down')
	Start-Sleep -Milliseconds 900
	$null = Invoke-TestCmd $portA (New-KeyCmd 's13s-walk-off' 'up' 'up')
	$null = Invoke-TestCmd $portA (New-LookCmd 's13s-look' 120 30)
	Start-Sleep -Milliseconds 500
	$last = (Invoke-TestCmd $portA (New-ObserveCmd 's13s-last')).result
	Start-Sleep -Seconds 2

	# The server stops on CTRL_CLOSE_EVENT: taskkill without /F posts the
	# window close to its console, which is the signal the server waits for.
	$stopAt = Get-Date
	$taskkill = & taskkill /PID $script:oursPid 2>&1 | Out-String
	$deadline = (Get-Date).AddSeconds(25)
	while ((Get-Date) -lt $deadline -and (Get-Process -Id $script:oursPid -ErrorAction SilentlyContinue)) {
		Start-Sleep -Milliseconds 300
	}
	$exited = -not (Get-Process -Id $script:oursPid -ErrorAction SilentlyContinue)
	$flushed = Select-String -LiteralPath $oursLog -Pattern 'player saves flushed' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S13 (4): the server stopped gracefully on the close signal' ($exited -and $flushed) `
		("exited={0} flushed line={1}; taskkill='{2}'" -f $exited, $flushed, $taskkill.Trim())
	if (-not $exited) {
		$script:s7Facts.Add('S13 stop: the close signal did not stop the server; no hard kill fallback was used for a flush check')
		return
	}
	$written = Wait-FileNewer $playerFile $stopAt 5
	$saved = if (Test-Path -LiteralPath $playerFile) { Get-PlayerNbtFacts $playerFile } else { $null }
	$stopPose = [PSCustomObject]@{ x = $last.pos.x; y = $last.pos.y; z = $last.pos.z }
	$savedPose = if ($saved -and $saved.pos) { [PSCustomObject]@{ x = $saved.pos[0]; y = $saved.pos[1]; z = $saved.pos[2] } } else { $null }
	$error = if ($savedPose) { Get-XzDistance $savedPose $stopPose } else { [double]::PositiveInfinity }
	Add-Check $Result 'S13 (4): the last snapshot survived the stop' ($written -and $saved -ne $null -and $error -le $poseTol) `
		("file newer than the stop={0}; saved Pos=({1}) last observed=({2},{3},{4}); dxz={5:N3}" -f $written, $(if ($saved) { $saved.pos -join ',' } else { 'none' }), $last.pos.x, $last.pos.y, $last.pos.z, $error)
	$script:s7Facts.Add(("S13 stop: file newer={0} saved=({1}) last=({2},{3},{4}) dxz={5:N3}" -f $written, $(if ($saved) { $saved.pos -join ',' } else { 'none' }), $last.pos.x, $last.pos.y, $last.pos.z, $error))
	$script:oursPid = $null
}

# S13-gamemode (Шаг 19a): force_gamemode=false lets the file decide.
function Invoke-S13Gamemode {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$saveDir = $OursSaveDir
	$configMode = Get-OursConfigMode

	# The server reads the player file during login, so the file must disagree
	# with the config (adventure 2 vs survival 0) *before* the client joins.
	# The file name comes from the offline UUID (Bob's file is in the same
	# directory after the s13 run, so "the only .dat" is not unique).
	$playerFile = Join-Path (Join-Path $saveDir 'players\data') (Get-OfflinePlayerFileName $nickA)
	if (-not (Test-Path -LiteralPath $playerFile)) {
		Add-Check $Result 'S13 (1, force_gamemode=false): the saved file exists' $false $playerFile
		return
	}
	Set-PlayerNbtInt $playerFile 'playerGameType' 2
	$fileFacts = Get-PlayerNbtFacts $playerFile

	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	if (-not $launchA.uuid) { throw 'S13 gamemode: could not resolve Alice offline UUID' }
	$aTrace = Get-FreshTrace $watermark
	if (-not $aTrace) { Add-Check $Result 'S13 gamemode: trace captured' $false 'no fresh proxy trace'; return }
	$gamemodeObs = (Invoke-TestCmd $portA (New-ObserveCmd 's13g-mode')).result
	$modeName = [string]$gamemodeObs.gameMode
	Add-Check $Result 'S13 (1, force_gamemode=false): the file mode wins' ($modeName -eq (ConvertTo-GameModeName ([int]$fileFacts.gameType)) -and $modeName -ne (ConvertTo-GameModeName $configMode)) `
		("client gameMode={0}, file playerGameType={1}, configured={2}" -f $modeName, $fileFacts.gameType, (ConvertTo-GameModeName $configMode))
	$script:s7Facts.Add(("S13 gamemode: client gameMode={0}, file mode={1}, configured={2}" -f $modeName, $fileFacts.gameType, (ConvertTo-GameModeName $configMode)))
	$null = Invoke-TestCmd $portA (New-SessionCmd 's13g-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# --- S16 (Шаг 23b): world-save restart and crash automation ---------------

function Get-S16BlockId {
	param([int]$Port, $Target, [string]$Id)
	$response = Invoke-TestCmd $Port (New-BlockCmd $Id ([int]$Target.x) ([int]$Target.y) ([int]$Target.z)) 4000
	if (-not $response.ok -or $response.result.inGame -ne $true) {
		throw "S16 block query failed for $($Target.name)"
	}
	return [string]$response.result.block.id
}

# Canonical rendering of a `block` command property map ("a=b,c=d", sorted),
# so the S17 expectation and the client answer compare as plain strings.
function Format-BlockProperties {
	param($Properties)
	if ($null -eq $Properties) { return '' }
	return (@($Properties.PSObject.Properties | ForEach-Object { "$($_.Name)=$($_.Value)" } | Sort-Object) -join ',')
}

# Step 24c: the mod's `block` command reports the block name and the property
# map but never a state id, so the id the vanilla run ended on is resolved
# through the generated reports/blocks.json (name + sorted properties -> id).
# The index is built once per run and cached.
$script:blockStateIndex = $null
function Resolve-BlockStateId {
	param([string]$Name, $Properties)
	if ($null -eq $script:blockStateIndex) {
		if (-not (Test-Path -LiteralPath $blocksReportPath)) { return $null }
		$report = Get-Content -LiteralPath $blocksReportPath -Raw | ConvertFrom-Json
		$index = @{}
		foreach ($blockProperty in $report.PSObject.Properties) {
			foreach ($state in @($blockProperty.Value.states)) {
				$key = '{0}[{1}]' -f $blockProperty.Name, (Format-BlockProperties $state.properties)
				$index[$key] = [int]$state.id
			}
		}
		$script:blockStateIndex = $index
	}
	$lookup = '{0}[{1}]' -f $Name, (Format-BlockProperties $Properties)
	return $script:blockStateIndex[$lookup]
}

function Wait-S16BlockId {
	param([int]$Port, $Target, [string]$Expected, [int]$Seconds = 10)
	$deadline = (Get-Date).AddSeconds($Seconds)
	$last = 'unread'
	while ((Get-Date) -lt $deadline) {
		try { $last = Get-S16BlockId $Port $Target ("s16-{0}-poll" -f $Target.name) } catch { }
		if ($last -eq $Expected) {
			return [PSCustomObject]@{ matched = $true; value = $last }
		}
		Start-Sleep -Milliseconds 150
	}
	return [PSCustomObject]@{ matched = $false; value = $last }
}

function Invoke-S16BreakTarget {
	param([int]$Port, $Target, $Result, [string]$Phase)
	$before = Get-S16BlockId $Port $Target ("$Phase-$($Target.name)-before")
	Add-Check $Result ("S16 {0}: {1} starts as {2}" -f $Phase, $Target.name, $Target.before) `
		($before -eq [string]$Target.before) ("block={0} at ({1},{2},{3})" -f $before, $Target.x, $Target.y, $Target.z)
	$reply = Invoke-TestCmd $Port (New-DigPacketCmd "$Phase-$($Target.name)-break" ([int]$Target.x) ([int]$Target.y) ([int]$Target.z) 1) 4000
	$after = Wait-S16BlockId $Port $Target ([string]$Target.after) 10
	Add-Check $Result ("S16 {0}: A breaks {1}" -f $Phase, $Target.name) `
		($reply.ok -and $after.matched) ("after={0}, expected={1}" -f $after.value, $Target.after)
	$script:s7Facts.Add(("S16 {0} break {1}: ({2},{3},{4}) {5}->{6}" -f `
			$Phase, $Target.name, $Target.x, $Target.y, $Target.z, $before, $after.value))
}

function Get-S16ChunkPath {
	param([string]$SaveDir, $Target)
	$cx = [int][Math]::Floor(([double]$Target.x) / 16.0)
	$cz = [int][Math]::Floor(([double]$Target.z) / 16.0)
	return Join-Path (Join-Path $SaveDir 'chunks') ("{0}.{1}.mrchunk" -f $cx, $cz)
}

function Test-S16MrChunk {
	param([string]$Path)
	if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
		return [PSCustomObject]@{ valid = $false; detail = 'missing' }
	}
	[byte[]]$bytes = [IO.File]::ReadAllBytes($Path)
	if ($bytes.Length -lt 21) {
		return [PSCustomObject]@{ valid = $false; detail = "short:$($bytes.Length)" }
	}
	$magic = [Text.Encoding]::ASCII.GetString($bytes, 0, 4)
	# Version 2 (step 34) stores calculated light; v2.1 (step 35) adds RLE, same
	# version byte. The checker must accept both, not only the old v1.
	if ($magic -ne 'MRSV' -or ($bytes[4] -ne 1 -and $bytes[4] -ne 2)) {
		return [PSCustomObject]@{ valid = $false; detail = "header:$magic/v$($bytes[4])" }
	}
	[uint64]$crc = 4294967295
	for ($i = 0; $i -lt ($bytes.Length - 4); $i++) {
		$crc = ($crc -bxor [uint64]$bytes[$i]) -band 0xffffffff
		for ($bit = 0; $bit -lt 8; $bit++) {
			if (($crc -band 1) -ne 0) {
				$crc = (($crc -shr 1) -bxor [uint64]3988292384) -band 4294967295
			} else {
				$crc = ($crc -shr 1) -band 4294967295
			}
		}
	}
	[uint32]$actual = [uint32](($crc -bxor 4294967295) -band 4294967295)
	[uint32]$stored = [BitConverter]::ToUInt32($bytes, $bytes.Length - 4)
	return [PSCustomObject]@{
		valid = ($actual -eq $stored)
		detail = ("bytes={0} crc={1:x8} stored={2:x8}" -f $bytes.Length, $actual, $stored)
	}
}

function Get-S16SaveAudit {
	param([string]$SaveDir)
	$chunkDir = Join-Path $SaveDir 'chunks'
	$files = if (Test-Path -LiteralPath $chunkDir) { @(Get-ChildItem -LiteralPath $chunkDir -File -Filter '*.mrchunk') } else { @() }
	$tmp = if (Test-Path -LiteralPath $chunkDir) { @(Get-ChildItem -LiteralPath $chunkDir -File -Filter '*.tmp') } else { @() }
	$bad = @()
	foreach ($file in $files) {
		$check = Test-S16MrChunk $file.FullName
		if (-not $check.valid) { $bad += ("{0}: {1}" -f $file.Name, $check.detail) }
	}
	return [PSCustomObject]@{ files = $files.Count; temporary = $tmp.Count; bad = $bad }
}

function Wait-S16DurableChunk {
	param([string]$Path, [datetime]$Since, [int]$Seconds = 20)
	$deadline = (Get-Date).AddSeconds($Seconds)
	while ((Get-Date) -lt $deadline) {
		if (Test-Path -LiteralPath $Path) {
			$item = Get-Item -LiteralPath $Path
			$check = Test-S16MrChunk $Path
			if ($item.LastWriteTime -gt $Since -and $check.valid) { return $check }
		}
		Start-Sleep -Milliseconds 200
	}
	return [PSCustomObject]@{ valid = $false; detail = 'no newer durable diff before timeout' }
}

function Add-S16ProtectionChecks {
	param($Result, $TemplateBefore, $VanillaBefore, [string]$Phase)
	$templateAfter = Get-TreeFingerprint $templateWorldDir
	$vanillaWorld = Join-Path $vanillaDir 'world'
	$vanillaAfter = Get-TreeFingerprint $vanillaWorld
	$templateDiff = @(Compare-Object $TemplateBefore $templateAfter)
	$vanillaDiff = @(Compare-Object $VanillaBefore $vanillaAfter)
	Add-Check $Result "S16 $Phase`: template v3 SHA-256 is unchanged" ($templateDiff.Count -eq 0) `
		("files={0} changed={1}" -f $templateAfter.Count, $templateDiff.Count)
	Add-Check $Result "S16 $Phase`: vanilla\world SHA-256 is unchanged" ($vanillaDiff.Count -eq 0) `
		("files={0} changed={1}" -f $vanillaAfter.Count, $vanillaDiff.Count)
}

function Start-S16Pair {
	param($Cfg)
	$null = Start-Client ([string]$Cfg.playerA) ([int]$Cfg.controlPortA) (Get-Date)
	$null = Start-Client ([string]$Cfg.playerB) ([int]$Cfg.controlPortB) (Get-Date)
	$null = Wait-ObserverChunksStable ([int]$Cfg.controlPortB) 30
}

function Stop-S16Clients {
	param($Cfg)
	Stop-ClientByName ([string]$Cfg.playerA)
	Stop-ClientByName ([string]$Cfg.playerB)
	Start-Sleep -Seconds 2
}

function Add-S16RestartBlockChecks {
	param($Cfg, $Result, $Targets, [string]$Phase)
	foreach ($target in @($Targets)) {
		$a = Get-S16BlockId ([int]$Cfg.controlPortA) $target ("$Phase-a-$($target.name)")
		$b = Get-S16BlockId ([int]$Cfg.controlPortB) $target ("$Phase-b-$($target.name)")
		$pass = ($a -eq [string]$target.after -and $b -eq [string]$target.after)
		Add-Check $Result ("S16 {0}: A and late B see {1} persisted" -f $Phase, $target.name) $pass `
			("A={0} B={1} expected={2}" -f $a, $b, $target.after)
	}
}

function Invoke-S16a {
	param($Cfg, $Result)
	if ($isVanilla) { throw 'S16a targets our world-save implementation' }
	$templateBefore = Get-TreeFingerprint $templateWorldDir
	$vanillaBefore = Get-TreeFingerprint (Join-Path $vanillaDir 'world')
	$configHash = (Get-FileHash -LiteralPath $script:oursConfig -Algorithm SHA256).Hash
	$null = Start-Client ([string]$Cfg.playerA) ([int]$Cfg.controlPortA) (Get-Date)
	$null = Wait-ObserverChunksStable ([int]$Cfg.controlPortA) 30
	$mode = (Invoke-TestCmd ([int]$Cfg.controlPortA) (New-ObserveCmd 's16a-mode')).result.gameMode
	Add-Check $Result 'S16a: A is in creative' ($mode -eq 'creative') "mode=$mode"
	foreach ($target in @($Cfg.targets)) {
		Invoke-S16BreakTarget ([int]$Cfg.controlPortA) $target $Result 'a'
	}

	$stopped = Stop-OursServer -Mode graceful -TimeoutSec 30
	$log = [string]$stopped.log
	$worldFlushed = Select-String -LiteralPath $log -Pattern 'final world save flushed' -Quiet -ErrorAction SilentlyContinue
	$writerStopped = Select-String -LiteralPath $log -Pattern 'world-save writer stopped' -Quiet -ErrorAction SilentlyContinue
	$playersFlushed = Select-String -LiteralPath $log -Pattern 'player saves flushed' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S16a: graceful stop exits 0 and flushes world before shutdown' `
		($stopped.exited -and $stopped.exitCode -eq 0 -and $worldFlushed -and $writerStopped -and $playersFlushed) `
		("exited={0} exitCode={1} world={2} writer={3} players={4} log={5}" -f `
			$stopped.exited, $stopped.exitCode, $worldFlushed, $writerStopped, $playersFlushed, $log)
	Stop-S16Clients $Cfg
	$null = Restart-OursServer
	$configHashAfter = (Get-FileHash -LiteralPath $script:oursConfig -Algorithm SHA256).Hash
	Add-Check $Result 'S16a: restart reuses the exact same config/save_dir' ($configHash -eq $configHashAfter) `
		("config sha before={0} after={1} save_dir={2}" -f $configHash, $configHashAfter, $OursSaveDir)
	Start-S16Pair $Cfg
	Add-S16RestartBlockChecks $Cfg $Result $Cfg.targets 'a'
	$audit = Get-S16SaveAudit $OursSaveDir
	Add-Check $Result 'S16a: every diff has a valid CRC and no .tmp remains' `
		($audit.files -gt 0 -and $audit.bad.Count -eq 0 -and $audit.temporary -eq 0) `
		("files={0} bad={1} tmp={2}" -f $audit.files, ($audit.bad -join '; '), $audit.temporary)
	Add-S16ProtectionChecks $Result $templateBefore $vanillaBefore 'a'
	try { $null = Invoke-TestCmd ([int]$Cfg.controlPortA) (New-SessionCmd 's16a-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd ([int]$Cfg.controlPortB) (New-SessionCmd 's16a-off-b' 'disconnect') } catch { }
}

function Invoke-S16b {
	param($Cfg, $Result)
	if ($isVanilla) { throw 'S16b targets our world-save implementation' }
	$templateBefore = Get-TreeFingerprint $templateWorldDir
	$vanillaBefore = Get-TreeFingerprint (Join-Path $vanillaDir 'world')
	$configHash = (Get-FileHash -LiteralPath $script:oursConfig -Algorithm SHA256).Hash
	$null = Start-Client ([string]$Cfg.playerA) ([int]$Cfg.controlPortA) (Get-Date)
	$null = Wait-ObserverChunksStable ([int]$Cfg.controlPortA) 30
	$mode = (Invoke-TestCmd ([int]$Cfg.controlPortA) (New-ObserveCmd 's16b-mode')).result.gameMode
	Add-Check $Result 'S16b: A is in creative' ($mode -eq 'creative') "mode=$mode"

	$durableTarget = $Cfg.beforeAutosave
	$breakAt = Get-Date
	Invoke-S16BreakTarget ([int]$Cfg.controlPortA) $durableTarget $Result 'b-durable'
	# Explicitly wait longer than one configured world-autosave period, then
	# demand a newer checksummed file; `world autosave queued` alone is not a
	# durability signal.
	Start-Sleep -Milliseconds (($OursWorldAutosaveTicks * 50) + 500)
	$chunkPath = Get-S16ChunkPath $OursSaveDir $durableTarget
	$durable = Wait-S16DurableChunk $chunkPath $breakAt 20
	Add-Check $Result 'S16b: the pre-kill edit reached an atomic CRC-valid autosave' $durable.valid `
		("path={0} {1}" -f $chunkPath, $durable.detail)

	$lateTarget = $Cfg.afterAutosave
	Invoke-S16BreakTarget ([int]$Cfg.controlPortA) $lateTarget $Result 'b-late'
	$stopped = Stop-OursServer -Mode hard -TimeoutSec 15
	$hardLog = [string]$stopped.log
	$gracefulMarker = Select-String -LiteralPath $hardLog -Pattern 'final world save flushed' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S16b: server was hard-killed without shutdown flush' (-not $gracefulMarker) `
		("exit={0} final-flush-line={1} log={2}" -f $stopped.exitCode, $gracefulMarker, $hardLog)
	Stop-S16Clients $Cfg
	$auditAfterKill = Get-S16SaveAudit $OursSaveDir
	Add-Check $Result 'S16b: hard kill left no corrupt or temporary diff files' `
		($auditAfterKill.files -gt 0 -and $auditAfterKill.bad.Count -eq 0 -and $auditAfterKill.temporary -eq 0) `
		("files={0} bad={1} tmp={2}" -f $auditAfterKill.files, ($auditAfterKill.bad -join '; '), $auditAfterKill.temporary)

	$null = Restart-OursServer
	$configHashAfter = (Get-FileHash -LiteralPath $script:oursConfig -Algorithm SHA256).Hash
	Add-Check $Result 'S16b: crash restart reuses the exact same config/save_dir' ($configHash -eq $configHashAfter) `
		("config sha before={0} after={1}" -f $configHash, $configHashAfter)
	Start-S16Pair $Cfg
	Add-S16RestartBlockChecks $Cfg $Result @($durableTarget) 'b-durable'
	$aLate = Get-S16BlockId ([int]$Cfg.controlPortA) $lateTarget 's16b-late-a'
	$bLate = Get-S16BlockId ([int]$Cfg.controlPortB) $lateTarget 's16b-late-b'
	$allowed = @([string]$lateTarget.before, [string]$lateTarget.after)
	Add-Check $Result 'S16b: the post-autosave edit is either saved or rolled back consistently' `
		($aLate -eq $bLate -and $allowed -contains $aLate) `
		("A={0} B={1} allowed={2}" -f $aLate, $bLate, ($allowed -join ','))
	$auditAfterRestart = Get-S16SaveAudit $OursSaveDir
	$damagedWarning = Select-String -LiteralPath $script:oursLog -Pattern 'damaged chunk diff|checksum' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S16b: restart reads every diff without CRC/format warnings' `
		($auditAfterRestart.bad.Count -eq 0 -and $auditAfterRestart.temporary -eq 0 -and -not $damagedWarning) `
		("bad={0} tmp={1} warning={2}" -f ($auditAfterRestart.bad -join '; '), $auditAfterRestart.temporary, $damagedWarning)
	Add-S16ProtectionChecks $Result $templateBefore $vanillaBefore 'b'
	try { $null = Invoke-TestCmd ([int]$Cfg.controlPortA) (New-SessionCmd 's16b-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd ([int]$Cfg.controlPortB) (New-SessionCmd 's16b-off-b' 'disconnect') } catch { }
}

# --- S17 (Шаг 23d): vanilla placement/inventory trace only -----------------

function Invoke-S17 {
	param($Cfg, $Result)
	# Step 23d collected the vanilla rows; step 24c replays the same cases
	# against our server and compares the answers. The scenario file carries
	# the block name, property set and state id measured from the vanilla trace
	# (docs/BLOCK-PLACING.md, section 24.0/24c), so the same assertions run on
	# both targets.
	$ours = -not $isVanilla
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$prefix = if ($ours) { 'S17 ours' } else { 'S17' }
	if ($ours -and -not $OursDevGeometry) {
		Add-Check $Result 'S17 ours: the fixture blocks reached our store' $false `
			'pass -OursDevGeometry <file>: the runner writes the s17 setblock/fill commands before start'
		return
	}
	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	$playable = Wait-ClientPlayable $portA 60
	Add-Check $Result 'S17: the loading screen is gone before the cases' $playable.playable `
		("mouse grabbed after {0} read(s), inGame={1}" -f $playable.reads, $(if ($null -ne $playable.last) { $playable.last.inGame } else { 'none' }))
	if ($ours) {
		# Our server has no console: creative mode comes from the generated
		# config (-OursGameMode 1) and the fixtures from -OursDevGeometry.
		$mode = (Invoke-TestCmd $portA (New-ObserveCmd 's17-mode')).result.gameMode
		Add-Check $Result 'S17 ours: A is in creative' ($mode -eq 'creative') "mode=$mode"
		# Live creative-inventory path of 24a: the mod's `creative` command ends
		# in handleCreativeModeItemAdd (a genuine set_creative_mode_slot), the
		# number key then sends set_carried_item. The server has to keep both.
		$menu = (Invoke-TestCmd $portA (New-CreativeCmd 's17-menu-add' 'minecraft:glass' 43 1)).result
		$null = Invoke-TestCmd $portA (New-KeyCmd 's17-menu-select' 'hotbar8' 'tap')
		Start-Sleep -Milliseconds 400
		$menuHeld = (Invoke-TestCmd $portA (New-ObserveCmd 's17-menu-held')).result
		Add-Check $Result 'S17 ours: creative menu add + hotbar key select glass' `
			([string]$menuHeld.heldItem -eq 'minecraft:glass' -and [int]$menuHeld.selectedSlot -eq 7) `
			("slot={0} item={1} menu={2}" -f $menuHeld.selectedSlot, $menuHeld.heldItem, ($menu | ConvertTo-Json -Compress))
	} else {
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
		}
	}
	Start-Sleep -Seconds 2

	$caseFacts = New-Object System.Collections.ArrayList
	foreach ($case in @($Cfg.cases)) {
		$name = [string]$case.name
		$source = @($case.source)
		$support = @($case.support)
		$dest = @($case.dest)
		$stand = @($case.stand)
		$initialId = ([string]$case.initial -split '\[')[0]

		# Every case owns unique coordinates, so its wire rows can be attributed
		# without comparing independent A/B clocks.
		if (-not $ours) {
			Invoke-VanillaConsole ("setblock {0} {1} {2} {3}" -f $source[0], $source[1], $source[2], $case.sourceBlock) | Out-Null
			Invoke-VanillaConsole ("setblock {0} {1} {2} minecraft:stone" -f $support[0], $support[1], $support[2]) | Out-Null
			Invoke-VanillaConsole ("setblock {0} {1} {2} {3}" -f $dest[0], $dest[1], $dest[2], $case.initial) | Out-Null
			Invoke-VanillaConsole ("setblock {0} {1} {2} minecraft:stone" -f $dest[0], ([int]$dest[1] - 1), $dest[2]) | Out-Null
			if ($case.surface) {
				Invoke-VanillaConsole ("setblock {0} {1} {2} {3}" -f $dest[0], ([int]$dest[1] - 1), $dest[2], ([string]$case.surface)) | Out-Null
				Invoke-VanillaConsole ("setblock {0} {1} {2} {3}" -f $dest[0], $dest[1], $dest[2], $case.initial) | Out-Null
			}
			Invoke-VanillaConsole ("fill {0} 200 {1} {2} 200 {3} minecraft:stone" -f `
				([int][Math]::Floor([double]$stand[0]) - 1), ([int][Math]::Floor([double]$stand[2]) - 1), `
				([int][Math]::Floor([double]$stand[0]) + 1), ([int][Math]::Floor([double]$stand[2]) + 1)) | Out-Null
		}
		Start-Sleep -Milliseconds 400

		# Creative pick-block is the real key path; its trace must prove whether
		# the client emitted set_creative_mode_slot.
		if ($ours) {
			$null = Invoke-TestCmd $portA (New-TpCmd "s17-$name-pick-tp" `
					([double]$source[0] + 0.5) ([double]$source[1] + 1.0) ([double]$source[2] + 0.5) 0.0 90.0)
		} else {
			$pickTp = [string]::Format($inv, "tp {0} {1} {2} {3} 0 90", $nickA, `
				([double]$source[0] + 0.5), ([double]$source[1] + 1.0), ([double]$source[2] + 0.5))
			Invoke-VanillaConsole $pickTp | Out-Null
		}
		Start-Sleep -Milliseconds 350
		$pickAim = (Invoke-TestCmd $portA (New-ObserveCmd "s17-$name-pick-aim")).result
		$pickAimed = ($pickAim.hitType -eq 'BLOCK' -and $null -ne $pickAim.hitBlock -and `
			[int]$pickAim.hitBlock.x -eq [int]$source[0] -and [int]$pickAim.hitBlock.y -eq [int]$source[1] -and `
			[int]$pickAim.hitBlock.z -eq [int]$source[2])
		Add-Check $Result "S17 $name`: pick crosshair reaches the source" $pickAimed `
			("hit={0} ({1},{2},{3})" -f $pickAim.hitType, $pickAim.hitBlock.x, $pickAim.hitBlock.y, $pickAim.hitBlock.z)
		if ($pickAimed) { $null = Invoke-TestCmd $portA (New-KeyCmd "s17-$name-pick" 'pick' 'tap') }
		Start-Sleep -Milliseconds 400
		$held = (Invoke-TestCmd $portA (New-ObserveCmd "s17-$name-held")).result
		Add-Check $Result "S17 $name`: creative pick selects the expected item" `
			([string]$held.heldItem -eq [string]$case.item) `
			("slot={0} held={1} count={2}" -f $held.selectedSlot, $held.heldItem, $held.heldCount)

		if ($case.occupyWithB -eq $true) {
			if ($ours) {
				# Every cast needs its own parentheses: in argument position
				# PowerShell otherwise swallows `[double]$x[0]` into one literal
				# word (observed 18.11.2026: the tp went out with garbage args).
				$null = Invoke-TestCmd $portB (New-TpCmd "s17-$name-b-tp" `
						(([double]$dest[0]) + 0.5) ([double]$dest[1]) (([double]$dest[2]) + 0.5) 0.0 0.0)
			} else {
				$bTp = [string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickB, `
					([double]$dest[0] + 0.5), [double]$dest[1], ([double]$dest[2] + 0.5))
				Invoke-VanillaConsole $bTp | Out-Null
			}
			Start-Sleep -Milliseconds 300
		}
		if ($ours) {
			$null = Invoke-TestCmd $portA (New-TpCmd "s17-$name-place-tp" `
					([double]$stand[0]) ([double]$stand[1]) ([double]$stand[2]) ([double]$stand[3]) ([double]$stand[4]))
		} else {
			$placeTp = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $nickA, `
				[double]$stand[0], [double]$stand[1], [double]$stand[2], [double]$stand[3], [double]$stand[4])
			Invoke-VanillaConsole $placeTp | Out-Null
		}
		Start-Sleep -Milliseconds 400
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd "s17-$name-place-aim")).result
		# Where the crosshair lands is itself traced behaviour:
		# - a normal case stops on the support or, when the destination is a
		#   targetable replaceable block (short grass, S17
		#   `replace-short-grass`), on the destination cell;
		# - the occupied case stops on the player standing in the cell, so the
		#   client sends `interact` and never asks the server to place;
		# - the out-of-range case is a MISS, so the client sends `use_item`.
		# SOURCE: 2026-11-18_s17-vanilla-step23-r2 — `placeHit` ENTITY / MISS,
		# serverbound interact 2 + use_item 2, use_item_on 12.
		$aimAtSupport = ($null -ne $aim.hitBlock -and `
			[int]$aim.hitBlock.x -eq [int]$support[0] -and [int]$aim.hitBlock.y -eq [int]$support[1] -and `
			[int]$aim.hitBlock.z -eq [int]$support[2])
		$aimAtDest = ($null -ne $aim.hitBlock -and `
			[int]$aim.hitBlock.x -eq [int]$dest[0] -and [int]$aim.hitBlock.y -eq [int]$dest[1] -and `
			[int]$aim.hitBlock.z -eq [int]$dest[2])
		if ($case.occupyWithB) {
			Add-Check $Result ("{0} {1}: the crosshair stops on the occupying player" -f $prefix, $name) `
				($aim.hitType -eq 'ENTITY') ("hit={0} expected=ENTITY" -f $aim.hitType)
		} elseif ($case.outOfRange) {
			Add-Check $Result ("{0} {1}: the crosshair misses beyond the creative reach" -f $prefix, $name) `
				($aim.hitType -eq 'MISS') ("hit={0} expected=MISS" -f $aim.hitType)
		} else {
			$placeAimed = ($aim.hitType -eq 'BLOCK' -and ($aimAtSupport -or $aimAtDest))
			Add-Check $Result ("{0} {1}: crosshair reaches the clicked cell before the click" -f $prefix, $name) $placeAimed `
				("hit={0} ({1},{2},{3}) support=({4},{5},{6}) dest=({7},{8},{9})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, `
					$aim.hitBlock.z, $support[0], $support[1], $support[2], $dest[0], $dest[1], $dest[2])
		}
		$preA = Get-S16BlockId $portA ([PSCustomObject]@{ name=$name; x=$dest[0]; y=$dest[1]; z=$dest[2] }) "s17-$name-pre-a"
		$preB = Get-S16BlockId $portB ([PSCustomObject]@{ name=$name; x=$dest[0]; y=$dest[1]; z=$dest[2] }) "s17-$name-pre-b"
		Add-Check $Result "S17 $name`: A and B see the prepared destination" `
			($preA -eq $initialId -and $preB -eq $initialId) ("A={0} B={1} expected={2}" -f $preA, $preB, $initialId)
		$null = Invoke-TestCmd $portA (New-KeyCmd "s17-$name-use" 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
		$postAResult = (Invoke-TestCmd $portA (New-BlockCmd "s17-$name-post-a" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$postBResult = (Invoke-TestCmd $portB (New-BlockCmd "s17-$name-post-b" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$postA = [string]$postAResult.block.id
		$postB = [string]$postBResult.block.id
		Add-Check $Result ("{0} {1}: placement outcome is visible to A and B" -f $prefix, $name) `
			($postA -eq [string]$case.expectBlock -and $postB -eq [string]$case.expectBlock) `
			("A={0} B={1} expected={2}" -f $postA, $postB, $case.expectBlock)
		$propsA = Format-BlockProperties $postAResult.block.properties
		$propsB = Format-BlockProperties $postBResult.block.properties
		$propsExpected = Format-BlockProperties $case.expectProps
		Add-Check $Result ("{0} {1}: client properties match the vanilla state" -f $prefix, $name) `
			($propsA -eq $propsExpected -and $propsB -eq $propsExpected) `
			("A=[{0}] B=[{1}] expected=[{2}]" -f $propsA, $propsB, $propsExpected)
		# Byte-exact wire rows and the final state id are the two acceptance
		# criteria agreed with the owner (BLOCK-PLACING.md §8.5).
		$stateA = Resolve-BlockStateId $postA $postAResult.block.properties
		$stateB = Resolve-BlockStateId $postB $postBResult.block.properties
		$expectState = [int]$case.expectState
		Add-Check $Result ("{0} {1}: final state id matches vanilla" -f $prefix, $name) `
			($null -ne $stateA -and $null -ne $stateB -and [int]$stateA -eq $expectState -and [int]$stateB -eq $expectState) `
			("A={0} B={1} expected={2} ({3}[{4}])" -f $stateA, $stateB, $expectState, $postA, $propsA)

		$caseFacts.Add([PSCustomObject]@{
			name = $name; source = @($source); support = @($support); destination = @($dest)
			item = [string]$case.item; selectedSlot = $held.selectedSlot; heldCount = $held.heldCount
			pickHit = $pickAim.hitBlock; placeHit = $aim.hitBlock
			beforeA = $preA; beforeB = $preB; afterA = $postA; afterB = $postB
			expectedState = $expectState; stateA = $stateA; stateB = $stateB
			propertiesA = $postAResult.block.properties; propertiesB = $postBResult.block.properties
			occupied = [bool]$case.occupyWithB; outOfRange = [bool]$case.outOfRange
		}) | Out-Null
		if ($case.occupyWithB -eq $true) {
			if ($ours) {
				$null = Invoke-TestCmd $portB (New-TpCmd "s17-$name-b-back" 96.5 145.0 -31.5 0.0 0.0)
			} else {
				Invoke-VanillaConsole ("tp {0} 96.5 145 -31.5 0 0" -f $nickB) | Out-Null
			}
		}
	}

	Start-Sleep -Seconds 1
	# Disconnect both clients before the trace is read. While they stay
	# connected the two vanilla clients keep streaming entity/rotation packets
	# into the trace, so a full-file read never converges (observed 18.11.2026:
	# the conn traces grew to ~300 MB during post-processing and the run
	# stalled for >35 min). Disconnecting first bounds the trace.
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's17-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's17-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:(set_creative_mode_slot|use_item_on)'
	$bTrace = if ($aTrace) { @($files | Where-Object { $_.FullName -ne $aTrace.FullName } | Select-Object -First 1) } else { $null }
	$packetNames = @(
		'minecraft:pick_item_from_block', 'minecraft:set_carried_item', 'minecraft:set_creative_mode_slot',
		'minecraft:use_item_on', 'minecraft:use_item', 'minecraft:interact',
		'minecraft:block_update', 'minecraft:block_changed_ack', 'minecraft:section_blocks_update',
		'minecraft:container_set_content', 'minecraft:container_set_slot', 'minecraft:set_held_slot',
		'minecraft:set_cursor_item', 'minecraft:level_event', 'minecraft:sound'
	)
	$wire = New-Object System.Collections.ArrayList
	foreach ($trace in @($aTrace, $bTrace)) {
		if ($null -eq $trace) { continue }
		foreach ($row in @(Read-TraceMatches $trace.FullName $packetNames)) {
			$wire.Add([PSCustomObject]@{
				trace = $trace.Name; seq = [int]$row.seq; ms = [double]$row.read_ms
				state = [string]$row.state; dir = [string]$row.dir; id = [int]$row.id
				name = [string]$row.name; b64 = [string]$row.b64
			}) | Out-Null
		}
	}
	$pickRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:pick_item_from_block' })
	$creativeRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:set_creative_mode_slot' })
	$useRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and ($_.name -eq 'minecraft:use_item_on' -or $_.name -eq 'minecraft:use_item') })
	$placeRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:use_item_on' })
	$askedCases = @($caseFacts | Where-Object { -not $_.occupied -and -not $_.outOfRange })
	Add-Check $Result ("{0}: creative pick sends pick_item_from_block" -f $prefix) ($pickRows.Count -gt 0) "count=$($pickRows.Count)"
	Add-Check $Result ("{0}: the trace carries use_item_on/use_item placements" -f $prefix) ($useRows.Count -gt 0) "count=$($useRows.Count)"
	# The two negative cases never ask the server to place (`interact` on the
	# occupying player, `use_item` on a miss), so the placement packets are
	# exactly the other cases — the same 12/2/2 split as the vanilla r2 trace.
	Add-Check $Result ("{0}: only the in-range cases ask the server to place" -f $prefix) `
		($placeRows.Count -eq $askedCases.Count) ("use_item_on={0} expected={1}" -f $placeRows.Count, $askedCases.Count)
	Add-Info $Result ("{0}: no set_creative_mode_slot in the pick-block flow (observed, not required)" -f $prefix) `
		("set_creative_mode_slot={0} set_carried_item={1}" -f $creativeRows.Count,
			@($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:set_carried_item' }).Count)

	$playerFile = $null
	$inventory = @()
	$selectedItemSlot = $null
	if ($ours) {
		# No console save-all on our server: the inventory in our own player
		# file is checked by S18 after the graceful stop, and 24d covers the
		# hotbar round trip.
		$script:s7Facts.Add('S17 ours: no save-all; the player-file hotbar is covered by S18/24d')
	} else {
		Invoke-VanillaConsole 'save-all flush' | Out-Null
		Start-Sleep -Seconds 2
		$playerFile = Join-Path (Join-Path $script:activeWorldDir 'players\data') (Get-OfflinePlayerFileName $nickA)
		if (Test-Path -LiteralPath $playerFile) {
			$playerDoc = Read-PlayerNbt $playerFile
			$selectedItemSlot = $playerDoc.root['SelectedItemSlot']
			$inventory = @($playerDoc.root['Inventory'])
		}
		Add-Check $Result 'S17: vanilla playerdata contains the creative inventory' `
			($inventory.Count -gt 0) ("file={0} selected={1} inventory entries={2}" -f $playerFile, $selectedItemSlot, $inventory.Count)
	}

	$artifact = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		target = $Target
		cases = @($caseFacts)
		wire = @($wire)
		playerdata = [PSCustomObject]@{ path = $playerFile; selectedItemSlot = $selectedItemSlot; inventory = @($inventory) }
	}
	$artifactPath = Join-Path $traceDir 's17-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S17 artifact: $artifactPath")
}

# --- S18 (step 24c): placed blocks survive a graceful stop and restart ------
# Reuses the S16a harness (graceful stop, same save_dir, restart, both clients
# rejoin) with blocks placed through the live mod path: the `creative` command
# fills a hotbar slot, the number key selects it, `use` sends use_item_on.
function Invoke-S18 {
	param($Cfg, $Result)
	if ($isVanilla) { throw 'S18 targets our world-save implementation' }
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S18: the fixture blocks reached our store' $false `
			'pass -OursDevGeometry <file>: the runner writes the s18 setblock/fill commands before start'
		return
	}
	if (-not $OursSaveDir) {
		Add-Check $Result 'S18: a persistent save_dir is configured' $false 'pass -OursSaveDir <dir>'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs

	$launchA = Start-Client $nickA $portA (Get-Date)
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	$mode = (Invoke-TestCmd $portA (New-ObserveCmd 's18-mode')).result.gameMode
	Add-Check $Result 'S18: A is in creative' ($mode -eq 'creative') "mode=$mode"

	$index = 0
	foreach ($case in @($Cfg.placements)) {
		$name = [string]$case.name
		$support = @($case.support)
		$dest = @($case.dest)
		$stand = @($case.stand)
		$menuSlot = 36 + $index
		$add = (Invoke-TestCmd $portA (New-CreativeCmd "s18-$name-add" ([string]$case.item) $menuSlot 1)).result
		Start-Sleep -Milliseconds 250
		$null = Invoke-TestCmd $portA (New-KeyCmd "s18-$name-key" ("hotbar{0}" -f ($index + 1)) 'tap')
		$null = Invoke-TestCmd $portA (New-TpCmd "s18-$name-tp" `
				([double]$stand[0]) ([double]$stand[1]) ([double]$stand[2]) ([double]$stand[3]) ([double]$stand[4]))
		Start-Sleep -Milliseconds 500
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd "s18-$name-aim")).result
		$aimed = ($aim.hitType -eq 'BLOCK' -and $null -ne $aim.hitBlock -and `
			[int]$aim.hitBlock.x -eq [int]$support[0] -and [int]$aim.hitBlock.y -eq [int]$support[1] -and `
			[int]$aim.hitBlock.z -eq [int]$support[2])
		Add-Check $Result ("S18 {0}: A aims at the support" -f $name) $aimed `
			("hit={0} ({1},{2},{3})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, $aim.hitBlock.z)
		if (-not $aimed) { $index++; continue }
		$held = (Invoke-TestCmd $portA (New-ObserveCmd "s18-$name-held")).result
		Add-Check $Result ("S18 {0}: the creative menu item is held" -f $name) `
			([string]$held.heldItem -eq [string]$case.item) `
			("slot={0} held={1} menu={2}" -f $held.selectedSlot, $held.heldItem, ($add | ConvertTo-Json -Compress))
		$null = Invoke-TestCmd $portA (New-KeyCmd "s18-$name-use" 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
		$postA = (Invoke-TestCmd $portA (New-BlockCmd "s18-$name-post-a" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$postB = (Invoke-TestCmd $portB (New-BlockCmd "s18-$name-post-b" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$expectedProps = Format-BlockProperties $case.expectProps
		Add-Check $Result ("S18 {0}: the placed state is visible to A and B" -f $name) `
			([string]$postA.block.id -eq [string]$case.expectBlock -and [string]$postB.block.id -eq [string]$case.expectBlock) `
			("A={0} B={1} expected={2}" -f $postA.block.id, $postB.block.id, $case.expectBlock)
		$stateA = Resolve-BlockStateId ([string]$postA.block.id) $postA.block.properties
		$stateB = Resolve-BlockStateId ([string]$postB.block.id) $postB.block.properties
		Add-Check $Result ("S18 {0}: final state id matches vanilla" -f $name) `
			([int]$case.expectState -eq [int]$stateA -and [int]$case.expectState -eq [int]$stateB) `
			("A={0} B={1} expected={2}" -f $stateA, $stateB, $case.expectState)
		Add-Check $Result ("S18 {0}: client properties match the vanilla state" -f $name) `
			((Format-BlockProperties $postA.block.properties) -eq $expectedProps -and `
				(Format-BlockProperties $postB.block.properties) -eq $expectedProps) `
			("A=[{0}] B=[{1}] expected=[{2}]" -f (Format-BlockProperties $postA.block.properties), `
				(Format-BlockProperties $postB.block.properties), $expectedProps)
		$index++
	}

	# Graceful stop with the S16a markers, then a restart on the same save_dir.
	$stopped = Stop-OursServer -Mode graceful -TimeoutSec 30
	$log = [string]$stopped.log
	$worldFlushed = Select-String -LiteralPath $log -Pattern 'final world save flushed' -Quiet -ErrorAction SilentlyContinue
	$playersFlushed = Select-String -LiteralPath $log -Pattern 'player saves flushed' -Quiet -ErrorAction SilentlyContinue
	Add-Check $Result 'S18: graceful stop flushed the world and the players' `
		($stopped.exited -and $stopped.exitCode -eq 0 -and $worldFlushed -and $playersFlushed) `
		("exited={0} exitCode={1} world={2} players={3} log={4}" -f $stopped.exited, $stopped.exitCode, $worldFlushed, $playersFlushed, $log)

	# 24d live: the hotbar of A reached our own player file.
	$playerFile = Join-Path (Join-Path $OursSaveDir 'players\data') (Get-OfflinePlayerFileName $nickA)
	$entries = @()
	if (Test-Path -LiteralPath $playerFile) {
		$doc = Read-PlayerNbt $playerFile
		$entries = @($doc.root['Inventory'])
	}
	$slot = 0
	foreach ($case in @($Cfg.placements)) {
		$entry = @($entries | Where-Object { $null -ne $_['Slot'] -and [int]$_['Slot'] -eq $slot })
		Add-Check $Result ("S18 {0}: our player file keeps hotbar slot {1}" -f $case.name, $slot) `
			($entry.Count -eq 1 -and [string]$entry[0]['id'] -eq [string]$case.item -and [int]$entry[0]['count'] -eq 1) `
			("file={0} slot={1} entry={2}" -f $playerFile, $slot, ($entry | ConvertTo-Json -Compress -Depth 4))
		$slot++
	}

	Stop-S16Clients $Cfg
	# The fixture must not be re-applied on the restart: dev geometry lives in
	# memory only and every start applies it after the save is loaded, so the
	# destinations would go back to `initial` and the check would read air
	# (proved by generation 1: 2026-11-18_s18-ours-step24-r1). Generation 2
	# gets the same config with a platform-only geometry file.
	$restartGeometry = Join-Path $RunDir 'dev-geometry-restart.txt'
	(Get-PlacementGeometry $Cfg -PlatformOnly) | Set-Content -LiteralPath $restartGeometry -Encoding utf8
	$restartConfig = Join-Path $RunDir 'server-ours-restart.toml'
	$restartGeometryPath = $restartGeometry -replace '\\', '/'
	$configText = Get-Content -LiteralPath $script:oursConfig -Raw
	$configText = $configText -replace '(?m)^dev_geometry\s*=.*$', "dev_geometry = `"$restartGeometryPath`""
	Set-Content -LiteralPath $restartConfig -Value $configText -Encoding utf8
	$script:oursConfig = $restartConfig
	Add-Check $Result 'S18: the restart geometry keeps only the stand floor' `
		(@(Get-Content -LiteralPath $restartGeometry).Count -gt 0 -and `
			@(Get-Content -LiteralPath $restartGeometry | Where-Object { $_ -like 'setblock*' }).Count -eq 0) `
		("lines={0} setblock={1}" -f @(Get-Content -LiteralPath $restartGeometry).Count, `
			@(Get-Content -LiteralPath $restartGeometry | Where-Object { $_ -like 'setblock*' }).Count)
	$null = Restart-OursServer
	Start-S16Pair $Cfg
	foreach ($case in @($Cfg.placements)) {
		$name = [string]$case.name
		$dest = @($case.dest)
		$afterA = (Invoke-TestCmd $portA (New-BlockCmd "s18-$name-restart-a" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$afterB = (Invoke-TestCmd $portB (New-BlockCmd "s18-$name-restart-b" ([int]$dest[0]) ([int]$dest[1]) ([int]$dest[2]))).result
		$expectedProps = Format-BlockProperties $case.expectProps
		Add-Check $Result ("S18 {0}: the placed block survived the restart" -f $name) `
			([string]$afterA.block.id -eq [string]$case.expectBlock -and [string]$afterB.block.id -eq [string]$case.expectBlock -and `
				(Format-BlockProperties $afterA.block.properties) -eq $expectedProps -and `
				(Format-BlockProperties $afterB.block.properties) -eq $expectedProps) `
			("A={0}[{1}] B={2}[{3}] expected={4}[{5}]" -f $afterA.block.id, (Format-BlockProperties $afterA.block.properties), `
				$afterB.block.id, (Format-BlockProperties $afterB.block.properties), $case.expectBlock, $expectedProps)
	}
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's18-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's18-off-b' 'disconnect') } catch { }
	$script:s7Facts.Add(("S18: placed {0} blocks, graceful stop, restart on {1}" -f @($Cfg.placements).Count, $OursSaveDir))
}

# --- S24a (Шаг 24.0a/e): creative-menu item add and hotbar selection --------
# Vanilla-only data collection: the real creative-inventory path
# (`creative` -> MultiPlayerGameMode.handleCreativeModeItemAdd ->
# serverbound set_creative_mode_slot) plus hotbar changes through the number
# keys and the mouse wheel. No server code is touched; the artifact carries the
# wire rows for the offline table builder.
function Invoke-S24a {
	param($Cfg, $Result)
	if (-not $isVanilla) { throw 'S24a is a vanilla trace scenario; no server implementation exists yet' }
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$watermark = Get-Date
	$launchA = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Start-Sleep -Seconds 2

	# Every menu add targets a distinct hotbar slot (inventory menu 36..44) and
	# is then selected through the number-key path, so one trace shows both
	# set_creative_mode_slot and set_carried_item.
	$menuFacts = New-Object System.Collections.ArrayList
	foreach ($entry in @($Cfg.menu)) {
		$item = [string]$entry.item
		$slot = [int]$entry.slot
		$add = Invoke-TestCmd $portA (New-CreativeCmd ("s24a-add-{0}" -f $slot) $item $slot)
		Start-Sleep -Milliseconds 350
		$obs = (Invoke-TestCmd $portA (New-ObserveCmd ("s24a-add-{0}-obs" -f $slot))).result
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s24a-key-{0}" -f $slot) ("hotbar" + ($slot - 35)) 'tap')
		Start-Sleep -Milliseconds 300
		$after = (Invoke-TestCmd $portA (New-ObserveCmd ("s24a-key-{0}-obs" -f $slot))).result
		$slotId = $null
		foreach ($h in @($obs.hotbar)) { if ([int]$h.slot -eq ($slot - 36)) { $slotId = [string]$h.id } }
		Add-Check $Result ("S24a menu add {0} -> hotbar slot {1}" -f $item, ($slot - 36)) `
			([string]$obs.hotbar[($slot - 36)].id -eq $item) `
			("add.ok={0} hotbarSlot={1} held={2} count={3} selected={4}" -f `
				$add.ok, ($slot - 36), $obs.heldItem, $obs.heldCount, $after.selectedSlot)
		$menuFacts.Add([PSCustomObject]@{
			item = $item; slot = $slot; hotbarIndex = ($slot - 36); addOk = [bool]$add.ok
			hotbarSlotId = $slotId; heldItem = [string]$obs.heldItem; heldCount = $obs.heldCount
			selectedAfterKey = [int]$after.selectedSlot; hotbar = @($obs.hotbar)
		}) | Out-Null
	}

	# Selection changes: number key then wheel ticks, recording the observed
	# selected slot after each so the trace can be tied to a known state.
	$slotFacts = New-Object System.Collections.ArrayList
	foreach ($op in @($Cfg.slotOps)) {
		$id = "s24a-op-$($slotFacts.Count)"
		if ([string]$op.op -eq 'key') {
			$n = [int]$op.value
			$null = Invoke-TestCmd $portA (New-KeyCmd $id ("hotbar" + $n) 'tap')
		} else {
			$null = Invoke-TestCmd $portA (New-ScrollCmd $id ([double]$op.value))
		}
		Start-Sleep -Milliseconds 300
		$obs = (Invoke-TestCmd $portA (New-ObserveCmd ($id + '-obs'))).result
		$slotFacts.Add([PSCustomObject]@{
			op = [string]$op.op; value = $op.value; selectedSlot = [int]$obs.selectedSlot
			heldItem = [string]$obs.heldItem
		}) | Out-Null
	}
	Add-Info $Result 'S24a the hotbar selection follows the wheel and the number keys' `
		(($slotFacts | ForEach-Object { "$($_.op)=$($_.value):$($_.selectedSlot)" }) -join ', ')

	Start-Sleep -Seconds 1
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's24a-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's24a-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:set_creative_mode_slot'
	$packetNames = @(
		'minecraft:set_creative_mode_slot', 'minecraft:set_carried_item',
		'minecraft:container_set_slot', 'minecraft:container_set_content',
		'minecraft:container_set_data', 'minecraft:set_held_slot', 'minecraft:set_cursor_item'
	)
	$wire = New-Object System.Collections.ArrayList
	if ($aTrace) {
		foreach ($row in @(Read-TraceMatches $aTrace.FullName $packetNames)) {
			$wire.Add([PSCustomObject]@{
				trace = $aTrace.Name; seq = [int]$row.seq; ms = [double]$row.read_ms
				state = [string]$row.state; dir = [string]$row.dir; id = [int]$row.id
				name = [string]$row.name; b64 = [string]$row.b64
			}) | Out-Null
		}
	}
	$creativeRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:set_creative_mode_slot' })
	$carriedRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:set_carried_item' })
	Add-Check $Result 'S24a the creative-menu path sends set_creative_mode_slot' ($creativeRows.Count -ge $menuFacts.Count) `
		("count={0} menu={1}" -f $creativeRows.Count, $menuFacts.Count)
	Add-Check $Result 'S24a hotbar selection sends set_carried_item' ($carriedRows.Count -gt 0) `
		("count={0}" -f $carriedRows.Count)

	Invoke-VanillaConsole 'save-all flush' | Out-Null
	Start-Sleep -Seconds 2
	$playerFile = Join-Path (Join-Path $script:activeWorldDir 'players\data') (Get-OfflinePlayerFileName $nickA)
	$inventory = @()
	$selectedItemSlot = $null
	if (Test-Path -LiteralPath $playerFile) {
		$playerDoc = Read-PlayerNbt $playerFile
		$selectedItemSlot = $playerDoc.root['SelectedItemSlot']
		$inventory = @($playerDoc.root['Inventory'])
	}
	$artifact = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		menu = @($menuFacts)
		slotOps = @($slotFacts)
		wire = @($wire)
		playerdata = [PSCustomObject]@{ path = $playerFile; selectedItemSlot = $selectedItemSlot; inventory = @($inventory) }
	}
	$artifactPath = Join-Path $traceDir 's24a-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S24a artifact: $artifactPath")
}

# --- S24b (Шаг 24.0b/c/d): placement limits, light, stairs shapes -----------
# Vanilla-only data collection. The reach boundary, the player-own-cell refusal
# and the waterlogged stair go through the real client use path (`use`); the
# stair-shape variants are built with the vanilla server's own `setblock`, so
# the "neighbours -> shape" rule comes from the game and not from our guesses.
# No server code is touched; the artifact carries the wire rows (including
# light_update) for the offline table builder.
function Invoke-S24b {
	param($Cfg, $Result)
	if (-not $isVanilla) { throw 'S24b is a vanilla trace scenario; no server implementation exists yet' }
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Invoke-VanillaConsole 'forceload add 60 -60 260 10' | Out-Null
	Start-Sleep -Seconds 2

	$facts = New-Object System.Collections.ArrayList
	# One real client use against a block face: give the item, teleport, confirm
	# the crosshair, tap use, read the destination cell. `$Stand` is feet+rot.
	function Invoke-S24bUse {
		param([string]$Id, $Stand, $Yaw, $Pitch, [string]$Item, [int]$Tx, [int]$Ty, [int]$Tz)
		Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $nickA, `
			[double]$Stand[0], [double]$Stand[1], [double]$Stand[2], [double]$Yaw, [double]$Pitch)) | Out-Null
		Start-Sleep -Milliseconds 350
		$null = Invoke-TestCmd $portA (New-CreativeCmd ("$Id-item") $Item 36)
		Start-Sleep -Milliseconds 250
		$null = Invoke-TestCmd $portA (New-KeyCmd ("$Id-sel") 'hotbar1' 'tap')
		Start-Sleep -Milliseconds 350
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd ("$Id-aim"))).result
		$pre = (Invoke-TestCmd $portA (New-BlockCmd ("$Id-pre") $Tx $Ty $Tz)).result
		$null = Invoke-TestCmd $portA (New-KeyCmd ("$Id-use") 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
		$post = (Invoke-TestCmd $portA (New-BlockCmd ("$Id-post") $Tx $Ty $Tz)).result
		return [PSCustomObject]@{
			aim = $aim; before = [string]$pre.block.id; after = [string]$post.block.id
			waterlogged = [bool]$post.block.waterlogged; properties = $post.block.properties
		}
	}

	# 24.0b: the reach boundary. A two-high wall at x=W, z=-40; the eye ray runs
	# along -X at y=202.62 and hits the east face of (W,202,-40) at x=W+1, so the
	# eye-to-face distance is exactly D. One distinct wall per distance, so a
	# close success cannot mask a farther miss.
	foreach ($d in @(4.5, 5.0, 5.5, 6.0)) {
		$w = 80 + [int](($d - 4.5) * 40)
		$standX = $w + 1 + $d
		Invoke-VanillaConsole ("fill {0} 200 -41 {1} 200 -39 minecraft:stone" -f ($w + 1), ($w + 11)) | Out-Null
		Invoke-VanillaConsole ("setblock {0} 201 -40 minecraft:stone" -f $w) | Out-Null
		Invoke-VanillaConsole ("setblock {0} 202 -40 minecraft:stone" -f $w) | Out-Null
		Invoke-VanillaConsole ("setblock {0} 202 -40 minecraft:air" -f ($w + 1)) | Out-Null
		Start-Sleep -Milliseconds 350
		$r = Invoke-S24bUse ("s24b-reach$d") @($standX, 201, -39.5) 90 0 'minecraft:stone' ($w + 1) 202 -40
		$hit = ($r.aim.hitType -eq 'BLOCK' -and [int]$r.aim.hitBlock.x -eq $w -and `
			[int]$r.aim.hitBlock.y -eq 202 -and [int]$r.aim.hitBlock.z -eq -40)
		Add-Check $Result ("S24b reach {0}: crosshair reaches the wall face" -f $d) $hit `
			("hit={0} ({1},{2},{3})" -f $r.aim.hitType, $r.aim.hitBlock.x, $r.aim.hitBlock.y, $r.aim.hitBlock.z)
		$facts.Add([PSCustomObject]@{
			kind = 'reach'; distance = $d; wall = $w; stand = @($standX, 201, -39.5)
			target = @(($w + 1), 202, -40); hitType = [string]$r.aim.hitType; hit = $r.aim.hitBlock
			before = $r.before; after = $r.after; properties = $r.properties
		}) | Out-Null
	}

	# 24.0b: place into the player's own cell. Looking straight down, the target
	# cell above the hit block is always the one the player occupies.
	Invoke-VanillaConsole 'fill 179 200 -41 181 200 -39 minecraft:stone' | Out-Null
	Start-Sleep -Milliseconds 300
	$own = Invoke-S24bUse 's24b-own' @(180.5, 201, -40.5) 0 90 'minecraft:stone' 180 201 -41
	Add-Check $Result "S24b own cell: vanilla refuses to place into the player's own block" `
		($own.after -eq 'minecraft:air') `
		("hit={0} ({1},{2},{3}) before={4} after={5}" -f $own.aim.hitType, $own.aim.hitBlock.x, `
			$own.aim.hitBlock.y, $own.aim.hitBlock.z, $own.before, $own.after)
	$facts.Add([PSCustomObject]@{
		kind = 'ownCell'; stand = @(180.5, 201, -40.5); target = @(180, 201, -41)
		hitType = [string]$own.aim.hitType; hit = $own.aim.hitBlock; before = $own.before; after = $own.after
	}) | Out-Null

	# 24.0c: a light-emitting block (torch) placed by the client, so the server
	# has a reason to send light_update; the plain stone placements above are the
	# no-change control.
	Invoke-VanillaConsole 'fill 169 200 -41 171 200 -37 minecraft:stone' | Out-Null
	Invoke-VanillaConsole 'setblock 170 201 -40 minecraft:stone' | Out-Null
	Invoke-VanillaConsole 'setblock 170 202 -40 minecraft:air' | Out-Null
	Start-Sleep -Milliseconds 300
	$torch = Invoke-S24bUse 's24b-torch' @(170.5, 201, -37.5) 180 17.2 'minecraft:torch' 170 202 -40
	Add-Check $Result 'S24b light: the client places the torch' `
		($torch.after -eq 'minecraft:torch') ("hit={0} after={1}" -f $torch.aim.hitType, $torch.after)
	$facts.Add([PSCustomObject]@{
		kind = 'light'; stand = @(170.5, 201, -37.5); target = @(170, 202, -40)
		hitType = [string]$torch.aim.hitType; hit = $torch.aim.hitBlock; before = $torch.before; after = $torch.after
	}) | Out-Null

	# 24.0d: waterlogged. A water source sits in the destination cell; the
	# vanilla server's own placement rule has to set waterlogged=true.
	Invoke-VanillaConsole 'fill 229 200 -41 231 200 -37 minecraft:stone' | Out-Null
	Invoke-VanillaConsole 'setblock 230 201 -40 minecraft:stone' | Out-Null
	Invoke-VanillaConsole 'setblock 230 202 -40 minecraft:water' | Out-Null
	Start-Sleep -Milliseconds 300
	$wet = Invoke-S24bUse 's24b-water' @(230.5, 201, -37.5) 180 17.2 'minecraft:oak_stairs' 230 202 -40
	Add-Check $Result 'S24b waterlogged: a stair placed into water becomes waterlogged' `
		($wet.waterlogged -eq $true) ("after={0} waterlogged={1} props={2}" -f $wet.after, $wet.waterlogged, ($wet.properties | ConvertTo-Json -Compress))
	$facts.Add([PSCustomObject]@{
		kind = 'waterlogged'; stand = @(230.5, 201, -37.5); target = @(230, 202, -40)
		hitType = [string]$wet.aim.hitType; hit = $wet.aim.hitBlock; before = $wet.before; after = $wet.after
		waterlogged = $wet.waterlogged; properties = $wet.properties
	}) | Out-Null

	# 24.0d: stairs shape from neighbours. The base stair faces east and stays in
	# place; the shape rule compares a stair in FRONT (relative to facing) and
	# BEHIND, so the neighbours must have perpendicular facings to move off
	# `straight`. Each variant clears the two neighbour cells, plants its own
	# neighbours and reads the base stair's shape.
	Invoke-VanillaConsole 'fill 199 200 -41 205 200 -38 minecraft:stone' | Out-Null
	Invoke-VanillaConsole 'setblock 200 201 -40 minecraft:oak_stairs[facing=east]' | Out-Null
	Start-Sleep -Milliseconds 400
	$stairShapes = New-Object System.Collections.ArrayList
	$variants = @(
		@{ call = 'lone'; neighbours = @() },
		@{ call = 'behind_north'; neighbours = @(@(199, -40, 'north')) },
		@{ call = 'behind_south'; neighbours = @(@(199, -40, 'south')) },
		@{ call = 'front_north'; neighbours = @(@(201, -40, 'north')) },
		@{ call = 'front_south'; neighbours = @(@(201, -40, 'south')) },
		@{ call = 'front_north_behind_north'; neighbours = @(@(201, -40, 'north'), @(199, -40, 'north')) }
	)
	for ($i = 0; $i -lt $variants.Count; $i++) {
		$v = $variants[$i]
		Invoke-VanillaConsole 'setblock 199 201 -40 minecraft:air' | Out-Null
		Invoke-VanillaConsole 'setblock 201 201 -40 minecraft:air' | Out-Null
		foreach ($nb in @($v.neighbours)) {
			Invoke-VanillaConsole ("setblock {0} 201 -40 minecraft:oak_stairs[facing={1}]" -f $nb[0], $nb[2]) | Out-Null
		}
		Start-Sleep -Milliseconds 400
		$base = (Invoke-TestCmd $portA (New-BlockCmd ("s24b-stair-$i") 200 201 -40)).result
		$back = (Invoke-TestCmd $portA (New-BlockCmd ("s24b-stair-$i-b") 199 201 -40)).result
		$front = (Invoke-TestCmd $portA (New-BlockCmd ("s24b-stair-$i-f") 201 201 -40)).result
		$stairShapes.Add([PSCustomObject]@{
			step = [string]$v.call; neighbours = @($v.neighbours)
			baseShape = [string]$base.block.properties.shape
			baseProps = $base.block.properties
			backShape = [string]$back.block.properties.shape
			frontShape = [string]$front.block.properties.shape
		}) | Out-Null
	}
	$centerStraight = [string]$stairShapes[0].baseShape
	Add-Check $Result 'S24b stairs: a lone stair is straight (baseline for the neighbour table)' `
		($centerStraight -eq 'straight') ("lone shape={0}" -f $centerStraight)
	$moved = @($stairShapes | Where-Object { $_.baseShape -ne 'straight' })
	Add-Check $Result 'S24b stairs: a perpendicular neighbour moves the base off straight (inner/outer)' `
		($moved.Count -gt 0) (($stairShapes | ForEach-Object { "$($_.step)=$($_.baseShape)" }) -join ', ')
	$facts.Add([PSCustomObject]@{
		kind = 'stairs'; baseFacing = 'east'; base = @(200, 201, -40); variants = @($stairShapes)
	}) | Out-Null

	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's24b-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's24b-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:(use_item_on|set_creative_mode_slot)'
	$bTrace = if ($aTrace) { @($files | Where-Object { $_.FullName -ne $aTrace.FullName } | Select-Object -First 1) } else { $null }
	$packetNames = @(
		'minecraft:use_item_on', 'minecraft:use_item', 'minecraft:set_creative_mode_slot', 'minecraft:set_carried_item',
		'minecraft:block_update', 'minecraft:block_changed_ack', 'minecraft:light_update', 'minecraft:section_blocks_update',
		'minecraft:container_set_slot', 'minecraft:container_set_content', 'minecraft:set_held_slot', 'minecraft:set_cursor_item',
		'minecraft:level_event', 'minecraft:sound'
	)
	$wire = New-Object System.Collections.ArrayList
	foreach ($trace in @($aTrace, $bTrace)) {
		if ($null -eq $trace) { continue }
		foreach ($row in @(Read-TraceMatches $trace.FullName $packetNames)) {
			$wire.Add([PSCustomObject]@{
				trace = $trace.Name; seq = [int]$row.seq; ms = [double]$row.read_ms
				state = [string]$row.state; dir = [string]$row.dir; id = [int]$row.id
				name = [string]$row.name; b64 = [string]$row.b64
			}) | Out-Null
		}
	}
	$useRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:use_item_on' })
	$lightRows = @($wire | Where-Object { $_.name -eq 'minecraft:light_update' })
	$ackRows = @($wire | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:block_changed_ack' })
	Add-Check $Result 'S24b: vanilla trace carries use_item_on placements' ($useRows.Count -gt 0) "count=$($useRows.Count)"
	Add-Check $Result 'S24b layer: block_changed_ack answers every use_item_on' ($ackRows.Count -ge $useRows.Count) `
		("use={0} ack={1}" -f $useRows.Count, $ackRows.Count)
	$script:s24bLightRows = $lightRows
	Add-Info $Result 'S24b light: light_update occurrences recorded (data only)' `
		("light_update={0}" -f $lightRows.Count)

	$artifact = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		facts = @($facts)
		wire = @($wire)
		lightUpdateCount = $lightRows.Count
	}
	$artifactPath = Join-Path $traceDir 's24b-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S24b artifact: $artifactPath")
}

# --- S26b (Step 26b): stair shapes, trapdoor placement and interaction ------
# The scenario file carries one static fixture (vanilla builds it over its
# console after the forceload, our server from -OursDevGeometry at startup)
# and 37 cases. Every case teleports A to a hand-traced stand, checks the
# crosshair on the traced block, pre-reads each fixture cell against
# `initial`, taps use (`taps` times for the trapdoor toggles) and reads the
# cells back. Vanilla run r1 fills `expect`/`expectMid` with the states below;
# run r2 replays them and our server must produce the same strings
# (name + sorted properties, resolved to a state id by the same report
# Resolve-BlockStateId uses). The samples artifact keeps the per-case states
# and the wire rows for the neighbour-announce rules.
function Invoke-S26b {
	param($Cfg, $Result)
	$ours = -not $isVanilla
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$prefix = if ($ours) { 'S26b ours' } else { 'S26b' }
	if ($ours -and -not $OursDevGeometry) {
		Add-Check $Result 'S26b ours: the fixture blocks reached our store' $false `
			'pass -OursDevGeometry <file>: the runner writes the s26b commands before start'
		return
	}
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	$playable = Wait-ClientPlayable $portA 60
	Add-Check $Result 'S26b: the loading screen is gone before the cases' $playable.playable `
		("mouse grabbed after {0} read(s), inGame={1}" -f $playable.reads, $(if ($null -ne $playable.last) { $playable.last.inGame } else { 'none' }))
	if ($ours) {
		$mode = (Invoke-TestCmd $portA (New-ObserveCmd 's26b-mode')).result.gameMode
		Add-Check $Result 'S26b ours: A is in creative' ($mode -eq 'creative') "mode=$mode"
	} else {
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
		Set-VanillaGamerule 'spawn_mobs' 'false'
		# The `t-water` fixture cell is water; the template biome is cold enough
		# that random ticks turn it to ice between runs (vanilla r4: `minecraft:ice`
		# instead of `minecraft:water[level=0]`). No random ticks, no freezing.
		Set-VanillaGamerule 'random_tick_speed' '0'
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
		}
		Start-Sleep -Seconds 2
		foreach ($cmd in @($Cfg.geometry)) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2
	}
	Start-Sleep -Seconds 1
	if ($ours -and @($Cfg.cases).Count -gt 0) {
		# Our fixture is pre-applied at startup, so the actor gets no console
		# settle time; warm the first case's chunk stream or its very first
		# crosshair check is a cold-load MISS (the ray falls through unloaded
		# terrain and ends far below the traced block).
		$warm = @($Cfg.cases)[0].stand
		$null = Invoke-TestCmd $portA (New-TpCmd 's26b-warmup' `
			([double]$warm[0]) ([double]$warm[1]) ([double]$warm[2]) ([double]$warm[3]) ([double]$warm[4]))
		Start-Sleep -Milliseconds 1200
	}

	# A block as the scenario file spells it: name plus the sorted property
	# map (air/water/stone carry no properties).
	function Format-S26bCell {
		param($Block)
		$props = Format-BlockProperties $Block.properties
		if ($props) { return ('{0}[{1}]' -f $Block.id, $props) }
		return [string]$Block.id
	}
	function Read-S26bCells {
		param([string]$Tag, $CellKeys)
		$state = [ordered]@{}
		foreach ($key in @($CellKeys)) {
			$xyz = @($key -split ',')
			$b = (Invoke-TestCmd $portA (New-BlockCmd ("s26b-$Tag-$key") `
				([int]$xyz[0]) ([int]$xyz[1]) ([int]$xyz[2]))).result.block
			$state[$key] = Format-S26bCell $b
		}
		return $state
	}
	function Compare-S26bState {
		param($Actual, $ExpectedMap, $Label)
		$bad = New-Object System.Collections.ArrayList
		foreach ($key in @($ExpectedMap.PSObject.Properties.Name)) {
			$want = [string]$ExpectedMap.$key
			$got = [string]$Actual[$key]
			if ($got -ne $want) { $bad.Add("$Label $key`: got=$got want=$want") | Out-Null }
		}
		return $bad
	}

	$caseFacts = New-Object System.Collections.ArrayList
	foreach ($case in @($Cfg.cases)) {
		$name = [string]$case.name
		$stand = @($case.stand)
		$hit = @($case.hit)
		$reads = @($case.reads)
		$taps = [int]$case.taps
		if ($taps -lt 1) { $taps = 1 }

		# One stand per case (feet + yaw/pitch); the item goes to hotbar1,
		# the empty-hand toggles select hotbar2, which no case ever fills.
		if ($ours) {
			$null = Invoke-TestCmd $portA (New-TpCmd "s26b-$name-tp" `
				([double]$stand[0]) ([double]$stand[1]) ([double]$stand[2]) ([double]$stand[3]) ([double]$stand[4]))
		} else {
			$tp = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $nickA, `
				[double]$stand[0], [double]$stand[1], [double]$stand[2], [double]$stand[3], [double]$stand[4])
			Invoke-VanillaConsole $tp | Out-Null
		}
		Start-Sleep -Milliseconds 400
		if ($null -eq $case.item) {
			$null = Invoke-TestCmd $portA (New-KeyCmd "s26b-$name-sel" 'hotbar2' 'tap')
		} else {
			$null = Invoke-TestCmd $portA (New-CreativeCmd ("s26b-$name-item") $case.item 36)
			$null = Invoke-TestCmd $portA (New-KeyCmd "s26b-$name-sel" 'hotbar1' 'tap')
		}
		Start-Sleep -Milliseconds 300

		# The traced ray must stop on the block the case was built against:
		# a miss here means the fixture or the aim is wrong, not the rules.
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd "s26b-$name-aim")).result
		$aimed = ($aim.hitType -eq 'BLOCK' -and $null -ne $aim.hitBlock -and
			[int]$aim.hitBlock.x -eq [int]$hit[0] -and [int]$aim.hitBlock.y -eq [int]$hit[1] -and
			[int]$aim.hitBlock.z -eq [int]$hit[2])
		Add-Check $Result ("{0} {1}: crosshair stops on the traced block" -f $prefix, $name) $aimed `
			("hit={0} ({1},{2},{3}) expected=({4},{5},{6})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, `
				$aim.hitBlock.z, $hit[0], $hit[1], $hit[2])

		# The pre-read validates the fixture itself before the click.
		$pre = Read-S26bCells "$name-pre" $reads
		$preBad = Compare-S26bState $pre $case.initial 'pre'
		Add-Check $Result ("{0} {1}: fixture matches the scenario file" -f $prefix, $name) ($preBad.Count -eq 0) `
			($preBad -join '; ')

		$null = Invoke-TestCmd $portA (New-KeyCmd "s26b-$name-use1" 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
		$after1 = Read-S26bCells "$name-post1" $reads
		$after2 = $null
		if ($taps -ge 2) {
			$null = Invoke-TestCmd $portA (New-KeyCmd "s26b-$name-use2" 'use' 'tap' 100)
			Start-Sleep -Milliseconds $settle
			$after2 = Read-S26bCells "$name-post2" $reads
		}
		$final = if ($null -ne $after2) { $after2 } else { $after1 }

		if ($null -ne $case.expect) {
			$bad = Compare-S26bState $final $case.expect 'post'
			Add-Check $Result ("{0} {1}: final state matches vanilla" -f $prefix, $name) ($bad.Count -eq 0) `
				($bad -join '; ')
			if ($taps -ge 2 -and $null -ne $case.expectMid) {
				$badMid = Compare-S26bState $after1 $case.expectMid 'mid'
				Add-Check $Result ("{0} {1}: first-tap state matches vanilla" -f $prefix, $name) ($badMid.Count -eq 0) `
					($badMid -join '; ')
			}
		} else {
			# r1 material: the actual states are recorded so expect can be
			# filled from this run; the check stays green by design.
			$joined = @($final.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; '
			Add-Info $Result ("{0} {1}: post-click state captured for expect" -f $prefix, $name) $joined
		}

		$caseFacts.Add([PSCustomObject]@{
			name = $name; kind = [string]$case.kind; approach = [string]$case.approach
			stand = $stand; hitBlock = $aim.hitBlock; item = [string]$case.item; taps = $taps
			initial = $pre; after1 = $after1; after2 = $after2
		}) | Out-Null
	}

	Start-Sleep -Seconds 1
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's26b-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's26b-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:(use_item_on|set_creative_mode_slot)'
	$bTrace = if ($aTrace) { @($files | Where-Object { $_.FullName -ne $aTrace.FullName } | Select-Object -First 1) } else { $null }
	$packetNames = @(
		'minecraft:use_item_on', 'minecraft:use_item', 'minecraft:set_creative_mode_slot', 'minecraft:set_carried_item',
		'minecraft:block_update', 'minecraft:block_changed_ack', 'minecraft:light_update', 'minecraft:section_blocks_update',
		'minecraft:container_set_slot', 'minecraft:container_set_content', 'minecraft:set_held_slot', 'minecraft:set_cursor_item',
		'minecraft:level_event', 'minecraft:sound'
	)
	$wire = New-Object System.Collections.ArrayList
	foreach ($trace in @($aTrace, $bTrace)) {
		if ($null -eq $trace) { continue }
		foreach ($row in @(Read-TraceMatches $trace.FullName $packetNames)) {
			$wire.Add([PSCustomObject]@{
				trace = $trace.Name; seq = [int]$row.seq; ms = [double]$row.read_ms
				state = [string]$row.state; dir = [string]$row.dir; id = [int]$row.id
				name = [string]$row.name; b64 = [string]$row.b64
			}) | Out-Null
		}
	}
	$useRows = @($wire | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:use_item_on' })
	$ackRows = @($wire | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:block_changed_ack' })
	# 33 placement taps + 2 taps on each of the 4 toggles = 41 use_item_on.
	Add-Check $Result ("{0}: the trace carries use_item_on taps" -f $prefix) ($useRows.Count -ge 33) `
		("count={0} expected>=33 (33 placements + 8 toggle taps)" -f $useRows.Count)
	Add-Check $Result ("{0}: block_changed_ack answers every use_item_on" -f $prefix) ($ackRows.Count -ge $useRows.Count) `
		("use={0} ack={1}" -f $useRows.Count, $ackRows.Count)
	# problems.md (step 26b): the server coalesces acks inside one tick, so the
	# packet count can be lower than the use count. Compare by the client's
	# action sequence instead (trace-dump), and report coalesced acks as a fact
	# rather than a failure.
	if ($aTrace) {
		$dump = @(Invoke-TraceDump $aTrace.FullName @('minecraft:use_item_on', 'minecraft:block_changed_ack'))
		$useSeqs = @($dump | Where-Object { $_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:use_item_on' } | ForEach-Object { [int]$_.fields.sequence })
		$ackDump = @($dump | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:block_changed_ack' })
		$ackSeqs = @($ackDump | ForEach-Object { [int]$_.fields.sequence })
		$coalesced = @($ackDump | Where-Object { $_.fields.coalesced }).Count
		$maxUse = if ($useSeqs.Count -gt 0) { ($useSeqs | Measure-Object -Maximum).Maximum } else { -1 }
		$maxAck = if ($ackSeqs.Count -gt 0) { ($ackSeqs | Measure-Object -Maximum).Maximum } else { -1 }
		Add-Check $Result ("{0}: every use_item_on sequence is acknowledged" -f $prefix) ($maxUse -ge 0 -and $maxAck -ge $maxUse) `
			("max_use={0} max_ack={1} acks={2} coalesced={3} (trace-dump)" -f $maxUse, $maxAck, $ackSeqs.Count, $coalesced)
	}
	Add-Info $Result ("{0}: neighbour/announce rows recorded (data only)" -f $prefix) `
		("block_update={0} section_blocks_update={1} level_event={2} sound={3}" -f `
			@($wire | Where-Object { $_.name -eq 'minecraft:block_update' }).Count, `
			@($wire | Where-Object { $_.name -eq 'minecraft:section_blocks_update' }).Count, `
			@($wire | Where-Object { $_.name -eq 'minecraft:level_event' }).Count, `
			@($wire | Where-Object { $_.name -eq 'minecraft:sound' }).Count)

	$artifact = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		facts = @($caseFacts)
		wire = @($wire)
	}
	$artifactPath = Join-Path $traceDir 's26b-samples.json'
	$artifact | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $artifactPath -Encoding utf8
	$script:s7Facts.Add("S26b artifact: $artifactPath")
}

# --- S15 (Шаг 20a): duplicate login on one name ---------------------------
# The scenario opens a second connection with the same player name and
# records what the first connection receives. The vanilla trace is the
# source for the kick packet and its text; our server must match it.

# Reads a wire String (VarInt length + UTF-8 bytes) from a trace payload.
function ConvertFrom-TraceString {
	param([byte[]]$Bytes, [int]$Offset = 0)
	$len = ConvertFrom-TraceVarInt $Bytes $Offset
	$start = $len.next
	$end = $start + $len.value
	if ($end -gt $Bytes.Length) { throw 'truncated string in trace payload' }
	return [PSCustomObject]@{
		value = [System.Text.Encoding]::UTF8.GetString($Bytes, $start, $len.value)
		next  = $end
	}
}

# The player name a connection logged in with (`minecraft:hello`, login state).
function Get-TraceLoginName {
	param($Rows)
	$hello = @($Rows | Where-Object { $_.state -eq 'login' -and $_.name -eq 'minecraft:hello' } | Select-Object -First 1)
	if ($hello.Count -eq 0) { return $null }
	$bytes = ConvertFrom-TraceB64 $hello[0].b64
	return (ConvertFrom-TraceString $bytes 0).value
}

# Clientbound `minecraft:disconnect` rows of the play state.
function Get-TracePlayDisconnects {
	param($Rows)
	return @($Rows | Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' -and $_.name -eq 'minecraft:disconnect' })
}

# The translation key (or literal text) of a play-state disconnect reason.
#
# 26.3 sends a text component as unnamed-root network NBT: 0x0A (compound),
# 0x08 (string) + u16 name length + name, u16 value length + value, 0x00 end.
# The S15 duplicate-login reason is `{"translate": "multiplayer.disconnect.
# duplicate_login"}`, so a plain wire String would decode as garbage.
function ConvertFrom-TraceDisconnectText {
	param([byte[]]$Bytes)
	if ($Bytes.Length -lt 3 -or $Bytes[0] -ne 0x0A) {
		throw 'disconnect reason is not an NBT compound'
	}
	$at = 1
	$field = ''
	$value = ''
	while ($at -lt $Bytes.Length) {
		$type = [int]$Bytes[$at]
		$at++
		if ($type -eq 0) { break }
		if ($type -ne 0x08) { throw "disconnect reason has an unsupported NBT tag $type" }
		$nameLen = ([int]$Bytes[$at] -shl 8) -bor [int]$Bytes[$at + 1]
		$at += 2
		$field = [System.Text.Encoding]::UTF8.GetString($Bytes, $at, $nameLen)
		$at += $nameLen
		$valueLen = ([int]$Bytes[$at] -shl 8) -bor [int]$Bytes[$at + 1]
		$at += 2
		$value = [System.Text.Encoding]::UTF8.GetString($Bytes, $at, $valueLen)
		$at += $valueLen
	}
	return $value
}

# Canonical UUID string and profile name of a clientbound `login_finished`
# payload: 16 UUID bytes (network order) followed by the name String.
function Get-TraceLoginProfile {
	param([byte[]]$Bytes)
	if ($Bytes.Length -lt 17) { throw 'truncated login_finished payload' }
	$hex = ($Bytes[0..15] | ForEach-Object { '{0:x2}' -f $_ }) -join ''
	$uuid = '{0}-{1}-{2}-{3}-{4}' -f $hex.Substring(0, 8), $hex.Substring(8, 4), $hex.Substring(12, 4), $hex.Substring(16, 4), $hex.Substring(20, 12)
	$name = (ConvertFrom-TraceString $Bytes 16).value
	return [PSCustomObject]@{ uuid = $uuid; name = $name }
}

# Classifies the fresh traces by profile name and by whatever disconnect the
# connection received. Login- and configuration-phase rejections carry no
# play state, so every trace with a profile counts; the disconnect may be a
# play packet (NBT component) or a login packet (wire String with JSON).
function Get-S15TraceFacts {
	param([datetime]$Since)
	$facts = @()
	foreach ($file in @(Get-NewTraceFiles $traceDir $Since)) {
		$rows = Read-Trace $file.FullName
		$finished = @($rows | Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'login' -and $_.name -eq 'minecraft:login_finished' } | Select-Object -First 1)
		$profile = $null
		if ($finished.Count -gt 0) {
			$profile = Get-TraceLoginProfile (ConvertFrom-TraceB64 $finished[0].b64)
		}
		$name = if ($profile) { $profile.name } else { Get-TraceLoginName $rows }
		if (-not $name) { continue }
		$states = @($rows | ForEach-Object { $_.state } | Sort-Object -Unique)
		$playRows = @($rows | Where-Object { $_.state -eq 'play' })
		$disconnectRow = @($rows | Where-Object {
			$_.dir -eq 'clientbound' -and
			($_.name -eq 'minecraft:disconnect' -or $_.name -eq 'minecraft:login_disconnect')
		} | Select-Object -First 1)
		$loginRow = @($playRows | Where-Object { $_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:login' } | Select-Object -First 1)
		$text = $null
		$seq = $null
		$readMs = $null
		$disconnectState = $null
		if ($disconnectRow.Count -gt 0) {
			$seq = [int]$disconnectRow[0].seq
			$readMs = [double]$disconnectRow[0].read_ms
			$disconnectState = [string]$disconnectRow[0].state
			$bytes = ConvertFrom-TraceB64 $disconnectRow[0].b64
			$text = if ($disconnectRow[0].state -eq 'login') {
				(ConvertFrom-TraceString $bytes 0).value
			} else {
				# Configuration and play both carry a network-NBT text
				# component in 26.3. Login Disconnect alone is a wire String.
				ConvertFrom-TraceDisconnectText $bytes
			}
		}
		$facts += [PSCustomObject]@{
			file             = $file.Name
			name             = $name
			uuid             = $(if ($profile) { $profile.uuid } else { $null })
			states           = ($states -join ',')
			reachedPlay      = ($playRows.Count -gt 0)
			loginSeq         = $(if ($loginRow.Count -gt 0) { [int]$loginRow[0].seq } else { $null })
			loginReadMs      = $(if ($loginRow.Count -gt 0) { [double]$loginRow[0].read_ms } else { $null })
			disconnects      = $disconnectRow.Count
			disconnectSeq    = $seq
			disconnectState  = $disconnectState
			disconnectReadMs = $readMs
			text             = $text
		}
	}
	return $facts
}

function Invoke-S15 {
	param($Cfg, $Result)
	$nickA = [string]$Cfg.playerA
	$nickB = if ($Cfg.playerB) { [string]$Cfg.playerB } else { $nickA }
	$sameName = [string]::Equals($nickA, $nickB, [StringComparison]::Ordinal)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$instanceA = [string]$Cfg.instanceA
	$instanceB = [string]$Cfg.instanceB
	$settleMs = [int]$Cfg.settleMs
	$outcome = if ($Cfg.expectOutcome) { [string]$Cfg.expectOutcome } else { 'old_kicked' }
	$fast = [bool]$Cfg.fastLaunch
	$expected = [string]$Cfg.expectedKickText
	$expectedState = [string]$Cfg.expectedDisconnectState

	# V1/V2: the first connection joins, then the second one connects. V4:
	# both launches are started back to back, so the first may still be in
	# configuration when the second logs in.
	$watermark = Get-Date
	if ($fast) {
		$launchA = Start-ClientNoWait $nickA $portA $instanceA
		$launchB = Start-ClientNoWait $nickB $portB $instanceB
		$outcomeA = Wait-S15Outcome $portA $watermark 120
		$outcomeB = Wait-S15Outcome $portB $watermark 120
	} else {
		$launchA = Start-ClientNoWait $nickA $portA $instanceA
		$outcomeA = Wait-S15Play $portA 120
		Add-Check $Result 'S15: the first connection joined' ($outcomeA -eq 'play') `
			("outcome={0}" -f $outcomeA)
		$script:s7Facts.Add("S15 first join: outcome=$outcomeA uuid=$($launchA.uuid)")
		$launchB = Start-ClientNoWait $nickB $portB $instanceB
		$outcomeB = Wait-S15Play $portB 120
	}
	if (-not $launchA.uuid) { throw 'S15: could not resolve the offline UUID' }
	$script:s7Facts.Add(("S15 launch: A='{0}' uuid={1} outcome={2}; B='{3}' uuid={4} outcome={5}" -f
		$nickA, $launchA.uuid, $outcomeA, $nickB, $launchB.uuid, $outcomeB))
	Start-Sleep -Milliseconds $settleMs

	# What each client sees in the end. `observe` also answers at the menu,
	# so a rejected or kicked connection is visible as inGame=false.
	$obsA = $null
	try { $obsA = (Invoke-TestCmd $portA (New-ObserveCmd 's15-a-after') 2000).result } catch { }
	$obsB = $null
	try { $obsB = (Invoke-TestCmd $portB (New-ObserveCmd 's15-b-after') 2000).result } catch { }
	$inGameA = ($obsA -ne $null -and $obsA.inGame -eq $true)
	$inGameB = ($obsB -ne $null -and $obsB.inGame -eq $true)
	$script:s7Facts.Add("S15 after settle: A inGame=$inGameA, B inGame=$inGameB")

	# Classify the fresh traces. The proxy may flush a kick row a little after
	# the client is already back in the menu (the r2 vanilla run read the trace
	# too early), so poll; stop early when the expected quiet state is seen.
	$deadline = (Get-Date).AddSeconds(20)
	$traces = @()
	do {
		$traces = @(Get-S15TraceFacts $watermark | Where-Object { $_.name -eq $nickA -or $_.name -eq $nickB })
		$kicked = @($traces | Where-Object { $_.disconnects -gt 0 })
		if ($kicked.Count -gt 0) { break }
		$allPlay = $traces.Count -ge 2 -and @($traces | Where-Object { $_.reachedPlay }).Count -ge 2
		if ($allPlay -and $inGameA -and $inGameB) { break }
		Start-Sleep -Milliseconds 500
	} while ((Get-Date) -lt $deadline)
	if ($traces.Count -eq 0) {
		Add-Check $Result 'S15: the connections are traced' $false 'no fresh trace with a profile'
		return
	}

	$kicked = @($traces | Where-Object { $_.disconnects -gt 0 })
	$survivors = @($traces | Where-Object { $_.disconnects -eq 0 })
	if ($outcome -eq 'old_kicked') {
		Add-Check $Result 'S15: the first connection was dropped' (-not $inGameA) `
			("inGame={0}" -f $(if ($obsA) { $obsA.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: the second connection stays in the game' $inGameB `
			("inGame={0}" -f $(if ($obsB) { $obsB.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: both connections are traced under the same name' ($sameName -and $traces.Count -eq 2) `
			(($traces | ForEach-Object { "$($_.file):$($_.name)" }) -join ', ')
		Add-Check $Result 'S15: the server disconnects exactly the first connection' ($kicked.Count -eq 1 -and $survivors.Count -eq 1) `
			("kicked=$($kicked.Count) survivors=$($survivors.Count)")
	} elseif ($outcome -eq 'new_rejected') {
		Add-Check $Result 'S15: the first connection stays in the game' $inGameA `
			("inGame={0}" -f $(if ($obsA) { $obsA.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: the second connection is not in the game' (-not $inGameB) `
			("inGame={0}" -f $(if ($obsB) { $obsB.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: the second name receives exactly one disconnect' ($kicked.Count -eq 1 -and $kicked[0].name -eq $nickB) `
			(($kicked | ForEach-Object { "$($_.file):$($_.name)" }) -join ', ')
	} elseif ($outcome -eq 'both_stay') {
		Add-Check $Result 'S15: the first connection stays in the game' $inGameA `
			("inGame={0}" -f $(if ($obsA) { $obsA.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: the second connection stays in the game' $inGameB `
			("inGame={0}" -f $(if ($obsB) { $obsB.inGame } else { 'no answer' }))
		Add-Check $Result 'S15: neither connection receives a disconnect' ($kicked.Count -eq 0) `
			("kicked=$($kicked.Count)")
		Add-Check $Result 'S15: both connections reached play' (@($traces | Where-Object { $_.reachedPlay }).Count -eq 2) `
			(($traces | ForEach-Object { "$($_.file):$($_.name):play=$($_.reachedPlay)" }) -join ', ')
		if (-not $sameName) {
			$uuids = @($traces | Where-Object { $_.uuid } | ForEach-Object { $_.uuid } | Sort-Object -Unique)
			Add-Check $Result 'S15: the two names keep distinct profiles' ($uuids.Count -eq 2) `
				(($traces | ForEach-Object { "$($_.name)=$($_.uuid)" }) -join ', ')
		}
	} else {
		# V4: the outcome itself is the fact; record who stayed and who was
		# disconnected without asserting a shape that is a race.
		Add-Check $Result 'S15: at least one connection reached play' (@($traces | Where-Object { $_.reachedPlay }).Count -ge 1) `
			(($traces | ForEach-Object { "$($_.file):$($_.name):play=$($_.reachedPlay)" }) -join ', ')
	}
	if ($kicked.Count -eq 1) {
		$kick = $kicked[0]
		Add-Check $Result 'S15: the disconnect carries a text component' (-not [string]::IsNullOrWhiteSpace($kick.text)) `
			("text='$($kick.text)'")
		if ($expected) {
			Add-Check $Result 'S15: the disconnect text matches the recorded vanilla text' ($kick.text -eq $expected) `
				("got='$($kick.text)' want='$expected'")
		}
		if ($expectedState) {
			Add-Check $Result 'S15: the disconnect is sent in the recorded protocol phase' ($kick.disconnectState -eq $expectedState) `
				("got='$($kick.disconnectState)' want='$expectedState'")
		}
	}
	foreach ($t in $traces) {
		$script:s7Facts.Add(("S15 trace '{0}': name={1} uuid={2} states={3} play={4} login_seq={5} login_read_ms={6:N1} disconnects={7} disconnect_state={8} disconnect_seq={9} disconnect_read_ms={10:N1} text={11}" -f
			$t.file, $t.name, $t.uuid, $t.states, $t.reachedPlay, $t.loginSeq, $t.loginReadMs, $t.disconnects, $t.disconnectState, $t.disconnectSeq, $t.disconnectReadMs, $t.text))
	}
	# The vanilla server log lines about the duplicate are the human-readable
	# counterpart of the packet; they are recorded, not asserted.
	if ($isVanilla) {
		$logLines = @(Get-Content $vanillaLog -ErrorAction SilentlyContinue | Where-Object {
			($_ -match [regex]::Escape($nickA)) -or ($_ -match [regex]::Escape($nickB))
		} | Where-Object { $_.Length -lt 400 } | Select-Object -Last 12)
		foreach ($line in $logLines) { $script:s7Facts.Add("S15 vanilla log: $line") }
	}

	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's15-b-off' 'disconnect') } catch { }
	Start-Sleep -Seconds 2
}

# --- S19-S21 (Шаг 25.0): chat, join/leave and commands ----------------------
# The packet names come from $env:MINERUST_DATA\reports\packets.json; the byte
# layouts are never guessed here, the artifact keeps the raw hex per row and
# the docs table is built from that hex.

# Every wire row this stage needs, streamed (the join chunk batch makes a
# whole-file parse wasteful).
function Get-ChatWireRows {
	param([string]$Path)
	$names = @(
		'minecraft:chat', 'minecraft:chat_ack', 'minecraft:chat_command',
		'minecraft:chat_command_signed', 'minecraft:chat_session_update',
		'minecraft:player_chat', 'minecraft:system_chat', 'minecraft:disguised_chat',
		'minecraft:delete_chat', 'minecraft:commands', 'minecraft:command_suggestions',
		'minecraft:player_info_update', 'minecraft:player_info_remove',
		'minecraft:add_entity', 'minecraft:remove_entities',
		'minecraft:game_event', 'minecraft:player_abilities', 'minecraft:update_attributes',
		'minecraft:set_entity_data', 'minecraft:set_time',
		'minecraft:entity_position_sync', 'minecraft:teleport_entity'
	)
	$out = New-Object System.Collections.ArrayList
	foreach ($row in @(Read-TraceMatches $Path $names)) {
		# read_ms counts from the start of *this* connection, not from the
		# proxy start (S21 r1: the same moment carried t=61 s in the first
		# trace and t=7 s in the second), so replies are attributed by seq.
		$out.Add([PSCustomObject]@{
				seq = [int]$row.seq; ms = [double]$row.read_ms
				state = [string]$row.state; dir = [string]$row.dir; id = [int]$row.id
				name = [string]$row.name; b64 = [string]$row.b64
			}) | Out-Null
	}
	return $out
}

# Dumps wire rows into the run facts: the docs table needs seq/time/direction/
# name/id and the hex. t is the per-connection read_ms.
function Add-WireFacts {
	param($Rows, [string]$Tag, [string[]]$Only = @())
	foreach ($r in @($Rows | Sort-Object seq)) {
		if ($Only.Count -gt 0 -and ($Only -notcontains $r.name)) { continue }
		$hex = [BitConverter]::ToString((ConvertFrom-TraceB64 $r.b64)).Replace('-', ' ').ToLowerInvariant()
		$script:s7Facts.Add(("{0} seq={1} t={2:0.0}ms dir={3} state={4} name={5} id={6} hex={7}" -f `
				$Tag, $r.seq, $r.ms, $r.dir, $r.state, $r.name, $r.id, $hex)) | Out-Null
	}
}

# Translation keys of a chat payload (for a readable fact line; the hex dump
# stays the source for the byte table).
function Get-PayloadKeys {
	param([string]$B64)
	return (@([regex]::Matches((Get-PayloadUtf8 $B64), '[a-z]+\.[a-z._]+') |
				ForEach-Object { $_.Value } | Select-Object -Unique) -join ',')
}

# The clientbound chat rows between two wire positions of one trace. The
# serverbound chat_command of the next command bounds the previous reply.
function Get-ChatReplyRows {
	param($Rows, [long]$After, [long]$Before = [long]::MaxValue)
	return @($Rows | Where-Object {
			$_.seq -gt $After -and $_.seq -lt $Before -and $_.dir -eq 'clientbound' -and `
				($_.name -eq 'minecraft:system_chat' -or $_.name -eq 'minecraft:player_chat' -or `
					$_.name -eq 'minecraft:disguised_chat')
		} | Sort-Object seq)
}

# S19: A and B send plain chat lines through the client's own chat path and
# each must receive both lines (clientbound player_chat in both traces).
function Invoke-S19 {
	param($Cfg, $Result)
	$prefix = if ($isVanilla) { 'S19' } else { 'S19 ours' }
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs

	$wmA = Get-Date
	$null = Start-Client $nickA $portA $wmA
	$aTrace = Get-FreshTrace $wmA
	$wmB = Get-Date
	$null = Start-Client $nickB $portB $wmB
	$bTrace = Get-FreshTrace $wmB
	if (-not $aTrace -or -not $bTrace) {
		Add-Check $Result ("{0}: both connections produced a trace" -f $prefix) $false `
			("A={0} B={1}" -f $aTrace, $bTrace)
		return
	}
	Start-Sleep -Milliseconds 800

	$marks = New-Object System.Collections.ArrayList
	$index = 0
	foreach ($m in @($Cfg.messages)) {
		$port = if ([string]$m.from -eq 'A') { $portA } else { $portB }
		$at = Get-Date
		$resp = Invoke-TestCmd $port (New-ChatCmd ("s19-msg-$index") ([string]$m.text))
		$marks.Add([PSCustomObject]@{
				text = [string]$m.text; from = [string]$m.from; at = $at; ok = [bool]$resp.ok
			}) | Out-Null
		Add-Check $Result ("{0}: {1} sent '{2}'" -f $prefix, $m.from, $m.text) ([bool]$resp.ok) `
			("sent={0} error={1}" -f $resp.result.sent, $resp.error)
		Start-Sleep -Milliseconds $settle
		$index++
	}
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's19-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's19-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3

	$aRows = @(Get-ChatWireRows $aTrace.FullName)
	$bRows = @(Get-ChatWireRows $bTrace.FullName)
	Add-WireFacts $aRows ("{0} A {1}" -f $prefix, $aTrace.Name)
	Add-WireFacts $bRows ("{0} B {1}" -f $prefix, $bTrace.Name)

	foreach ($m in $marks) {
		$senderRows = if ($m.from -eq 'A') { $aRows } else { $bRows }
		$sent = @($senderRows | Where-Object {
				$_.dir -eq 'serverbound' -and $_.name -eq 'minecraft:chat' -and `
					(Get-PayloadUtf8 $_.b64).Contains($m.text)
			})
		Add-Check $Result ("{0}: '{1}' reached the wire as serverbound chat" -f $prefix, $m.text) `
			($sent.Count -ge 1) ("rows={0}" -f $sent.Count)
		foreach ($side in @(@('A', $aRows), @('B', $bRows))) {
			$received = @($side[1] | Where-Object {
					$_.dir -eq 'clientbound' -and $_.name -eq 'minecraft:player_chat' -and `
						(Get-PayloadUtf8 $_.b64).Contains($m.text)
				})
			Add-Check $Result ("{0}: {1} received '{2}' as player_chat" -f $prefix, $side[0], $m.text) `
				($received.Count -ge 1) ("rows={0}" -f $received.Count)
		}
	}
	$script:s7Facts.Add(("S19: messages={0}, traces A={1} B={2}, runner target={3}" -f `
				$marks.Count, $aTrace.Name, $bTrace.Name, $Target))
}

# S20: an observer's view of a player leaving and coming back. The join/leave
# messages, their translation keys and their order against player_info_update
# and add_entity are record facts; the checks only assert presence/absence.
function Invoke-S20 {
	param($Cfg, $Result)
	$prefix = if ($isVanilla) { 'S20' } else { 'S20 ours' }
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs

	$wmA = Get-Date
	$null = Start-Client $nickA $portA $wmA
	$aTrace = Get-FreshTrace $wmA
	$wmB = Get-Date
	$null = Start-Client $nickB $portB $wmB
	$bTrace = Get-FreshTrace $wmB
	if (-not $aTrace -or -not $bTrace) {
		Add-Check $Result ("{0}: both connections produced a trace" -f $prefix) $false `
			("A={0} B={1}" -f $aTrace, $bTrace)
		return
	}
	$bJoinAt = Get-Date
	Start-Sleep -Milliseconds $settle

	# B leaves: A must see the leave message.
	$bLeftAt = Get-Date
	$null = Invoke-TestCmd $portB (New-SessionCmd 's20-b-off' 'disconnect')
	Start-Sleep -Milliseconds 2500

	# B comes back on a fresh connection and trace.
	$wmB2 = Get-Date
	$null = Start-Client $nickB $portB $wmB2
	$bTrace2 = Get-FreshTrace $wmB2
	$bBackAt = Get-Date
	Start-Sleep -Milliseconds $settle

	# A leaves: the new B connection must see it.
	$aLeftAt = Get-Date
	$null = Invoke-TestCmd $portA (New-SessionCmd 's20-a-off' 'disconnect')
	Start-Sleep -Milliseconds 2500
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's20-b2-off' 'disconnect') } catch { }
	Start-Sleep -Seconds 3

	$aRows = @(Get-ChatWireRows $aTrace.FullName)
	$bRows = @(Get-ChatWireRows $bTrace.FullName)
	$b2Rows = if ($bTrace2) { @(Get-ChatWireRows $bTrace2.FullName) } else { @() }
	Add-WireFacts $aRows ("{0} A {1}" -f $prefix, $aTrace.Name)
	Add-WireFacts $bRows ("{0} B1 {1}" -f $prefix, $bTrace.Name)
	if ($bTrace2) { Add-WireFacts $b2Rows ("{0} B2 {1}" -f $prefix, $bTrace2.Name) }

	$find = {
		param($Rows, [string]$Key, [string]$Nick)
		@($Rows | Where-Object {
				$_.dir -eq 'clientbound' -and ($_.name -eq 'minecraft:system_chat' -or $_.name -eq 'minecraft:player_chat') -and `
					(Get-PayloadUtf8 $_.b64).Contains($Key) -and (Get-PayloadUtf8 $_.b64).Contains($Nick)
			})
	}
	# Every call is wrapped in @(): a scriptblock that returns exactly one
	# object would otherwise unroll to a scalar without Count (S20 r1 read a
	# present leave message as rows=null).
	$joinedB = @(& $find $aRows 'multiplayer.player.joined' $nickB)
	$leftB = @(& $find $aRows 'multiplayer.player.left' $nickB)
	# The rejoin is told apart by wire order, not by a clock window: any join
	# message after the leave message is the rejoin (S20 r2/r3 filtered by
	# wall time and read 0 rows).
	$leftSeq = if ($leftB.Count -gt 0) { ($leftB | Measure-Object -Property seq -Minimum).Minimum } else { 0 }
	$joinedB2 = @($joinedB | Where-Object { $_.seq -gt $leftSeq })
	$leftA = @(& $find $b2Rows 'multiplayer.player.left' $nickA)
	Add-Check $Result ("{0}: A saw '{1} joined'" -f $prefix, $nickB) ($joinedB.Count -ge 1) `
		("rows={0} keys={1}" -f $joinedB.Count, (@($joinedB | ForEach-Object { Get-PayloadKeys $_.b64 }) -join ' | '))
	Add-Check $Result ("{0}: A saw '{1} left'" -f $prefix, $nickB) ($leftB.Count -ge 1) `
		("rows={0}" -f $leftB.Count)
	Add-Check $Result ("{0}: A saw the rejoin of '{1}'" -f $prefix, $nickB) ($joinedB2.Count -ge 1) `
		("rows={0} (total joined={1})" -f $joinedB2.Count, $joinedB.Count)
	Add-Check $Result ("{0}: the new connection of B saw '{1} left'" -f $prefix, $nickA) ($leftA.Count -ge 1) `
		("rows={0}" -f $leftA.Count)
	$ownJoin = @(& $find $bRows 'multiplayer.player.joined' $nickB)
	Add-Check $Result ("{0}: the joining client does not receive its own join message" -f $prefix) `
		($ownJoin.Count -eq 0) ("rows={0} (vanilla observation)" -f $ownJoin.Count)
	$ownLeave = @(& $find $bRows 'multiplayer.player.left' $nickA)
	Add-Check $Result ("{0}: B1 did not see A leave while B1 was offline" -f $prefix) ($ownLeave.Count -eq 0) `
		("rows={0}" -f $ownLeave.Count)

	# Order facts around B's first join: the join message against the player
	# list and the entity spawn (docs table 25.0/S20). Neighbour seqs, not a
	# clock window.
	if ($joinedB.Count -gt 0) {
		$firstJoin = ($joinedB | Where-Object { $_.seq -lt $leftSeq } | Measure-Object -Property seq -Minimum).Minimum
		$orderNames = @('minecraft:player_info_update', 'minecraft:add_entity', 'minecraft:player_info_remove')
		$nearBefore = @($aRows | Where-Object { $_.seq -lt $firstJoin -and $orderNames -contains $_.name } |
				Sort-Object seq | Select-Object -Last 3)
		$nearAfter = @($aRows | Where-Object { $_.seq -gt $firstJoin -and $orderNames -contains $_.name } |
				Sort-Object seq | Select-Object -First 3)
		$script:s7Facts.Add(("S20 A order: join message seq={0}; before=[{1}]; after=[{2}]" -f $firstJoin,
				(($nearBefore | ForEach-Object { "$($_.name)@$($_.seq)" }) -join ' '),
				(($nearAfter | ForEach-Object { "$($_.name)@$($_.seq)" }) -join ' '))) | Out-Null
		Add-WireFacts ($nearBefore + $nearAfter) ("{0} A order B-join" -f $prefix)
	}
}

# S21: commands and rights. The operator level is a run-level parameter
# (ops.json is read at server start); the scenario file states which level it
# expects, so a mismatch stops the run instead of collecting wrong data.
function Invoke-S21 {
	param($Cfg, $Result)
	$prefix = if ($isVanilla) { 'S21' } else { 'S21 ours' }
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$level = if ($Cfg.PSObject.Properties.Name -contains 'opLevel') { [int]$Cfg.opLevel } else { 0 }

	if ($isVanilla) {
		$runnerLevel = [Math]::Max(0, $VanillaOpsLevel)
		$script:s7Facts.Add(("S21 ops: scenario level={0} runner level={1} player='{2}'" -f `
					$level, $runnerLevel, $VanillaOpsPlayer))
		if ($level -ne $runnerLevel -or ($level -gt 0 -and $VanillaOpsPlayer -ne $nickA)) {
			Add-Check $Result ("{0}: the stand runs with the scenario's operator level" -f $prefix) $false `
				("scenario={0} runner={1} opPlayer='{2}' playerA='{3}'" -f $level, $runnerLevel, $VanillaOpsPlayer, $nickA)
			return
		}
	}

	$wmA = Get-Date
	$null = Start-Client $nickA $portA $wmA
	$aTrace = Get-FreshTrace $wmA
	$wmB = Get-Date
	$null = Start-Client $nickB $portB $wmB
	$bTrace = Get-FreshTrace $wmB
	if (-not $aTrace -or -not $bTrace) {
		Add-Check $Result ("{0}: both connections produced a trace" -f $prefix) $false `
			("A={0} B={1}" -f $aTrace, $bTrace)
		return
	}
	Start-Sleep -Milliseconds 1000

	$marks = New-Object System.Collections.ArrayList
	$index = 0
	foreach ($c in @($Cfg.commands)) {
		$port = if ([string]$c.actor -eq 'A') { $portA } else { $portB }
		$at = Get-Date
		$resp = Invoke-TestCmd $port (New-CommandCmd ("s21-cmd-$index") ([string]$c.text))
		$mark = [PSCustomObject]@{
			text = [string]$c.text; actor = [string]$c.actor; at = $at; ok = [bool]$resp.ok
			expectMode = $c.expectMode; expectPos = $c.expectPos; expectNear = $c.expectNear
			expectText = $c.expectText; expectPacket = $c.expectPacket; expectTime = $c.expectTime
		}
		Add-Check $Result ("{0}: {1} sent /{2}" -f $prefix, $c.actor, $c.text) ([bool]$resp.ok) `
			("sent={0} error={1}" -f $resp.result.sent, $resp.error)
		Start-Sleep -Milliseconds ([int]$c.waitMs)
		if ($mark.expectMode) {
			# The mode change always lands on the command's actor; the other
			# client is the observer that has to see it too.
			$actorPort = if ($mark.actor -eq 'A') { $portA } else { $portB }
			$actorNick = if ($mark.actor -eq 'A') { $nickA } else { $nickB }
			$observerPort = if ($mark.actor -eq 'A') { $portB } else { $portA }
			$seenSelf = (Invoke-TestCmd $actorPort (New-ObserveCmd ("s21-$index-a"))).result
			$seenOther = (Invoke-TestCmd $observerPort (New-ObserveCmd ("s21-$index-b") $actorNick)).result
			$mark | Add-Member -NotePropertyName modeSelf -NotePropertyValue ([string]$seenSelf.gameMode)
			$mark | Add-Member -NotePropertyName modeOther -NotePropertyValue ([string]$seenOther.gameMode)
			# Vanilla stops tracking a spectator for non-spectator players:
			# the observer gets remove_entities and its level no longer holds
			# the actor (S21 r1: observer found=false right after the change).
			$goneForObserver = ($seenOther.found -eq $false)
			$sameForObserver = [string]$seenOther.gameMode -eq [string]$mark.expectMode
			Add-Check $Result ("{0}: /{1}: both clients see {2}" -f $prefix, $c.text, $mark.expectMode) `
				([string]$seenSelf.gameMode -eq [string]$mark.expectMode -and
					($sameForObserver -or ([string]$mark.expectMode -eq 'spectator' -and $goneForObserver))) `
				("self={0} observer={1} found={2} (spectator is untracked for non-spectators)" -f `
						$seenSelf.gameMode, $seenOther.gameMode, $seenOther.found)
		}
		if ($mark.expectPos) {
			$target = @($mark.expectPos)
			$pos = (Invoke-TestCmd $portA (New-ObserveCmd ("s21-$index-pos"))).result
			$seenB = (Invoke-TestCmd $portB (New-ObserveCmd ("s21-$index-posb") $nickA)).result
			$dx = [Math]::Abs([double]$pos.pos.x - [double]$target[0])
			$dy = [Math]::Abs([double]$pos.pos.y - [double]$target[1])
			$dz = [Math]::Abs([double]$pos.pos.z - [double]$target[2])
			$bx = [Math]::Abs([double]$seenB.pos.x - [double]$target[0])
			$bz = [Math]::Abs([double]$seenB.pos.z - [double]$target[2])
			# Vanilla applies gravity right after the teleport: the client
			# reads the landed position (S21 r1: y 60.27 for a target of 64).
			Add-Check $Result ("{0}: /{1}: A stands at ({2},{3},{4})" -f $prefix, $c.text, $target[0], $target[1], $target[2]) `
				($dx -le 0.75 -and $dy -le 5.0 -and $dz -le 0.75 -and $bx -le 1.0 -and $bz -le 1.0) `
				("A=({0:0.00},{1:0.00},{2:0.00}) B=({3:0.00},{4:0.00},{5:0.00})" -f `
						$pos.pos.x, $pos.pos.y, $pos.pos.z, $seenB.pos.x, $seenB.pos.y, $seenB.pos.z)
		}
		if ($mark.expectNear) {
			$posA = (Invoke-TestCmd $portA (New-ObserveCmd ("s21-$index-neara"))).result
			$posB = (Invoke-TestCmd $portB (New-ObserveCmd ("s21-$index-nearb") $nickB)).result
			$dist = [Math]::Sqrt([Math]::Pow([double]$posA.pos.x - [double]$posB.pos.x, 2) + `
					[Math]::Pow([double]$posA.pos.z - [double]$posB.pos.z, 2))
			Add-Check $Result ("{0}: /{1}: A stands next to {2}" -f $prefix, $c.text, $mark.expectNear) `
				($dist -le 1.0) ("distance={0:0.00} A=({1:0.00},{2:0.00},{3:0.00}) B=({4:0.00},{5:0.00},{6:0.00})" -f `
						$dist, $posA.pos.x, $posA.pos.y, $posA.pos.z, $posB.pos.x, $posB.pos.y, $posB.pos.z)
		}
		$marks.Add($mark) | Out-Null
		$index++
	}
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's21-off-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's21-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3

	$aRows = @(Get-ChatWireRows $aTrace.FullName)
	$bRows = @(Get-ChatWireRows $bTrace.FullName)
	Add-WireFacts $aRows ("{0} A {1}" -f $prefix, $aTrace.Name)
	Add-WireFacts $bRows ("{0} B {1}" -f $prefix, $bTrace.Name)

	$cmdNames = @('minecraft:chat_command', 'minecraft:chat_command_signed')
	$consumed = @{ A = 0L; B = 0L }
	for ($i = 0; $i -lt $marks.Count; $i++) {
		$m = $marks[$i]
		$actorRows = if ($m.actor -eq 'A') { $aRows } else { $bRows }
		$observerRows = if ($m.actor -eq 'A') { $bRows } else { $aRows }
		# The command row is the wire anchor; replies are the clientbound chat
		# rows between it and the actor's next command (per-connection clocks
		# make a wall-time window unusable, S21 r1).
		$cmdSeq = $null
		foreach ($r in @($actorRows | Where-Object {
					$_.dir -eq 'serverbound' -and $cmdNames -contains $_.name -and $_.seq -gt $consumed[$m.actor]
				} | Sort-Object seq)) {
			if ((Get-PayloadUtf8 $r.b64).Contains($m.text)) { $cmdSeq = [long]$r.seq; break }
		}
		if ($null -eq $cmdSeq) {
			Add-Check $Result ("{0}: /{1} reached the wire as chat_command" -f $prefix, $m.text) $false `
				'no matching serverbound chat_command row'
			continue
		}
		$consumed[$m.actor] = $cmdSeq
		$nextCmd = @($actorRows | Where-Object {
				$_.dir -eq 'serverbound' -and $cmdNames -contains $_.name -and $_.seq -gt $cmdSeq
			} | Sort-Object seq | Select-Object -First 1)
		$before = if ($nextCmd.Count -gt 0) { [long]$nextCmd[0].seq } else { [long]::MaxValue }
		$replies = @(Get-ChatReplyRows $actorRows $cmdSeq $before)
		Add-Check $Result ("{0}: /{1} got a chat reply" -f $prefix, $m.text) ($replies.Count -ge 1) `
			("cmdSeq={0} rows={1} keys={2}" -f $cmdSeq, $replies.Count,
				(@($replies | ForEach-Object { Get-PayloadKeys $_.b64 }) -join ' | '))
		$script:s7Facts.Add(("S21 reply /{0} by {1}: cmdSeq={2} nextCmd={3} replySeqs=[{4}]" -f `
					$m.text, $m.actor, $cmdSeq, $before, (($replies | ForEach-Object { $_.seq }) -join ','))) | Out-Null
		if ($m.expectText) {
			$hit = @($replies | Where-Object { (Get-PayloadUtf8 $_.b64).Contains([string]$m.expectText) })
			# The observer copy is found anywhere in its trace: the text is
			# unique to this run.
			$seen = @($observerRows | Where-Object {
					$_.dir -eq 'clientbound' -and ($_.name -eq 'minecraft:system_chat' -or $_.name -eq 'minecraft:player_chat') -and `
						(Get-PayloadUtf8 $_.b64).Contains([string]$m.expectText)
				})
			Add-Check $Result ("{0}: /{1}: both clients read '{2}'" -f $prefix, $m.text, $m.expectText) `
				($hit.Count -ge 1 -and $seen.Count -ge 1) ("actor={0} observer={1}" -f $hit.Count, $seen.Count)
		}
		if ($m.expectPacket) {
			$name = [string]$m.expectPacket
			$actorHit = @($actorRows | Where-Object { $_.seq -gt $cmdSeq -and $_.seq -lt $before -and $_.name -eq $name })
			$observerHit = @($observerRows | Where-Object { $_.name -eq $name })
			Add-Check $Result ("{0}: /{1} traces {2} to A and B" -f $prefix, $m.text, $name) `
				($actorHit.Count -ge 1 -and $observerHit.Count -ge 1) `
				("actor={0} observer={1}" -f $actorHit.Count, $observerHit.Count)
			if ($name -eq 'minecraft:set_time') {
				# 26.3 SetTime carries game time plus a clock structure whose
				# fields are not resolved from the trace yet (S21 r1: 9 bytes
				# normally, 21 after /time set day). The hex is kept as a fact;
				# no numeric assertion is made.
				foreach ($r in $actorHit) {
					$p = ConvertFrom-TraceB64 $r.b64
					$hex = ($p | ForEach-Object { '{0:x2}' -f $_ }) -join ' '
					$script:s7Facts.Add(("S21 set_time after /{0}: seq={1} len={2} hex={3}" -f `
								$m.text, $r.seq, $p.Length, $hex)) | Out-Null
				}
			}
		}
	}
	$script:s7Facts.Add(("S21: opLevel={0} commands={1} traces A={2} B={3}" -f `
				$level, $marks.Count, $aTrace.Name, $bTrace.Name))
}

# --- S24-Tab (Шаг 32a): live tab completion on the real client path ---------
function Invoke-S24Tab {
	param($Cfg, $Result)
	$prefix = if ($isVanilla) { 'S24-Tab' } else { 'S24-Tab ours' }
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$level = if ($Cfg.PSObject.Properties.Name -contains 'opLevel') { [int]$Cfg.opLevel } else { 0 }

	if ($isVanilla) {
		$runnerLevel = [Math]::Max(0, $VanillaOpsLevel)
		Add-Check $Result ("{0}: the stand runs at operator level {1} for '{2}'" -f $prefix, $level, $nickA) `
			($level -eq $runnerLevel -and $VanillaOpsPlayer -eq $nickA) `
			("scenario={0} runner={1} opPlayer='{2}'" -f $level, $runnerLevel, $VanillaOpsPlayer)
		if ($level -ne $runnerLevel -or $VanillaOpsPlayer -ne $nickA) { return }
	}

	$wm = Get-Date
	$null = Start-Client $nickA $portA $wm
	$trace = Get-FreshTrace $wm
	if (-not $trace) {
		Add-Check $Result ("{0}: the connection produced a trace" -f $prefix) $false 'no fresh mcproxy trace'
		return
	}
	Start-Sleep -Milliseconds 1200

	# Step 33a: a second online player, so the server's entity suggestions
	# carry more than one name. A joins first, B second; B never types and
	# needs no operator rights.
	$hasB = ($Cfg.PSObject.Properties.Name -contains 'playerB') -and [bool]$Cfg.playerB
	$portB = 0
	$nickB = ''
	if ($hasB) {
		$portB = [int]$Cfg.controlPortB
		$nickB = [string]$Cfg.playerB
		$null = Start-Client $nickB $portB (Get-Date)
		$null = Wait-ObserverChunksStable $portB 30
		Add-Info $Result ("{0}: the second player '{1}' is online" -f $prefix, $nickB) `
			("players={0},{1}" -f $nickA, $nickB)
	}

	$requests = @($Cfg.requests)
	$collected = New-Object System.Collections.ArrayList
	$index = 0
	foreach ($text in $requests) {
		$suggestId = 500 + $index
		$client = $null
		$clientError = ''
		$clientList = @()
		$clientStart = $null
		$clientLength = $null
		try {
			$client = Invoke-TestCmd $portA (New-CompletionCmd ("s24-client-$index") ([string]$text)) 8000
			if ($client -and $client.ok) {
				$clientList = @($client.result.suggestions)
				$clientStart = [int]$client.result.start
				$clientLength = [int]$client.result.length
			}
		} catch {
			$clientError = $_.Exception.Message
		}
		Start-Sleep -Milliseconds 400
		$forced = $null
		$forcedError = ''
		try {
			$forced = Invoke-TestCmd $portA (New-SuggestCmd ("s24-suggest-$index") ([string]$text) $suggestId) 8000
		} catch {
			$forcedError = $_.Exception.Message
		}
		Start-Sleep -Milliseconds 400
		$collected.Add([PSCustomObject]@{
				text         = [string]$text
				suggestId    = $suggestId
				clientOk     = [bool]($client -and $client.ok)
				clientError  = $clientError
				client       = $clientList
				clientStart  = $clientStart
				clientLength = $clientLength
				suggestOk    = [bool]($forced -and $forced.ok)
				suggestError = $forcedError
			}) | Out-Null
		$index++
	}
	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's24-tab-off' 'disconnect') } catch { }
	if ($hasB) { try { $null = Invoke-TestCmd $portB (New-SessionCmd 's24-tab-off-b' 'disconnect') } catch { } }
	Start-Sleep -Seconds 3

	$rows = @(Invoke-TraceDump -Path $trace.FullName -Names @('minecraft:command_suggestion', 'minecraft:command_suggestions'))
	$sbRows = @($rows | Where-Object { $_.dir -eq 'serverbound' })
	$cbRows = @($rows | Where-Object { $_.dir -eq 'clientbound' })
	$script:s7Facts.Add(("S24-Tab: {0} request(s), wire rows sb={1} cb={2} trace={3}" -f `
				$collected.Count, $sbRows.Count, $cbRows.Count, $trace.Name)) | Out-Null

	$timeMarkers = @('minecraft:day', 'minecraft:midnight', 'minecraft:night', 'minecraft:noon')
	# Second-argument cases recorded for the vanilla reference only. Our tree
	# stops at `/gamemode <mode>` (the optional `<target>` argument is
	# separate debt), so `/gamemode creative ` is not compared. `/tp <name> `
	# is a terminal destination: vanilla answers it with an empty suggestion
	# (start=0, length=0) and so must we.
	$recordOnly = @('/gamemode creative ')
	$facts = New-Object System.Collections.ArrayList
	foreach ($sample in $collected) {
		$text = [string]$sample.text
		$sb = @($sbRows | Where-Object { [string]$_.fields.text -eq $text })
		$cb = @($cbRows | Where-Object { [int]$_.fields.suggestion_id -eq [int]$sample.suggestId })
		$answer = if ($cb.Count -gt 0) { $cb[0].fields } else { $null }
		$expected = Get-SuggestionOffsets $text
		$matches = if ($answer) { @($answer.matches) } else { @() }
		# The client-path request carries the client's own id, not our forced one.
		$clientAsked = @($sb | Where-Object { [int]$_.fields.suggestion_id -ne [int]$sample.suggestId }).Count -gt 0

		# Step 33a: the owner's bug report - with two players online the
		# empty `/tp ` must list both, not only the first one.
		if ($hasB -and $text -eq '/tp ') {
			Add-Check $Result ("{0}: '/tp ' lists both online players" -f $prefix) `
				((@($matches) -contains $nickA) -and (@($matches) -contains $nickB)) `
				("matches=[{0}]" -f (@($matches) -join ','))
		}

		Add-Check $Result ("{0}: '{1}' reached the wire as command_suggestion" -f $prefix, $text) ($sb.Count -ge 1) `
			("serverbound rows={0} clientAsked={1}" -f $sb.Count, $clientAsked)
		Add-Check $Result ("{0}: '{1}' got a command_suggestions answer" -f $prefix, $text) ($cb.Count -ge 1) `
			("clientbound rows={0}" -f $cb.Count)
		if ($answer -and -not ($recordOnly -contains $text) -and $text -ne '/tp TabB ') {
			Add-Check $Result ("{0}: '{1}' start/length = {2}/{3}" -f $prefix, $text, $expected.start, $expected.length) `
				(([int]$answer.start -eq $expected.start) -and ([int]$answer.length -eq $expected.length)) `
				("got={0}/{1} want={2}/{3}" -f $answer.start, $answer.length, $expected.start, $expected.length)
		}
		# Only `/time set ` has a pinned list. Everything else is recorded and
		# compared by the golden step; the second-argument cases above are
		# recorded only.
		if ($recordOnly -contains $text) {
			# recorded only: see $recordOnly.
		} elseif ($text -eq '/time set ') {
			Add-Check $Result ("{0}: '/time set ' answers the four time markers" -f $prefix) `
				((@($matches | Sort-Object) -join '|') -eq (@($timeMarkers | Sort-Object) -join '|')) `
				("matches=[{0}]" -f ($matches -join ','))
		} elseif ($text -eq '/tp TabB ') {
			Add-Check $Result ("{0}: '/tp TabB ' answers an empty suggestion" -f $prefix) ($matches.Count -eq 0) `
				("matches=[{0}]" -f ($matches -join ','))
			Add-Check $Result ("{0}: '/tp TabB ' start/length = 0/0" -f $prefix) `
				([bool]$answer -and ([int]$answer.start -eq 0) -and ([int]$answer.length -eq 0)) `
				("got={0}/{1}" -f $(if ($answer) { $answer.start } else { '?' }), $(if ($answer) { $answer.length } else { '?' }))
		} else {
			Add-Check $Result ("{0}: '{1}' answers at least one suggestion" -f $prefix, $text) ($matches.Count -ge 1) `
				("matches=[{0}]" -f ($matches -join ','))
		}

		# The client's own completion path: `completion` returns the merged list
		# the chat screen would render; the wire shows whether it asked the
		# server (a request with the client's id) or filled the token locally.
		# Only the local literal prefix is asserted here (`/g` must offer our
		# `gamemode`); everything else is recorded and compared by the golden
		# step.
		Add-Check $Result ("{0}: the client completion path answered for '{1}'" -f $prefix, $text) $sample.clientOk `
			("error={0}" -f $sample.clientError)
		if ($sample.clientOk -and $text -eq '/g') {
			Add-Check $Result ("{0}: '/g' completes locally to our literal" -f $prefix) (@($sample.client) -contains 'gamemode') `
				("client=[{0}] asked={1}" -f (@($sample.client) -join ','), $clientAsked)
		}
		$facts.Add([PSCustomObject]@{
				text         = $text
				suggestId    = $sample.suggestId
				start        = if ($answer) { [int]$answer.start } else { $null }
				length       = if ($answer) { [int]$answer.length } else { $null }
				matches      = @($matches)
				client       = @($sample.client)
				clientStart  = $sample.clientStart
				clientLength = $sample.clientLength
				clientAsked  = [bool]$clientAsked
			}) | Out-Null
	}

	$out = Join-Path $traceDir 's24-tab-samples.json'
	[PSCustomObject]@{
		target   = $Target
		opLevel  = $level
		requests = @($facts)
	} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $out -Encoding utf8
	$script:s7Facts.Add(("S24-Tab: samples -> {0}" -f $out)) | Out-Null
}

# Step 30a.3/30a.4: read the light of the chosen cells with the mod's `light`
# command on the connected client, and optionally export the block-state light
# properties from the same in-world client. The readings go to
# `<RunDir>\step30-light.json` so the live runner can compare the vanilla and
# ours targets point by point.
function Invoke-Step30Light {
	param($Cfg, $Result)
	$prefix = if ($isVanilla) { 'Step30-light' } else { 'Step30-light ours' }
	if (-not $LightPoints -or -not (Test-Path -LiteralPath $LightPoints)) {
		Add-Check $Result ("{0}: the light points file is present" -f $prefix) $false `
			("-LightPoints = '{0}'" -f $LightPoints)
		return
	}
	$document = Get-Content -LiteralPath $LightPoints -Raw | ConvertFrom-Json
	$points = @($document.points)
	if ($points.Count -lt 7) {
		Add-Check $Result ("{0}: the light points file carries the seven cells" -f $prefix) $false `
			("points={0}" -f $points.Count)
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$wm = Get-Date
	$null = Start-Client $nickA $portA $wm
	Start-Sleep -Seconds 3
	try {
		$payload = ConvertTo-Json -InputObject $points -Depth 6 -Compress
		$json = '{"id":"step30-light","cmd":"light","args":{"points":' + $payload + '}}'
		$resp = Invoke-TestCmd $portA $json 20000
		Add-Check $Result ("{0}: the light command answered" -f $prefix) ([bool]$resp.ok) `
			("error={0}" -f $resp.error)
		$readings = @($resp.result.points)
		Add-Check $Result ("{0}: every point has a reading" -f $prefix) ($readings.Count -eq $points.Count) `
			("readings={0} points={1}" -f $readings.Count, $points.Count)
		$out = Join-Path $RunDir 'step30-light.json'
		[PSCustomObject]@{
			target     = $Target
			pointsFile = $LightPoints
			readings   = $readings
		} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $out -Encoding utf8
		$script:s7Facts.Add(("Step30 light: {0} reading(s) -> {1}" -f $readings.Count, $out)) | Out-Null
		if ($LightPropsPath) {
			$escaped = $LightPropsPath.Replace('\', '\\')
			$propsJson = '{"id":"step30-lightprops","cmd":"lightprops","args":{"path":"' + $escaped + '"}}'
			$props = Invoke-TestCmd $portA $propsJson 60000
			$exists = Test-Path -LiteralPath $LightPropsPath
			$size = if ($exists) { (Get-Item -LiteralPath $LightPropsPath).Length } else { 0 }
			Add-Check $Result ("{0}: lightprops wrote the report" -f $prefix) `
				([bool]$props.ok -and $exists) `
				("states={0} bytes={1} error={2} path={3}" -f $props.result.states, $size, $props.error, $LightPropsPath)
			$script:s7Facts.Add(("Step30 lightprops: states={0} bytes={1} path={2}" -f `
						$props.result.states, $size, $LightPropsPath)) | Out-Null
		}
	} finally {
		try { $null = Invoke-TestCmd $portA (New-SessionCmd 'step30-light-off' 'disconnect') } catch { }
	}
}

# --- S27a (Step 32b): does the client recalculate light itself? -------------
# The owner's experiment. A places a glowstone through the real client use
# path while A and B watch; the mod reads the client's stored block light
# (Level.getBrightness(BLOCK)) at 1/2/4/8 blocks before, right after and 1 s
# later. Our server sends only block_update, so a changed reading means the
# client recalculated the light by itself. The same script runs on vanilla
# (which also sends light_update) as the reference. A then breaks the source,
# places/breaks an opaque stone next to it, B reconnects (late join) and, on
# our server only, the server is stopped and restarted on the same save_dir.
# The fixture is a stone platform at y=200 above the terrain; the source cell
# is above the platform, so the stored block light is 0 before the edit.
function Invoke-S27a {
	param($Cfg, $Result)
	$ours = -not $isVanilla
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$prefix = if ($ours) { 'S27a ours' } else { 'S27a' }
	if ($ours -and -not $OursDevGeometry) {
		Add-Check $Result 'S27a ours: the fixture reached our store' $false `
			'pass -OursDevGeometry <file>: the runner writes the s27a commands before start'
		return
	}
	$source = @($Cfg.source)
	$aimBase = @($Cfg.aimBase)
	$opaqueCell = @($Cfg.opaqueCell)
	$aimOpaqueBase = @($Cfg.aimOpaqueBase)
	$standA = @($Cfg.standA)
	$standB = @($Cfg.standB)
	$opaqueStand = @($Cfg.opaqueStand)
	$probes = @($Cfg.probes)
	$points = @($probes | ForEach-Object {
			[PSCustomObject]@{ name = [string]$_.name; x = [int]$_.x; y = [int]$_.y; z = [int]$_.z }
		})
	$rows = New-Object System.Collections.ArrayList

	# Reads the probes on one client: name -> @{ sky; block }.
	function Read-S27aLight {
		param([int]$Port, [string]$Tag)
		$resp = Invoke-TestCmd $Port (New-LightCmd "s27a-$Tag" $points) 20000
		if (-not $resp.ok) { throw ("S27a light read failed on port {0}: {1}" -f $Port, $resp.error) }
		$map = [ordered]@{}
		foreach ($p in @($resp.result.points)) {
			$map[[string]$p.name] = [PSCustomObject]@{ sky = [int]$p.sky; block = [int]$p.block }
		}
		return $map
	}
	# "d1=14 d2=13 ..." for one layer.
	function Format-S27aLight {
		param($Reading, [string]$Layer = 'block')
		if ($null -eq $Reading) { return '' }
		$parts = foreach ($key in @($Reading.Keys)) { "{0}={1}" -f $key, $Reading[$key].$Layer }
		return ($parts -join ' ')
	}
	function Add-S27aRow {
		param([string]$Step, $A, $B, [string]$Note = '')
		$rows.Add([PSCustomObject]@{
				step = $Step
				blockA = (Format-S27aLight $A 'block')
				blockB = (Format-S27aLight $B 'block')
				skyA = (Format-S27aLight $A 'sky')
				skyB = (Format-S27aLight $B 'sky')
				note = $Note
			}) | Out-Null
	}
	function Set-S27aStand {
		param([int]$Port, [string]$Nick, $Stand, [string]$Tag)
		if ($ours) {
			$null = Invoke-TestCmd $Port (New-TpCmd "s27a-tp-$Tag" ([double]$Stand[0]) `
				([double]$Stand[1]) ([double]$Stand[2]) ([double]$Stand[3]) ([double]$Stand[4]))
		} else {
			$tp = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $Nick, `
					[double]$Stand[0], [double]$Stand[1], [double]$Stand[2], [double]$Stand[3], [double]$Stand[4])
			Invoke-VanillaConsole $tp | Out-Null
		}
		Start-Sleep -Milliseconds 700
	}
	function Get-S27aBlock {
		param([int]$Port, [string]$Tag, [int]$X, [int]$Y, [int]$Z)
		$b = (Invoke-TestCmd $Port (New-BlockCmd "s27a-$Tag" $X $Y $Z)).result.block
		return [string]$b.id
	}
	# Places one item through the real client path: creative slot 36, hotbar1,
	# a crosshair check on the traced base and a use tap.
	function Add-S27aPlace {
		param([int]$Port, [string]$Tag, [string]$Item, $Stand, $AimBase)
		Set-S27aStand $Port $nickA $Stand "$Tag-stand"
		$null = Invoke-TestCmd $Port (New-CreativeCmd "s27a-$Tag-item" $Item 36)
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27a-$Tag-sel" 'hotbar1' 'tap')
		Start-Sleep -Milliseconds 300
		$aim = (Invoke-TestCmd $Port (New-ObserveCmd "s27a-$Tag-aim")).result
		$onBase = ($aim.hitType -eq 'BLOCK' -and $null -ne $aim.hitBlock -and
			[int]$aim.hitBlock.x -eq [int]$AimBase[0] -and [int]$aim.hitBlock.y -eq [int]$AimBase[1] -and
			[int]$aim.hitBlock.z -eq [int]$AimBase[2])
		Add-Check $Result ("{0} {1}: the crosshair is on the traced base" -f $prefix, $Tag) $onBase `
			("hit={0} ({1},{2},{3}) expected=({4},{5},{6})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, `
				$aim.hitBlock.z, $AimBase[0], $AimBase[1], $AimBase[2])
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27a-$Tag-use" 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
	}
	# Breaks the block under the crosshair in creative (the start action breaks).
	#
	# One quick tap, not a held attack: a held attack that reaches the 5-tick
	# break cooldown (250 ms) chains into the base block below the placed one,
	# which made the later `glow2`/`opaque` aim checks flaky on vanilla. A
	# 100 ms tap ends before the cooldown, so exactly the intended block breaks.
	function Invoke-S27aBreak {
		param([int]$Port, [string]$Tag)
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27a-$Tag-tap" 'attack' 'tap' 100)
		Start-Sleep -Milliseconds $settle
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	$playable = Wait-ClientPlayable $portA 60
	Add-Check $Result 'S27a: the loading screen is gone before the edits' $playable.playable `
		("reads={0}" -f $playable.reads)
	if ($ours) {
		$mode = (Invoke-TestCmd $portA (New-ObserveCmd 's27a-mode')).result.gameMode
		Add-Check $Result 'S27a ours: A is in creative' ($mode -eq 'creative') "mode=$mode"
	} else {
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
		Set-VanillaGamerule 'random_tick_speed' '0'
		Set-VanillaGamerule 'spawn_mobs' 'false'
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
		}
		Start-Sleep -Seconds 2
		foreach ($cmd in @($Cfg.geometry)) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2
	}
	Set-S27aStand $portA $nickA $standA 'a'
	Set-S27aStand $portB $nickB $standB 'b'
	$null = Wait-ObserverChunksStable $portA 30

	$beforeA = Read-S27aLight $portA 'before-a'
	$beforeB = Read-S27aLight $portB 'before-b'
	Add-S27aRow 'before (platform only)' $beforeA $beforeB
	$dirtyBefore = @($beforeA.Keys | Where-Object { $beforeA[$_].block -ne 0 })
	Add-Check $Result 'S27a: the probe cells carry no block light before the source' `
		($dirtyBefore.Count -eq 0 -and @($beforeB.Keys | Where-Object { $beforeB[$_].block -ne 0 }).Count -eq 0) `
		("A={0} B={1}" -f (Format-S27aLight $beforeA), (Format-S27aLight $beforeB))

	# 1. Place the glowstone.
	Add-S27aPlace $portA 'glow' 'minecraft:glowstone' $standA $aimBase
	$srcA = Get-S27aBlock $portA 'src-a' $source[0] $source[1] $source[2]
	$srcB = Get-S27aBlock $portB 'src-b' $source[0] $source[1] $source[2]
	Add-Check $Result 'S27a: the glowstone is in the source cell for both clients' `
		($srcA -eq 'minecraft:glowstone' -and $srcB -eq 'minecraft:glowstone') ("A=$srcA B=$srcB")
	$afterA = Read-S27aLight $portA 'after-a'
	$afterB = Read-S27aLight $portB 'after-b'
	Add-S27aRow 'placed glowstone (immediately)' $afterA $afterB
	Start-Sleep -Milliseconds 1000
	$after1A = Read-S27aLight $portA 'after1-a'
	$after1B = Read-S27aLight $portB 'after1-b'
	Add-S27aRow 'placed glowstone (+1 s)' $after1A $after1B

	# 2. Break the glowstone. The crosshair now sits on the placed block.
	Invoke-S27aBreak $portA 'glow-break'
	$goneA = Get-S27aBlock $portA 'gone-a' $source[0] $source[1] $source[2]
	$goneB = Get-S27aBlock $portB 'gone-b' $source[0] $source[1] $source[2]
	Add-Check $Result 'S27a: the glowstone is gone after the break on both clients' `
		($goneA -eq 'minecraft:air' -and $goneB -eq 'minecraft:air') ("A=$goneA B=$goneB")
	$brkA = Read-S27aLight $portA 'brk-a'
	$brkB = Read-S27aLight $portB 'brk-b'
	Add-S27aRow 'broke glowstone' $brkA $brkB

	# 3. Put it back, then place an opaque block at d1 and break it again.
	Add-S27aPlace $portA 'glow2' 'minecraft:glowstone' $standA $aimBase
	$reA = Read-S27aLight $portA 're-a'
	$reB = Read-S27aLight $portB 're-b'
	Add-S27aRow 'glowstone placed again' $reA $reB
	Add-S27aPlace $portA 'opaque' 'minecraft:stone' $opaqueStand $aimOpaqueBase
	$opA = Get-S27aBlock $portA 'op-a' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	$opB = Get-S27aBlock $portB 'op-b' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	Add-Check $Result 'S27a: the opaque block is next to the source on both clients' `
		($opA -eq 'minecraft:stone' -and $opB -eq 'minecraft:stone') ("A=$opA B=$opB")
	$opLightA = Read-S27aLight $portA 'op-light-a'
	$opLightB = Read-S27aLight $portB 'op-light-b'
	Add-S27aRow 'opaque stone at d1 (glowstone still there)' $opLightA $opLightB
	Invoke-S27aBreak $portA 'opaque-break'
	$opGoneA = Get-S27aBlock $portA 'op-gone-a' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	$opGoneB = Get-S27aBlock $portB 'op-gone-b' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	Add-Check $Result 'S27a: the opaque block is gone after the break' `
		($opGoneA -eq 'minecraft:air' -and $opGoneB -eq 'minecraft:air') ("A=$opGoneA B=$opGoneB")
	$opBrkA = Read-S27aLight $portA 'op-brk-a'
	$opBrkB = Read-S27aLight $portB 'op-brk-b'
	Add-S27aRow 'broke the opaque stone' $opBrkA $opBrkB

	# 4. A late joiner: the glowstone is still at the source; B reconnects.
	$srcStill = Get-S27aBlock $portA 'still-a' $source[0] $source[1] $source[2]
	Add-Check $Result 'S27a: the glowstone is still at the source for the late join' `
		($srcStill -eq 'minecraft:glowstone') ("source=$srcStill")
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27a-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	Stop-ClientByName $nickB
	Start-Sleep -Seconds 2
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	Set-S27aStand $portB $nickB $standB 'b-late'
	$lateB = Read-S27aLight $portB 'late-b'
	Add-S27aRow 'B reconnected after the edit (late join)' $null $lateB 'fresh client loads the chunk from the server'

	# 4b. Sky probe for stage 2 (Шаг 33c, data only): put the opaque stone
	# back and keep it, then reconnect B under the new roof. A fresh client
	# trusts the server's sky array, so a fresh B that still reads 15 under the
	# stone (vanilla recalculates sky and stores 0) shows that the server-side
	# sky recalculation is needed for late joiners and restarts.
	Add-S27aPlace $portA 'roof' 'minecraft:stone' $opaqueStand $aimOpaqueBase
	$roofA = Get-S27aBlock $portA 'roof-a' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	$roofB = Get-S27aBlock $portB 'roof-b' $opaqueCell[0] $opaqueCell[1] $opaqueCell[2]
	Add-Check $Result 'S27a: the roof block is next to the source for both clients' `
		($roofA -eq 'minecraft:stone' -and $roofB -eq 'minecraft:stone') ("A=$roofA B=$roofB")
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27a-roof-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	Stop-ClientByName $nickB
	Start-Sleep -Seconds 2
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	Set-S27aStand $portB $nickB $standB 'b-roof-late'
	$roofLateB = Read-S27aLight $portB 'roof-late-b'
	Add-S27aRow 'roof kept: fresh B under it' $null $roofLateB `
		'stage-2 probe: client trusts the server sky array'

	# 5. Our server only: graceful stop + restart on the same save_dir, then a
	# fresh join reads the same cells. Vanilla has no equivalent here.
	if ($ours) {
		try { $null = Invoke-TestCmd $portA (New-SessionCmd 's27a-off-a2' 'disconnect') } catch { }
		try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27a-off-b2' 'disconnect') } catch { }
		Start-Sleep -Seconds 3
		Stop-ClientByName $nickA
		Stop-ClientByName $nickB
		Start-Sleep -Seconds 2
		$stopped = Stop-OursServer -Mode graceful -TimeoutSec 30
		Add-Check $Result 'S27a ours: the server stops gracefully before the restart' `
			($stopped.exited -and $stopped.exitCode -eq 0) `
			("exit={0} code={1}" -f $stopped.exited, $stopped.exitCode)
		$null = Restart-OursServer
		$null = Start-Client $nickA $portA (Get-Date)
		$null = Wait-ObserverChunksStable $portA 30
		Set-S27aStand $portA $nickA $standA 'a-restart'
		$restartSrc = Get-S27aBlock $portA 'restart-src' $source[0] $source[1] $source[2]
		Add-Check $Result 'S27a ours: the glowstone survived the restart' `
			($restartSrc -eq 'minecraft:glowstone') ("source=$restartSrc")
		$restartA = Read-S27aLight $portA 'restart-a'
		Add-S27aRow 'after server restart (fresh join)' $restartA $null 'same save_dir, new server generation'
	}

	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's27a-off-final-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27a-off-final-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3

	# Wire evidence: how many block_update and light_update packets each trace
	# carried. Vanilla answers an edit with light_update; our server does not.
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$wire = New-Object System.Collections.ArrayList
	foreach ($trace in $files) {
		$counts = @{}
		foreach ($row in @(Read-TraceMatches $trace.FullName @('minecraft:block_update', 'minecraft:light_update', 'minecraft:section_blocks_update'))) {
			$key = [string]$row.name
			if (-not $counts.ContainsKey($key)) { $counts[$key] = 0 }
			$counts[$key]++
		}
		$wire.Add([PSCustomObject]@{
				trace = $trace.Name
				blockUpdate = [int]$counts['minecraft:block_update']
				lightUpdate = [int]$counts['minecraft:light_update']
				sectionBlocksUpdate = [int]$counts['minecraft:section_blocks_update']
			}) | Out-Null
	}
	$totalLight = ($wire | Measure-Object -Property lightUpdate -Sum).Sum
	Add-Info $Result ("{0}: light_update is recorded on the wire" -f $prefix) `
		("traces={0} light_update={1}" -f $wire.Count, $totalLight)

	$out = Join-Path $RunDir 's27a-light.json'
	[PSCustomObject]@{
		target = $Target
		source = $source
		probes = $probes
		rows = @($rows)
		wire = @($wire)
	} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $out -Encoding utf8
	$script:s7Facts.Add(("S27a rows -> {0}" -f $out)) | Out-Null
}

# --- Step 40: survival core vanilla traces ----------------------------------
# 40b collects the vanilla behaviour of the survival core in six topics. The
# mod drives the real client UI paths (InventoryCommands) and the proxy records
# the packets; every scenario below writes an artifact with the wire rows (id,
# name, direction, hex) and the client-side observations, and its checks fail
# if the expected path did not run. The tables in
# docs/STEP40-VANILLA-TRACES.md are built from these artifacts.
#
# All five are vanilla-only: our server does not implement the survival core
# yet; SURVIVAL-PLAN.md schedules that implementation next.

function Get-S40StackFacts {
	param($Inventory, [string]$ItemId)
	if ($null -eq $Inventory -or $null -eq $Inventory.slots) { return @() }
	return @($Inventory.slots |
		Where-Object { -not [bool]$_.stack.empty -and [string]$_.stack.id -eq $ItemId } |
		Sort-Object { [int]$_.slot } |
		ForEach-Object {
			[PSCustomObject]@{ slot = [int]$_.slot; count = [int]$_.stack.count; damage = [int]$_.stack.damage }
		})
}

function Get-S40SlotStack {
	param($Inventory, [int]$Slot)
	if ($null -eq $Inventory -or $null -eq $Inventory.slots) { return $null }
	$hit = @($Inventory.slots | Where-Object { [int]$_.slot -eq $Slot })
	if ($hit.Count -eq 0) { return $null }
	return $hit[0].stack
}

function Get-S40TraceLineCount {
	param([string]$Path)
	if (-not (Test-Path -LiteralPath $Path)) { return 0 }
	$count = 0
	$stream = [IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite')
	try {
		$reader = New-Object IO.StreamReader($stream)
		try { while ($null -ne $reader.ReadLine()) { $count++ } } finally { $reader.Dispose() }
	} finally { $stream.Dispose() }
	return $count
}

function Write-S40Artifact {
	param([string]$Name, $Document)
	$path = Join-Path $traceDir ("{0}-samples.json" -f $Name)
	$Document | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $path -Encoding utf8
	$script:s7Facts.Add(("S40 artifact {0}: {1}" -f $Name, $path)) | Out-Null
	$goldenDir = Join-Path (Join-Path $env:MINERUST_DATA 'golden') 'step40'
	if (-not (Test-Path -LiteralPath $goldenDir)) { New-Item -ItemType Directory -Path $goldenDir | Out-Null }
	Copy-Item -LiteralPath $path -Destination (Join-Path $goldenDir ("{0}-samples.json" -f $Name)) -Force
	return $path
}

function Get-S40GiveTool {
	param([int]$Port, [string]$Nick, [string]$ItemId, [int]$Damage)
	Invoke-VanillaConsole ("clear {0}" -f $Nick) | Out-Null
	$forms = @(("{0}[minecraft:damage={1}]" -f $ItemId, $Damage), ("{0}[damage={1}]" -f $ItemId, $Damage))
	foreach ($form in $forms) {
		Invoke-VanillaConsole ("give {0} {1}" -f $Nick, $form) | Out-Null
		Start-Sleep -Milliseconds 450
		$inv = (Invoke-TestCmd $Port (New-InventoryCmd 's32-give-check')).result
		$facts = Get-S40StackFacts $inv $ItemId
		if ($facts.Count -gt 0) {
			return [PSCustomObject]@{ form = $form; damage = [int]$facts[0].damage; ok = $true }
		}
	}
	return [PSCustomObject]@{ form = $null; damage = -1; ok = $false }
}

# Topic 1+2: block break drop, Q / Ctrl+Q and pickup. One survival client
# stands on a stone platform at y=base+1 looking straight down; /give and
# /setblock build the two sources (a stack in the hotbar and a dirt block), and
# the mod's drop/items/inventory commands read the client state.
function Invoke-S30 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S30: skipped on ours (vanilla trace collection)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$stackSize = [int]$Cfg.stackSize
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
	Start-Sleep -Milliseconds 800

	$line = [string]::Format($inv, "tp {0} {1} {2} {3} 0 90", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))
	Invoke-VanillaConsole $line | Out-Null
	Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:stone {1}" -f $nickA, $stackSize) | Out-Null
	Start-Sleep -Milliseconds $settle
	$null = Invoke-TestCmd $portA (New-KeyCmd 's30-hotbar0' 'hotbar0' 'tap')
	Start-Sleep -Milliseconds 400

	$inv0 = (Invoke-TestCmd $portA (New-InventoryCmd 's30-inv0')).result
	$stone0 = Get-S40StackFacts $inv0 'minecraft:stone'
	Add-Check $Result 'S30: /give put the stone stack into the hotbar' `
		($stone0.Count -ge 1 -and [int]$stone0[0].count -eq $stackSize) `
		("stacks={0} count={1}" -f $stone0.Count, $(if ($stone0.Count -gt 0) { $stone0[0].count } else { 'none' }))

	# 1) Q: one item.
	$dropOne = (Invoke-TestCmd $portA (New-DropCmd 's30-drop-one' $false)).result
	Start-Sleep -Milliseconds 700
	$items1 = (Invoke-TestCmd $portA (New-ItemsCmd 's30-items1' 8)).result
	$stoneItems1 = @($items1.items | Where-Object { $_.stack.id -eq 'minecraft:stone' })
	Add-Check $Result 'S30: Q spawns one stone item entity' `
		($stoneItems1.Count -ge 1 -and [int]$stoneItems1[0].stack.count -eq 1) `
		("entities={0} counts={1}" -f $stoneItems1.Count, (($stoneItems1 | ForEach-Object { $_.stack.count }) -join ','))
	Start-Sleep -Seconds 3
	$inv1 = (Invoke-TestCmd $portA (New-InventoryCmd 's30-inv1')).result
	$stone1 = Get-S40StackFacts $inv1 'minecraft:stone'
	Add-Check $Result 'S30: the dropped stone is picked up again' `
		($stone1.Count -ge 1 -and [int]$stone1[0].count -eq $stackSize) `
		("count={0}" -f $(if ($stone1.Count -gt 0) { $stone1[0].count } else { 'none' }))

	# 2) Ctrl+Q: the whole stack.
	$dropAll = (Invoke-TestCmd $portA (New-DropCmd 's30-drop-all' $true)).result
	Start-Sleep -Milliseconds 700
	$items2 = (Invoke-TestCmd $portA (New-ItemsCmd 's30-items2' 8)).result
	$stoneItems2 = @($items2.items | Where-Object { $_.stack.id -eq 'minecraft:stone' })
	Add-Check $Result 'S30: Ctrl+Q spawns the whole stone stack' `
		($stoneItems2.Count -ge 1 -and [int]$stoneItems2[0].stack.count -eq $stackSize) `
		("entities={0} counts={1}" -f $stoneItems2.Count, (($stoneItems2 | ForEach-Object { $_.stack.count }) -join ','))
	Start-Sleep -Seconds 3
	$inv2 = (Invoke-TestCmd $portA (New-InventoryCmd 's30-inv2')).result
	$stone2 = Get-S40StackFacts $inv2 'minecraft:stone'
	Add-Check $Result 'S30: the whole dropped stack is picked up again' `
		($stone2.Count -ge 1 -and [int]$stone2[0].count -eq $stackSize) `
		("count={0}" -f $(if ($stone2.Count -gt 0) { $stone2[0].count } else { 'none' }))

	# 3) Block break: the block's own drop becomes an item entity.
	Invoke-VanillaConsole ("setblock {0} {1} {2} minecraft:dirt" -f $x, $base, $z) | Out-Null
	Start-Sleep -Milliseconds 500
	$null = Invoke-TestCmd $portA (New-KeyCmd 's30-attack-on' 'attack' 'down')
	Start-Sleep -Milliseconds 2500
	$null = Invoke-TestCmd $portA (New-KeyCmd 's30-attack-up' 'attack' 'up')
	Start-Sleep -Milliseconds 700
	$items3 = (Invoke-TestCmd $portA (New-ItemsCmd 's30-items3' 8)).result
	$dirtItems = @($items3.items | Where-Object { $_.stack.id -eq 'minecraft:dirt' })
	Start-Sleep -Seconds 2
	$inv3 = (Invoke-TestCmd $portA (New-InventoryCmd 's30-inv3')).result
	$dirt3 = Get-S40StackFacts $inv3 'minecraft:dirt'
	# The player stands directly above the broken cell, so the drop is picked
	# up almost immediately; the entity read can legitimately only see the
	# inventory half. Either observation proves the block drop happened.
	Add-Check $Result 'S30: breaking dirt produces a dirt drop' `
		($dirtItems.Count -ge 1 -or $dirt3.Count -ge 1) `
		("entities={0} picked={1}" -f $dirtItems.Count, $(if ($dirt3.Count -gt 0) { $dirt3[0].count } else { 0 }))
	Add-Check $Result 'S30: the block drop is picked up' ($dirt3.Count -ge 1) `
		("count={0}" -f $(if ($dirt3.Count -gt 0) { $dirt3[0].count } else { 'none' }))

	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:player_action'
	if (-not $aTrace) {
		Add-Check $Result 'S30: the client trace is available' $false ("files={0}" -f $files.Count)
		return
	}
	$names = @(
		'minecraft:player_action', 'minecraft:add_entity', 'minecraft:set_entity_data',
		'minecraft:set_entity_motion', 'minecraft:teleport_entity', 'minecraft:remove_entities',
		'minecraft:container_set_slot', 'minecraft:container_set_content',
		'minecraft:set_held_slot', 'minecraft:block_destruction', 'minecraft:level_event',
		'minecraft:block_changed_ack', 'minecraft:set_cursor_item'
	)
	$wire = @(Get-S40WireRows $aTrace.FullName $names)
	$actions = @(Get-S40PlayerActions $aTrace.FullName)
	Add-Check $Result 'S30: the drops and the dig are on the wire' ($actions.Count -ge 4) `
		("player_action={0} actions={1}" -f $actions.Count, (($actions | ForEach-Object { $_.action }) -join ','))
	Add-Check $Result 'S30: the break sends player_action start and finish' `
		(@($actions | Where-Object { $_.action -eq 0 }).Count -ge 1 -and @($actions | Where-Object { $_.action -in @(2, 3) }).Count -ge 1) `
		("start={0} finish={1}" -f @($actions | Where-Object { $_.action -eq 0 }).Count, @($actions | Where-Object { $_.action -in @(2, 3) }).Count)
	$addEntities = @($wire | Where-Object { $_.name -eq 'minecraft:add_entity' -and $_.dir -eq 'clientbound' })
	Add-Check $Result 'S30: the server spawns item entities (add_entity)' ($addEntities.Count -ge 3) `
		("add_entity={0}" -f $addEntities.Count)
	$contentRows = @($wire | Where-Object { $_.name -eq 'minecraft:container_set_content' -or $_.name -eq 'minecraft:container_set_slot' })
	Add-Check $Result 'S30: pickups arrive as container content updates' ($contentRows.Count -ge 1) `
		("rows={0}" -f $contentRows.Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's30'
		source    = $aTrace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		steps     = @(
			[PSCustomObject]@{ name = 'drop_one'; result = $dropOne; entities = $items1.items; inventory = $inv0 },
			[PSCustomObject]@{ name = 'drop_all'; result = $dropAll; entities = $items2.items; inventory = $inv1 },
			[PSCustomObject]@{ name = 'break_dirt'; entities = $items3.items; inventory = $inv2 }
		)
		actions   = @($actions)
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's30' $document
	Add-Info $Result 'S30 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's30-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# Topic 3: the player inventory menu. Opens the real InventoryScreen, then
# every click goes through MultiPlayerGameMode.handleContainerInput: pick and
# place, quick-move the 2x2 result, swap with a hotbar key, pickup-all and
# throw. The creative menu (set_creative_mode_slot) is re-recorded at the end.
function Invoke-S31 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S31: skipped on ours (vanilla trace collection)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
	Start-Sleep -Milliseconds 800
	$line = [string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))
	Invoke-VanillaConsole $line | Out-Null
	Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:oak_log 4" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:stick 2" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds $settle

	$open = (Invoke-TestCmd $portA (New-ContainerOpenCmd 's31-open')).result
	Add-Check $Result 'S31: container_open shows the player InventoryScreen' `
		([string]$open.screen -eq 'InventoryScreen') ("screen={0}" -f $open.screen)
	Start-Sleep -Milliseconds 400
	$inv0 = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv0')).result
	$logFacts = Get-S40StackFacts $inv0 'minecraft:oak_log'
	$stickFacts = Get-S40StackFacts $inv0 'minecraft:stick'
	Add-Check $Result 'S31: the inventory read sees the given stacks' `
		($logFacts.Count -ge 1 -and $stickFacts.Count -ge 1 -and [int]$inv0.containerSlots -eq 46) `
		("slots={0} logs={1} sticks={2}" -f $inv0.containerSlots, $logFacts.Count, $stickFacts.Count)
	if ($logFacts.Count -eq 0 -or $stickFacts.Count -eq 0) { return }
	$logSlot = [int]$logFacts[0].slot
	$stickSlot = [int]$stickFacts[0].slot

	# 2x2: one log in craft slot 1 -> result slot 0 has 4 planks. Put the rest
	# of the log stack back before the quick-move so the cursor is empty.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-pick-log' $logSlot 0 'pick')
	Start-Sleep -Milliseconds 250
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-place-log' 1 1 'pick')
	Start-Sleep -Milliseconds 250
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-return-log' $logSlot 0 'pick')
	Start-Sleep -Milliseconds 300
	$invCraft = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-craft')).result
	$gridLog = Get-S40SlotStack $invCraft 1
	$resultStack = Get-S40SlotStack $invCraft 0
	Add-Check $Result 'S31: the 2x2 log recipe appears in the result slot' `
		($gridLog.id -eq 'minecraft:oak_log' -and [int]$gridLog.count -eq 1 -and `
			$resultStack.id -eq 'minecraft:oak_planks' -and [int]$resultStack.count -eq 4) `
		("grid={0}x{1} result={2}x{3}" -f $gridLog.id, $gridLog.count, $resultStack.id, $resultStack.count)
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-quick-move-result' 0 0 'quick_move')
	Start-Sleep -Milliseconds 400
	$invPlanks = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-planks')).result
	$planks = Get-S40StackFacts $invPlanks 'minecraft:oak_planks'
	Add-Check $Result 'S31: quick-move crafts the planks into the inventory' `
		($planks.Count -ge 1 -and [int]$planks[0].count -eq 4) `
		("planckStacks={0} count={1}" -f $planks.Count, $(if ($planks.Count -gt 0) { $planks[0].count } else { 'none' }))

	# Swap: move the planks onto hotbar key 4 (menu slot 40).
	$planckSlot = if ($planks.Count -gt 0) { [int]$planks[0].slot } else { 9 }
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-swap' $planckSlot 4 'swap')
	Start-Sleep -Milliseconds 350
	$invSwap = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-swap')).result
	$swapped = Get-S40SlotStack $invSwap 40
	Add-Check $Result 'S31: swap puts the stack on hotbar key 4' `
		($swapped.id -eq 'minecraft:oak_planks' -and [int]$swapped.count -eq 4) `
		("slot40={0}x{1}" -f $swapped.id, $swapped.count)

	# Pickup-all: split the sticks into two slots, then double-click one.
	# A real double-click is two clicks: the first PICKUP takes the clicked
	# stack and leaves the slot empty, the second PICKUP_ALL (on that now
	# empty slot) collects the matching stacks. 26.3's PICKUP_ALL ignores a
	# click whose slot still holds an item, so both steps are needed.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-pick-sticks' $stickSlot 0 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-split-1' 9 1 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-split-2' 10 1 'pick')
	Start-Sleep -Milliseconds 200
	$invSplit = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-split')).result
	$slot9 = Get-S40SlotStack $invSplit 9
	$slot10 = Get-S40SlotStack $invSplit 10
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-pick-one' 9 0 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-pickup-all' 9 0 'pickup_all')
	Start-Sleep -Milliseconds 300
	$invAll = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-all')).result
	Add-Check $Result 'S31: pickup-all collects the split sticks onto the cursor' `
		($slot9.id -eq 'minecraft:stick' -and $slot10.id -eq 'minecraft:stick' -and `
			$invAll.carried.id -eq 'minecraft:stick' -and [int]$invAll.carried.count -eq 2) `
		("slot9={0} slot10={1} carried={2}x{3}" -f $slot9.count, $slot10.count, $invAll.carried.id, $invAll.carried.count)

	# Put the cursor stack down, then verify BOTH throw buttons by record:
	# button 0 drops one item, button 1 drops the stack (step 43b.3).
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-place-sticks' 9 0 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-throw-one' 9 0 'throw')
	Start-Sleep -Milliseconds 500
	$invOne = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-throw-one')).result
	$itemsOne = (Invoke-TestCmd $portA (New-ItemsCmd 's31-items-throw-one' 8)).result
	$oneEntities = @($itemsOne.items | Where-Object { $_.stack.id -eq 'minecraft:stick' })
	$slotAfterOne = Get-S40SlotStack $invOne 9
	Add-Check $Result 'S31: throw button 0 drops exactly one item' `
		($oneEntities.Count -ge 1 -and [int]$oneEntities[0].stack.count -eq 1 -and `
			[int]$slotAfterOne.count -eq 1) `
		("entities={0} counts={1} slot9={2}" -f $oneEntities.Count, `
			(($oneEntities | ForEach-Object { $_.stack.count }) -join ','), $slotAfterOne.count)

	# The one remaining stick is thrown as a stack (button 1).
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's31-throw' 9 1 'throw')
	Start-Sleep -Milliseconds 500
	$invAfter = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-throw')).result
	$slotAfterAll = Get-S40SlotStack $invAfter 9
	Add-Check $Result 'S31: throw button 1 clears the slot' ([bool]$slotAfterAll.empty) `
		("slot9={0}" -f $slotAfterAll.id)

	$close = (Invoke-TestCmd $portA (New-ContainerCloseCmd 's31-close')).result
	Add-Check $Result 'S31: container_close leaves the screen' ([string]$close.screen -eq 'none') `
		("screen={0}" -f $close.screen)

	# Creative menu: the real handleCreativeModeItemAdd path.
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 800
	$null = Invoke-TestCmd $portA (New-CreativeCmd 's31-creative' 'minecraft:diamond' 38 1)
	Start-Sleep -Milliseconds 500
	$invCreative = (Invoke-TestCmd $portA (New-InventoryCmd 's31-inv-creative')).result
	$diamond = Get-S40SlotStack $invCreative 38
	Add-Check $Result 'S31: the creative menu add fills hotbar slot 2 (38)' `
		($diamond.id -eq 'minecraft:diamond' -and [int]$diamond.count -eq 1) `
		("slot38={0}x{1}" -f $diamond.id, $diamond.count)

	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:container_click'
	if (-not $aTrace) {
		Add-Check $Result 'S31: the client trace is available' $false ("files={0}" -f $files.Count)
		return
	}
	$names = @(
		'minecraft:container_click', 'minecraft:container_close', 'minecraft:container_set_content',
		'minecraft:container_set_slot', 'minecraft:container_set_data', 'minecraft:set_cursor_item',
		'minecraft:set_held_slot', 'minecraft:set_creative_mode_slot', 'minecraft:player_action',
		'minecraft:add_entity', 'minecraft:set_entity_data'
	)
	$wire = @(Get-S40WireRows $aTrace.FullName $names)
	$clicks = @(Get-S40ContainerClicks $aTrace.FullName)
	Add-Check $Result 'S31: every click is a serverbound container_click' ($clicks.Count -ge 10) `
		("clicks={0} modes={1}" -f $clicks.Count, (($clicks | ForEach-Object { $_.mode }) -join ','))
	Add-Check $Result 'S31: the clicks carry the four ContainerInput modes' `
		(@($clicks | Where-Object { $_.mode -eq 0 }).Count -ge 1 -and `
			@($clicks | Where-Object { $_.mode -eq 1 }).Count -ge 1 -and `
			@($clicks | Where-Object { $_.mode -eq 2 }).Count -ge 1 -and `
			@($clicks | Where-Object { $_.mode -eq 4 }).Count -ge 1) `
		("pickup={0} quickMove={1} swap={2} throw={3} pickupAll={4}" -f `
			@($clicks | Where-Object { $_.mode -eq 0 }).Count, @($clicks | Where-Object { $_.mode -eq 1 }).Count, `
			@($clicks | Where-Object { $_.mode -eq 2 }).Count, @($clicks | Where-Object { $_.mode -eq 4 }).Count, `
			@($clicks | Where-Object { $_.mode -eq 6 }).Count)
	$closeRows = @($wire | Where-Object { $_.name -eq 'minecraft:container_close' -and $_.dir -eq 'serverbound' })
	Add-Check $Result 'S31: closing the inventory sends container_close' ($closeRows.Count -ge 1) `
		("rows={0}" -f $closeRows.Count)
	$creativeRows = @($wire | Where-Object { $_.name -eq 'minecraft:set_creative_mode_slot' -and $_.dir -eq 'serverbound' })
	Add-Check $Result 'S31: the creative menu add sends set_creative_mode_slot' ($creativeRows.Count -ge 1) `
		("rows={0}" -f $creativeRows.Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's31'
		source    = $aTrace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		inventories = [PSCustomObject]@{
			start = $inv0; craft = $invCraft; planks = $invPlanks; swap = $invSwap
			split = $invSplit; pickupAll = $invAll; creative = $invCreative
		}
		clicks    = @($clicks)
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's31' $document
	Add-Info $Result 'S31 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's31-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# Topic 4: tools. Each case clears the inventory, gives one tool (or none for
# the hand case), places one stone at the same cell, stands above it looking
# down and holds attack. The trace's player_action start/finish pair gives the
# dig duration; the inventory gives the durability damage. The damaged-tool
# cases use /give item components and try both namespace forms.
function Invoke-S32 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S32: skipped on ours (vanilla trace collection)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$trace = Get-FreshTrace $watermark
	if (-not $trace) { Add-Check $Result 'S32: the client trace is available' $false 'no trace file'; return }
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Invoke-VanillaConsole 'difficulty peaceful' | Out-Null
	Start-Sleep -Milliseconds 800

	$caseFacts = New-Object System.Collections.ArrayList
	foreach ($case in @($Cfg.cases)) {
		$name = [string]$case.name
		$itemId = [string]$case.itemId
		$damage = if ($null -ne $case.damage) { [int]$case.damage } else { -1 }
		Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
		$give = $null
		if ($itemId) {
			if ($damage -ge 0) {
				$give = Get-S40GiveTool $portA $nickA $itemId $damage
			} else {
				Invoke-VanillaConsole ("give {0} {1}" -f $nickA, $itemId) | Out-Null
			}
			Start-Sleep -Milliseconds 450
			$null = Invoke-TestCmd $portA (New-KeyCmd ("s32-$name-hotbar") 'hotbar0' 'tap')
			Start-Sleep -Milliseconds 200
		}
		Invoke-VanillaConsole ("setblock {0} {1} {2} minecraft:stone" -f $x, $base, $z) | Out-Null
		$line = [string]::Format($inv, "tp {0} {1} {2} {3} 0 90", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))
		Invoke-VanillaConsole $line | Out-Null
		Start-Sleep -Milliseconds 700

		$lineStart = Get-S40TraceLineCount $trace.FullName
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s32-$name-attack-on") 'attack' 'down')
		Start-Sleep -Milliseconds ([int]$case.holdMs)
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s32-$name-attack-up") 'attack' 'up')
		Start-Sleep -Milliseconds 600
		$lineEnd = Get-S40TraceLineCount $trace.FullName

		$after = (Invoke-TestCmd $portA (New-ObserveCmd ("s32-$name-after"))).result
		$gone = $true
		if ($null -ne $after -and $null -ne $after.hitBlock) {
			$gone = -not ([int]$after.hitBlock.x -eq $x -and [int]$after.hitBlock.y -eq $base -and [int]$after.hitBlock.z -eq $z)
		}
		$invAfter = (Invoke-TestCmd $portA (New-InventoryCmd ("s32-$name-inv"))).result
		$toolFacts = if ($itemId) { @(Get-S40StackFacts $invAfter $itemId) } else { @() }
		$toolDamage = if ($toolFacts.Count -gt 0) { [int]$toolFacts[0].damage } else { -1 }
		$fact = [PSCustomObject]@{
			name = $name; itemId = $itemId; holdMs = [int]$case.holdMs; lineStart = $lineStart; lineEnd = $lineEnd
			blockGone = $gone; toolCount = $toolFacts.Count; toolDamage = $toolDamage
			give = $give; durationMs = -1; startMs = -1; finishMs = -1
		}
		$caseFacts.Add($fact) | Out-Null
		Add-Check $Result ("S32 {0}: the stone block is gone" -f $name) $gone `
			("hit={0}" -f $(if ($null -ne $after -and $null -ne $after.hitBlock) { "$($after.hitBlock.x),$($after.hitBlock.y),$($after.hitBlock.z)" } else { 'none' }))
		if ($damage -ge 0) {
			Add-Check $Result ("S32 {0}: the damaged tool was given" -f $name) ($null -ne $give -and $give.ok) `
				("form={0} damage={1}" -f $(if ($give) { $give.form } else { 'none' }), $toolDamage)
			Add-Check $Result ("S32 {0}: the durability damage moved" -f $name) ($toolDamage -eq ($damage + 1) -or $toolFacts.Count -eq 0) `
				("before={0} after={1} count={2}" -f $damage, $toolDamage, $toolFacts.Count)
		}
	}

	Start-Sleep -Seconds 1
	$actions = @(Get-S40PlayerActions $trace.FullName)
	foreach ($fact in $caseFacts) {
		$rows = @($actions | Where-Object { $_.line -ge $fact.lineStart -and $_.line -le $fact.lineEnd })
		$starts = @($rows | Where-Object { $_.action -eq 0 })
		$finishes = @($rows | Where-Object { $_.action -in @(2, 3) })
		if ($starts.Count -gt 0 -and $finishes.Count -gt 0) {
			$start = $starts[0]
			# The first finish after the first start is the target block's own
			# stop; holding on past the break adds a second start/finish pair on
			# the unbreakable floor below, which must not stretch the duration.
			$finish = $finishes[0]
			$fact | Add-Member -NotePropertyName startMs -NotePropertyValue ([double]$start.ms) -Force
			$fact | Add-Member -NotePropertyName finishMs -NotePropertyValue ([double]$finish.ms) -Force
			$fact | Add-Member -NotePropertyName durationMs -NotePropertyValue ([double]($finish.ms - $start.ms)) -Force
		}
		Add-Check $Result ("S32 {0}: the trace has a dig start and finish" -f $fact.name) `
			($fact.durationMs -ge 0) ("start={0} finish={1} duration={2}ms" -f $fact.startMs, $fact.finishMs, $fact.durationMs)
	}
	$wireNames = @('minecraft:player_action', 'minecraft:block_destruction', 'minecraft:level_event',
		'minecraft:block_changed_ack', 'minecraft:container_set_slot', 'minecraft:container_set_content',
		'minecraft:set_cursor_item', 'minecraft:command_suggestion', 'minecraft:chat_command')
	$wire = @(Get-S40WireRows $trace.FullName $wireNames)
	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's32'
		source    = $trace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		cases     = @($caseFacts)
		actions   = @($actions)
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's32' $document
	Add-Info $Result 'S32 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's32-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# Topic 5: health, food, regeneration, death, drops and respawn. The server
# console applies the damage/hunger/effect and the client is read through
# `vitals`; the death drops are `items` before the respawn command.
# S59fall (step 59a): fall damage by height, the death message, keep_inventory
# and immediate_respawn. Vanilla-only trace collection.
function Invoke-S59fall {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S59fall: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$heights = @($Cfg.fallHeights)
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$feetY = $base + 1.0

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$trace = Get-FreshTrace $watermark
	if (-not $trace) { Add-Check $Result 'S59fall: the client trace is available' $false 'no trace file'; return }
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Set-VanillaGamerule 'natural_health_regeneration' 'false'
	Set-VanillaGamerule 'keep_inventory' 'false'
	Set-VanillaGamerule 'immediate_respawn' 'false'
	Set-VanillaGamerule 'show_death_messages' 'true'
	Invoke-VanillaConsole 'difficulty normal' | Out-Null
	Start-Sleep -Milliseconds 800
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), $feetY, ($z + 0.5))) | Out-Null
	Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds $settle

	function Get-Vitals([string]$Tag) { (Invoke-TestCmd $portA (New-VitalsCmd $Tag)).result }

	# Part A: fall from y = feet + h. Instant health tops the player up before
	# every drop so the damage is read from a full 20.
	$falls = New-Object System.Collections.ArrayList
	foreach ($h in $heights) {
		Invoke-VanillaConsole ("effect give {0} minecraft:instant_health 1 10" -f $nickA) | Out-Null
		Start-Sleep -Milliseconds 400
		$before = Get-Vitals ("s59fall-before-{0}" -f $h)
		Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($feetY + $h), ($z + 0.5))) | Out-Null
		$after = $null
		$landed = $false
		for ($i = 0; $i -lt 30; $i++) {
			Start-Sleep -Milliseconds 200
			$after = Get-Vitals ("s59fall-after-{0}-{1}" -f $h, $i)
			if ([double]$after.pos.y -le ($feetY + 0.05)) { $landed = $true; break }
		}
		Start-Sleep -Milliseconds 300
		$after = Get-Vitals ("s59fall-final-{0}" -f $h)
		$damage = [double]$before.health - [double]$after.health
		$falls.Add([PSCustomObject]@{
				height = [int]$h; beforeHealth = [double]$before.health
				afterHealth = [double]$after.health; damage = $damage; landed = $landed
			}) | Out-Null
		Add-Check $Result ("S59fall: h={0} fall is recorded" -f $h) $landed `
			("before={0} after={1} damage={2}" -f $before.health, $after.health, $damage)
	}

	# Part B: keep_inventory=false death, message and drops, then respawn.
	Invoke-VanillaConsole ("effect clear {0}" -f $nickA) | Out-Null
	Set-VanillaGamerule 'keep_inventory' 'false'
	Invoke-VanillaConsole ("give {0} minecraft:stone 5" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:cooked_beef 3" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 500
	$bLine = Get-S40TraceLineCount $trace.FullName
	Invoke-VanillaConsole ("damage {0} 100" -f $nickA) | Out-Null
	$dead = $null
	for ($i = 0; $i -lt 20; $i++) {
		Start-Sleep -Milliseconds 250
		$dead = Get-Vitals ("s59fall-dead-{0}" -f $i)
		if ([bool]$dead.dead) { break }
	}
	Add-Check $Result 'S59fall: keep_inventory=false death reaches health 0' `
		([bool]$dead.dead -and [double]$dead.health -le 0) ("health={0} dead={1}" -f $dead.health, $dead.dead)
	Start-Sleep -Milliseconds 800
	$respB = (Invoke-TestCmd $portA (New-RespawnCmd 's59fall-respawn-b')).result
	Start-Sleep -Seconds 2
	$aliveB = Get-Vitals 's59fall-alive-b'
	$wireB = @(Get-S40WireRows $trace.FullName @(
			'minecraft:set_health', 'minecraft:entity_event', 'minecraft:add_entity',
			'minecraft:remove_entities', 'minecraft:client_command', 'minecraft:respawn',
			'minecraft:game_event', 'minecraft:player_info_update', 'minecraft:system_chat',
			'minecraft:player_chat'))
	$deathRows = @($wireB | Where-Object { [int]$_.line -gt $bLine })
	$deathSpawns = @(@(Get-S40EntitySpawns $trace.FullName) | Where-Object { $_.type -eq 'minecraft:item' -and [int]$_.line -gt $bLine })
	$deathMessages = @($deathRows | Where-Object { $_.name -in @('minecraft:system_chat', 'minecraft:player_chat') })
	Add-Check $Result 'S59fall: keep_inventory=false drops items on death' ($deathSpawns.Count -ge 1) `
		("deathSpawns={0}" -f $deathSpawns.Count)
	Add-Check $Result 'S59fall: respawn after death is alive at full health' `
		(-not [bool]$aliveB.dead -and [double]$aliveB.health -eq [double]$aliveB.maxHealth) `
		("wasDead={0} health={1}" -f $respB.wasDead, $aliveB.health)

	# Part C: keep_inventory=true keeps the inventory across the death.
	Set-VanillaGamerule 'keep_inventory' 'true'
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), $feetY, ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 500
	Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:stone 5" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 500
	$invBeforeC = (Invoke-TestCmd $portA (New-InventoryCmd 's59fall-inv-before-c')).result
	$stoneBeforeC = @(Get-S40StackFacts $invBeforeC 'minecraft:stone')
	$stoneCountC = if ($stoneBeforeC.Count -gt 0) { [int]$stoneBeforeC[0].count } else { 0 }
	$cLine = Get-S40TraceLineCount $trace.FullName
	Invoke-VanillaConsole ("damage {0} 100" -f $nickA) | Out-Null
	$deadC = $null
	for ($i = 0; $i -lt 20; $i++) {
		Start-Sleep -Milliseconds 250
		$deadC = Get-Vitals ("s59fall-dead-c-{0}" -f $i)
		if ([bool]$deadC.dead) { break }
	}
	$respC = (Invoke-TestCmd $portA (New-RespawnCmd 's59fall-respawn-c')).result
	Start-Sleep -Seconds 2
	$invAfterC = (Invoke-TestCmd $portA (New-InventoryCmd 's59fall-inv-after-c')).result
	$stoneAfterC = @(Get-S40StackFacts $invAfterC 'minecraft:stone')
	$stoneCountAfterC = if ($stoneAfterC.Count -gt 0) { [int]$stoneAfterC[0].count } else { 0 }
	$spawnsC = @(@(Get-S40EntitySpawns $trace.FullName) | Where-Object { $_.type -eq 'minecraft:item' -and [int]$_.line -gt $cLine })
	Add-Check $Result 'S59fall: keep_inventory=true keeps the stone' ($stoneCountC -eq 5 -and $stoneCountAfterC -eq 5) `
		("stone {0} -> {1}; deathSpawns={2}" -f $stoneCountC, $stoneCountAfterC, $spawnsC.Count)

	# Part D: immediate_respawn=true. Kill and watch whether a respawn arrives
	# without the client sending PERFORM_RESPAWN.
	Set-VanillaGamerule 'keep_inventory' 'false'
	Set-VanillaGamerule 'immediate_respawn' 'true'
	Start-Sleep -Milliseconds 500
	$dLine = Get-S40TraceLineCount $trace.FullName
	Invoke-VanillaConsole ("damage {0} 100" -f $nickA) | Out-Null
	Start-Sleep -Seconds 3
	$aliveD = Get-Vitals 's59fall-alive-d'
	$wireD = @(Get-S40WireRows $trace.FullName @('minecraft:client_command', 'minecraft:respawn', 'minecraft:set_health'))
	$dRows = @($wireD | Where-Object { [int]$_.line -gt $dLine })
	$dRespawn = @($dRows | Where-Object { $_.name -eq 'minecraft:respawn' -and $_.dir -eq 'clientbound' })
	$dCommand = @($dRows | Where-Object { $_.name -eq 'minecraft:client_command' -and $_.dir -eq 'serverbound' })
	Add-Info $Result 'S59fall: immediate_respawn result' `
		("alive={0} health={1} respawnRows={2} clientCommandRows={3}" -f (-not [bool]$aliveD.dead), $aliveD.health, $dRespawn.Count, $dCommand.Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's59fall'
		source    = $trace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		falls     = @($falls)
		death     = [PSCustomObject]@{
			dead = $dead; respawn = $respB; alive = $aliveB
			spawns = @($deathSpawns); messages = @($deathMessages); wire = @($deathRows)
		}
		keepInventory = [PSCustomObject]@{
			stoneBefore = $stoneCountC; stoneAfter = $stoneCountAfterC
			dead = $deadC; respawn = $respC; spawns = @($spawnsC)
		}
		immediateRespawn = [PSCustomObject]@{
			alive = $aliveD; respawnRows = @($dRespawn); clientCommandRows = @($dCommand)
		}
	}
	$path = Write-S40Artifact 's59fall' $document
	Add-Info $Result 'S59fall artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's59fall-off' 'disconnect')
	Start-Sleep -Seconds 3
}
# S63wear (step 63c): does a tool wear in creative and on an instant block?
# Vanilla-only trace collection.
# S64dmg (step 64a): player damage from lava, fire, cactus, suffocation, void
# and a PvP hit. Vanilla-only trace collection.
function Invoke-S64dmg {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S64dmg: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$trace = Get-FreshTrace $watermark
	if (-not $trace) { Add-Check $Result 'S64dmg: the client trace is available' $false 'no trace file'; return }
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Set-VanillaGamerule 'keep_inventory' 'true'
	Set-VanillaGamerule 'natural_health_regeneration' 'false'
	Invoke-VanillaConsole 'difficulty normal' | Out-Null
	Start-Sleep -Milliseconds 1000

	function Vitals([string]$Tag) { (Invoke-TestCmd $portA (New-VitalsCmd $Tag)).result }
	function VitalsB([string]$Tag) { (Invoke-TestCmd $portB (New-VitalsCmd $Tag)).result }

	function Reset-A {
		Invoke-VanillaConsole ("effect clear {0}" -f $nickA) | Out-Null
		$v = Vitals 's64dmg-check'
		if ([bool]$v.dead) {
			$null = Invoke-TestCmd $portA (New-RespawnCmd 's64dmg-respawn')
			Start-Sleep -Seconds 2
		}
		Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))) | Out-Null
		Invoke-VanillaConsole ("effect give {0} minecraft:instant_health 1 10" -f $nickA) | Out-Null
		Start-Sleep -Milliseconds 600
	}

	$cases = New-Object System.Collections.ArrayList
	function RunCase {
		param([string]$Name, [int]$LineBefore)
		$series = New-Object System.Collections.ArrayList
		$dead = $false
		$min = 20.0
		$deathPoll = -1
		for ($i = 0; $i -lt 24; $i++) {
			Start-Sleep -Milliseconds 250
			$v = Vitals ("s64dmg-$Name-$i")
			$health = [double]$v.health
			if ($health -lt $min) { $min = $health }
			$series.Add([PSCustomObject]@{ poll = $i; health = $health }) | Out-Null
			if ([bool]$v.dead) { $dead = $true; $deathPoll = $i; break }
		}
		$cases.Add([PSCustomObject]@{
				case = $Name; dead = $dead; minHealth = $min; deathPoll = $deathPoll
				polls = @($series)
			}) | Out-Null
	}

	$lava = [string]::Format($inv, "setblock {0} {1} {2} minecraft:lava", $x, ($base + 1), $z)
	$lava2 = [string]::Format($inv, "setblock {0} {1} {2} minecraft:lava", $x, ($base + 2), $z)
	$fire = [string]::Format($inv, "setblock {0} {1} {2} minecraft:fire", $x, ($base + 1), $z)
	$cactus = [string]::Format($inv, "setblock {0} {1} {2} minecraft:cactus", ($x + 1), ($base + 1), $z)
	$stoneHead = [string]::Format($inv, "setblock {0} {1} {2} minecraft:stone", $x, ($base + 2), $z)
	$air = [string]::Format($inv, "fill {0} {1} {2} {3} {4} {5} minecraft:air", ($x - 2), ($base + 1), ($z - 2), ($x + 2), ($base + 4), ($z + 2))

	# 1. Lava.
	Reset-A
	Invoke-VanillaConsole $air | Out-Null
	Invoke-VanillaConsole $lava | Out-Null
	Invoke-VanillaConsole $lava2 | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 400
	RunCase 'lava' 0

	# 2. Fire.
	Reset-A
	Invoke-VanillaConsole $air | Out-Null
	Invoke-VanillaConsole $fire | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 400
	RunCase 'fire' 0

	# 3. Cactus (sand support under it, A stands against the block at x+1).
	Reset-A
	Invoke-VanillaConsole $air | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:sand", ($x + 1), $base, $z)) | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:cactus", ($x + 1), ($base + 1), $z)) | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.9), ($base + 1.0), ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 400
	RunCase 'cactus' 0

	# 4. Suffocation (a sealed 1x1 pocket; the head block is placed after the tp
	# so the player cannot be ejected before it lands).
	Reset-A
	Invoke-VanillaConsole $air | Out-Null
	foreach ($dy in @(1, 2)) {
		foreach ($d in @(@(1, 0), @(-1, 0), @(0, 1), @(0, -1))) {
			Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:stone", ($x + $d[0]), ($base + $dy), ($z + $d[1]))) | Out-Null
		}
	}
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 300
	Invoke-VanillaConsole $stoneHead | Out-Null
	Start-Sleep -Milliseconds 300
	RunCase 'suffocation' 0

	# 5. Void (below the world).
	Reset-A
	Invoke-VanillaConsole $air | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), -80.0, ($z + 0.5))) | Out-Null
	Start-Sleep -Milliseconds 400
	RunCase 'void' 0

	# 6. PvP: both survival, A 1.5 blocks from B and looking at B; hold attack
	# for a second (several swings) and record B's health series and the wire.
	Invoke-VanillaConsole $air | Out-Null
	Invoke-VanillaConsole ("gamemode survival {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("gamemode survival {0}" -f $nickB) | Out-Null
	Invoke-VanillaConsole ("effect give {0} minecraft:instant_health 1 10" -f $nickB) | Out-Null
	Invoke-VanillaConsole ("effect give {0} minecraft:instant_health 1 10" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 500
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickB, ($x + 0.5), ($base + 1.0), ($z + 0.5))) | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z - 1.0))) | Out-Null
	Start-Sleep -Milliseconds 800
	$bBefore = VitalsB 's64dmg-pvp-b0'
	$null = Invoke-TestCmd $portA (New-KeyCmd 's64dmg-pvp-down' 'attack' 'down')
	Start-Sleep -Milliseconds 1200
	$null = Invoke-TestCmd $portA (New-KeyCmd 's64dmg-pvp-up' 'attack' 'up')
	$bAfter = $null
	for ($i = 0; $i -lt 12; $i++) {
		Start-Sleep -Milliseconds 250
		$bAfter = VitalsB ("s64dmg-pvp-b{0}" -f ($i + 1))
		if ([double]$bAfter.health -lt [double]$bBefore.health) { break }
	}
	$pvp = [PSCustomObject]@{
		before = [double]$bBefore.health
		after = if ($bAfter) { [double]$bAfter.health } else { [double]$bBefore.health }
	}

	$wireNames = @('minecraft:set_health', 'minecraft:set_entity_data', 'minecraft:set_entity_motion',
		'minecraft:entity_event', 'minecraft:sound', 'minecraft:system_chat', 'minecraft:remove_entities',
		'minecraft:respawn', 'minecraft:interact', 'minecraft:player_action', 'minecraft:swing_animation')
	$wire = @(Get-S40WireRows $trace.FullName $wireNames)

	$lavaCase = @($cases | Where-Object { $_.case -eq 'lava' })[0]
	$fireCase = @($cases | Where-Object { $_.case -eq 'fire' })[0]
	Add-Info $Result 'S64dmg: lava result' ("dead={0} min={1} poll={2}" -f $lavaCase.dead, $lavaCase.minHealth, $lavaCase.deathPoll)
	Add-Info $Result 'S64dmg: fire result' ("dead={0} min={1} poll={2}" -f $fireCase.dead, $fireCase.minHealth, $fireCase.deathPoll)
	Add-Info $Result 'S64dmg: pvp health' ("{0} -> {1}" -f $pvp.before, $pvp.after)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's64dmg'
		source    = $trace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		cases     = @($cases)
		pvp       = $pvp
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's64dmg' $document
	Add-Info $Result 'S64dmg artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's64dmg-off-a' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's64dmg-off-b' 'disconnect')
	Start-Sleep -Seconds 3
}
function Invoke-S63wear {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S63wear: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$hold = [int]$Cfg.holdMs
	$standY = [double]$Cfg.standY
	$standZ = [double]$Cfg.standZ
	$yaw = [int]$Cfg.yaw
	$pitch = [int]$Cfg.pitch
	$t = $Cfg.targets
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$trace = Get-FreshTrace $watermark
	if (-not $trace) { Add-Check $Result 'S63wear: the client trace is available' $false 'no trace file'; return }
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Set-VanillaGamerule 'keep_inventory' 'true'
	Invoke-VanillaConsole 'difficulty normal' | Out-Null
	Invoke-VanillaConsole ("gamemode survival {0}" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 800

	function ToolDamage([string]$Tag) {
		$invr = (Invoke-TestCmd $portA (New-InventoryCmd $Tag)).result
		$tool = @(Get-S40StackFacts $invr 'minecraft:wooden_pickaxe')
		if ($tool.Count -gt 0) { return [int]$tool[0].damage }
		return [int]-1
	}
	function AimAt([int]$Tx, [int]$Ty, [int]$Tz) {
		Invoke-VanillaConsole ([string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $nickA, ($Tx + 0.5), $standY, $standZ, $yaw, $pitch)) | Out-Null
		Start-Sleep -Milliseconds $settle
	}
	function GiveTool {
		Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
		Invoke-VanillaConsole ("give {0} minecraft:wooden_pickaxe[minecraft:damage=5]" -f $nickA) | Out-Null
		Start-Sleep -Milliseconds 500
		$null = Invoke-TestCmd $portA (New-KeyCmd 's63wear-hotbar0' 'hotbar0' 'tap')
		Start-Sleep -Milliseconds 300
	}

	$cases = New-Object System.Collections.ArrayList

	# Case 1: survival break of stone -> one wear.
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:stone", $t.survival[0], $t.survival[1], $t.survival[2])) | Out-Null
	GiveTool
	AimAt $t.survival[0] $t.survival[1] $t.survival[2]
	$before = ToolDamage 's63wear-inv-survival0'
	$null = Invoke-TestCmd $portA (New-KeyCmd 's63wear-survival-on' 'attack' 'down')
	Start-Sleep -Milliseconds $hold
	$null = Invoke-TestCmd $portA (New-KeyCmd 's63wear-survival-off' 'attack' 'up')
	Start-Sleep -Milliseconds 400
	$after = ToolDamage 's63wear-inv-survival1'
	$cases.Add([PSCustomObject]@{ case = 'survival_stone'; before = $before; after = $after; worn = $after - $before }) | Out-Null

	# Case 2: creative break of stone -> no wear expected.
	Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 500
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:stone", $t.creative[0], $t.creative[1], $t.creative[2])) | Out-Null
	GiveTool
	AimAt $t.creative[0] $t.creative[1] $t.creative[2]
	$before = ToolDamage 's63wear-inv-creative0'
	$null = Invoke-TestCmd $portA (New-KeyCmd 's63wear-creative-tap' 'attack' 'tap' 200)
	Start-Sleep -Milliseconds 700
	$after = ToolDamage 's63wear-inv-creative1'
	$cases.Add([PSCustomObject]@{ case = 'creative_stone'; before = $before; after = $after; worn = $after - $before }) | Out-Null

	# Case 3: survival break of an instant block (hardness 0) -> no wear
	# expected. The plant needs a support block under it.
	Invoke-VanillaConsole ("gamemode survival {0}" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 500
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:dirt", $t.instant[0], ($t.instant[1] - 1), $t.instant[2])) | Out-Null
	Invoke-VanillaConsole ([string]::Format($inv, "setblock {0} {1} {2} minecraft:short_grass", $t.instant[0], $t.instant[1], $t.instant[2])) | Out-Null
	GiveTool
	AimAt $t.instant[0] $t.instant[1] $t.instant[2]
	$before = ToolDamage 's63wear-inv-instant0'
	$null = Invoke-TestCmd $portA (New-KeyCmd 's63wear-instant-tap' 'attack' 'tap' 200)
	Start-Sleep -Milliseconds 700
	$after = ToolDamage 's63wear-inv-instant1'
	$cases.Add([PSCustomObject]@{ case = 'instant_short_grass'; before = $before; after = $after; worn = $after - $before }) | Out-Null

	$survival = @($cases | Where-Object { $_.case -eq 'survival_stone' })[0]
	$creative = @($cases | Where-Object { $_.case -eq 'creative_stone' })[0]
	$instant = @($cases | Where-Object { $_.case -eq 'instant_short_grass' })[0]
	Add-Check $Result 'S63wear: survival break wears the tool by one' `
		($survival.worn -eq 1) ("{0} -> {1}" -f $survival.before, $survival.after)
	Add-Info $Result 'S63wear: creative break wear' ("{0} -> {1} (delta {2})" -f $creative.before, $creative.after, $creative.worn)
	Add-Info $Result 'S63wear: instant (hardness 0) break wear' ("{0} -> {1} (delta {2})" -f $instant.before, $instant.after, $instant.worn)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's63wear'
		source    = $trace.Name
		stand     = [PSCustomObject]@{ player = $nickA; x = $x; z = $z }
		cases     = @($cases)
	}
	$path = Write-S40Artifact 's63wear' $document
	Add-Info $Result 'S63wear artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's63wear-off' 'disconnect')
	Start-Sleep -Seconds 3
}
function Invoke-S33 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S33: skipped on ours (vanilla trace collection)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$base = [int]$Cfg.baseY
	$x = [int]$Cfg.columnX
	$z = [int]$Cfg.columnZ
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$trace = Get-FreshTrace $watermark
	if (-not $trace) { Add-Check $Result 'S33: the client trace is available' $false 'no trace file'; return }
	$fl = @($Cfg.forceload)
	Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
	foreach ($cmd in @($Cfg.platform)) { Invoke-VanillaConsole $cmd | Out-Null }
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Set-VanillaGamerule 'random_tick_speed' '0'
	Set-VanillaGamerule 'keep_inventory' 'false'
	Set-VanillaGamerule 'natural_health_regeneration' 'true'
	Set-VanillaGamerule 'immediate_respawn' 'false'
	Set-VanillaGamerule 'show_death_messages' 'true'
	Invoke-VanillaConsole 'difficulty normal' | Out-Null
	Start-Sleep -Milliseconds 800
	$line = [string]::Format($inv, "tp {0} {1} {2} {3} 0 0", $nickA, ($x + 0.5), ($base + 1.0), ($z + 0.5))
	Invoke-VanillaConsole $line | Out-Null
	Invoke-VanillaConsole ("clear {0}" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:cooked_beef 3" -f $nickA) | Out-Null
	Invoke-VanillaConsole ("give {0} minecraft:stone 5" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds $settle
	$null = Invoke-TestCmd $portA (New-KeyCmd 's33-hotbar0' 'hotbar0' 'tap')
	Start-Sleep -Milliseconds 300

	$v0 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals0')).result
	Add-Check $Result 'S33: the fresh survival player is at full health and food' `
		([double]$v0.health -eq [double]$v0.maxHealth -and [int]$v0.food -eq 20) `
		("health={0}/{1} food={2}" -f $v0.health, $v0.maxHealth, $v0.food)

	# Damage 6: set_health and the hurt entity_event.
	Invoke-VanillaConsole ("damage {0} 6" -f $nickA) | Out-Null
	Start-Sleep -Milliseconds 900
	$v1 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals1')).result
	Add-Check $Result 'S33: /damage lowers the client health' ([double]$v1.health -lt [double]$v0.health -and -not [bool]$v1.dead) `
		("health={0} dead={1}" -f $v1.health, $v1.dead)

	# Natural regeneration: food is still 20, so health climbs back. The window
	# is measured in server ticks (the client's `time` gameTime), not seconds.
	$regenStart = (Invoke-TestCmd $portA '{"id":"s33-time-regen0","cmd":"time"}').result
	Start-Sleep -Seconds 6
	$v2 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals2')).result
	$regenEnd = (Invoke-TestCmd $portA '{"id":"s33-time-regen1","cmd":"time"}').result
	$regenTicks = [long]$regenEnd.gameTime - [long]$regenStart.gameTime
	Add-Check $Result 'S33: natural regeneration raises the health again' `
		([double]$v2.health -gt [double]$v1.health -and $regenTicks -le 400) `
		("health {0} -> {1}; ticks={2}" -f $v1.health, $v2.health, $regenTicks)

	# Hunger effect: the effect spends saturation before it lowers the food bar,
	# and natural regeneration also consumes saturation, so a fixed wait can
	# land on "saturation fell, food unchanged". Poll for the food drop and
	# bound the wait by server ticks (600 ticks = 30 s), not wall seconds.
	$hungerStart = (Invoke-TestCmd $portA '{"id":"s33-time-hunger0","cmd":"time"}').result
	Invoke-VanillaConsole ("effect give {0} minecraft:hunger 40 6" -f $nickA) | Out-Null
	$v3 = $null
	$foodDropped = $false
	$hungerTicks = 0
	for ($i = 0; $i -lt 30; $i++) {
		Start-Sleep -Milliseconds 1000
		$v3 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals3')).result
		$now = (Invoke-TestCmd $portA '{"id":"s33-time-hunger1","cmd":"time"}').result
		$hungerTicks = [long]$now.gameTime - [long]$hungerStart.gameTime
		if ([int]$v3.food -lt 20) { $foodDropped = $true; break }
		if ($hungerTicks -gt 600) { break }
	}
	$hungerOk = $foodDropped -and $hungerTicks -le 600
	Invoke-VanillaConsole ("effect clear {0}" -f $nickA) | Out-Null
	Add-Check $Result 'S33: the hunger effect lowers the food bar' $hungerOk `
		("food={0} saturation={1} ticks={2}" -f $v3.food, $v3.saturation, $hungerTicks)
	$beefBefore = Get-S40StackFacts ((Invoke-TestCmd $portA (New-InventoryCmd 's33-inv-beef0')).result) 'minecraft:cooked_beef'
	$use = (Invoke-TestCmd $portA (New-UseItemCmd 's33-use-beef' 2400)).result
	Start-Sleep -Milliseconds 500
	$v4 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals4')).result
	$beefAfter = Get-S40StackFacts ((Invoke-TestCmd $portA (New-InventoryCmd 's33-inv-beef1')).result) 'minecraft:cooked_beef'
	$beefBeforeCount = if ($beefBefore.Count -gt 0) { [int]$beefBefore[0].count } else { 0 }
	$beefAfterCount = if ($beefAfter.Count -gt 0) { [int]$beefAfter[0].count } else { 0 }
	Add-Check $Result 'S33: eating cooked beef raises the food bar and uses one item' `
		([int]$v4.food -gt [int]$v3.food -and $beefAfterCount -eq ($beefBeforeCount - 1)) `
		("food {0} -> {1}; beef {2} -> {3}; using={4}" -f $v3.food, $v4.food, $beefBeforeCount, $beefAfterCount, $use.usingItem)

	# Death: health 0, death screen, inventory drops (keep_inventory false).
	$killLine = Get-S40TraceLineCount $trace.FullName
	$deathStart = (Invoke-TestCmd $portA '{"id":"s33-time-death0","cmd":"time"}').result
	Invoke-VanillaConsole ("damage {0} 100" -f $nickA) | Out-Null
	$v5 = $null
	$deathTicks = 0
	for ($i = 0; $i -lt 20; $i++) {
		Start-Sleep -Milliseconds 250
		$v5 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals5')).result
		$now = (Invoke-TestCmd $portA '{"id":"s33-time-death1","cmd":"time"}').result
		$deathTicks = [long]$now.gameTime - [long]$deathStart.gameTime
		if ([bool]$v5.dead) { break }
		if ($deathTicks -gt 100) { break }
	}
	Add-Check $Result 'S33: the second hit kills the player' `
		([bool]$v5.dead -and [double]$v5.health -le 0 -and $deathTicks -le 100) `
		("health={0} dead={1} deathTime={2} ticks={3}" -f $v5.health, $v5.dead, $v5.deathTime, $deathTicks)
	$items = (Invoke-TestCmd $portA (New-ItemsCmd 's33-items-death' 8)).result
	$stoneItems = @($items.items | Where-Object { $_.stack.id -eq 'minecraft:stone' })
	$beefItems = @($items.items | Where-Object { $_.stack.id -eq 'minecraft:cooked_beef' })
	# The client clears its own entity list around death/respawn, so the client
	# read is not the only evidence: the item spawns are decoded straight from
	# the wire (clientbound add_entity of type minecraft:item), only those after
	# the killing /damage line. The template world already carries some item
	# entities at login, so the window matters.
	$deathSpawns = @(@(Get-S40EntitySpawns $trace.FullName) |
		Where-Object { $_.type -eq 'minecraft:item' -and [int]$_.line -gt $killLine })
	Add-Check $Result 'S33: death drops the inventory (keep_inventory=false)' `
		($stoneItems.Count -ge 1 -or $beefItems.Count -ge 1 -or $deathSpawns.Count -ge 1) `
		("clientEntities={0} stone={1} beef={2} deathSpawns={3}" -f $items.count, $stoneItems.Count, $beefItems.Count, $deathSpawns.Count)

	# Respawn through the death-screen path.
	$respawn = (Invoke-TestCmd $portA (New-RespawnCmd 's33-respawn')).result
	Start-Sleep -Seconds 3
	$v6 = (Invoke-TestCmd $portA (New-VitalsCmd 's33-vitals6')).result
	Add-Check $Result 'S33: respawn returns a living player at full health' `
		(-not [bool]$v6.dead -and [bool]$v6.alive -and [double]$v6.health -eq [double]$v6.maxHealth) `
		("wasDead={0} health={1}/{2} dead={3} pos={4},{5},{6}" -f $respawn.wasDead, $v6.health, $v6.maxHealth, `
			$v6.dead, $v6.pos.x, $v6.pos.y, $v6.pos.z)

	Start-Sleep -Seconds 1
	$names = @('minecraft:set_health', 'minecraft:entity_event', 'minecraft:game_event',
		'minecraft:set_entity_data', 'minecraft:add_entity', 'minecraft:remove_entities',
		'minecraft:container_set_slot', 'minecraft:container_set_content', 'minecraft:set_cursor_item',
		'minecraft:client_command', 'minecraft:respawn', 'minecraft:player_info_update',
		'minecraft:player_info_remove', 'minecraft:player_combat')
	$wire = @(Get-S40WireRows $trace.FullName $names)
	$healthRows = @($wire | Where-Object { $_.name -eq 'minecraft:set_health' -and $_.dir -eq 'clientbound' })
	$hurtRows = @($wire | Where-Object { $_.name -eq 'minecraft:entity_event' -and $_.dir -eq 'clientbound' })
	$respawnRows = @($wire | Where-Object { $_.name -eq 'minecraft:respawn' -and $_.dir -eq 'clientbound' })
	Add-Check $Result 'S33: set_health carries the health/food changes' ($healthRows.Count -ge 3) `
		("rows={0}" -f $healthRows.Count)
	Add-Check $Result 'S33: the hurt entity_event is on the wire' ($hurtRows.Count -ge 1) `
		("rows={0}" -f $hurtRows.Count)
	Add-Check $Result 'S33: respawn is on the wire' ($respawnRows.Count -ge 1) `
		("rows={0}" -f $respawnRows.Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's33'
		source    = $trace.Name
		stand     = [PSCustomObject]@{ player = $nickA; base = $base; x = $x; z = $z }
		vitals    = @(
			[PSCustomObject]@{ step = 'fresh'; value = $v0 },
			[PSCustomObject]@{ step = 'damage6'; value = $v1 },
			[PSCustomObject]@{ step = 'regen'; value = $v2 },
			[PSCustomObject]@{ step = 'hunger'; value = $v3 },
			[PSCustomObject]@{ step = 'ate'; value = $v4 },
			[PSCustomObject]@{ step = 'dead'; value = $v5 },
			[PSCustomObject]@{ step = 'respawned'; value = $v6 }
		)
		beef = [PSCustomObject]@{ before = $beefBeforeCount; after = $beefAfterCount }
		deathItems = @($items.items)
		itemSpawns = @($deathSpawns)
		useItem = $use
		respawn = $respawn
		wire = @($wire)
	}
	$path = Write-S40Artifact 's33' $document
	Add-Info $Result 'S33 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's33-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# Topic 6: game-mode transitions. The console changes the mode; the client's
# `vitals` shows the mode it applied and the trace carries game_event/abilities.
function Invoke-S34 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S34: skipped on ours (vanilla trace collection)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$modes = @($Cfg.modes)
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Start-Sleep -Milliseconds $settle

	$facts = New-Object System.Collections.ArrayList
	foreach ($mode in $modes) {
		Invoke-VanillaConsole ("gamemode {0} {1}" -f $mode, $nickA) | Out-Null
		Start-Sleep -Milliseconds 800
		$v = (Invoke-TestCmd $portA (New-VitalsCmd ("s34-vitals-{0}" -f $mode))).result
		$fact = [PSCustomObject]@{ mode = [string]$mode; clientMode = [string]$v.gameMode; health = [double]$v.health }
		$facts.Add($fact) | Out-Null
		Add-Check $Result ("S34: the client applies gamemode {0}" -f $mode) `
			([string]$v.gameMode -eq [string]$mode) ("clientMode={0}" -f $v.gameMode)
	}
	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:game_event'
	if (-not $aTrace) {
		Add-Check $Result 'S34: the client trace is available' $false ("files={0}" -f $files.Count)
		return
	}
	$names = @('minecraft:game_event', 'minecraft:player_abilities', 'minecraft:set_health', 'minecraft:set_entity_data')
	$wire = @(Get-S40WireRows $aTrace.FullName $names)
	$events = @($wire | Where-Object { $_.name -eq 'minecraft:game_event' -and $_.dir -eq 'clientbound' })
	Add-Check $Result 'S34: every mode change has a game_event' ($events.Count -ge $modes.Count) `
		("events={0} modes={1}" -f $events.Count, $modes.Count)
	$decoded = @($events | ForEach-Object {
		$bytes = ConvertFrom-TraceB64 $_.b64
		$event = [int]$bytes[0]
		$value = [BitConverter]::ToSingle([byte[]]@($bytes[4], $bytes[3], $bytes[2], $bytes[1]), 0)
		[PSCustomObject]@{ seq = $_.seq; ms = $_.ms; event = $event; value = $value; hex = $_.hex }
	})
	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's34'
		source    = $aTrace.Name
		player    = $nickA
		transitions = @($facts)
		events    = @($decoded)
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's34' $document
	Add-Info $Result 'S34 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's34-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# Data export (Шаг 41): every item's max stack size and max damage from the
# public item API. The stack rules (merge cap, quick-move) need it and
# registries.json has neither. Vanilla-only; the report stays outside the
# repository and is not part of the parity golden.
function Invoke-S35 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Check $Result 'S35: skipped on ours (vanilla data export)' $false 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$target = [string]$Cfg.out
	if (-not $target) { $target = Join-Path $env:MINERUST_DATA 'reports\items.json' }
	$target = $target -replace '\\', '/'
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Set-VanillaGamerule 'spawn_mobs' 'false'
	Start-Sleep -Milliseconds $settle
	$res = (Invoke-TestCmd $portA (New-ItemReportCmd 's35-items' $target)).result
	Add-Check $Result 'S35: the item report was written' ($null -ne $res -and [int]$res.count -gt 1000) `
		("count={0} path={1}" -f $res.count, $res.path)
	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's35'
		count     = $res.count
		path      = $res.path
	}
	$null = Write-S40Artifact 's35' $document
	Add-Info $Result 'S35 item report' $res.path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's35-off' 'disconnect')
	Start-Sleep -Seconds 3
}

# S3 on our server (Шаг 41): the same clicks as the vanilla s31 trace, checked
# by the client inventory state after each step and by the server's
# `container_set_slot` answers. Ours-only: the click path needs `items_report`
# and `recipes_report` (the run-all s36 extras), and the setup uses the creative
# `set_creative_mode_slot` path because our server has no `/give`.
function Invoke-S36 {
	param($Cfg, $Result)
	if ($isVanilla) {
		Add-Check $Result 'S36: skipped on vanilla (our inventory implementation)' $false 'run with -Target ours'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark

	$null = Invoke-TestCmd $portA (New-CreativeCmd 's36-log' 'minecraft:oak_log' 36 4)
	$null = Invoke-TestCmd $portA (New-CreativeCmd 's36-sticks' 'minecraft:stick' 37 2)
	Start-Sleep -Milliseconds $settle
	# Shortcut into survival (the survival InventoryScreen is the one with the
	# 2x2 grid; the creative screen has none). The client is an operator for
	# this scenario (`-OursOps` in the run-all extras).
	$null = Invoke-TestCmd $portA (New-CommandCmd 's36-gamemode' 'gamemode survival')
	$gameModeNow = ''
	for ($i = 0; $i -lt 20; $i++) {
		Start-Sleep -Milliseconds 250
		$v = (Invoke-TestCmd $portA (New-VitalsCmd 's36-vitals')).result
		if ([string]$v.gameMode -eq 'survival') { $gameModeNow = 'survival'; break }
	}
	Add-Check $Result 'S36: the player switches to survival for the grid screen' `
		($gameModeNow -eq 'survival') ("gameMode={0}" -f $gameModeNow)
	$open = (Invoke-TestCmd $portA (New-ContainerOpenCmd 's36-open')).result
	Add-Check $Result 'S36: container_open shows the InventoryScreen' ([string]$open.screen -eq 'InventoryScreen') `
		("screen={0}" -f $open.screen)

	# 1) Pick the four logs, put one into the 2x2 grid slot 1.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-pick-log' 36 0 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-place-log' 1 1 'pick')
	Start-Sleep -Milliseconds 300
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-craft')).result
	$grid = Get-S40SlotStack $inv 1
	$resultSlot = Get-S40SlotStack $inv 0
	Add-Check $Result 'S36: the 2x2 log recipe fills the result slot' `
		($grid.id -eq 'minecraft:oak_log' -and [int]$grid.count -eq 1 -and `
			$resultSlot.id -eq 'minecraft:oak_planks' -and [int]$resultSlot.count -eq 4) `
		("grid={0}x{1} result={2}x{3}" -f $grid.id, $grid.count, $resultSlot.id, $resultSlot.count)

	# 2) Put the remaining three logs back into slot 36: no server answer.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-return-log' 36 0 'pick')
	Start-Sleep -Milliseconds 300
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-return')).result
	$returned = Get-S40SlotStack $inv 36
	Add-Check $Result 'S36: the rest of the stack returns to the hotbar' `
		($returned.id -eq 'minecraft:oak_log' -and [int]$returned.count -eq 3) `
		("slot36={0}x{1}" -f $returned.id, $returned.count)

	# 3) Quick-move the result: backwards scan puts planks into slot 44.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-quick-move' 0 0 'quick_move')
	Start-Sleep -Milliseconds 400
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-quick')).result
	$planks = Get-S40SlotStack $inv 44
	$emptied = Get-S40SlotStack $inv 0
	Add-Check $Result 'S36: quick-move crafts the planks into slot 44' `
		($planks.id -eq 'minecraft:oak_planks' -and [int]$planks.count -eq 4 -and `
			[bool]$emptied.empty) `
		("slot44={0}x{1} resultEmpty={2}" -f $planks.id, $planks.count, $emptied.empty)
	Add-Check $Result 'S36: the crafting grid is empty after the quick-move' `
		([bool](Get-S40SlotStack $inv 1).empty) ("slot1={0}" -f (Get-S40SlotStack $inv 1).id)

	# 4) Swap the planks onto hotbar key 4 (menu slot 40).
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-swap' 44 4 'swap')
	Start-Sleep -Milliseconds 300
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-swap')).result
	$swapped = Get-S40SlotStack $inv 40
	Add-Check $Result 'S36: swap puts the planks on hotbar key 4' `
		($swapped.id -eq 'minecraft:oak_planks' -and [int]$swapped.count -eq 4) `
		("slot40={0}x{1}" -f $swapped.id, $swapped.count)

	# 5) Split the sticks and double-click (pickup_all).
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-pick-sticks' 37 0 'pick')
	Start-Sleep -Milliseconds 150
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-split-1' 9 1 'pick')
	Start-Sleep -Milliseconds 150
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-split-2' 10 1 'pick')
	Start-Sleep -Milliseconds 200
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-split')).result
	$slot9 = Get-S40SlotStack $inv 9
	$slot10 = Get-S40SlotStack $inv 10
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-pick-one' 9 0 'pick')
	Start-Sleep -Milliseconds 150
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-pickup-all' 9 0 'pickup_all')
	Start-Sleep -Milliseconds 300
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-pickup-all')).result
	Add-Check $Result 'S36: pickup-all collects the split sticks onto the cursor' `
		($slot9.id -eq 'minecraft:stick' -and $slot10.id -eq 'minecraft:stick' -and `
			$inv.carried.id -eq 'minecraft:stick' -and [int]$inv.carried.count -eq 2) `
		("slot9={0} slot10={1} carried={2}x{3}" -f $slot9.count, $slot10.count, $inv.carried.id, $inv.carried.count)

	# 6) Throw the slot stack (inventory side; the entity is stage S1/S2).
	$place = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-place-sticks' 9 0 'pick')
	Start-Sleep -Milliseconds 150
	$throw = Invoke-TestCmd $portA (New-ContainerClickCmd 's36-throw' 9 1 'throw')
	Start-Sleep -Milliseconds 300
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's36-inv-throw')).result
	Add-Check $Result 'S36: throwing clears the clicked slot' ([bool](Get-S40SlotStack $inv 9).empty) `
		("slot9={0}" -f (Get-S40SlotStack $inv 9).id)
	Add-Check $Result 'S36: the last click commands were accepted' `
		([bool]$place.ok -and [bool]$throw.ok) `
		("place={0} throw={1}" -f $place.error, $throw.error)

	$close = (Invoke-TestCmd $portA (New-ContainerCloseCmd 's36-close')).result
	Add-Check $Result 'S36: container_close leaves the screen' ([string]$close.screen -eq 'none') `
		("screen={0}" -f $close.screen)

	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:container_click'
	if (-not $aTrace) {
		Add-Check $Result 'S36: the client trace is available' $false ("files={0}" -f $files.Count)
		return
	}
	$names = @('minecraft:container_click', 'minecraft:container_set_slot', 'minecraft:container_set_content', 'minecraft:container_close')
	$wire = @(Get-S40WireRows $aTrace.FullName $names)
	$setSlots = @($wire | Where-Object { $_.name -eq 'minecraft:container_set_slot' -and $_.dir -eq 'clientbound' })
	$decoded = @($setSlots | ForEach-Object {
		$bytes = ConvertFrom-TraceB64 $_.b64
		$state = ConvertFrom-TraceVarInt $bytes 1
		$slot = ([int]$bytes[$state.next] -shl 8) -bor [int]$bytes[$state.next + 1]
		[PSCustomObject]@{ ms = $_.ms; state = [int]$state.value; slot = $slot; hex = $_.hex }
	})
	$resultRows = @($decoded | Where-Object { $_.slot -eq 0 })
	Add-Check $Result 'S36: the server answers only the two result-slot changes' `
		($decoded.Count -eq 2 -and $resultRows.Count -eq 2) `
		("set_slot={0} result_rows={1} rows={2}" -f $decoded.Count, $resultRows.Count, (($decoded | ForEach-Object { "slot$($_.slot)/state$($_.state)" }) -join ','))
	Add-Check $Result 'S36: the result-slot state ids advance one per craft step' `
		($resultRows.Count -ge 2 -and [int]$resultRows[0].state -eq 2 -and [int]$resultRows[1].state -eq 3) `
		("states={0}" -f (($resultRows | ForEach-Object { $_.state }) -join ','))
	Add-Check $Result 'S36: every click is a serverbound container_click' `
		(@($wire | Where-Object { $_.name -eq 'minecraft:container_click' -and $_.dir -eq 'serverbound' }).Count -ge 12) `
		("clicks={0}" -f @($wire | Where-Object { $_.name -eq 'minecraft:container_click' -and $_.dir -eq 'serverbound' }).Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's36'
		source    = $aTrace.Name
		player    = $nickA
		setSlots  = @($decoded)
		wire      = @($wire)
	}
	$path = Write-S40Artifact 's36' $document
	Add-Info $Result 'S36 artifact' $path
	$null = Invoke-TestCmd $portA (New-SessionCmd 's36-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S37 (steps 44b/45b): the player file keeps every modelled slot across a
# graceful restart and a hard kill after a player autosave. Ours-only; the
# client is relaunched after each server restart (quickPlay connects at launch).
function Invoke-S37 {
	param($Cfg, $Result)
	if ($isVanilla) {
		Add-Check $Result 'S37: skipped on vanilla (our inventory persistence)' $false 'run with -Target ours'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	# The scenario is a fixture, not a player path: force-seed the slots (the
	# client must still be in creative for handleCreativeModeItemAdd, which the
	# run-all extras guarantee with -OursGameMode 1).
	$seed = {
		# tool: a damaging `minecraft:damage`; unk: an unmodelled
		# `minecraft:unbreakable`; unk2: both at once (two added components).
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-tool' 'minecraft:wooden_pickaxe' 36 1 -Damage 10)
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-main' 'minecraft:stone' 9 5)
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-armor' 'minecraft:diamond_helmet' 5 1)
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-offhand' 'minecraft:shield' 45 1)
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-unk' 'minecraft:wooden_pickaxe' 37 1 -Unbreakable)
		$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-unk2' 'minecraft:wooden_pickaxe' 11 1 -Damage 10 -Unbreakable)
		Start-Sleep -Milliseconds 600
	}
	$readSlots = {
		$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's37-inv')).result
		[PSCustomObject]@{
			tool    = Get-S40SlotStack $inv 36
			main    = Get-S40SlotStack $inv 9
			armor   = Get-S40SlotStack $inv 5
			offhand = Get-S40SlotStack $inv 45
			unk     = Get-S40SlotStack $inv 37
			unk2    = Get-S40SlotStack $inv 11
		}
	}
	$same = {
		param($a, $b)
		($a.tool.id -eq $b.tool.id -and [int]$a.tool.count -eq [int]$b.tool.count -and [int]$a.tool.damage -eq [int]$b.tool.damage -and
			$a.main.id -eq $b.main.id -and [int]$a.main.count -eq [int]$b.main.count -and
			$a.armor.id -eq $b.armor.id -and [int]$a.armor.count -eq [int]$b.armor.count -and
			$a.offhand.id -eq $b.offhand.id -and [int]$a.offhand.count -eq [int]$b.offhand.count -and
			$a.unk.id -eq $b.unk.id -and [int]$a.unk.count -eq [int]$b.unk.count -and
			$a.unk2.id -eq $b.unk2.id -and [int]$a.unk2.count -eq [int]$b.unk2.count -and [int]$a.unk2.damage -eq [int]$b.unk2.damage)
	}
	$hasUnbreakable = {
		param($s)
		($null -ne $s -and $null -ne $s.components -and `
			@($s.components.PSObject.Properties.Name) -contains 'minecraft:unbreakable')
	}
	$describe = {
		param($s)
		("tool={0}x{1}/d{2} main={3}x{4} armor={5} off={6} unk={7} unk2={8}/d{9}" -f `
			$s.tool.id, $s.tool.count, $s.tool.damage, $s.main.id, $s.main.count, `
			$s.armor.id, $s.offhand.id, $s.unk.id, $s.unk2.id, $s.unk2.damage)
	}

	# --- graceful restart ---
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle
	& $seed
	$before = & $readSlots
	$stopped = Stop-OursServer -Mode graceful -TimeoutSec 30
	$flushed = Select-String -LiteralPath ([string]$stopped.log) -Pattern 'player saves flushed' -Quiet -ErrorAction SilentlyContinue
	$null = Restart-OursServer
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	$after = & $readSlots
	Add-Check $Result 'S37: graceful stop flushed the player files' ([bool]$flushed) ("log={0}" -f $stopped.log)
	Add-Check $Result 'S37: the inventory survives a graceful restart' (& $same $before $after) `
		("before[{0}] after[{1}]" -f (& $describe $before), (& $describe $after))
	Add-Check $Result 'S37: an unmodelled component survives a graceful restart' `
		((& $hasUnbreakable $after.unk) -and (& $hasUnbreakable $after.unk2) -and [int]$after.unk2.damage -eq 10) `
		("unk={0} unk2={1}/d{2}" -f (& $hasUnbreakable $after.unk), (& $hasUnbreakable $after.unk2), $after.unk2.damage)

	# --- hard kill after an autosave ---
	& $seed
	$beforeHard = & $readSlots
	# Wait longer than one player autosave period (run-all passes
	# -OursAutosaveTicks 40); the write is atomic, so the file is durable.
	$autosaveMs = if ($OursAutosaveTicks -gt 0) { $OursAutosaveTicks * 50 } else { 3000 }
	Start-Sleep -Milliseconds ($autosaveMs + 1500)
	$null = Stop-OursServer -Mode hard -TimeoutSec 15
	$null = Restart-OursServer
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	$afterHard = & $readSlots
	Add-Check $Result 'S37: the inventory survives a hard kill after an autosave' (& $same $beforeHard $afterHard) `
		("before[{0}] after[{1}]" -f (& $describe $beforeHard), (& $describe $afterHard))
	Add-Check $Result 'S37: an unmodelled component survives a hard kill' `
		((& $hasUnbreakable $afterHard.unk) -and (& $hasUnbreakable $afterHard.unk2) -and [int]$afterHard.unk2.damage -eq 10) `
		("unk={0} unk2={1}/d{2}" -f (& $hasUnbreakable $afterHard.unk), (& $hasUnbreakable $afterHard.unk2), $afterHard.unk2.damage)

	# --- the crafting grid is not stored: closing the window returns it ---
	# The 2x2 grid lives on the survival InventoryScreen (the creative screen
	# has none), so switch to survival first. The client is an operator for this
	# scenario (`-OursOps SaveOurs` in the run-all extras).
	$null = Invoke-TestCmd $portA (New-CreativeCmd 's37-grid-item' 'minecraft:oak_log' 10 1)
	Start-Sleep -Milliseconds 300
	$null = Invoke-TestCmd $portA (New-CommandCmd 's37-gamemode' 'gamemode survival')
	$gameModeNow = ''
	for ($i = 0; $i -lt 20; $i++) {
		Start-Sleep -Milliseconds 250
		$v = (Invoke-TestCmd $portA (New-VitalsCmd 's37-vitals')).result
		if ([string]$v.gameMode -eq 'survival') { $gameModeNow = 'survival'; break }
	}
	$open = (Invoke-TestCmd $portA (New-ContainerOpenCmd 's37-open')).result
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's37-grid-pick' 10 0 'pick')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's37-grid-place' 1 0 'pick')
	Start-Sleep -Milliseconds 200
	$gridBefore = Get-S40SlotStack ((Invoke-TestCmd $portA (New-InventoryCmd 's37-inv-grid')).result) 1
	$null = Invoke-TestCmd $portA (New-ContainerCloseCmd 's37-close')
	# The server answers the close with a set_slot per changed slot; poll briefly
	# so the client has applied them before the grid is read.
	$afterClose = $null
	$gridAfter = $null
	for ($i = 0; $i -lt 12; $i++) {
		Start-Sleep -Milliseconds 250
		$afterClose = (Invoke-TestCmd $portA (New-InventoryCmd ("s37-inv-after-close-{0}" -f $i))).result
		$gridAfter = Get-S40SlotStack $afterClose 1
		if ($null -eq $gridAfter -or [bool]$gridAfter.empty) { break }
	}
	$logsAfter = @($afterClose.slots | Where-Object { -not [bool]$_.stack.empty -and $_.stack.id -eq 'minecraft:oak_log' })
	Add-Check $Result 'S37: the player switches to survival for the grid screen' `
		($gameModeNow -eq 'survival') ("gameMode={0}" -f $gameModeNow)
	Add-Check $Result 'S37: the survival inventory screen is open before the grid test' ([string]$open.screen -eq 'InventoryScreen') `
		("screen={0}" -f $open.screen)
	Add-Check $Result 'S37: closing the window returns the grid stack to the inventory' `
		($gridBefore.id -eq 'minecraft:oak_log' -and [bool]$gridAfter.empty -and $logsAfter.Count -ge 1) `
		("gridBefore={0} gridAfter={1} logsInInventory={2}" -f $gridBefore.id, $gridAfter.id, $logsAfter.Count)

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's37'
		graceful  = [PSCustomObject]@{ before = $before; after = $after; flushed = [bool]$flushed }
		hardKill  = [PSCustomObject]@{ before = $beforeHard; after = $afterHard }
		grid      = [PSCustomObject]@{ before = $gridBefore; after = $gridAfter; logsInInventory = $logsAfter.Count }
	}
	$null = Write-S40Artifact 's37' $document
	$null = Invoke-TestCmd $portA (New-SessionCmd 's37-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S46a (step 46a): vanilla item data for topics ж/з/в. Vanilla-only; drives the
# server console over RCON (level 4) and freezes the tick for controlled steps.
function Invoke-S46a {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S46a: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc 'gamerule random_tick_speed 0' | Out-Null
	Rc 'gamerule do_daylight_cycle false' | Out-Null
	Rc ("gamemode creative " + $nickA) | Out-Null
	Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
	# The platform is not built by the stand (that is S10-only): build it here
	# after the join, when the chunks are loaded.
	Rc 'forceload add 80 -60 130 -10' | Out-Null
	Start-Sleep -Milliseconds 1000
	Rc 'fill 92 199 -60 112 199 -40 minecraft:bedrock' | Out-Null
	Rc 'fill 92 200 -60 112 202 -40 minecraft:air' | Out-Null
	Start-Sleep -Milliseconds 1200
	# Clean the world: the only entities left are the ones this probe spawns.
	Rc 'kill @e[type=!player]' | Out-Null
	Start-Sleep -Milliseconds 900
	Rc 'kill @e[type=item,x=99,y=199,z=-51,dx=3,dy=5,dz=3]' | Out-Null
	Start-Sleep -Milliseconds 300

	# (ж)+(з): three plain summons issued back to back, then one with Motion.
	Rc 'summon minecraft:item 100 200 -49 {Item:{id:"minecraft:stone",count:1}}' | Out-Null
	Rc 'summon minecraft:item 101 200 -49 {Item:{id:"minecraft:stone",count:1}}' | Out-Null
	Rc 'summon minecraft:item 102 200 -49 {Item:{id:"minecraft:stone",count:1}}' | Out-Null
	Rc 'summon minecraft:item 105 200 -49 {Item:{id:"minecraft:stone",count:1},Motion:[0.1d,0.2d,0.3d]}' | Out-Null
	Start-Sleep -Milliseconds 800
	$items = Rc 'execute as @e[type=item] run data get entity @s'
	$positions = Rc 'execute as @e[type=item] run data get entity @s Pos'
	$motion = Rc 'execute as @e[type=item] run data get entity @s Motion'
	$age = Rc 'execute as @e[type=item] run data get entity @s Age'
	$delay = Rc 'execute as @e[type=item] run data get entity @s PickupDelay'
	Write-Host ('S46a items: ' + $items)

	# (в) merge: two stones at offsets 0.0 / 0.4 / 0.8 / 1.2, 40 frozen steps each.
	Rc 'tick freeze' | Out-Null
	$merge = [ordered]@{}
	foreach ($off in @('0.0', '0.4', '0.8', '1.2')) {
		Rc 'kill @e[type=item]' | Out-Null
		Start-Sleep -Milliseconds 200
		Rc 'summon minecraft:item 100 200 -49 {Item:{id:"minecraft:stone",count:1}}' | Out-Null
		$second = [double]$off
		Rc ('summon minecraft:item ' + (100.0 + $second).ToString([Globalization.CultureInfo]::InvariantCulture) + ' 200 -49 {Item:{id:"minecraft:stone",count:1}}') | Out-Null
		Rc 'tick step 40' | Out-Null
		Start-Sleep -Milliseconds 400
		$count = Rc 'execute if entity @e[type=item]'
		$stacks = Rc 'execute as @e[type=item] run data get entity @s Item'
		$merge[$off] = "$count | $stacks"
		Write-Host ("S46a merge offset ${off}: " + $merge[$off])
	}
	# (в) merge on the real drop path: Q one stone twice at the same spot.
	Rc 'kill @e[type=item]' | Out-Null
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-CreativeCmd 's46a-givem' 'minecraft:stone' 36 2)
	Start-Sleep -Milliseconds 400
	$null = Invoke-TestCmd $portA (New-DropCmd 's46a-dropm1' $false)
	Start-Sleep -Milliseconds 250
	$null = Invoke-TestCmd $portA (New-DropCmd 's46a-dropm2' $false)
	Rc 'tick step 40' | Out-Null
	Start-Sleep -Milliseconds 500
	$dropMergeCount = Rc 'execute if entity @e[type=item]'
	$dropMergeStacks = Rc 'execute as @e[type=item] run data get entity @s Item'
	$merge['drop'] = "$dropMergeCount | $dropMergeStacks"
	Write-Host ('S46a drop merge: ' + $merge['drop'])
	# (в) merge with the game running normally (not frozen/stepped): frozen steps
	# do not run the merge, normal ticks do. Measure the distance threshold.
	Rc 'tick unfreeze' | Out-Null
	$normalMerge = [ordered]@{}
	foreach ($off in @('0.0', '0.4', '0.6', '0.8', '1.0')) {
		Rc 'kill @e[type=item]' | Out-Null
		Start-Sleep -Milliseconds 250
		Rc 'summon minecraft:item 100 200 -49 {Item:{id:"minecraft:stone",count:1}}' | Out-Null
		$second = [double]$off
		Rc ('summon minecraft:item ' + (100.0 + $second).ToString([Globalization.CultureInfo]::InvariantCulture) + ' 200 -49 {Item:{id:"minecraft:stone",count:1}}') | Out-Null
		Start-Sleep -Milliseconds 1800
		$cnt = Rc 'execute if entity @e[type=item]'
		$st = Rc 'execute as @e[type=item] run data get entity @s Item'
		$normalMerge[$off] = "$cnt | $st"
		Write-Host ("S46a merge normal ${off}: " + $normalMerge[$off])
	}
	$mergeNear = [string]$merge['0.0']
	$mergeFar = [string]$merge['1.2']

	# (в) lifetime: start at Age 5995, ten steps must remove it at 6000.
	Rc 'kill @e[type=item]' | Out-Null
	Start-Sleep -Milliseconds 200
	Rc 'summon minecraft:item 100 200 -49 {Item:{id:"minecraft:stone",count:1},Age:5995s}' | Out-Null
	$lifeBefore = Rc 'execute as @e[type=item] run data get entity @s Age'
	Rc 'tick step 10' | Out-Null
	Start-Sleep -Milliseconds 400
	$lifeAfter = Rc 'execute as @e[type=item] run data get entity @s Age'
	Write-Host ('S46a lifetime before: ' + $lifeBefore)
	Write-Host ('S46a lifetime after: ' + $lifeAfter)

	# (в) player drop: Q from creative, read PickupDelay right away.
	Rc 'tick step 1' | Out-Null
	$null = Invoke-TestCmd $portA (New-CreativeCmd 's46a-giveq' 'minecraft:stone' 36 1)
	Start-Sleep -Milliseconds 500
	$null = Invoke-TestCmd $portA (New-DropCmd 's46a-dropq' $false)
	Start-Sleep -Milliseconds 500
	$dropDelay = Rc 'execute as @e[type=item] run data get entity @s PickupDelay'
	Write-Host ('S46a drop PickupDelay: ' + $dropDelay)

	$query = Rc 'tick query'
	$document = [PSCustomObject]@{
		generated   = (Get-Date).ToString('o')
		scenario    = 's46a'
		items       = $items
		pos         = $positions
		motion      = $motion
		age         = $age
		pickupDelay = $delay
		mergeNear   = $mergeNear
		mergeFar    = $mergeFar
		lifeBefore  = $lifeBefore
		lifeAfter   = $lifeAfter
		dropDelay   = $dropDelay
		tickQuery   = $query
	}
	$null = Write-S40Artifact 's46a' $document
	Add-Info $Result 'S46a artifact' (Join-Path $traceDir 's46a-samples.json')
	Start-Sleep -Milliseconds 300
	$null = Invoke-TestCmd $portA (New-SessionCmd 's46a-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S46d (step 46a-д): CLONE (creative middle click) and QUICK_CRAFT (drag) click
# sequences. Vanilla-only; the server answers are read from the trace.
function Invoke-S46d {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S46d: vanilla-only click data' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc ("gamemode creative " + $nickA) | Out-Null
	Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
	Rc ("give " + $nickA + " minecraft:stone 10") | Out-Null
	Rc ("give " + $nickA + " minecraft:dirt 10") | Out-Null
	Start-Sleep -Milliseconds 900
	$open = (Invoke-TestCmd $portA (New-ContainerOpenCmd 's46d-open')).result
	Start-Sleep -Milliseconds 400
	$before = (Invoke-TestCmd $portA (New-InventoryCmd 's46d-inv0')).result
	# CLONE: empty cursor, creative, middle click on a stone slot (9..35 main).
	$clone = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-clone' 9 2 'clone')
	Start-Sleep -Milliseconds 400
	$afterClone = (Invoke-TestCmd $portA (New-InventoryCmd 's46d-inv-clone')).result
	# Clear the cursor (throw) so the drag starts clean.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-cur-throw' 9 1 'throw')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-cur-throw2' 9 1 'throw')
	Start-Sleep -Milliseconds 200
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-pick' 9 0 'pick')
	Start-Sleep -Milliseconds 200
	# QUICK_CRAFT left drag: start 0, add 1, end 2 (button = type | phase<<2).
	$qc0 = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-qc-start' 10 0 'quick_craft')
	Start-Sleep -Milliseconds 200
	$qc1 = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-qc-add1' 11 1 'quick_craft')
	Start-Sleep -Milliseconds 200
	$qc2 = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-qc-add2' 12 1 'quick_craft')
	Start-Sleep -Milliseconds 200
	$qc3 = Invoke-TestCmd $portA (New-ContainerClickCmd 's46d-qc-end' -999 2 'quick_craft')
	Start-Sleep -Milliseconds 500
	$afterQc = (Invoke-TestCmd $portA (New-InventoryCmd 's46d-inv-qc')).result
	Write-Host ("S46d clone ok={0} err={1} screen={2}" -f $clone.ok, $clone.error, $open.screen)
	Write-Host ("S46d qc ok={0},{1},{2},{3}" -f $qc0.ok, $qc1.ok, $qc2.ok, $qc3.ok)
	$document = [PSCustomObject]@{
		generated  = (Get-Date).ToString('o')
		scenario   = 's46d'
		clone      = [PSCustomObject]@{ ok = $clone.ok; error = $clone.error }
		afterClone = $afterClone
		quickCraft = [PSCustomObject]@{ start = $qc0.ok; add1 = $qc1.ok; add2 = $qc2.ok; end = $qc3.ok }
		afterQc    = $afterQc
	}
	$null = Write-S40Artifact 's46d' $document
	Add-Info $Result 'S46d artifact' (Join-Path $traceDir 's46d-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's46d-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S47a (step 47a): item merge measured tick by tick (tick step 1), plus the
# source of the PickupDelay 10 sample. Vanilla-only.
function Invoke-S47a {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S47a: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc 'gamerule random_tick_speed 0' | Out-Null
	Rc ("gamemode creative " + $nickA) | Out-Null
	Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
	Rc 'forceload add 80 -60 130 -10' | Out-Null
	Start-Sleep -Milliseconds 1000
	Rc 'fill 92 199 -60 112 199 -40 minecraft:bedrock' | Out-Null
	Rc 'fill 92 200 -60 112 202 -40 minecraft:air' | Out-Null
	Start-Sleep -Milliseconds 1200
	Rc 'kill @e[type=!player]' | Out-Null
	Start-Sleep -Milliseconds 900

	# Counts the item entities, returning the parsed number.
	function ItemCount { if ((Rc 'execute if entity @e[type=item]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { -1 } }

	$rows = New-Object System.Collections.ArrayList
	foreach ($phase in @(@('rest', '200', ''), @('fall', '206', ''))) {
		$name = $phase[0]
		$y = $phase[1]
		foreach ($d in @('0.0', '0.2', '0.4', '0.5', '0.6', '0.8', '1.0', '1.25')) {
			$merges = @()
			foreach ($rep in 1..3) {
				Rc 'kill @e[type=item]' | Out-Null
				Start-Sleep -Milliseconds 150
				Rc ("summon minecraft:item 100 $y -49 {Item:{id:`"minecraft:stone`",count:1}}") | Out-Null
				$dd = [double]$d
				Rc ('summon minecraft:item ' + (100.0 + $dd).ToString([Globalization.CultureInfo]::InvariantCulture) + " $y -49 {Item:{id:`"minecraft:stone`",count:1}}") | Out-Null
				Rc 'tick freeze' | Out-Null
				$mergeStep = 0
				for ($s = 1; $s -le 60; $s++) {
					Rc 'tick step 1' | Out-Null
					if ((ItemCount) -le 1) { $mergeStep = $s; break }
				}
				$merges += $mergeStep
			}
			$ageAt = Rc 'execute as @e[type=item] run data get entity @s Age'
			$rows.Add([PSCustomObject]@{ phase = $name; distance = $d; mergeAt = ($merges -join '/'); ageAfter = $ageAt }) | Out-Null
			Write-Host ("S47a merge $name d=$d mergeAt=$($merges -join '/')")
		}
	}

	# Dependency on PickupDelay and Age, at distance 0.0.
	$variants = New-Object System.Collections.ArrayList
	foreach ($v in @(@('pickup40', ',PickupDelay:40s'), @('age100', ',Age:100s'), @('pickup40age100', ',PickupDelay:40s,Age:100s'))) {
		$merges = @()
		foreach ($rep in 1..3) {
			Rc 'kill @e[type=item]' | Out-Null
			Start-Sleep -Milliseconds 150
			Rc ("summon minecraft:item 100 200 -49 {Item:{id:`"minecraft:stone`",count:1}" + $v[1] + "}") | Out-Null
			Rc ("summon minecraft:item 100 200 -49 {Item:{id:`"minecraft:stone`",count:1}" + $v[1] + "}") | Out-Null
			Rc 'tick freeze' | Out-Null
			$mergeStep = 0
			for ($s = 1; $s -le 60; $s++) {
				Rc 'tick step 1' | Out-Null
				if ((ItemCount) -le 1) { $mergeStep = $s; break }
			}
			$merges += $mergeStep
		}
		$variants.Add([PSCustomObject]@{ variant = $v[0]; mergeAt = ($merges -join '/') }) | Out-Null
		Write-Host ("S47a merge variant $($v[0]) mergeAt=$($merges -join '/')")
	}

	# (47a-2) block-break drop: survival with a diamond pickaxe, break a stone at
	# the player's feet, read the drop in its PickupDelay window.
	Rc 'tick unfreeze' | Out-Null
	$null = Invoke-TestCmd $portA (New-LookCmd 's47a-look-down' 0 300)
	Start-Sleep -Milliseconds 400
	Rc ("gamemode survival " + $nickA) | Out-Null
	Rc ("give " + $nickA + " minecraft:diamond_pickaxe 1") | Out-Null
	Start-Sleep -Milliseconds 500
	$drops = New-Object System.Collections.ArrayList
	for ($rep = 1; $rep -le 20; $rep++) {
		Rc 'kill @e[type=item]' | Out-Null
		Rc ("tp " + $nickA + " 100 201 -50") | Out-Null
		Rc 'setblock 100 200 -50 minecraft:stone' | Out-Null
		Start-Sleep -Milliseconds 180
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s47a-atk-on-{0}" -f $rep) 'attack' 'down')
		Start-Sleep -Milliseconds 700
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s47a-atk-off-{0}" -f $rep) 'attack' 'up')
		$data = Rc 'execute as @e[type=item] run data get entity @s'
		$pd = if ($data -match 'PickupDelay:\s*(\d+)s') { [int]$Matches[1] } else { -1 }
		$ag = if ($data -match 'Age:\s*(\d+)s') { [int]$Matches[1] } else { -1 }
		$mo = if ($data -match 'Motion:\s*\[([^\]]+)\]') { $Matches[1] } else { '' }
		$drops.Add([PSCustomObject]@{ pickupDelay = $pd; age = $ag; motion = $mo }) | Out-Null
		Start-Sleep -Milliseconds 150
	}
	Write-Host ('S47a block drop: PD=' + (($drops | ForEach-Object { $_.pickupDelay }) -join ',') + ' Age=' + (($drops | ForEach-Object { $_.age }) -join ','))

	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's47a'
		merge     = $rows
		variants  = $variants
		blockDrops = $drops
	}
	$null = Write-S40Artifact 's47a' $document
	Add-Info $Result 'S47a artifact' (Join-Path $traceDir 's47a-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's47a-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S47drop (step 47a-2): block-break drop PickupDelay/Age/Motion, and the
# PickupDelay of the items already in the template world. Vanilla-only.
function Invoke-S47drop {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S47drop: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	function ItemCount { if ((Rc 'execute if entity @e[type=item]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { -1 } }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc 'gamerule random_tick_speed 0' | Out-Null
	Rc 'difficulty peaceful' | Out-Null
	# The items already present in the template world (the PickupDelay 10 sample).
	$initial = Rc 'execute as @e[type=item] run data get entity @s PickupDelay'
	Write-Host ('S47drop initial item delays: ' + $initial)
	Rc 'kill @e[type=!player]' | Out-Null
	Start-Sleep -Milliseconds 800
	Rc 'forceload add 80 -60 130 -10' | Out-Null
	Start-Sleep -Milliseconds 1000
	Rc 'fill 92 199 -60 112 199 -40 minecraft:bedrock' | Out-Null
	Rc 'fill 92 200 -60 112 202 -40 minecraft:air' | Out-Null
	Start-Sleep -Milliseconds 1000
	Rc ("gamemode survival " + $nickA) | Out-Null
	Rc ("clear " + $nickA) | Out-Null
	Rc ("give " + $nickA + " minecraft:diamond_pickaxe 1") | Out-Null
	Start-Sleep -Milliseconds 600
	$drops = New-Object System.Collections.ArrayList
	for ($rep = 1; $rep -le 20; $rep++) {
		Rc 'kill @e[type=item]' | Out-Null
		Rc 'setblock 100 200 -50 minecraft:stone' | Out-Null
		Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 201.0 -49.5 0 90", $nickA)) | Out-Null
		Start-Sleep -Milliseconds 300
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s47drop-hotbar-{0}" -f $rep) 'hotbar0' 'tap')
		Start-Sleep -Milliseconds 150
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s47drop-on-{0}" -f $rep) 'attack' 'down')
		$data = ''
		for ($t = 0; $t -lt 30; $t++) {
			Start-Sleep -Milliseconds 40
			if ((ItemCount) -ge 1) { $data = Rc 'execute as @e[type=item] run data get entity @s'; break }
		}
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s47drop-off-{0}" -f $rep) 'attack' 'up')
		$broken = ((Rc 'execute if block 100 200 -50 minecraft:air') -match 'Test passed')
		$pd = if ($data -match 'PickupDelay:\s*(-?\d+)s') { [int]$Matches[1] } else { -999 }
		$ag = if ($data -match 'Age:\s*(-?\d+)s') { [int]$Matches[1] } else { -999 }
		$mo = if ($data -match 'Motion:\s*\[([^\]]+)\]') { $Matches[1] } else { '' }
		$drops.Add([PSCustomObject]@{ rep = $rep; broken = $broken; pickupDelay = $pd; age = $ag; motion = $mo }) | Out-Null
		Start-Sleep -Milliseconds 250
	}
	Write-Host ('S47drop broken=' + (($drops | Where-Object { $_.broken }).Count) + '/20 PD=' + (($drops | ForEach-Object { $_.pickupDelay }) -join ',') + ' Age=' + (($drops | ForEach-Object { $_.age }) -join ','))
	$document = [PSCustomObject]@{
		generated    = (Get-Date).ToString('o')
		scenario     = 's47drop'
		initialItems = $initial
		drops        = $drops
	}
	$null = Write-S40Artifact 's47drop' $document
	Add-Info $Result 'S47drop artifact' (Join-Path $traceDir 's47drop-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's47drop-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S48phys (step 48a-1): item physics on the ground, read every tick. One
#      frozen tick at a time, twenty lanes per series, exact Pos/Motion from
#      /data get (double), never from the i16 packets.
function Invoke-S48phys {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48phys: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'gamerule do_mob_spawning false' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 212 -50") | Out-Null
		Rc 'forceload add 84 -80 150 0' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 86 198 -76 148 198 -24 minecraft:bedrock' | Out-Null
		Rc 'fill 86 199 -76 148 199 -24 minecraft:stone' | Out-Null
		Rc 'fill 86 200 -76 148 206 -24 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 600

		$z0 = -60.0
		$dz = 1.5
		$lanes = 20
		$rows = New-Object System.Collections.ArrayList
		function Add-PhysRows($surface, [int]$tick, $items) {
			foreach ($e in $items) {
				$rows.Add([PSCustomObject]@{
						surface = $surface; tick = $tick
						x = [math]::Round($e.pos[0], 9); y = [math]::Round($e.pos[1], 9); z = [math]::Round($e.pos[2], 3)
						mx = $e.motion[0]; my = $e.motion[1]; mz = $e.motion[2]
						onGround = $e.onGround; age = $e.age; uuid = $e.uuid
					}) | Out-Null
			}
		}
		function RunSeries([string]$name, [string]$surface, [double]$y, [double]$mx, [double]$my, [double]$mz, [int]$ticks, [int]$reps) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 120
			$fillResp = Rc ("fill 86 199 -76 148 199 -24 " + $surface)
			Start-Sleep -Milliseconds 120
			for ($i = 0; $i -lt $reps; $i++) {
				$summonResp = Rc (New-S48ItemSummon 100.0 $y ($z0 + $i * $dz) $mx $my $mz)
				if ($i -eq 0 -and -not $script:s48Diag) {
					Write-Host ("S48phys first fill: " + $fillResp)
					Write-Host ("S48phys first summon: " + $summonResp)
					Write-Host ("S48phys count after 1: " + (Rc 'execute if entity @e[type=item]'))
					$script:s48Diag = $true
				}
			}
			Start-Sleep -Milliseconds 150
			Add-PhysRows $name 0 (ReadItems)
			for ($t = 1; $t -le $ticks; $t++) {
				Step-StandTick
				Add-PhysRows $name $t (ReadItems)
			}
			Write-Host ("S48phys {0}: {1} rows, {2} ticks" -f $name, ($reps * ($ticks + 1)), $ticks)
		}

		# Horizontal friction on each surface, 20 lanes, 20 ticks, x=1.0.
		foreach ($surf in @('minecraft:grass_block', 'minecraft:stone', 'minecraft:ice', 'minecraft:blue_ice', 'minecraft:soul_sand')) {
			RunSeries ('friction-' + $surf.Replace('minecraft:', '')) $surf 200.0 1.0 0.0 0.0 20 $lanes
		}
		# The same at x=0.2: the decay must be speed-independent.
		RunSeries 'friction-stone-02' 'minecraft:stone' 200.0 0.2 0.0 0.0 12 $lanes
		# Vertical behaviour after a short fall: does Motion.y settle at -0.04?
		# 40 ticks: enough to see the 4-tick resting cadence of a landed item.
		RunSeries 'vertical-stone' 'minecraft:stone' 200.5 0.0 0.0 0.0 40 $lanes
		# Stop threshold: tiny horizontal speeds, long enough to catch the
		# switch from a per-tick move to the 4-tick resting cadence.
		RunSeries 'threshold-001' 'minecraft:stone' 200.0 0.01 0.0 0.0 30 $lanes
		RunSeries 'threshold-0003' 'minecraft:stone' 200.0 0.003 0.0 0.0 30 $lanes
		RunSeries 'threshold-0005' 'minecraft:stone' 200.0 0.005 0.0 0.0 30 $lanes
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null

		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48phys'
			note      = 'one /tick step 1 at a time; Pos/Motion are exact /data get doubles; y=200.0 on a block whose top is 200.0'
			rows      = $rows
		}
		$null = Write-S40Artifact 's48phys' $document
		Add-Info $Result 'S48phys artifact' (Join-Path $traceDir 's48phys-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's48phys-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S48water (step 48a-2): item physics in water, per tick.
function Invoke-S48water {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48water: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 212 -50") | Out-Null
		Rc 'forceload add 84 -80 150 0' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 86 198 -76 148 198 -24 minecraft:bedrock' | Out-Null
		Rc 'fill 86 199 -76 148 199 -24 minecraft:stone' | Out-Null
		Rc 'fill 86 200 -76 148 206 -24 minecraft:air' | Out-Null
		Start-Sleep -Milliseconds 500
		$floorScan = @()
		foreach ($fz in @(-60.0, -50.0, -40.0)) {
			$floorScan += (Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, 'execute if block 100 199 {0} minecraft:stone', $fz)))
		}
		Write-Host ('S48water floor checks: ' + ($floorScan -join ' | '))
		# A walled basin, three water blocks deep, surface at y=203.
		Rc 'fill 94 200 -68 106 202 -32 minecraft:stone' | Out-Null
		Rc 'fill 95 200 -67 105 202 -33 minecraft:water' | Out-Null
		Start-Sleep -Milliseconds 400
		$water = Rc 'execute if block 100 201 -50 minecraft:water'
		Write-Host ('S48water basin water check: ' + $water)
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 400
		$z0 = -60.0
		$dz = 1.5
		$rows = New-Object System.Collections.ArrayList
		function Add-WaterRows($name, [int]$tick, $items) {
			foreach ($e in $items) {
				$rows.Add([PSCustomObject]@{
						series = $name; tick = $tick
						x = [math]::Round($e.pos[0], 9); y = [math]::Round($e.pos[1], 9); z = [math]::Round($e.pos[2], 3)
						mx = $e.motion[0]; my = $e.motion[1]; mz = $e.motion[2]
						onGround = $e.onGround; age = $e.age; uuid = $e.uuid
					}) | Out-Null
			}
		}
		function RunWater([string]$name, [double]$y, [double]$mx, [double]$my, [double]$mz, [int]$ticks) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 120
			for ($i = 0; $i -lt 20; $i++) {
				Rc (New-S48ItemSummon 100.0 $y ($z0 + $i * $dz) $mx $my $mz) | Out-Null
			}
			Start-Sleep -Milliseconds 150
			Add-WaterRows $name 0 (ReadItems)
			for ($t = 1; $t -le $ticks; $t++) {
				Step-StandTick
				Add-WaterRows $name $t (ReadItems)
			}
			Write-Host ("S48water {0}: {1} ticks" -f $name, $ticks)
		}
		RunWater 'water-x1' 200.5 1.0 0.0 0.0 30
		RunWater 'water-rest' 200.5 0.0 0.0 0.0 40
		RunWater 'water-down' 202.0 0.0 -0.5 0.0 30
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48water'
			waterCheck = $water
			rows      = $rows
			floorScan = $floorScan
		}
		$null = Write-S40Artifact 's48water' $document
		Add-Info $Result 'S48water artifact' (Join-Path $traceDir 's48water-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's48water-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S48collide (step 48a-3): item collisions with a wall, a ceiling, a corner
#      and inside a one-block gap, per tick.
function Invoke-S48collide {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48collide: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 212 -50") | Out-Null
		Rc 'forceload add 84 -80 150 0' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 86 198 -76 148 198 -24 minecraft:bedrock' | Out-Null
		Rc 'fill 86 199 -76 148 199 -24 minecraft:stone' | Out-Null
		Rc 'fill 86 200 -76 148 206 -24 minecraft:air' | Out-Null
		Start-Sleep -Milliseconds 500
		$floorScan = @()
		foreach ($fz in @(-60.0, -50.0, -40.0)) {
			$floorScan += (Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, 'execute if block 100 199 {0} minecraft:stone', $fz)))
		}
		Write-Host ('S48collide floor checks: ' + ($floorScan -join ' | '))
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 400
		$z0 = -60.0
		$dz = 1.5
		$rows = New-Object System.Collections.ArrayList
		function Add-CollideRows($name, [int]$tick, $items) {
			foreach ($e in $items) {
				$rows.Add([PSCustomObject]@{
						series = $name; tick = $tick
						x = $e.pos[0]; y = $e.pos[1]; z = $e.pos[2]
						mx = $e.motion[0]; my = $e.motion[1]; mz = $e.motion[2]
						onGround = $e.onGround; age = $e.age; uuid = $e.uuid
					}) | Out-Null
			}
		}
		function RunCollide([string]$name, [double]$x, [double]$y, [double]$mx, [double]$my, [double]$mz, [int]$ticks, [double]$laneZ0 = -60.0, [double]$laneStep = 1.5) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 120
			for ($i = 0; $i -lt 20; $i++) {
				Rc (New-S48ItemSummon $x $y ($laneZ0 + $i * $laneStep) $mx $my $mz) | Out-Null
			}
			Start-Sleep -Milliseconds 150
			Add-CollideRows $name 0 (ReadItems)
			for ($t = 1; $t -le $ticks; $t++) {
				Step-StandTick
				Add-CollideRows $name $t (ReadItems)
			}
			Write-Host ("S48collide {0}: {1} ticks" -f $name, $ticks)
		}
		# Wall at x=101: the item moves +x into it.
		Rc 'fill 101 200 -72 101 202 -28 minecraft:stone' | Out-Null
		RunCollide 'wall-x' 100.5 200.0 0.5 0.0 0.0 20
		Rc 'fill 101 200 -72 101 202 -28 minecraft:air' | Out-Null
		# Ceiling at y=201: the item moves +y into it.
		Rc 'fill 95 201 -66 105 201 -28 minecraft:stone' | Out-Null
		RunCollide 'ceiling' 100.0 200.0 0.0 0.6 0.0 20
		Rc 'fill 95 201 -66 105 201 -28 minecraft:air' | Out-Null
		# Corner: walls at x=101 and z=lane+1. Lanes are 2.0 apart on a separate
		# z band so no lane starts inside the previous lane's wall (1.5 spacing
		# put every other item 0.125 into the neighbour's wall block).
		$cornerZ0 = -70.0
		$cornerStep = 2.0
		Rc 'fill 101 200 -72 101 202 -28 minecraft:stone' | Out-Null
		for ($i = 0; $i -lt 20; $i++) {
			$zw = [int][math]::Floor($cornerZ0 + $i * $cornerStep) + 1
			Rc ("fill 96 200 $zw 100 202 $zw minecraft:stone") | Out-Null
		}
		RunCollide 'corner' 100.5 200.0 0.5 0.0 0.5 20 $cornerZ0 $cornerStep
		Rc 'fill 101 200 -72 101 202 -28 minecraft:air' | Out-Null
		Rc 'fill 96 200 -72 100 202 -28 minecraft:air' | Out-Null
		# One-block gap between x=100 and x=102.
		Rc 'fill 100 200 -66 100 202 -28 minecraft:stone' | Out-Null
		Rc 'fill 102 200 -66 102 202 -28 minecraft:stone' | Out-Null
		RunCollide 'gap-1' 101.0 200.0 0.5 0.0 0.0 20
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48collide'
			rows      = $rows
			floorScan = $floorScan
		}
		$null = Write-S40Artifact 's48collide' $document
		Add-Info $Result 'S48collide artifact' (Join-Path $traceDir 's48collide-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's48collide-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S48throw (step 48a-4): player drops Q / Ctrl+Q / while moving / on death.
#      Vanilla-only. The client sends the real serverbound player_action via
#      MultiPlayerGameMode.dropItem; the server answer is read from the world
#      with /data get, twenty repeats per kind. One kind per scenario id so the
#      data lands in its own commit: s48throw-q, -all, -move, -death.
function Invoke-S48throw {
	param($Cfg, $Result, [string]$Kind)
	if (-not $isVanilla) {
		Add-Info $Result ("S48throw-" + $Kind + ': vanilla-only data collection') 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ItemCount { if ((Rc 'execute if entity @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { -1 } }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'gamerule do_mob_spawning false' | Out-Null
		Rc 'gamerule keep_inventory false' | Out-Null
		Rc 'gamerule do_immediate_respawn false' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode survival " + $nickA) | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Start-Sleep -Milliseconds 500

		$rows = New-Object System.Collections.ArrayList
		for ($rep = 1; $rep -le 20; $rep++) {
			Rc 'kill @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24]' | Out-Null
			Rc ("clear " + $nickA) | Out-Null
			Rc ("give " + $nickA + " minecraft:stone 64") | Out-Null
			$null = Invoke-TestCmd $portA (New-KeyCmd ("s48t{0}-hb-{1}" -f $Kind, $rep) 'hotbar1' 'tap')
			Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 200.0 -50.0 0 0", $nickA)) | Out-Null
			Start-Sleep -Milliseconds 500
			$posBefore = Rc ("data get entity " + $nickA + " Pos")
			$rotBefore = Rc ("data get entity " + $nickA + " Rotation")
			$moveStart = ''
			$frozen = $false
			$drop = $null
			switch ($Kind) {
				'q' {
					Rc 'tick freeze' | Out-Null; Start-Sleep -Milliseconds 200; $frozen = $true
					$drop = Invoke-TestCmd $portA (New-DropCmd ("s48t-q-{0}" -f $rep) $false)
					Start-Sleep -Milliseconds 150
				}
				'all' {
					Rc 'tick freeze' | Out-Null; Start-Sleep -Milliseconds 200; $frozen = $true
					$drop = Invoke-TestCmd $portA (New-DropCmd ("s48t-all-{0}" -f $rep) $true)
					Start-Sleep -Milliseconds 150
				}
				'move' {
					$moveStart = Rc ("data get entity " + $nickA + " Pos")
					$null = Invoke-TestCmd $portA (New-KeyCmd ("s48t-move-on-{0}" -f $rep) 'up' 'down')
					Start-Sleep -Milliseconds 500
					Rc 'tick freeze' | Out-Null; Start-Sleep -Milliseconds 120; $frozen = $true
					$drop = Invoke-TestCmd $portA (New-DropCmd ("s48t-move-{0}" -f $rep) $false)
					Start-Sleep -Milliseconds 100
					$null = Invoke-TestCmd $portA (New-KeyCmd ("s48t-move-off-{0}" -f $rep) 'up' 'up')
					Start-Sleep -Milliseconds 150
				}
				'death' {
					Rc 'tick freeze' | Out-Null
					Start-Sleep -Milliseconds 200
					$frozen = $true
					Rc ("kill " + $nickA) | Out-Null
					Step-StandTick
				}
				default { throw "unknown s48throw kind: $Kind" }
			}
			$found = $false
			$count = 0
			for ($t = 0; $t -lt 40; $t++) {
				Start-Sleep -Milliseconds 10
				$count = ItemCount
				if ($count -ge 1) { $found = $true; break }
			}
			$posAfter = Rc ("data get entity " + $nickA + " Pos")
			$items = @(ConvertFrom-EntityDump (Rc 'execute as @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24] run data get entity @s'))
			if ($frozen) { Rc 'tick unfreeze' | Out-Null; Start-Sleep -Milliseconds 200 }
			$itemsJson = @($items | ForEach-Object {
					$stackCount = if ($_.snbt -match 'count:\s*(\d+)') { [int]$Matches[1] } else { -1 }
					[PSCustomObject]@{
						x = $_.pos[0]; y = $_.pos[1]; z = $_.pos[2]
						mx = $_.motion[0]; my = $_.motion[1]; mz = $_.motion[2]
						onGround = $_.onGround; age = $_.age
						pickupDelay = $_.pickupDelay; uuid = $_.uuid
						itemCount = $stackCount
					}
				})
			$dropItem = if ($drop) { $drop.result.item } else { '' }
			$dropCount = if ($drop) { $drop.result.count } else { -1 }
			$rows.Add([PSCustomObject]@{
					rep = $rep; kind = $Kind; found = $found; count = $count
					playerPosBefore = $posBefore; playerRotation = $rotBefore
					playerMoveStart = $moveStart; playerPosAfter = $posAfter
					dropItem = $dropItem
					dropCount = $dropCount
					items = $itemsJson
				}) | Out-Null
			if ($Kind -eq 'death') {
				$null = Invoke-TestCmd $portA (New-RespawnCmd ("s48t-respawn-{0}" -f $rep))
				Start-Sleep -Milliseconds 900
			}
			Start-Sleep -Milliseconds 200
		}
		$withItem = @($rows | Where-Object { $_.found }).Count
		Write-Host ("S48throw-{0}: {1}/20 reps produced an item" -f $Kind, $withItem)
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48throw-' + $Kind
			rows      = $rows
		}
		$null = Write-S40Artifact ('s48throw-' + $Kind) $document
		Add-Info $Result ('S48throw-' + $Kind + ' artifact') (Join-Path $traceDir ('s48throw-' + $Kind + '-samples.json'))
		$null = Invoke-TestCmd $portA (New-SessionCmd ("s48t-off-" + $Kind) 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S48pickup (step 48b): item pickup. Vanilla-only. A survival player stands on
# a stone platform, the tick is frozen and stepped one at a time; positions,
# Inventory and the item entity are read after every step. The proxy trace is
# kept for the take_item_entity layout and the packet order.
function Invoke-S48pickup {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48pickup: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ItemCount { if ((Rc 'execute if entity @e[type=item,tag=s48]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { 0 } }
	function PlayerInv { return (Rc ('data get entity ' + $nickA + ' Inventory')) }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 800
		Rc ("gamemode survival " + $nickA) | Out-Null
		Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 200.0 -50.0 0 0", $nickA)) | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$rows = New-Object System.Collections.ArrayList
		function SummonItem([double]$dx, [int]$pd, [string]$item, [int]$count = 1) {
			return (Rc (New-S48ItemSummon (100.5 + $dx) 200.0 -50.0 0.0 0.0 0.0 $item $pd $count))
		}
		# Radius sweep: distance 0.0..1.9 from the player centre, PD 0.
		for ($i = 0; $i -lt 20; $i++) {
			$d = [math]::Round(0.1 * $i, 1)
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Rc ('clear ' + $nickA) | Out-Null
			Start-Sleep -Milliseconds 60
			$null = SummonItem $d 0 'minecraft:stone'
			$before = ItemCount
			Step-StandTick
			$after = ItemCount
			$inv = PlayerInv
			$rows.Add([PSCustomObject]@{ series = 'radius'; d = $d; before = $before; after = $after; inventory = $inv }) | Out-Null
		}
		# PickupDelay: PD 0 and 40 at distance 0.5.
		foreach ($pd in @(0, 40)) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Rc ('clear ' + $nickA) | Out-Null
			Start-Sleep -Milliseconds 60
			$null = SummonItem 0.5 $pd 'minecraft:stone'
			$first = -1
			$ages = @()
			for ($t = 1; $t -le 45; $t++) {
				Step-StandTick
				if ($first -lt 0 -and (ItemCount) -eq 0) { $first = $t }
				if ($first -lt 0) { $ages += $t }
			}
			$rows.Add([PSCustomObject]@{ series = 'delay'; pd = $pd; firstEmptyTick = $first; stillThereUntil = ($ages | Measure-Object -Maximum).Maximum }) | Out-Null
		}
		# Full pickup of a 64 stack into an empty inventory: the take count field.
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc ('clear ' + $nickA) | Out-Null
		Start-Sleep -Milliseconds 80
		$null = SummonItem 0.5 0 'minecraft:stone' 64
		$before = ItemCount
		Step-StandTick
		$rows.Add([PSCustomObject]@{ series = 'full64'; before = $before; after = (ItemCount); inventory = (PlayerInv) }) | Out-Null
		# Partial stack: 35 full stone slots + slot 35 with 32 diamonds (all slots
		# occupied); a 64-diamond item can only top the partial stack up.
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc ('clear ' + $nickA) | Out-Null
		for ($s = 0; $s -lt 35; $s++) {
			$slot = if ($s -lt 9) { 'hotbar.' + $s } else { 'inventory.' + ($s - 9) }
			Rc ('item replace entity ' + $nickA + ' ' + $slot + ' with minecraft:stone 64') | Out-Null
		}
		Rc ('item replace entity ' + $nickA + ' inventory.26 with minecraft:diamond 32') | Out-Null
		Start-Sleep -Milliseconds 120
		$null = SummonItem 0.5 0 'minecraft:diamond' 64
		$before = ItemCount
		Step-StandTick
		$survivor = Rc 'execute as @e[type=item,tag=s48] run data get entity @s Item'
		$rows.Add([PSCustomObject]@{ series = 'partial'; before = $before; after = (ItemCount); item = $survivor; inventory = (PlayerInv) }) | Out-Null
		# Full inventory: 36 full slots.
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc ('clear ' + $nickA) | Out-Null
		for ($s = 0; $s -lt 36; $s++) {
			$slot = if ($s -lt 9) { 'hotbar.' + $s } else { 'inventory.' + ($s - 9) }
			Rc ('item replace entity ' + $nickA + ' ' + $slot + ' with minecraft:stone 64') | Out-Null
		}
		Start-Sleep -Milliseconds 120
		$null = SummonItem 0.5 0 'minecraft:diamond' 64
		$before = ItemCount
		Step-StandTick
		$survivor = Rc 'execute as @e[type=item,tag=s48] run data get entity @s Item'
		$rows.Add([PSCustomObject]@{ series = 'full'; before = $before; after = (ItemCount); item = $survivor; inventory = (PlayerInv) }) | Out-Null
		# Creative and spectator.
		foreach ($mode in @('creative', 'spectator')) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Rc ('clear ' + $nickA) | Out-Null
			Rc ("gamemode " + $mode + " " + $nickA) | Out-Null
			Start-Sleep -Milliseconds 80
			$null = SummonItem 0.5 0 'minecraft:stone'
			$before = ItemCount
			Step-StandTick
			$rows.Add([PSCustomObject]@{ series = $mode; before = $before; after = (ItemCount); inventory = (PlayerInv) }) | Out-Null
		}
		Rc ("gamemode survival " + $nickA) | Out-Null
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48pickup'
			rows      = $rows
		}
		$null = Write-S40Artifact 's48pickup' $document
		Add-Info $Result 'S48pickup artifact' (Join-Path $traceDir 's48pickup-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's48pickup-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S48quickcraft (step 48b): QUICK_CRAFT in survival with the real client
# state id (47b did it in creative, where the state id stayed 0). The mod
# reads containerMenu.getStateId() after every click; the trace keeps the
# serverbound container_click and the server answers.
function Invoke-S48quickcraft {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48quickcraft: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	function State($tag) {
		$s = (Invoke-TestCmd $portA (New-StateCmd $tag)).result
		Write-Host ("S48quickcraft state $tag : id=$($s.containerId) state=$($s.stateId) screen=$($s.screen)")
		return $s
	}
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc 'gamerule random_tick_speed 0' | Out-Null
	Rc 'forceload add 88 -62 112 -38' | Out-Null
	Start-Sleep -Milliseconds 800
	Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
	Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
	Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
	Rc ("gamemode survival " + $nickA) | Out-Null
	Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 200.0 -50.0 0 0", $nickA)) | Out-Null
	Rc ("clear " + $nickA) | Out-Null
	Rc ("give " + $nickA + " minecraft:stone 64") | Out-Null
	Start-Sleep -Milliseconds 800
	$null = Invoke-TestCmd $portA (New-ContainerOpenCmd 's48qc-open')
	Start-Sleep -Milliseconds 600
	$s0 = State 's48qc-s0'
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's48qc-pick' 36 0 'pick')
	Start-Sleep -Milliseconds 300
	$s1 = State 's48qc-s1'
	$qc0 = Invoke-TestCmd $portA (New-ContainerClickCmd 's48qc-start' 9 0 'quick_craft')
	Start-Sleep -Milliseconds 250
	$s2 = State 's48qc-s2'
	$qc1 = Invoke-TestCmd $portA (New-ContainerClickCmd 's48qc-add1' 10 1 'quick_craft')
	Start-Sleep -Milliseconds 250
	$qc2 = Invoke-TestCmd $portA (New-ContainerClickCmd 's48qc-add2' 11 1 'quick_craft')
	Start-Sleep -Milliseconds 250
	$s3 = State 's48qc-s3'
	$qc3 = Invoke-TestCmd $portA (New-ContainerClickCmd 's48qc-end' -999 2 'quick_craft')
	Start-Sleep -Milliseconds 400
	$s4 = State 's48qc-s4'
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's48qc-inv')).result
	$null = Invoke-TestCmd $portA (New-ContainerCloseCmd 's48qc-close')
	Start-Sleep -Milliseconds 300
	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's48quickcraft'
		state0    = $s0
		statePick = $s1
		stateStart = $s2
		stateAdd  = $s3
		stateEnd  = $s4
		clickStart = $qc0.result
		clickAdd1 = $qc1.result
		clickAdd2 = $qc2.result
		clickEnd  = $qc3.result
		inventory = $inv
	}
	$null = Write-S40Artifact 's48quickcraft' $document
	Add-Info $Result 'S48quickcraft artifact' (Join-Path $traceDir 's48quickcraft-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's48qc-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S48pickup2 (step 48b): who receives take_item_entity. A (survival) picks
# the item up while B (spectator, nearby) tracks it. The two proxy traces are
# compared: the collector should get take_item_entity, the observer only
# remove_entities.
function Invoke-S48pickup2 {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48pickup2: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds 900
	$null = Start-Client $nickB $portB (Get-Date)
	Start-Sleep -Milliseconds 900
	function Rc([string]$c) { Invoke-StandRcon $c }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc 'gamerule random_tick_speed 0' | Out-Null
	Rc 'difficulty peaceful' | Out-Null
	Rc 'forceload add 88 -62 112 -38' | Out-Null
	Start-Sleep -Milliseconds 800
	Rc 'kill @e[type=item,tag=s48]' | Out-Null
	Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
	Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
	Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
	Rc ("gamemode survival " + $nickA) | Out-Null
	Rc ("gamemode spectator " + $nickB) | Out-Null
	Rc ("tp " + $nickA + " 100.5 200.0 -50.0") | Out-Null
	Rc ("tp " + $nickB + " 100.5 202.0 -47.0") | Out-Null
	Start-Sleep -Milliseconds 600
	Rc 'tick freeze' | Out-Null
	Start-Sleep -Milliseconds 300
	Rc ('clear ' + $nickA) | Out-Null
	$null = Rc (New-S48ItemSummon 100.5 200.0 -50.0 0.0 0.0 0.0 'minecraft:stone' 0)
	Start-Sleep -Milliseconds 200
	$invA = Rc ('data get entity ' + $nickA + ' Inventory')
	$invB = Rc ('data get entity ' + $nickB + ' Inventory')
	$itemCount = Rc 'execute if entity @e[type=item,tag=s48]'
	Write-Host ('S48pickup2 A inventory: ' + $invA)
	Write-Host ('S48pickup2 B inventory: ' + $invB)
	Write-Host ('S48pickup2 items left: ' + $itemCount)
	$document = [PSCustomObject]@{
		generated = (Get-Date).ToString('o')
		scenario  = 's48pickup2'
		inventoryA = $invA
		inventoryB = $invB
		itemCount = $itemCount
	}
	$null = Write-S40Artifact 's48pickup2' $document
	Add-Info $Result 'S48pickup2 artifact' (Join-Path $traceDir 's48pickup2-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's48p2-a-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's48p2-b-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S48merge (step 48c): merge threshold 0.8..1.0 (3 repeats, tick by tick to
# 60), stack-size limits 64/16/1 and the Age 6000 lifetime boundary.
function Invoke-S48merge {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S48merge: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ItemCount { if ((Rc 'execute if entity @e[type=item,tag=s48]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { 0 } }
	function ItemStacks { return (Rc 'execute as @e[type=item,tag=s48] run data get entity @s Item') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 900
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$rows = New-Object System.Collections.ArrayList

		# Merge threshold: distance d between two 1-stone items, 3 repeats.
		foreach ($d in @(0.8, 0.85, 0.9, 0.95, 1.0)) {
			$merges = @()
			foreach ($rep in 1..3) {
				Rc 'kill @e[type=item,tag=s48]' | Out-Null
				Start-Sleep -Milliseconds 80
				$null = Rc (New-S48ItemSummon 100.0 200.0 -49.0 0.0 0.0 0.0 'minecraft:stone' 0 1)
				$null = Rc (New-S48ItemSummon (100.0 + $d) 200.0 -49.0 0.0 0.0 0.0 'minecraft:stone' 0 1)
				$mergeStep = 0
				for ($s = 1; $s -le 60; $s++) {
					Step-StandTick
					if ((ItemCount) -le 1) { $mergeStep = $s; break }
				}
				$merges += $mergeStep
			}
			$rows.Add([PSCustomObject]@{ series = 'threshold'; d = $d; mergeAt = ($merges -join '/') }) | Out-Null
			Write-Host ("S48merge d={0} mergeAt={1}" -f $d, ($merges -join '/'))
		}

		# PickupDelay blocks merging; sweep it at d=0.5 (2 repeats, up to 120 ticks).
		foreach ($pd in @(0, 5, 10, 20, 39, 40, 41)) {
			$merges = @()
			foreach ($rep in 1..2) {
				Rc 'kill @e[type=item,tag=s48]' | Out-Null
				Start-Sleep -Milliseconds 80
				$null = Rc (New-S48ItemSummon 100.0 200.0 -49.0 0.0 0.0 0.0 'minecraft:stone' $pd 1)
				$null = Rc (New-S48ItemSummon 100.5 200.0 -49.0 0.0 0.0 0.0 'minecraft:stone' $pd 1)
				$mergeStep = 0
				for ($s = 1; $s -le 120; $s++) {
					Step-StandTick
					if ((ItemCount) -le 1) { $mergeStep = $s; break }
				}
				$merges += $mergeStep
			}
			$rows.Add([PSCustomObject]@{ series = 'pickupDelay'; pd = $pd; mergeAt = ($merges -join '/') }) | Out-Null
			Write-Host ("S48merge pd={0} mergeAt={1}" -f $pd, ($merges -join '/'))
		}

		# Stack-size limits: two stacks at the same point, 60 ticks.
		foreach ($case in @(@('stone', 'minecraft:stone', 40, 40), @('pearl', 'minecraft:ender_pearl', 10, 10), @('bucket', 'minecraft:water_bucket', 1, 1))) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 80
			$null = Rc (New-S48ItemSummon 100.0 200.0 -49.0 0.0 0.0 0.0 $case[1] 0 $case[2])
			$null = Rc (New-S48ItemSummon 100.0 200.0 -49.0 0.0 0.0 0.0 $case[1] 0 $case[3])
			for ($s = 1; $s -le 60; $s++) { Step-StandTick }
			$rows.Add([PSCustomObject]@{ series = 'limit'; name = $case[0]; in1 = $case[2]; in2 = $case[3]; count = (ItemCount); stacks = (ItemStacks) }) | Out-Null
			Write-Host ("S48merge limit {0}: {1} item(s) {2}" -f $case[0], (ItemCount), (ItemStacks))
		}

		# Lifetime boundary: Age 5995 and 5990, ten ticks.
		foreach ($age in @(5995, 5990)) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 80
			$null = Rc (New-S48ItemSummon 100.0 200.0 -49.0 0.0 0.0 0.0 'minecraft:stone' 0 1 $age)
			$seen = @()
			for ($s = 1; $s -le 10; $s++) {
				Step-StandTick
				$seen += (ItemCount)
			}
			$rows.Add([PSCustomObject]@{ series = 'lifetime'; startAge = $age; counts = ($seen -join ',') }) | Out-Null
			Write-Host ("S48merge lifetime age={0}: counts={1}" -f $age, ($seen -join ','))
		}

		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's48merge'
			rows      = $rows
		}
		$null = Write-S40Artifact 's48merge' $document
		Add-Info $Result 'S48merge artifact' (Join-Path $traceDir 's48merge-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's48merge-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S49vec (step 49b): velocity wire format. One item at a time, known Motion,
# spectator client, frozen world. The artifact stores the item UUID, exact
# NBT Motion at tick 0 and after step 1; the proxy trace has add_entity and
# set_entity_motion. Also: entity-id series with and without /kill.
function Invoke-S49vec {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S49vec: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 900
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$rows = New-Object System.Collections.ArrayList
		$motions = New-Object System.Collections.ArrayList
		$motions.Add(@(0.0, 0.0, 0.0)) | Out-Null
		$motions.Add(@(0.1, 0.2, 0.3)) | Out-Null
		$motions.Add(@(-0.1, 0.05, 0.4)) | Out-Null
		$motions.Add(@(0.5, 0.0, 0.0)) | Out-Null
		$motions.Add(@(0.0, -0.3, 0.0)) | Out-Null
		$motions.Add(@(1.0, 1.0, 1.0)) | Out-Null
		$motions.Add(@(0.003, 0.001, 0.002)) | Out-Null
		$motions.Add(@(3.0, 0.0, 0.0)) | Out-Null
		$motions.Add(@(0.0001, 0.0, 0.0)) | Out-Null
		foreach ($m in $motions) {
			foreach ($rep in 1..3) {
				Rc 'kill @e[type=item,tag=s48]' | Out-Null
				Start-Sleep -Milliseconds 80
				$null = Rc (New-S48ItemSummon 100.0 200.0 -50.0 $m[0] $m[1] $m[2] 'minecraft:stone' 32767 1)
				Start-Sleep -Milliseconds 150
				$t0 = @(ReadItems)
				Step-StandTick
				$t1 = @(ReadItems)
				$rows.Add([PSCustomObject]@{
						series = 'motion'; mx = $m[0]; my = $m[1]; mz = $m[2]; rep = $rep
						uuid = if ($t0.Count) { $t0[0].uuid } else { '' }
						motion0 = if ($t0.Count) { $t0[0].motion } else { @() }
						motion1 = if ($t1.Count) { $t1[0].motion } else { @() }
						age1 = if ($t1.Count) { $t1[0].age } else { -1 }
					}) | Out-Null
			}
		}
		# Axis/rotation probes: does the 6-byte field depend on the item's yaw/pitch?
		$extras = New-Object System.Collections.ArrayList
		$extras.Add(@(0.5, 0.0, 0.0, 0.0, 0.0, 'x-yaw0')) | Out-Null
		$extras.Add(@(0.5, 0.0, 0.0, 90.0, 0.0, 'x-yaw90')) | Out-Null
		$extras.Add(@(0.5, 0.0, 0.0, 0.0, 90.0, 'x-pitch90')) | Out-Null
		$extras.Add(@(0.0, 0.0, 0.5, 0.0, 0.0, 'z-yaw0')) | Out-Null
		$extras.Add(@(0.0, 0.0, 0.5, 90.0, 0.0, 'z-yaw90')) | Out-Null
		$extras.Add(@(0.0, 0.0, 3.0, 0.0, 0.0, 'z3-yaw0')) | Out-Null
		$extras.Add(@(0.0, 0.5, 0.0, 0.0, 0.0, 'y-yaw0')) | Out-Null
		foreach ($e in $extras) {
			foreach ($rep in 1..2) {
				Rc 'kill @e[type=item,tag=s48]' | Out-Null
				Start-Sleep -Milliseconds 80
				$null = Rc (New-S48ItemSummon 100.0 200.0 -50.0 $e[0] $e[1] $e[2] 'minecraft:stone' 32767 1 0 $e[3] $e[4])
				Start-Sleep -Milliseconds 150
				$t0 = @(ReadItems)
				Step-StandTick
				$t1 = @(ReadItems)
				$rows.Add([PSCustomObject]@{
						series = 'axis'; label = $e[5]; mx = $e[0]; my = $e[1]; mz = $e[2]; yaw = $e[3]; pitch = $e[4]; rep = $rep
						uuid = if ($t0.Count) { $t0[0].uuid } else { '' }
						motion0 = if ($t0.Count) { $t0[0].motion } else { @() }
						motion1 = if ($t1.Count) { $t1[0].motion } else { @() }
					}) | Out-Null
			}
		}
		# id after kill: summon, read UUID, kill, repeat 20 times (frozen).
		$idKill = New-Object System.Collections.ArrayList
		for ($i = 0; $i -lt 20; $i++) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 50
			$null = Rc (New-S48ItemSummon 100.0 200.0 -50.0 0.0 0.0 0.0 'minecraft:stone' 32767 1)
			Start-Sleep -Milliseconds 80
			$items = @(ReadItems)
			$idKill.Add([PSCustomObject]@{ i = $i; uuid = if ($items.Count) { $items[0].uuid } else { '' } }) | Out-Null
		}
		# id without kill: 20 live items in z lanes.
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Start-Sleep -Milliseconds 80
		for ($i = 0; $i -lt 20; $i++) {
			$null = Rc (New-S48ItemSummon 100.0 200.0 (-60.0 + $i * 1.5) 0.0 0.0 0.0 'minecraft:stone' 32767 1)
		}
		Start-Sleep -Milliseconds 200
		$idLive = @(ReadItems | ForEach-Object { [PSCustomObject]@{ uuid = $_.uuid; z = $_.pos[2] } })
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's49vec'
			rows      = $rows
			idKill    = $idKill
			idLive    = $idLive
		}
		$null = Write-S40Artifact 's49vec' $document
		Add-Info $Result 'S49vec artifact' (Join-Path $traceDir 's49vec-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's49vec-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S49fluid (step 49c): item in water/lava and a fall into water. Vanilla-only,
# spectator, frozen, one item, per-tick Age/Health/Fire/Pos/Motion; the trace
# keeps entity_event/sound/remove_entities.
function Invoke-S49fluid {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S49fluid: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 212 -50") | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 900
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 206 -38 minecraft:air' | Out-Null
		$rows = New-Object System.Collections.ArrayList
		function StepRows([string]$name, [int]$ticks) {
			$count = 0
			for ($t = 0; $t -le $ticks; $t++) {
				if ($t -gt 0) { Step-StandTick }
				$items = @(ReadItems)
				$count = $items.Count
				$e = if ($count) { $items[0] } else { $null }
				$rows.Add([PSCustomObject]@{
						series = $name; tick = $t; count = $count
						x = if ($e) { $e.pos[0] } else { 0 }; y = if ($e) { $e.pos[1] } else { 0 }; z = if ($e) { $e.pos[2] } else { 0 }
						mx = if ($e) { $e.motion[0] } else { 0 }; my = if ($e) { $e.motion[1] } else { 0 }; mz = if ($e) { $e.motion[2] } else { 0 }
						age = if ($e) { $e.age } else { -1 }; health = if ($e) { $e.health } else { -1 }
						fire = if ($e) { $e.fire } else { -1 }; onGround = if ($e) { $e.onGround } else { -1 }
						pickupDelay = if ($e) { $e.pickupDelay } else { -1 }
					}) | Out-Null
				if ($count -eq 0 -and $t -gt 0) { continue }
			}
		}
		# Water basin (stones walls, three water layers).
		Rc 'fill 94 200 -68 106 202 -32 minecraft:stone' | Out-Null
		Rc 'fill 95 200 -67 105 202 -33 minecraft:water' | Out-Null
		Start-Sleep -Milliseconds 500
		$waterCheck = Rc 'execute if block 100 201 -50 minecraft:water'
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$null = Rc (New-S48ItemSummon 100.0 200.5 -50.0 0.0 0.0 0.0 'minecraft:stone' 32767 1)
		StepRows 'water' 60
		# Lava basin (replaces the water area, lava two layers).
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 94 200 -68 106 202 -32 minecraft:air' | Out-Null
		Rc 'fill 94 200 -60 106 202 -45 minecraft:stone' | Out-Null
		Rc 'fill 95 200 -59 105 201 -46 minecraft:lava' | Out-Null
		Start-Sleep -Milliseconds 500
		$lavaCheck = Rc 'execute if block 100 200 -52 minecraft:lava'
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$null = Rc (New-S48ItemSummon 100.0 200.5 -52.0 0.0 0.0 0.0 'minecraft:stone' 32767 1)
		StepRows 'lava' 100
		# Fall into water from y=210.
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 94 200 -60 106 202 -45 minecraft:air' | Out-Null
		Rc 'fill 94 200 -60 106 202 -45 minecraft:stone' | Out-Null
		Rc 'fill 95 200 -59 105 202 -46 minecraft:water' | Out-Null
		Rc 'fill 95 203 -59 105 210 -46 minecraft:air' | Out-Null
		Start-Sleep -Milliseconds 500
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$null = Rc (New-S48ItemSummon 100.0 210.0 -52.0 0.0 0.0 0.0 'minecraft:stone' 32767 1)
		StepRows 'fall-water' 60
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's49fluid'
			waterCheck = $waterCheck
			lavaCheck  = $lavaCheck
			rows       = $rows
		}
		$null = Write-S40Artifact 's49fluid' $document
		Add-Info $Result 'S49fluid artifact' (Join-Path $traceDir 's49fluid-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's49fluid-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S49soul (step 49c): independent soul-sand friction check. Two 20-lane
# series at x=0.5, soul sand vs stone, frozen per-tick Pos/Motion.
function Invoke-S49soul {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S49soul: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 900
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$rows = New-Object System.Collections.ArrayList
		foreach ($surface in @('minecraft:stone', 'minecraft:soul_sand')) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Rc ("fill 88 199 -62 112 199 -38 " + $surface) | Out-Null
			Start-Sleep -Milliseconds 120
			for ($i = 0; $i -lt 20; $i++) {
				$null = Rc (New-S48ItemSummon 100.0 200.0 (-60.0 + $i * 1.5) 0.5 0.0 0.0 'minecraft:stone' 32767 1)
			}
			Start-Sleep -Milliseconds 150
			for ($t = 0; $t -le 10; $t++) {
				if ($t -gt 0) { Step-StandTick }
				foreach ($e in @(ReadItems)) {
					$rows.Add([PSCustomObject]@{
							surface = $surface; tick = $t; z = $e.pos[2]
							x = $e.pos[0]; y = $e.pos[1]; mx = $e.motion[0]; my = $e.motion[1]
						}) | Out-Null
				}
			}
			Write-Host ("S49soul {0}: done" -f $surface)
		}
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's49soul'
			rows      = $rows
		}
		$null = Write-S40Artifact 's49soul' $document
		Add-Info $Result 'S49soul artifact' (Join-Path $traceDir 's49soul-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's49soul-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S49window (step 49c): closing the player inventory with a full inventory and
# a cursor stack. Vanilla-only, survival. Two cases: all 36 slots full (the
# cursor stack has nowhere to go) and one empty slot (it should return).
function Invoke-S49window {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S49window: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function VolumeItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc ("gamemode survival " + $nickA) | Out-Null
		Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 200.0 -50.0 0 0", $nickA)) | Out-Null
		Start-Sleep -Milliseconds 700
		$rows = New-Object System.Collections.ArrayList
		$frozen = $false
		foreach ($case in @('full', 'full-refill', 'one-empty')) {
			Rc 'kill @e[type=item,x=88,y=199,z=-62,dx=24,dy=6,dz=24]' | Out-Null
			Rc ('clear ' + $nickA) | Out-Null
			$slots = if ($case -eq 'one-empty') { 35 } else { 36 }
			for ($s = 0; $s -lt $slots; $s++) {
				$slot = if ($s -lt 9) { 'hotbar.' + $s } else { 'inventory.' + ($s - 9) }
				Rc ('item replace entity ' + $nickA + ' ' + $slot + ' with minecraft:stone 64') | Out-Null
			}
			Start-Sleep -Milliseconds 150
			$null = Invoke-TestCmd $portA (New-ContainerOpenCmd ('s49w-open-' + $case))
			Start-Sleep -Milliseconds 500
			$null = Invoke-TestCmd $portA (New-ContainerClickCmd ('s49w-pick-' + $case) 36 0 'pick')
			Start-Sleep -Milliseconds 300
			if ($case -eq 'full-refill') {
				Rc ('item replace entity ' + $nickA + ' hotbar.0 with minecraft:stone 64') | Out-Null
				Start-Sleep -Milliseconds 200
			}
			$carriedPick = (Invoke-TestCmd $portA (New-InventoryCmd ('s49w-carried-' + $case))).result.carried
			$null = Invoke-TestCmd $portA (New-ContainerCloseCmd ('s49w-close-' + $case))
			Start-Sleep -Milliseconds 600
			$items = @(VolumeItems)
			$inv = Rc ('data get entity ' + $nickA + ' Inventory')
			$rows.Add([PSCustomObject]@{
					case = $case; slots = $slots
					carried = $carriedPick
					itemsAfter = @($items | ForEach-Object { [PSCustomObject]@{ x = $_.pos[0]; y = $_.pos[1]; z = $_.pos[2]; mx = $_.motion[0]; my = $_.motion[1]; mz = $_.motion[2]; age = $_.age; pickupDelay = $_.pickupDelay } })
					inventory = $inv
				}) | Out-Null
			Write-Host ("S49window {0}: items={1}" -f $case, $items.Count)
		}
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's49window'
			rows      = $rows
		}
		$null = Write-S40Artifact 's49window' $document
		Add-Info $Result 'S49window artifact' (Join-Path $traceDir 's49window-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's49window-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally {
		Close-StandRcon
	}
}

# S50vec (step 50a): independent LpVec3 samples. Known Motion, spectator,
# frozen; one item per sample. The artifact stores UUID, exact NBT Motion at
# tick 0 and after step 1; the trace keeps add_entity/set_entity_motion bytes.
function Invoke-S50vec {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S50vec: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ReadItems { return ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s') }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode spectator " + $nickA) | Out-Null
		Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 900
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc 'tick freeze' | Out-Null
		Start-Sleep -Milliseconds 300
		$motions = New-Object System.Collections.ArrayList
		foreach ($m in @(
				@(0.000032, 0.0, 0.0), @(0.00004, 0.0, 0.0), @(0.00005, 0.0, 0.0),
				@(20.0, 0.0, 0.0), @(-20.0, 0.0, 0.0), @(30.0, 0.0, 0.0),
				@(0.00001, 0.0, 0.0), @(0.00003, 0.0, 0.0), @(0.00006, 0.0, 0.0), @(0.0001, 0.0, 0.0),
				@(-0.00001, 0.0, 0.0), @(-0.00006, 0.0, 0.0),
				@(0.5, 0.0, 0.0), @(1.0, 0.0, 0.0), @(1.5, 0.0, 0.0), @(2.0, 0.0, 0.0), @(2.5, 0.0, 0.0), @(3.0, 0.0, 0.0),
				@(3.5, 0.0, 0.0), @(5.0, 0.0, 0.0), @(10.0, 0.0, 0.0), @(100.0, 0.0, 0.0),
				@(-5.0, 0.0, 0.0), @(-10.0, 0.0, 0.0), @(-100.0, 0.0, 0.0),
				@(2.0, -3.0, 0.5), @(-0.5, 0.25, -0.75), @(0.0, -10.0, 0.0), @(0.0, 0.0, 100.0),
				@(0.999, 0.0, 0.0), @(0.0000001, 0.0, 0.0)
			)) { $motions.Add($m) | Out-Null }
		$rows = New-Object System.Collections.ArrayList
		foreach ($m in $motions) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Start-Sleep -Milliseconds 70
			$null = Rc (New-S48ItemSummon 100.0 200.0 -50.0 $m[0] $m[1] $m[2] 'minecraft:stone' 32767 1)
			Start-Sleep -Milliseconds 130
			$t0 = @(ReadItems)
			Step-StandTick
			$t1 = @(ReadItems)
			$rows.Add([PSCustomObject]@{
					mx = $m[0]; my = $m[1]; mz = $m[2]
					uuid = if ($t0.Count) { $t0[0].uuid } else { '' }
					motion0 = if ($t0.Count) { $t0[0].motion } else { @() }
					motion1 = if ($t1.Count) { $t1[0].motion } else { @() }
				}) | Out-Null
		}
		Rc 'tick unfreeze' | Out-Null
		Rc 'kill @e[type=item,tag=s48]' | Out-Null
		$document = [PSCustomObject]@{ generated = (Get-Date).ToString('o'); scenario = 's50vec'; rows = $rows }
		$null = Write-S40Artifact 's50vec' $document
		Add-Info $Result 'S50vec artifact' (Join-Path $traceDir 's50vec-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's50vec-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally { Close-StandRcon }
}

# S51drop (step 51a2): exact Pos/UUID of the item spawned by breaking a block.
# Vanilla-only, survival, diamond pickaxe. Twenty reps of the same stone block
# at (100,200,-50); each rep records the item Pos, Motion, PickupDelay, Age and
# UUID from /data get. The UUID rule (random vs deterministic) is read from the
# row-to-row comparison.
function Invoke-S51drop {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S51drop: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	function ItemCount { if ((Rc 'execute if entity @e[type=item,tag=s51]') -match 'Count:\s*(\d+)') { [int]$Matches[1] } else { -1 } }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode survival " + $nickA) | Out-Null
		Rc 'forceload add 88 -62 112 -38' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=!player]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 202 -38 minecraft:air' | Out-Null
		Rc ("clear " + $nickA) | Out-Null
		Rc ("give " + $nickA + " minecraft:diamond_pickaxe 1") | Out-Null
		Start-Sleep -Milliseconds 700
		$rows = New-Object System.Collections.ArrayList
		for ($rep = 1; $rep -le 20; $rep++) {
			Rc 'kill @e[type=item,x=99,y=199,z=-51,dx=3,dy=5,dz=3]' | Out-Null
			Rc 'kill @e[type=item]' | Out-Null
			Rc 'setblock 100 200 -50 minecraft:stone' | Out-Null
			Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 201.0 -47.5 180 15", $nickA)) | Out-Null
			Start-Sleep -Milliseconds 300
			$null = Invoke-TestCmd $portA (New-KeyCmd ("s51-hb-{0}" -f $rep) 'hotbar1' 'tap')
			Start-Sleep -Milliseconds 120
			$null = Invoke-TestCmd $portA (New-KeyCmd ("s51-on-{0}" -f $rep) 'attack' 'down')
			$items = @()
			for ($t = 0; $t -lt 30; $t++) {
				Start-Sleep -Milliseconds 40
				$items = @(ConvertFrom-EntityDump (Rc 'execute as @e[type=item,x=99,y=199,z=-51,dx=3,dy=5,dz=3] run data get entity @s'))
				if ($items.Count -ge 1) { break }
			}
			$null = Invoke-TestCmd $portA (New-KeyCmd ("s51-off-{0}" -f $rep) 'attack' 'up')
			$broken = ((Rc 'execute if block 100 200 -50 minecraft:air') -match 'Test passed')
			$e = if ($items.Count) { $items[0] } else { $null }
			$rows.Add([PSCustomObject]@{
					rep = $rep; broken = $broken
					block = @(100, 200, -50)
					x = if ($e) { $e.pos[0] } else { 0 }; y = if ($e) { $e.pos[1] } else { 0 }; z = if ($e) { $e.pos[2] } else { 0 }
					mx = if ($e) { $e.motion[0] } else { 0 }; my = if ($e) { $e.motion[1] } else { 0 }; mz = if ($e) { $e.motion[2] } else { 0 }
					age = if ($e) { $e.age } else { -1 }; pickupDelay = if ($e) { $e.pickupDelay } else { -1 }
					uuid = if ($e) { $e.uuid } else { '' }
				}) | Out-Null
			Start-Sleep -Milliseconds 200
		}
		$document = [PSCustomObject]@{ generated = (Get-Date).ToString('o'); scenario = 's51drop'; rows = $rows }
		$null = Write-S40Artifact 's51drop' $document
		Add-Info $Result 'S51drop artifact' (Join-Path $traceDir 's51drop-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's51drop-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally { Close-StandRcon }
}

# S55 (step 58d): a diamond pickaxe wears by one damage per break and a wooden
# pickaxe at damage 58 breaks. Ours-only. A is op (/give).
# S56 (step 59e): a 31-block fall kills A, the death drops the stone, the
# respawn returns A alive and the stone is picked up again (debt 55d).
# S57 (step 60a/b/d/e): non-lethal fall (set_health only), death message,
# respawn without /tp and the re-sent chunk window.
# S67rt (step 67.0): the live random-tick oracle. A 16x16 field of cacti is
# placed next to the player; the client reads the age of 16 diagonal cells
# through its own `block` command, so vanilla and ours are observed the same
# way. Vanilla is the source of the rule: speed 0 + 400 steps must leave every
# age at 0, speed 3 + 400 steps must age at least one cell (expected ~4 of 16:
# 400 ticks x 3 attempts / 4096 cells of the section). Ours must age at least
# one cell under the same 400 steps; the exact +1/growth semantics is covered
# by the unit tests of `random_tick.rs`.
function Invoke-S67rt {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$ticks = [int]$Cfg.ticks
	$x = [int]$Cfg.standX
	$z = [int]$Cfg.standZ
	$y = [double]$Cfg.standY
	$inv = [Globalization.CultureInfo]::InvariantCulture

	# The 16 sampled cells: the row z = -49 of the field at y=201, so every
	# cell sits within 3..18 blocks of the player and in the two chunks the
	# teleport itself loads (a diagonal reached 18 blocks out, where the
	# client's own chunk window can end).
	$samples = @()
	for ($i = 0; $i -lt 16; $i++) {
		$samples += , @((100 + $i), 201, -49)
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$playable = Wait-ClientPlayable $portA
	Add-Check $Result 'S67rt: the client reached the playable state' ([bool]$playable.playable) `
		("playable={0} reads={1}" -f $playable.playable, $playable.reads)
	if (-not $playable.playable) { return }
	Start-Sleep -Milliseconds $settle

	function Get-Ages {
		$ages = @()
		foreach ($cell in $samples) {
			$block = $null
			try {
				$block = (Invoke-TestCmd $portA (New-BlockCmd ("s67rt-{0}-{1}" -f $cell[0], $cell[2]) $cell[0] $cell[1] $cell[2])).result.block
			} catch {
				$block = $null
			}
			if ($null -eq $block -or [string]$block.id -ne 'minecraft:cactus') {
				$ages += -1
				continue
			}
			$age = $block.properties.age
			$ages += $(if ($null -ne $age) { [int]$age } else { -1 })
		}
		return $ages
	}

	# Waits until the client's own pose reports the field's neighbourhood: the
	# server teleport is applied by the client's tick, and until then the camera
	# (and its loaded chunks) may still be at the old place.
	function Wait-Arrival {
		param([int]$TimeoutSec = 40)
		$deadline = (Get-Date).AddSeconds($TimeoutSec)
		while ((Get-Date) -lt $deadline) {
			try {
				$obs = (Invoke-TestCmd $portA (New-VitalsCmd 's67rt-arrive') 3000).result
				if ($obs -and
					[math]::Abs([double]$obs.pos.x - $x) -lt 2.0 -and
					[math]::Abs([double]$obs.pos.z - $z) -lt 2.0) {
					return $true
				}
			} catch { }
			Start-Sleep -Milliseconds 500
		}
		return $false
	}

	# Waits until the client has the whole field in its own loaded world: a
	# chunk the client has not received yet reads as air, so the first reads
	# after a teleport are -1/0 for a moment.
	function Wait-Field {
		param([int]$TimeoutSec = 120)
		$deadline = (Get-Date).AddSeconds($TimeoutSec)
		$ages = Get-Ages
		while ((Get-Date) -lt $deadline) {
			if (@($ages | Where-Object { $_ -ge 0 }).Count -eq 16) { return $ages }
			Start-Sleep -Seconds 1
			$ages = Get-Ages
		}
		return $ages
	}

	$teleport = [string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), $y, ($z + 0.5))
	# Vanilla `/tp` needs the target; ours accepts the three-number self form
	# (the shape S57 uses).
	$teleportVanilla = [string]::Format($inv, 'tp {0} {1} {2} {3}', $nickA, ($x + 0.5), $y, ($z + 0.5))

	if ($isVanilla) {
		Connect-StandRcon
		try {
			# Forceload first: chunks that no player stands in are unloaded, and
			# `/fill` refuses them ("That position is not loaded"). The template
			# world has no terrain at the field, so the floor is built while the
			# chunks are pinned, then the player is teleported onto it.
			Send-StandRcon 'forceload add 94 -60 126 -40' | Out-Null
			Start-Sleep -Seconds 3
			$replies = @()
			foreach ($cmd in @($Cfg.geometry)) { $replies += (Send-StandRcon $cmd) }
			$tpReply = Send-StandRcon $teleportVanilla
			Start-Sleep -Seconds 1
			$arrived = Wait-Arrival
			Add-Check $Result 'S67rt vanilla: the client applied the teleport' $arrived 'the client pose is near the field'
			$visible = Wait-Field
			$posReply = Send-StandRcon ("data get entity {0} Pos" -f $nickA)
			$dimReply = Send-StandRcon ("data get entity {0} Dimension" -f $nickA)
			$feet = $null
			try { $feet = (Invoke-TestCmd $portA (New-BlockCmd 's67rt-feet' 118 200 -50)).result.block } catch { $feet = $null }
			Add-Info $Result 'S67rt vanilla: teleport and client position' `
				("tp reply='{0}' pos={1} dim={2} feet={3}" -f $tpReply, (($posReply -split '\r?\n' | Where-Object { $_ }) -join ' '), (($dimReply -split '\r?\n' | Where-Object { $_ }) -join ' '), $(if ($feet) { $feet.id } else { 'none' }))
			$visibleCount = @($visible | Where-Object { $_ -ge 0 }).Count
			Add-Check $Result 'S67rt vanilla: the client sees the 16 cactus cells' ($visibleCount -eq 16) `
				("cacti={0}/16 ages={1}" -f $visibleCount, ($visible -join ','))
			if ($visibleCount -ne 16) {
				Add-Info $Result 'S67rt vanilla: the geometry replies' (($replies | Where-Object { $_ }) -join ' | ')
				$raw = ''
				try { $raw = (Invoke-TestCmd $portA (New-BlockCmd 's67rt-raw' 100 201 -49)) | ConvertTo-Json -Compress -Depth 6 } catch { $raw = "error: $($_.Exception.Message)" }
				Add-Info $Result 'S67rt vanilla: the first cell as the client sees it' $raw
				$near = ''
				try { $near = (Invoke-TestCmd $portA (New-BlockCmd 's67rt-near' 115 201 -49)) | ConvertTo-Json -Compress -Depth 6 } catch { $near = "error: $($_.Exception.Message)" }
				Add-Info $Result 'S67rt vanilla: the nearest cell as the client sees it' $near
				$obs = ''
				try { $obs = (Invoke-TestCmd $portA (New-ObserveCmd 's67rt-chunks')) | ConvertTo-Json -Compress -Depth 6 } catch { $obs = "error: $($_.Exception.Message)" }
				Add-Info $Result 'S67rt vanilla: the client chunk count' $obs
				return
			}

			$null = Set-VanillaGamerule 'random_tick_speed' '0'
			Send-StandRcon 'tick freeze' | Out-Null
			Start-Sleep -Milliseconds 300
			Send-StandRcon ("tick step {0}" -f $ticks) | Out-Null
			Start-Sleep -Seconds 3
			$control = Get-Ages
			$controlAged = @($control | Where-Object { $_ -gt 0 }).Count
			Add-Check $Result 'S67rt vanilla: speed 0 leaves every cactus at age 0' ($controlAged -eq 0) `
				("aged={0}/16 ages={1}" -f $controlAged, ($control -join ','))

			$null = Set-VanillaGamerule 'random_tick_speed' '3'
			Send-StandRcon ("tick step {0}" -f $ticks) | Out-Null
			Start-Sleep -Seconds 3
			$aged = Get-Ages
			$agedCount = @($aged | Where-Object { $_ -gt 0 }).Count
			$lost = @($aged | Where-Object { $_ -lt 0 }).Count
			Add-Check $Result 'S67rt vanilla: speed 3 gives random ticks (age > 0 somewhere)' `
				($agedCount -ge 1 -and $lost -eq 0) ("aged={0}/16 ages={1}" -f $agedCount, ($aged -join ','))
			Add-Info $Result 'S67rt vanilla: sampled aged cacti after one step run' `
				("{0}/16 after {1} ticks at speed 3; expected ~4 (3 attempts / 4096 cells per tick)" -f $agedCount, $ticks)
			Send-StandRcon 'tick unfreeze' | Out-Null
		} finally {
			Close-StandRcon
		}
		return
	}

	if (-not $OursDevGeometry) {
		Add-Check $Result 'S67rt needs the geometry file' $false 'pass -OursDevGeometry'
		return
	}
	$null = Invoke-TestCmd $portA (New-CommandCmd 's67rt-tp' $teleport)
	$arrived = Wait-Arrival
	Add-Check $Result 'S67rt ours: the client applied the teleport' $arrived 'the client pose is near the field'
	$visible = Wait-Field
	$visibleCount = @($visible | Where-Object { $_ -ge 0 }).Count
	Add-Check $Result 'S67rt ours: the client sees the 16 cactus cells' ($visibleCount -eq 16) `
		("cacti={0}/16 ages={1}" -f $visibleCount, ($visible -join ','))
	if ($visibleCount -ne 16) { return }

	$null = Invoke-TestCmd $portA (New-CommandCmd 's67rt-freeze' 'tick freeze')
	Start-Sleep -Milliseconds 300
	$null = Invoke-TestCmd $portA (New-CommandCmd 's67rt-step' ("tick step {0}" -f $ticks))
	# 400 ticks at 20 TPS = 20 s; the client applies the block updates as the
	# server sends them, so poll the field until an age moves (90 s cap).
	$aged = $visible
	$deadline = (Get-Date).AddSeconds(90)
	while ((Get-Date) -lt $deadline) {
		Start-Sleep -Seconds 2
		$aged = Get-Ages
		if (@($aged | Where-Object { $_ -gt 0 }).Count -ge 1) { break }
	}
	$agedCount = @($aged | Where-Object { $_ -gt 0 }).Count
	$lost = @($aged | Where-Object { $_ -lt 0 }).Count
	Add-Check $Result 'S67rt ours: speed 3 gives random ticks (age > 0 somewhere)' `
		($agedCount -ge 1 -and $lost -eq 0) ("aged={0}/16 ages={1}" -f $agedCount, ($aged -join ','))
	Add-Info $Result 'S67rt ours: sampled aged cacti after one step run' `
		("{0}/16 after {1} ticks at speed 3" -f $agedCount, $ticks)
	$null = Invoke-TestCmd $portA (New-CommandCmd 's67rt-unfreeze' 'tick unfreeze')
}

# S76 (step 76c): the world-state oracle on our own server. The client runs an
# idempotent series (setblock + fill + /tick), the server writes three canonical
# snapshots (before, after, after a repeat), and the release `world-snapshot`
# binary diffs them: the series must change exactly the touched cells, and a
# repeat must change nothing.
function Invoke-S76 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs

	if ($isVanilla) {
		Add-Info $Result 'S76: ours-only' 'run with -Target ours'
		return
	}
	$diffBinary = Join-Path (Join-Path $script:repoRoot 'target\release') 'world-snapshot.exe'
	if (-not (Test-Path -LiteralPath $diffBinary)) {
		Add-Check $Result 'S76 needs the release world-snapshot binary' $false 'run with -Build/-Release'
		return
	}
	$null = Start-Client $nickA $portA
	$playable = Wait-ClientPlayable $portA
	Add-Check $Result 'S76: the client reached the playable state' ([bool]$playable.playable) `
		("playable={0} reads={1}" -f $playable.playable, $playable.reads)
	if (-not $playable.playable) { return }
	Start-Sleep -Milliseconds $settle

	$box = '96 200 -60 112 220 -40'
	$snapC = Join-Path $RunDir 's76-snap-c.bin'
	$snapA = Join-Path $RunDir 's76-snap-a.bin'
	$snapB = Join-Path $RunDir 's76-snap-b.bin'

	function Invoke-S76Series {
		$commands = @(
			'setblock 100 210 -50 minecraft:stone',
			'fill 102 210 -50 105 210 -50 minecraft:oak_planks',
			# Шаг 77c: shapes driven by the neighbour cascade. The fences were
			# placed as a straight run; vanilla's own update turns the
			# connections on, and ours must do the same.
			'setblock 106 210 -50 minecraft:oak_fence',
			'setblock 107 210 -50 minecraft:oak_fence',
			'setblock 108 210 -50 minecraft:oak_fence_gate[facing=north]',
			'setblock 109 210 -50 minecraft:oak_stairs[facing=east,half=bottom]',
			'setblock 110 210 -50 minecraft:oak_stairs[facing=west,half=bottom]',
			'tick freeze',
			'tick step 2'
		)
		foreach ($command in $commands) {
			$null = Invoke-TestCmd $portA (New-CommandCmd ("s76-" + ($command -replace '[^a-z0-9]', '-')) $command)
			Start-Sleep -Milliseconds 250
		}
	}

	function New-S76Snapshot([string]$Path) {
		$null = Invoke-TestCmd $portA (New-CommandCmd ("s76-snap-" + [IO.Path]::GetFileNameWithoutExtension($Path)) ("snapshot " + $box + ' ' + $Path))
		Start-Sleep -Milliseconds 300
		return (Test-Path -LiteralPath $Path)
	}

	function Get-S76Diff([string]$A, [string]$B) {
		$output = & $diffBinary diff $A $B 2>&1
		return [PSCustomObject]@{ exit = $LASTEXITCODE; text = ($output -join "`n") }
	}

	Add-Check $Result 'S76: the before snapshot is written' (New-S76Snapshot $snapC) $snapC
	Invoke-S76Series
	Add-Check $Result 'S76: the after snapshot is written' (New-S76Snapshot $snapA) $snapA
	Invoke-S76Series
	Add-Check $Result 'S76: the repeat snapshot is written' (New-S76Snapshot $snapB) $snapB
	if (-not (Test-Path $snapC) -or -not (Test-Path $snapA) -or -not (Test-Path $snapB)) { return }

	$change = Get-S76Diff $snapC $snapA
	$namedCells = @('(100, 210, -50)', '(102, 210, -50)', '(103, 210, -50)', '(104, 210, -50)', '(105, 210, -50)',
		'(106, 210, -50)', '(107, 210, -50)', '(108, 210, -50)', '(109, 210, -50)', '(110, 210, -50)')
	$named = @($namedCells | Where-Object { $change.text.Contains($_) }).Count
	Add-Check $Result 'S76: the series changes the ten touched cells' `
		($change.exit -eq 0 -and $change.text.Contains('block (100, 210, -50)') -and $named -eq 10) `
		("diff exit={0}; cells={1}/10; {2}" -f $change.exit, $named, ($change.text -split "`n" | Select-Object -First 1))
	$repeat = Get-S76Diff $snapA $snapB
	Add-Check $Result 'S76: repeating the series changes nothing (deterministic)' `
		($repeat.exit -eq 0 -and $repeat.text.Contains('worlds match')) `
		(($repeat.text -split "`n" | Select-Object -First 1))
	Add-Info $Result 'S76: diff of the series' (($change.text -split "`n" | Select-Object -First 8) -join ' | ')
	$null = Invoke-TestCmd $portA (New-CommandCmd 's76-unfreeze' 'tick unfreeze')
}

# S58 (step 64b/64d): lava and void damage, death keys. Ours-only.
function Invoke-S58 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$x = [int]$Cfg.standX
	$z = [int]$Cfg.standZ
	$inv = [Globalization.CultureInfo]::InvariantCulture

	if ($isVanilla) {
		Add-Info $Result 'S58: ours-only' 'run with -Target ours (player damage is our mechanic)'
		return
	}
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S58 needs the geometry file' $false 'pass -OursDevGeometry'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle

	function Wait-Dead([string]$Tag) {
		$v = $null
		for ($i = 0; $i -lt 32; $i++) {
			Start-Sleep -Milliseconds 250
			$v = (Invoke-TestCmd $portA (New-VitalsCmd ("{0}-{1}" -f $Tag, $i))).result
			if ([bool]$v.dead) { break }
		}
		return $v
	}

	# 1. Cactus: A stands against the cactus at (x+2). 1 damage per 10 ticks.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's58-cactus-tp' `
			([string]::Format($inv, 'tp {0} {1} {2}', ($x + 1.9), 201.0, ($z + 0.5))))
	Start-Sleep -Milliseconds 500
	$cactusBefore = (Invoke-TestCmd $portA (New-VitalsCmd 's58-cactus-before')).result
	Start-Sleep -Seconds 2
	$cactusAfter = (Invoke-TestCmd $portA (New-VitalsCmd 's58-cactus-after')).result
	Add-Check $Result 'S58: the cactus damages the player' `
		([double]$cactusAfter.health -le ([double]$cactusBefore.health - 2.0)) `
		("health {0} -> {1}" -f $cactusBefore.health, $cactusAfter.health)

	# 2. Lava: feet in the lava column.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's58-lava-tp' `
			([string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), 201.25, ($z + 0.5))))
	$lavaDead = Wait-Dead 's58-lava'
	Add-Check $Result 'S58: lava kills the player' `
		([bool]$lavaDead.dead -and [double]$lavaDead.health -le 0) `
		("health={0} dead={1}" -f $lavaDead.health, $lavaDead.dead)

	$null = Invoke-TestCmd $portA (New-RespawnCmd 's58-respawn')
	Start-Sleep -Seconds 2
	$alive = (Invoke-TestCmd $portA (New-VitalsCmd 's58-alive')).result
	Add-Check $Result 'S58: respawn returns a living player at full health' `
		(-not [bool]$alive.dead -and [double]$alive.health -eq 20.0) `
		("dead={0} health={1}" -f $alive.dead, $alive.health)

	# 2. Void: below the world.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's58-void-tp' `
			([string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), -80.0, ($z + 0.5))))
	$voidDead = Wait-Dead 's58-void'
	Add-Check $Result 'S58: the void kills the player' `
		([bool]$voidDead.dead -and [double]$voidDead.health -le 0) `
		("health={0} dead={1}" -f $voidDead.health, $voidDead.dead)

	Start-Sleep -Seconds 2
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:set_health'
	$lavaKey = $false
	$voidKey = $false
	$deathEvents = 0
	$healthZero = 0
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName `
				-Pattern 'minecraft:set_health|minecraft:entity_event|minecraft:system_chat' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			if ($row.name -eq 'minecraft:entity_event' -and $p.Length -ge 5 -and $p[4] -eq 3) { $deathEvents++; continue }
			if ($row.name -eq 'minecraft:set_health' -and $p.Length -ge 4) {
				$bytes = [byte[]]@($p[3], $p[2], $p[1], $p[0])
				if ([BitConverter]::ToSingle($bytes, 0) -le 0.0) { $healthZero++ }
				continue
			}
			if ($row.name -eq 'minecraft:system_chat') {
				$text = -join ($p | ForEach-Object { if ($_ -ge 32 -and $_ -lt 127) { [char]$_ } else { '.' } })
				if ($text -match 'death\.attack\.lava') { $lavaKey = $true }
				if ($text -match 'death\.attack\.outOfWorld') { $voidKey = $true }
			}
		}
	}
	Add-Check $Result 'S58: the lava death message key is on the wire' $lavaKey 'death.attack.lava'
	Add-Check $Result 'S58: the void death message key is on the wire' $voidKey 'death.attack.outOfWorld'
	Add-Check $Result 'S58: both deaths send health 0 and entity_event 3' ($healthZero -ge 2 -and $deathEvents -ge 2) `
		("health0={0} deathEvents={1}" -f $healthZero, $deathEvents)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's58-off' 'disconnect')
	Start-Sleep -Seconds 2
}
function Invoke-S57 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$x = [int]$Cfg.standX
	$z = [int]$Cfg.standZ
	$y = [double]$Cfg.standY
	$hurtH = [int]$Cfg.nonLethalHeight
	$deadH = [int]$Cfg.lethalHeight
	$inv = [Globalization.CultureInfo]::InvariantCulture

	if ($isVanilla) {
		Add-Info $Result 'S57: ours-only' 'run with -Target ours'
		return
	}
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S57 needs the geometry file' $false 'pass -OursDevGeometry'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle

	function Drop([int]$Height) {
		$null = Invoke-TestCmd $portA (New-CommandCmd ("s57-up-{0}" -f $Height) `
				([string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), ($y + 1.0 + $Height), ($z + 0.5))))
	}

	# Non-lethal fall (6 blocks -> 3 damage). 60d: the record shows only
	# set_health for the hurt player, no entity_event.
	Drop $hurtH
	$hurt = $null
	for ($i = 0; $i -lt 30; $i++) {
		Start-Sleep -Milliseconds 200
		$hurt = (Invoke-TestCmd $portA (New-VitalsCmd ("s57-hurt-{0}" -f $i))).result
		if ([double]$hurt.health -lt 20.0) { break }
	}
	Add-Check $Result 'S57: the fall hurts but does not kill (set_health only)' `
		([double]$hurt.health -eq 17.0 -and -not [bool]$hurt.dead) `
		("health={0} dead={1}" -f $hurt.health, $hurt.dead)

	# Lethal fall (31 blocks -> 28 damage).
	Drop $deadH
	$dead = $null
	for ($i = 0; $i -lt 40; $i++) {
		Start-Sleep -Milliseconds 200
		$dead = (Invoke-TestCmd $portA (New-VitalsCmd ("s57-dead-{0}" -f $i))).result
		if ([bool]$dead.dead) { break }
	}
	Add-Check $Result 'S57: the fall kills the player' `
		([bool]$dead.dead -and [double]$dead.health -le 0) `
		("health={0} dead={1}" -f $dead.health, $dead.dead)

	# Respawn; from here on there is no /tp.
	$resp = (Invoke-TestCmd $portA (New-RespawnCmd 's57-respawn')).result
	Start-Sleep -Seconds 2
	$alive = (Invoke-TestCmd $portA (New-VitalsCmd 's57-alive')).result
	Add-Check $Result 'S57: respawn returns a living player at full health' `
		([bool]$resp.wasDead -and -not [bool]$alive.dead -and [double]$alive.health -eq 20.0) `
		("wasDead={0} health={1} pos={2},{3},{4}" -f $resp.wasDead, $alive.health, $alive.pos.x, $alive.pos.y, $alive.pos.z)

	# The client must see the spawn chunk again: read the block under the
	# player. No /tp is used after the respawn.
	$bx = [int][Math]::Floor([double]$alive.pos.x)
	$by = [int][Math]::Floor([double]$alive.pos.y) - 1
	$bz = [int][Math]::Floor([double]$alive.pos.z)
	$block = $null
	try {
		$under = Invoke-TestCmd $portA (New-BlockCmd 's57-under' $bx $by $bz)
		if ($null -ne $under -and $null -ne $under.result -and [bool]$under.result.inGame) {
			$block = $under.result.block
		}
	} catch { $block = $null }
	$loaded = $null -ne $block -and -not [bool]$block.air
	Add-Check $Result 'S57: the client sees the spawn chunk after respawn (no /tp)' $loaded `
		("block=({0},{1},{2}) id={3} air={4}" -f $bx, $by, $bz, $(if ($block) { $block.id } else { '?' }), $(if ($block) { $block.air } else { '?' }))

	# Wire: the death message and a full chunk window after respawn.
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:respawn'
	$deathMessage = $false
	$respawnSeq = -1
	$chunksAfter = 0
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:respawn|minecraft:level_chunk_with_light|minecraft:system_chat' |
			ForEach-Object { $_.Line | ConvertFrom-Json } |
			Where-Object { $_.dir -eq 'clientbound' })
		foreach ($row in $rows) {
			if ($row.name -eq 'minecraft:respawn') { $respawnSeq = [int]$row.seq; continue }
			if ($row.name -eq 'minecraft:system_chat') {
				$p = ConvertFrom-TraceB64 $row.b64
				$text = -join ($p | ForEach-Object { if ($_ -ge 32 -and $_ -lt 127) { [char]$_ } else { '.' } })
				if ($text -match 'death\.attack\.generic') { $deathMessage = $true }
			}
		}
		foreach ($row in $rows) {
			if ($row.name -eq 'minecraft:level_chunk_with_light' -and [int]$row.seq -gt $respawnSeq) { $chunksAfter++ }
		}
	}
	Add-Check $Result 'S57: the death message is on the wire (death.attack.generic)' $deathMessage 'system_chat after death'
	Add-Check $Result 'S57: the respawn re-sends the chunk window' ($chunksAfter -ge 1) `
		("respawnSeq={0} chunksAfter={1}" -f $respawnSeq, $chunksAfter)

	# /tick freeze|query|step|unfreeze (Шаг 61d): every subcommand answers.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's57-tick-freeze' 'tick freeze')
	Start-Sleep -Milliseconds 300
	$null = Invoke-TestCmd $portA (New-CommandCmd 's57-tick-query' 'tick query')
	$null = Invoke-TestCmd $portA (New-CommandCmd 's57-tick-step' 'tick step 5')
	$null = Invoke-TestCmd $portA (New-CommandCmd 's57-tick-unfreeze' 'tick unfreeze')
	Start-Sleep -Milliseconds 600
	$tickReplies = 0
	if ($null -ne $aTrace) {
		$tickRows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:system_chat' |
			ForEach-Object { $_.Line | ConvertFrom-Json } |
			Where-Object { $_.dir -eq 'clientbound' })
		foreach ($row in $tickRows) {
			$p = ConvertFrom-TraceB64 $row.b64
			$text = -join ($p | ForEach-Object { if ($_ -ge 32 -and $_ -lt 127) { [char]$_ } else { '.' } })
			if ($text -match 'Froze the game|The game is frozen|Stepped the game|Unfroze the game') { $tickReplies++ }
		}
	}
	Add-Check $Result 'S57: /tick freeze/query/step/unfreeze answer' ($tickReplies -ge 4) `
		("replies={0}" -f $tickReplies)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's57-off' 'disconnect')
	Start-Sleep -Seconds 2
}
function Invoke-S56 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$x = [int]$Cfg.standX
	$z = [int]$Cfg.standZ
	$y = [double]$Cfg.standY
	$h = [int]$Cfg.fallHeight
	$inv = [Globalization.CultureInfo]::InvariantCulture

	if ($isVanilla) {
		Add-Info $Result 'S56: ours-only' 'run with -Target ours (fall damage/death are our mechanics)'
		return
	}
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S56 needs the geometry file' $false 'pass -OursDevGeometry'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle

	function StoneCount([string]$Tag) {
		$inv = (Invoke-TestCmd $portA (New-InventoryCmd $Tag)).result
		$stone = @(Get-S40StackFacts $inv 'minecraft:stone')
		if ($stone.Count -gt 0) { return [int]$stone[0].count }
		return 0
	}

	# One stone in the selected slot.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's56-give' 'give @s minecraft:stone')
	Start-Sleep -Milliseconds 500
	$stoneBefore = StoneCount 's56-inv-before'
	Add-Info $Result 'S56 the stone is in the inventory before the fall' ("count={0}" -f $stoneBefore)

	# Fall from 31 blocks; `h - 3 = 28` damage kills a full-health player.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's56-up' ([string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), ($y + 1.0 + $h), ($z + 0.5))))
	$dead = $null
	for ($i = 0; $i -lt 40; $i++) {
		Start-Sleep -Milliseconds 250
		$dead = (Invoke-TestCmd $portA (New-VitalsCmd ("s56-vitals-{0}" -f $i))).result
		if ([bool]$dead.dead) { break }
	}
	Add-Check $Result 'S56: the fall kills the player' `
		([bool]$dead.dead -and [double]$dead.health -le 0) `
		("health={0} dead={1}" -f $dead.health, $dead.dead)

	# Respawn through the death screen; its `container_set_content` carries the
	# cleared inventory (the server dropped the stone at death).
	$resp = (Invoke-TestCmd $portA (New-RespawnCmd 's56-respawn')).result
	Start-Sleep -Seconds 2
	$alive = (Invoke-TestCmd $portA (New-VitalsCmd 's56-alive')).result
	Add-Check $Result 'S56: respawn returns a living player at full health' `
		([bool]$resp.wasDead -and -not [bool]$alive.dead -and [double]$alive.health -eq 20.0) `
		("wasDead={0} health={1}" -f $resp.wasDead, $alive.health)
	$stoneRespawn = StoneCount 's56-inv-respawn'
	Add-Check $Result 'S56: the death dropped the stone (respawn inventory empty)' ($stoneRespawn -eq 0) `
		("count={0}" -f $stoneRespawn)

	$null = Invoke-TestCmd $portA (New-CommandCmd 's56-back' ([string]::Format($inv, 'tp {0} {1} {2}', ($x + 0.5), ($y + 1.0), ($z + 0.5))))
	$picked = 0
	for ($i = 0; $i -lt 40; $i++) {
		Start-Sleep -Milliseconds 250
		$picked = StoneCount ("s56-inv-pick-{0}" -f $i)
		if ($picked -gt 0) { break }
	}
	Add-Check $Result 'S56: the stone is picked up after the death' ($picked -eq $stoneBefore) `
		("count={0} (before {1})" -f $picked, $stoneBefore)

	# Wire: a health-0 set_health, a death entity_event and a respawn.
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:respawn'
	$deathHealth = 0
	$deathEvents = 0
	$respawns = 0
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName `
				-Pattern 'minecraft:set_health|minecraft:entity_event|minecraft:respawn' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			if ($row.name -eq 'minecraft:respawn') { $respawns++; continue }
			if ($row.name -eq 'minecraft:entity_event' -and $p.Length -ge 5 -and $p[4] -eq 3) { $deathEvents++; continue }
			if ($row.name -eq 'minecraft:set_health' -and $p.Length -ge 4) {
				$bytes = [byte[]]@($p[3], $p[2], $p[1], $p[0])
				if ([BitConverter]::ToSingle($bytes, 0) -le 0.0) { $deathHealth++ }
			}
		}
	}
	Add-Check $Result 'S56: the death sends set_health 0 and entity_event 3' ($deathHealth -ge 1 -and $deathEvents -ge 1) `
		("health0={0} deathEvents={1}" -f $deathHealth, $deathEvents)
	Add-Check $Result 'S56: the respawn packet is on the wire' ($respawns -ge 1) ("rows={0}" -f $respawns)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's56-off' 'disconnect')
	Start-Sleep -Seconds 2
}
function Invoke-S55 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$targets = @($Cfg.targets)
	$standZ = [double]$Cfg.standZ
	$standY = [double]$Cfg.standY
	$yaw = if ($null -ne $Cfg.yaw) { [int]$Cfg.yaw } else { 180 }
	$pitch = if ($null -ne $Cfg.pitch) { [int]$Cfg.pitch } else { 0 }

	if ($isVanilla) {
		Add-Info $Result 'S55: ours-only' 'run with -Target ours (tools are our mechanic)'
		return
	}
	if (-not $OursDevGeometry -or -not $HardnessReport -or -not $LootReport) {
		Add-Check $Result 'S55 needs the geometry, hardness and loot reports' $false `
			'pass -OursDevGeometry, -HardnessReport and -LootReport'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark

	# Шаг 63b diagnosis moved to the end of the scenario (after the wear checks),
	# so the probe's extra items do not disturb slot 36.

	function Aim-And-Break {
		param([int]$Tx, [int]$Ty, [int]$Tz)
		$null = Invoke-TestCmd $portA (New-TpCmd ("s55-tp-{0}-{1}" -f $Tx, $Tz) ($Tx + 0.5) $standY $standZ $yaw $pitch)
		Start-Sleep -Milliseconds $settle
		$aimed = $false
		$deadline = (Get-Date).AddSeconds(8)
		while ((Get-Date) -lt $deadline) {
			Start-Sleep -Milliseconds 250
			$aim = (Invoke-TestCmd $portA (New-ObserveCmd ("s55-aim-{0}-{1}" -f $Tx, $Tz))).result
			if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
			if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq $Tx -and `
					[int]$aim.hitBlock.y -eq $Ty -and [int]$aim.hitBlock.z -eq $Tz) {
				$aimed = $true
				break
			}
		}
		Add-Check $Result ("A aims at ({0},{1},{2})" -f $Tx, $Ty, $Tz) $aimed 'see s50 for the fixture'
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s55-atk-on-{0}-{1}" -f $Tx, $Tz) 'attack' 'down')
		Start-Sleep -Milliseconds $holdMs
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s55-atk-up-{0}-{1}" -f $Tx, $Tz) 'attack' 'up')
		Start-Sleep -Milliseconds 500
	}

	# Target 1 is glass: hardness 0.3, no tool required and no drop without silk
	# touch, so a break there leaves slot 36 empty and nothing to pick up. The
	# wooden pickaxe one short of its max (58 + 1 = 59) breaks on that break.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's55-give-wood' 'give @s minecraft:wooden_pickaxe[minecraft:damage=58]')
	Start-Sleep -Milliseconds 500
	$held = (Invoke-TestCmd $portA (New-ObserveCmd 's55-held-wood')).result
	Add-Info $Result 'S55 the wooden pickaxe is in the selected slot before the break' `
		("slot={0} held={1}" -f $held.selectedSlot, $held.heldItem)
	Aim-And-Break $targets[0][0] $targets[0][1] $targets[0][2]

	# The empty slot 36 is still selected, so the diamond pickaxe given next
	# lands there with no hotbar switch; it wears by one on the stone break.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's55-give-diamond' 'give @s minecraft:diamond_pickaxe')
	Start-Sleep -Milliseconds 500
	$held = (Invoke-TestCmd $portA (New-ObserveCmd 's55-held-diamond')).result
	Add-Info $Result 'S55 the diamond pickaxe is in the selected slot before the break' `
		("slot={0} held={1}" -f $held.selectedSlot, $held.heldItem)
	Aim-And-Break $targets[1][0] $targets[1][1] $targets[1][2]

	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:container_set_slot'
	$worn = $false
	$broke = $false
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:container_set_slot' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			$state = ConvertFrom-TraceVarInt $p 1
			$slotOff = $state.next
			$slot = [int][int16](($p[$slotOff] -shl 8) -bor $p[$slotOff + 1])
			$countv = ConvertFrom-TraceVarInt $p ($slotOff + 2)
			if ($slot -ne 36) { continue }
			if ($countv.value -eq 0) {
				# A break empties the selected slot.
				$broke = $true
				continue
			}
			# A damage component (`01 00 03 <varint>` after the item varint)
			# whose value is 1 is the diamond pickaxe's first wear.
			$itemv = ConvertFrom-TraceVarInt $p $countv.next
			if ($itemv.next + 3 -lt $p.Length -and $p[$itemv.next] -eq 0x01 -and `
					$p[$itemv.next + 1] -eq 0x00 -and $p[$itemv.next + 2] -eq 0x03) {
				$dmgv = ConvertFrom-TraceVarInt $p ($itemv.next + 3)
				if ($dmgv.value -eq 1) { $worn = $true }
			}
		}
	}
	Add-Check $Result 'the wooden pickaxe broke (slot 36 is empty)' $broke '58 + 1 = 59 = max'
	Add-Check $Result 'the diamond pickaxe wore by one (slot 36 carries damage 1)' $worn 'the break sends the damaged tool'

	# Шаг 63b: the hotbar number key is 1-based (`hotbar2` = the second slot).
	# The old scenario used `hotbar1` for slot 1 (off by one): the client stayed
	# on slot 0 and sent no `set_carried_item`. Give a second tool into slot 37,
	# tap `hotbar2`, and check the client switched and the packet went out.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's63b-give' 'give @s minecraft:wooden_pickaxe')
	Start-Sleep -Milliseconds 400
	$hbBefore = (Invoke-TestCmd $portA (New-ObserveCmd 's63b-before')).result
	$null = Invoke-TestCmd $portA (New-KeyCmd 's63b-hotbar2' 'hotbar2' 'tap')
	Start-Sleep -Milliseconds 700
	$hbAfter = (Invoke-TestCmd $portA (New-ObserveCmd 's63b-after')).result
	Add-Check $Result 'S63b: hotbar2 selects the second slot in survival' `
		([int]$hbAfter.selectedSlot -eq 1) `
		("before={0} after={1} held={2}" -f $hbBefore.selectedSlot, $hbAfter.selectedSlot, $hbAfter.heldItem)
	# The proxy writes its trace asynchronously; give it a moment before the
	# scan, or the just-sent packet is still in the buffer.
	Start-Sleep -Seconds 2
	$carriedRows = 0
	if ($null -ne $aTrace) {
		$carriedRows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:set_carried_item' |
			ForEach-Object { $_.Line | ConvertFrom-Json } |
			Where-Object { $_.dir -eq 'serverbound' }).Count
	}
	Add-Check $Result 'S63b: the client sends set_carried_item' ($carriedRows -ge 1) ("count={0}" -f $carriedRows)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's55-off' 'disconnect')
	Start-Sleep -Seconds 2
}
# S54 (step 57c): an item dropped into lava dies on the second tick with the
# death sound. Ours-only.
function Invoke-S54 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$afterMs = [int]$Cfg.afterMs
	$target = @($Cfg.target)
	$standA = @($Cfg.standA)
	$yaw = if ($null -ne $Cfg.yaw) { [int]$Cfg.yaw } else { 180 }
	$pitch = if ($null -ne $Cfg.pitch) { [int]$Cfg.pitch } else { 0 }

	if ($isVanilla) {
		Add-Info $Result 'S54: ours-only' 'run with -Target ours (the lava death is our mechanic)'
		return
	}
	if (-not $OursDevGeometry -or -not $HardnessReport -or -not $LootReport) {
		Add-Check $Result 'S54 needs the geometry, hardness and loot reports' $false `
			'pass -OursDevGeometry, -HardnessReport and -LootReport'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Invoke-TestCmd $portA (New-TpCmd 's54-tp' $standA[0] $standA[1] $standA[2] $yaw $pitch)
	Start-Sleep -Milliseconds $settle
	$aimed = $false
	$deadline = (Get-Date).AddSeconds(8)
	while ((Get-Date) -lt $deadline) {
		Start-Sleep -Milliseconds 250
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd 's54-aim')).result
		if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
		if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq [int]$target[0] -and `
				[int]$aim.hitBlock.y -eq [int]$target[1] -and [int]$aim.hitBlock.z -eq [int]$target[2]) {
			$aimed = $true
			break
		}
	}
	Add-Check $Result 'A aims at the target block' $aimed 'see s50 for the fixture'

	$null = Invoke-TestCmd $portA (New-KeyCmd 's54-atk-on' 'attack' 'down')
	Start-Sleep -Milliseconds $holdMs
	$null = Invoke-TestCmd $portA (New-KeyCmd 's54-atk-up' 'attack' 'up')
	Start-Sleep -Milliseconds $afterMs

	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:add_entity'
	$itemIds = New-Object System.Collections.Generic.HashSet[int]
	$removedIds = New-Object System.Collections.Generic.HashSet[int]
	$sounds = New-Object System.Collections.ArrayList
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:(add_entity|remove_entities|sound)' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			if ($row.name -eq 'minecraft:add_entity') {
				$idv = ConvertFrom-TraceVarInt $p 0
				$tv = ConvertFrom-TraceVarInt $p ($idv.next + 16)
				if ($tv.value -eq 72) { $null = $itemIds.Add($idv.value) }
			} elseif ($row.name -eq 'minecraft:remove_entities') {
				$countv = ConvertFrom-TraceVarInt $p 0
				$i = $countv.next
				for ($k = 0; $k -lt $countv.value; $k++) {
					$ev = ConvertFrom-TraceVarInt $p $i
					$null = $removedIds.Add($ev.value)
					$i = $ev.next
				}
			} else {
				$sv = ConvertFrom-TraceVarInt $p 0
				$sounds.Add([int]$sv.value) | Out-Null
			}
		}
	}
	Add-Check $Result 'the drop reached the wire' ($itemIds.Count -ge 1) ("item add_entity count: {0}" -f $itemIds.Count)
	$removedDrop = $false
	foreach ($id in $itemIds) { if ($removedIds.Contains($id)) { $removedDrop = $true } }
	Add-Check $Result 'the drop in lava was removed' $removedDrop 'remove_entities carries the item id'
	Add-Check $Result 'the death sound (sound_event 700) was played' ($sounds -contains 700) `
		("sounds: {0}" -f (($sounds | Select-Object -First 8) -join ','))

	$null = Invoke-TestCmd $portA (New-SessionCmd 's54-off' 'disconnect')
	Start-Sleep -Seconds 2
}
# S53 (step 56c): two adjacent stone drops stay apart (no merge at 1.0). Ours.
# S53 (step 56c): two adjacent stone drops merge if their drift brings them
# under the 1.0 threshold; the check verifies the merge packets when it happens.
# S53 (step 56c): two adjacent stone drops; each removal must be a pickup or a
# merge, never an unexplained one (the merge at 1.0 is not guaranteed because of
# random horizontal drift).
function Invoke-S53 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$afterMs = [int]$Cfg.afterMs
	$targets = @($Cfg.targets)
	$standZ = [double]$Cfg.standZ
	$standY = [double]$Cfg.standY
	$yaw = if ($null -ne $Cfg.yaw) { [int]$Cfg.yaw } else { 180 }
	$pitch = if ($null -ne $Cfg.pitch) { [int]$Cfg.pitch } else { 0 }

	if ($isVanilla) {
		Add-Info $Result 'S53: ours-only' 'run with -Target ours (the merge is our mechanic)'
		return
	}
	if (-not $OursDevGeometry -or -not $HardnessReport -or -not $LootReport) {
		Add-Check $Result 'S53 needs the geometry, hardness and loot reports' $false `
			'pass -OursDevGeometry, -HardnessReport and -LootReport'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	foreach ($target in $targets) {
		$tx = [int]$target[0]; $ty = [int]$target[1]; $tz = [int]$target[2]
		$null = Invoke-TestCmd $portA (New-TpCmd ("s53-tp-{0}" -f $tx) ($tx + 0.5) $standY $standZ $yaw $pitch)
		Start-Sleep -Milliseconds $settle
		$aimed = $false
		$deadline = (Get-Date).AddSeconds(8)
		while ((Get-Date) -lt $deadline) {
			Start-Sleep -Milliseconds 250
			$aim = (Invoke-TestCmd $portA (New-ObserveCmd ("s53-aim-{0}" -f $tx))).result
			if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
			if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq $tx -and `
					[int]$aim.hitBlock.y -eq $ty -and [int]$aim.hitBlock.z -eq $tz) {
				$aimed = $true
				break
			}
		}
		Add-Check $Result ("A aims at the target ({0},{1},{2})" -f $tx, $ty, $tz) $aimed 'see s50 for the fixture'
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s53-atk-on-{0}" -f $tx) 'attack' 'down')
		Start-Sleep -Milliseconds $holdMs
		$null = Invoke-TestCmd $portA (New-KeyCmd ("s53-atk-up-{0}" -f $tx) 'attack' 'up')
		Start-Sleep -Milliseconds 300
	}
	Start-Sleep -Milliseconds $afterMs

	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:add_entity'
	$itemIds = New-Object System.Collections.Generic.HashSet[int]
	$removedIds = New-Object System.Collections.Generic.HashSet[int]
	$takenIds = New-Object System.Collections.Generic.HashSet[int]
	$mergedStacks = 0
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:(add_entity|remove_entities|set_entity_data|take_item_entity)' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			if ($row.name -eq 'minecraft:add_entity') {
				$idv = ConvertFrom-TraceVarInt $p 0
				$tv = ConvertFrom-TraceVarInt $p ($idv.next + 16)
				if ($tv.value -eq 72) { $null = $itemIds.Add($idv.value) }
			} elseif ($row.name -eq 'minecraft:remove_entities') {
				$countv = ConvertFrom-TraceVarInt $p 0
				$i = $countv.next
				for ($k = 0; $k -lt $countv.value; $k++) {
					$ev = ConvertFrom-TraceVarInt $p $i
					$null = $removedIds.Add($ev.value)
					$i = $ev.next
				}
			} elseif ($row.name -eq 'minecraft:take_item_entity') {
				$idv = ConvertFrom-TraceVarInt $p 0
				$null = $takenIds.Add($idv.value)
			} else {
				$idv = ConvertFrom-TraceVarInt $p 0
				if ($itemIds.Contains($idv.value) -and $idv.next + 3 -lt $p.Length -and $p[$idv.next] -eq 0x08 -and $p[$idv.next + 1] -eq 0x07) {
					$countv = ConvertFrom-TraceVarInt $p ($idv.next + 2)
					if ($countv.value -ge 2) { $mergedStacks++ }
				}
			}
		}
	}
	Add-Check $Result 'two drops reached the wire' ($itemIds.Count -ge 2) ("item add_entity count: {0}" -f $itemIds.Count)

	# Every removed drop must be explained: picked up or merged (the merge at
	# exactly 1.0 is not guaranteed, so both outcomes are valid).
	$unexplained = 0
	foreach ($id in $removedIds) {
		if (-not $itemIds.Contains($id)) { continue }
		if ($takenIds.Contains($id)) { continue }
		if ($mergedStacks -ge 1) { continue }
		$unexplained++
	}
	Add-Check $Result 'every removed drop is a pickup or a merge' ($unexplained -eq 0) `
		("removed: {0}, taken: {1}, merged stack packets: {2}" -f $removedIds.Count, $takenIds.Count, $mergedStacks)
	Add-Info $Result 'S53 merge observation' ("removed drops {0}, merge packets {1}" -f $removedIds.Count, $mergedStacks)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's53-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# S52 (step 55e): a single player breaks a stone block and picks up the drop.
# Ours-only; the item comes from a real break, no /summon.
function Invoke-S52 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$afterMs = [int]$Cfg.afterMs
	$target = @($Cfg.target)
	$standA = @($Cfg.standA)

	if ($isVanilla) {
		Add-Info $Result 'S52: ours-only' 'run with -Target ours (the pickup is our mechanic)'
		return
	}
	if (-not $OursDevGeometry -or -not $HardnessReport -or -not $LootReport) {
		Add-Check $Result 'S52 needs the geometry, hardness and loot reports' $false `
			'pass -OursDevGeometry, -HardnessReport and -LootReport'
		return
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Invoke-TestCmd $portA (New-TpCmd 's52-tp' $standA[0] $standA[1] $standA[2] 0 90)
	Start-Sleep -Milliseconds $settle

	$aimed = $false
	$deadline = (Get-Date).AddSeconds(8)
	while ((Get-Date) -lt $deadline) {
		Start-Sleep -Milliseconds 250
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd 's52-aim')).result
		if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
		if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq [int]$target[0] -and `
				[int]$aim.hitBlock.y -eq [int]$target[1] -and [int]$aim.hitBlock.z -eq [int]$target[2]) {
			$aimed = $true
			break
		}
	}
	Add-Check $Result 'A aims at the target block' $aimed 'see s50 for the same fixture'

	$null = Invoke-TestCmd $portA (New-KeyCmd 's52-atk-on' 'attack' 'down')
	Start-Sleep -Milliseconds $holdMs
	$null = Invoke-TestCmd $portA (New-KeyCmd 's52-atk-up' 'attack' 'up')
	Start-Sleep -Milliseconds $afterMs

	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:take_item_entity'
	$itemId = -1
	$takes = 0
	$slots = 0
	$removed = $false
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:(add_entity|take_item_entity|container_set_slot|remove_entities)' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' } |
				Sort-Object { [int]$_.seq })
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			switch ($row.name) {
				'minecraft:add_entity' {
					$idv = ConvertFrom-TraceVarInt $p 0
					$tv = ConvertFrom-TraceVarInt $p ($idv.next + 16)
					if ($tv.value -eq 72) { $itemId = $idv.value }
				}
				'minecraft:take_item_entity' {
					$idv = ConvertFrom-TraceVarInt $p 0
					if ($itemId -lt 0 -or $idv.value -eq $itemId) { $takes++ }
				}
				'minecraft:container_set_slot' { $slots++ }
				'minecraft:remove_entities' {
					$countv = ConvertFrom-TraceVarInt $p 0
					$i = $countv.next
					for ($k = 0; $k -lt $countv.value; $k++) {
						$ev = ConvertFrom-TraceVarInt $p $i
						if ($ev.value -eq $itemId) { $removed = $true }
						$i = $ev.next
					}
				}
			}
		}
	}
	Add-Check $Result 'the block drop reached the wire' ($itemId -ge 0) ("item id: {0}" -f $itemId)
	Add-Check $Result 'A received take_item_entity' ($takes -ge 1) ("take_item_entity count: {0}" -f $takes)
	Add-Check $Result 'A received container_set_slot' ($slots -ge 1) ("container_set_slot count: {0}" -f $slots)
	Add-Check $Result 'the item was removed' $removed 'remove_entities carries the item id'

	$null = Invoke-TestCmd $portA (New-SessionCmd 's52-off' 'disconnect')
	Start-Sleep -Seconds 2
}


# S51 (step 54f): a dropped item falls, slides and rests, and the viewers get
# motion updates. Ours-only; the drop comes from a real break (no /summon).
function Invoke-S51 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$afterMs = [int]$Cfg.afterMs
	$target = @($Cfg.target)
	$standA = @($Cfg.standA)

	if ($isVanilla) {
		Add-Info $Result 'S51: ours-only' 'run with -Target ours (the physics is our mechanic)'
		return
	}
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S51 geometry is available on our server' $false `
			'pass -OursDevGeometry <file>: the runner writes the s51 fixture there before start'
		return
	}
	if (-not $HardnessReport) {
		Add-Check $Result 'the survival dig timer is on' $false `
			'pass -HardnessReport <hardness.json>: without it our server trusts every finish and times nothing'
		return
	}
	if (-not $LootReport) {
		Add-Check $Result 'the block drop table is loaded' $false `
			'pass -LootReport <loot_tables.json>: without it a broken block leaves no item'
		return
	}
	$script:s7Facts.Add("S51 dev geometry applied at startup: $OursDevGeometry")

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$yaw = if ($null -ne $Cfg.yaw) { [int]$Cfg.yaw } else { 0 }
	$pitch = if ($null -ne $Cfg.pitch) { [int]$Cfg.pitch } else { 90 }
	$null = Invoke-TestCmd $portA (New-TpCmd 's51-tp' $standA[0] $standA[1] $standA[2] $yaw $pitch)
	Start-Sleep -Milliseconds $settle

	$aimed = $false
	$deadline = (Get-Date).AddSeconds(8)
	while ((Get-Date) -lt $deadline) {
		Start-Sleep -Milliseconds 250
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd 's51-aim')).result
		if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
		if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq [int]$target[0] -and `
				[int]$aim.hitBlock.y -eq [int]$target[1] -and [int]$aim.hitBlock.z -eq [int]$target[2]) {
			$aimed = $true
			break
		}
	}
	Add-Check $Result 'A aims at the target block' $aimed 'see s50 for the same fixture'

	$null = Invoke-TestCmd $portA (New-KeyCmd 's51-atk-on' 'attack' 'down')
	Start-Sleep -Milliseconds $holdMs
	$null = Invoke-TestCmd $portA (New-KeyCmd 's51-atk-up' 'attack' 'up')
	Start-Sleep -Milliseconds $afterMs

	# Parse A's trace: the item add_entity (type 72) and its set_entity_motion
	# velocities in order.
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:(set_entity_motion|set_entity_data)'
	$motions = @()
	$idOk = $false
	if ($null -ne $aTrace) {
		$rows = @(Select-String -LiteralPath $aTrace.FullName -Pattern 'minecraft:(add_entity|set_entity_motion)' |
				ForEach-Object { $_.Line | ConvertFrom-Json } |
				Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' } |
				Sort-Object { [int]$_.seq })
		$itemId = -1
		foreach ($row in $rows) {
			$p = ConvertFrom-TraceB64 $row.b64
			$idv = ConvertFrom-TraceVarInt $p 0
			if ($row.name -eq 'minecraft:add_entity') {
				$tv = ConvertFrom-TraceVarInt $p ($idv.next + 16)
				if ($tv.value -eq 72) { $itemId = $idv.value; $idOk = $true }
				continue
			}
			if ($row.name -eq 'minecraft:set_entity_motion' -and $idv.value -eq $itemId) {
				$motions += $row
			}
		}
	}
	Add-Check $Result 'the dropped item exists on the wire' $idOk ("item id seen: {0}" -f $(if ($idOk) { 'yes' } else { 'no' }))
	Add-Check $Result 'the item got at least one motion update' ($motions.Count -ge 1) ("set_entity_motion count: {0}" -f $motions.Count)

	# The last update's velocity magnitude: a rested item sends ~0.
	$lastMag = -1.0
	if ($motions.Count -ge 1) {
		$p = ConvertFrom-TraceB64 $motions[-1].b64
		$idv = ConvertFrom-TraceVarInt $p 0
		$lastMag = Get-LpVec3Magnitude $p $idv.next
	}
	Add-Check $Result 'the item comes to rest (last velocity is small)' `
		($motions.Count -ge 1 -and $lastMag -ge 0.0 -and $lastMag -lt 0.2) `
		("last |v| = {0:N5} (a resting item reports the sleep cycle my, <=0.12)" -f $lastMag)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's51-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# Decodes one LpVec3 at `offset` and returns the vector magnitude (Шаг 50a).
function Get-LpVec3Magnitude {
	param([byte[]]$Bytes, [int]$Offset)
	if ($Bytes[$Offset] -eq 0) { return 0.0 }
	$v = [uint64]$Bytes[$Offset] -bor ([uint64]$Bytes[$Offset + 1] -shl 8)
	for ($i = 0; $i -lt 4; $i++) { $v = $v -bor ([uint64]$Bytes[$Offset + 2 + $i] -shl (16 + 8 * (3 - $i))) }
	$base = $v -band 3
	$cont = ($v -shr 2) -band 1
	$raw = @()
	foreach ($shift in 3, 18, 33) { $raw += [int](($v -shr $shift) -band 0x7fff) }
	$scale = [int]$base
	if ($cont -eq 1) {
		$i = $Offset + 6
		$extra = 0
		$s = 0
		while ($true) { $c = [int]$Bytes[$i]; $i++; $extra = $extra -bor (($c -band 0x7f) -shl $s); if (($c -band 0x80) -eq 0) { break }; $s += 7 }
		$scale = ($extra -shl 2) -bor $base
	}
	$sum = 0.0
	foreach ($r in $raw) { $c = ($r * 2.0 / 32766.0 - 1.0) * $scale; $sum += $c * $c }
	return [Math]::Sqrt($sum)
}


# S54tick (step 54d0b): item motion on the NORMAL tick (no /tick freeze). A tall
# fall; /time query gametime is sampled against wall-clock ms so the packet
# intervals can be converted to ticks. The wire is parsed from the proxy trace.
function Invoke-S54tick {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S54tick: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode creative " + $nickA) | Out-Null
		Rc 'forceload add 80 -60 130 -10' | Out-Null
		Start-Sleep -Milliseconds 1200
		Rc 'kill @e[type=!player]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 320 -38 minecraft:air' | Out-Null
		Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 201.0 -45.5 0 0", $nickA)) | Out-Null
		Start-Sleep -Milliseconds 1000

		$t0 = Get-Date
		$samples = New-Object System.Collections.ArrayList
		$samples.Add([PSCustomObject]@{ ms = 0; gameTime = (Get-StandGameTime) }) | Out-Null
		Rc 'summon minecraft:item 100.5 300.0 -49.5 {Tags:["s48"],Item:{id:"minecraft:stone",count:1},Motion:[0.3,0.0,0.0],PickupDelay:32767}' | Out-Null
		for ($i = 0; $i -lt 14; $i++) {
			Start-Sleep -Milliseconds 350
			$samples.Add([PSCustomObject]@{
					ms = [int]((Get-Date) - $t0).TotalMilliseconds
					gameTime = (Get-StandGameTime)
				}) | Out-Null
		}
		$finalData = Rc 'execute as @e[type=item,tag=s48] run data get entity @s'
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's54tick'
			samples   = $samples
			finalData = $finalData
		}
		$null = Write-S40Artifact 's54tick' $document
		Add-Info $Result 'S54tick artifact' (Join-Path $traceDir 's54tick-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's54tick-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally { Close-StandRcon }
}


# S54move (step 54d0): the clientbound packets of one moving/falling item, one
# tick at a time. Vanilla-only: a floor, /tick freeze and repeated /tick step 1;
# the proxy records the wire and the artifact records /data get per tick. The
# packet sequence is parsed from the proxy trace afterwards.
function Invoke-S54move {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S54move: vanilla-only data collection' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$ticks = [int]$Cfg.ticks
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Send-StandRcon $c }
	Connect-StandRcon
	try {
		Rc 'gamerule spawn_mobs false' | Out-Null
		Rc 'gamerule random_tick_speed 0' | Out-Null
		Rc 'difficulty peaceful' | Out-Null
		Rc ("gamemode creative " + $nickA) | Out-Null
		Rc 'forceload add 80 -60 130 -10' | Out-Null
		Start-Sleep -Milliseconds 1000
		Rc 'kill @e[type=!player]' | Out-Null
		Rc 'fill 88 198 -62 112 198 -38 minecraft:bedrock' | Out-Null
		Rc 'fill 88 199 -62 112 199 -38 minecraft:stone' | Out-Null
		Rc 'fill 88 200 -62 112 205 -38 minecraft:air' | Out-Null
		Rc ([string]::Format([Globalization.CultureInfo]::InvariantCulture, "tp {0} 100.5 201.0 -45.5 0 0", $nickA)) | Out-Null
		Start-Sleep -Milliseconds 800
		$inv = [Globalization.CultureInfo]::InvariantCulture
		$rows = New-Object System.Collections.ArrayList
		foreach ($case in @(@('ground', '200.0', '[0.5,0.0,0.0]'), @('air', '203.0', '[0.5,0.2,0.0]'), @('burst', '203.0', '[0.5,0.0,0.0]'))) {
			Rc 'kill @e[type=item,tag=s48]' | Out-Null
			Rc 'tick freeze' | Out-Null
			Start-Sleep -Milliseconds 120
			$summon = 'summon minecraft:item 100.5 ' + $case[1] + ' -49.5 ' +
				'{Tags:["s48"],Item:{id:"minecraft:stone",count:1},Motion:' + $case[2] + ',PickupDelay:32767}'
			Rc $summon | Out-Null
			if ($case[0] -eq 'burst') {
				# No /data get between the steps: 40 clean ticks so the wire
				# packet count per tick is exact.
				for ($t = 0; $t -lt 40; $t++) { Step-StandTick }
				$e = @(ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s'))
				$one = if ($e.Count) { $e[0] } else { $null }
				$rows.Add([PSCustomObject]@{ case = 'burst'; tick = 40; x = if ($one) { $one.pos[0] } else { 0 }; y = if ($one) { $one.pos[1] } else { 0 }; z = if ($one) { $one.pos[2] } else { 0 }; mx = if ($one) { $one.motion[0] } else { 0 }; my = if ($one) { $one.motion[1] } else { 0 }; mz = if ($one) { $one.motion[2] } else { 0 }; age = if ($one) { $one.age } else { -1 }; onGround = if ($one) { [int]$one.onGround } else { -1 } }) | Out-Null
				Rc 'tick unfreeze' | Out-Null
				Start-Sleep -Milliseconds 150
				continue
			}
			for ($t = 0; $t -le $ticks; $t++) {
				Step-StandTick
				$e = @(ConvertFrom-EntityDump (Rc 'execute as @e[type=item,tag=s48] run data get entity @s'))
				$one = if ($e.Count) { $e[0] } else { $null }
				$rows.Add([PSCustomObject]@{
						case = $case[0]; tick = $t
						x = if ($one) { $one.pos[0] } else { 0 }; y = if ($one) { $one.pos[1] } else { 0 }; z = if ($one) { $one.pos[2] } else { 0 }
						mx = if ($one) { $one.motion[0] } else { 0 }; my = if ($one) { $one.motion[1] } else { 0 }; mz = if ($one) { $one.motion[2] } else { 0 }
						age = if ($one) { $one.age } else { -1 }
						onGround = if ($one) { [int]$one.onGround } else { -1 }
					}) | Out-Null
			}
			Rc 'tick unfreeze' | Out-Null
			Start-Sleep -Milliseconds 150
		}
		$document = [PSCustomObject]@{
			generated = (Get-Date).ToString('o')
			scenario  = 's54move'
			rows      = $rows
		}
		$null = Write-S40Artifact 's54move' $document
		Add-Info $Result 'S54move artifact' (Join-Path $traceDir 's54move-samples.json')
		$null = Invoke-TestCmd $portA (New-SessionCmd 's54move-off' 'disconnect')
		Start-Sleep -Seconds 2
	} finally { Close-StandRcon }
}


# S50 (step 53c): A breaks a stone block in survival and A and B both see the
# dropped item. Ours-only (no RCON): the fixture comes from -OursDevGeometry,
# the dig timer from -HardnessReport and the drop from -LootReport. The check is
# the wire shape on both traces. Removal when a viewer leaves the item zone is
# covered in-process (53a/53b); the live removal needs movement (step 54).
function Invoke-S50 {
	param($Cfg, $Result)
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$holdMs = [int]$Cfg.holdMs
	$target = @($Cfg.target)
	$standA = @($Cfg.standA)
	$standB = @($Cfg.standB)

	if ($isVanilla) {
		Add-Info $Result 'S50: ours-only' 'run with -Target ours (the item spawn is our mechanic)'
		return
	}
	if (-not $OursDevGeometry) {
		Add-Check $Result 'S50 geometry is available on our server' $false `
			'pass -OursDevGeometry <file>: the runner writes the s50 fixture there before start'
		return
	}
	if (-not $HardnessReport) {
		Add-Check $Result 'the survival dig timer is on' $false `
			'pass -HardnessReport <hardness.json>: without it our server trusts every finish and times nothing'
		return
	}
	if (-not $LootReport) {
		Add-Check $Result 'the block drop table is loaded' $false `
			'pass -LootReport <loot_tables.json>: without it a broken block leaves no item'
		return
	}
	$script:s7Facts.Add("S50 dev geometry applied at startup: $OursDevGeometry")
	$script:s7Facts.Add("S50 hardness report: $HardnessReport")
	$script:s7Facts.Add("S50 loot report: $LootReport")

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$observer = Wait-ObserverChunksStable $portB 30
	$script:s7Facts.Add(("S50 B chunk drain: settled={0} loadedChunks={1}" -f $observer.settled, $observer.loadedChunks))

	# Both stand beside the target; only A looks straight down at it.
	$null = Invoke-TestCmd $portA (New-TpCmd 's50-a-tp' $standA[0] $standA[1] $standA[2] 0 90)
	$null = Invoke-TestCmd $portB (New-TpCmd 's50-b-tp' $standB[0] $standB[1] $standB[2] 0 0)
	Start-Sleep -Milliseconds $settle

	$aim = $null
	$aimed = $false
	$deadline = (Get-Date).AddSeconds(8)
	while ((Get-Date) -lt $deadline) {
		Start-Sleep -Milliseconds 250
		$aim = (Invoke-TestCmd $portA (New-ObserveCmd 's50-a-aim')).result
		if ($null -eq $aim -or $null -eq $aim.hitBlock) { continue }
		if ($aim.hitType -eq 'BLOCK' -and [int]$aim.hitBlock.x -eq [int]$target[0] -and `
				[int]$aim.hitBlock.y -eq [int]$target[1] -and [int]$aim.hitBlock.z -eq [int]$target[2]) {
			$aimed = $true
			break
		}
	}
	$aimFact = if ($null -ne $aim -and $null -ne $aim.hitBlock) { ("hitType={0} block=({1},{2},{3})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, $aim.hitBlock.z) } else { 'no observe result' }
	Add-Check $Result 'A aims at the target block' $aimed $aimFact
	if (-not $aimed) {
		$null = Invoke-TestCmd $portA (New-SessionCmd 's50-off' 'disconnect')
		$null = Invoke-TestCmd $portB (New-SessionCmd 's50-offb' 'disconnect')
		Start-Sleep -Seconds 3
		return
	}

	# A holds attack; the client digs and our server breaks the target.
	$null = Invoke-TestCmd $portA (New-KeyCmd 's50-atk-on' 'attack' 'down')
	Start-Sleep -Milliseconds $holdMs
	$null = Invoke-TestCmd $portA (New-KeyCmd 's50-atk-up' 'attack' 'up')
	Start-Sleep -Milliseconds $settle

	$after = (Invoke-TestCmd $portA (New-ObserveCmd 's50-a-after')).result
	$gone = $true
	if ($null -ne $after -and $null -ne $after.hitBlock) {
		$gone = -not ([int]$after.hitBlock.x -eq [int]$target[0] -and `
				[int]$after.hitBlock.y -eq [int]$target[1] -and [int]$after.hitBlock.z -eq [int]$target[2])
	}
	$afterFact = if ($null -ne $after) { ("hitType={0}" -f $after.hitType) } else { 'no observe result' }
	Add-Check $Result 'the target block is gone' $gone $afterFact

	# The wire facts: an item add_entity (type 72) followed immediately by its
	# set_entity_data (metadata index 8, type 7) on A's and on B's trace.
	Start-Sleep -Seconds 1
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$aTrace = Select-TraceByPattern $files 'minecraft:player_action'
	$bTrace = $null
	if ($null -ne $aTrace) {
		$bTrace = Select-TraceByPattern $files 'minecraft:add_entity' @($aTrace.FullName)
	}
	$aShape = Get-S50ItemShape $aTrace
	$bShape = Get-S50ItemShape $bTrace
	$script:s7Facts.Add("S50 A item shape: $($aShape.fact)")
	$script:s7Facts.Add("S50 B item shape: $($bShape.fact)")
	Add-Check $Result 'A receives the item add_entity + set_entity_data' ($aShape.items -ge 1 -and $aShape.ok -ge 1) $aShape.fact
	Add-Check $Result 'B receives the item add_entity + set_entity_data' ($bShape.items -ge 1 -and $bShape.ok -ge 1) $bShape.fact
	Add-Check $Result 'the item spawn carries no player packets' ($aShape.items -eq $aShape.ok -and $bShape.items -eq $bShape.ok) ("A: {0}; B: {1}" -f $aShape.fact, $bShape.fact)

	$null = Invoke-TestCmd $portA (New-SessionCmd 's50-off' 'disconnect')
	$null = Invoke-TestCmd $portB (New-SessionCmd 's50-offb' 'disconnect')
	Start-Sleep -Seconds 2
}

# Counts the item add_entity (type 72) packets of one trace and how many are
# followed immediately (consecutive seq) by their set_entity_data with the item
# metadata. Returns items, ok and a fact string (S50).
function Get-S50ItemShape {
	param($Trace)
	if ($null -eq $Trace) { return [PSCustomObject]@{ items = 0; ok = 0; fact = 'no trace' } }
	$rows = @(Select-String -LiteralPath $Trace.FullName -Pattern 'minecraft:(add_entity|set_entity_data)' |
			ForEach-Object { $_.Line | ConvertFrom-Json } |
			Where-Object { $_.dir -eq 'clientbound' -and $_.state -eq 'play' } |
			Sort-Object { [int]$_.seq })
	$items = 0
	$ok = 0
	$bad = ''
	for ($i = 0; $i -lt $rows.Count; $i++) {
		$row = $rows[$i]
		if ($row.name -ne 'minecraft:add_entity') { continue }
		$p = ConvertFrom-TraceB64 $row.b64
		$idv = ConvertFrom-TraceVarInt $p 0
		$typev = ConvertFrom-TraceVarInt $p ($idv.next + 16)
		if ($typev.value -ne 72) { continue }
		$items++
		if ($i + 1 -ge $rows.Count) { $bad = "item $($idv.value): no set_entity_data"; continue }
		$next = $rows[$i + 1]
		if ($next.name -ne 'minecraft:set_entity_data' -or [int]$next.seq -ne ([int]$row.seq + 1)) {
			$bad = "item $($idv.value): next $($next.name) seq $($next.seq) after $($row.seq)"
			continue
		}
		$sp = ConvertFrom-TraceB64 $next.b64
		$sidv = ConvertFrom-TraceVarInt $sp 0
		if ($sidv.value -eq $idv.value -and ($sidv.next + 1) -lt $sp.Length -and $sp[$sidv.next] -eq 0x08 -and $sp[$sidv.next + 1] -eq 0x07) {
			$ok++
		} else {
			$bad = "item $($idv.value): bad metadata"
		}
	}
	$fact = "items=$items okPairs=$ok"
	if ($bad) { $fact += " ($bad)" }
	return [PSCustomObject]@{ items = $items; ok = $ok; fact = $fact }
}


# S47b (step 47b-д): CLONE and QUICK_CRAFT with the client state id read first.
function Invoke-S47b {
	param($Cfg, $Result)
	if (-not $isVanilla) {
		Add-Info $Result 'S47b: vanilla-only click data' 'run with -Target vanilla'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = [int]$Cfg.settleMs
	$null = Start-Client $nickA $portA (Get-Date)
	Start-Sleep -Milliseconds $settle
	function Rc([string]$c) { Invoke-StandRcon $c }
	function State($tag) { $s = (Invoke-TestCmd $portA (New-StateCmd $tag)).result; Write-Host ("S47b state $tag : id=$($s.containerId) state=$($s.stateId) screen=$($s.screen)"); return $s }
	Rc 'gamerule spawn_mobs false' | Out-Null
	Rc ("gamemode creative " + $nickA) | Out-Null
	Rc ("tp " + $nickA + " 100 203 -50") | Out-Null
	Rc ("give " + $nickA + " minecraft:stone 10") | Out-Null
	Rc ("give " + $nickA + " minecraft:dirt 10") | Out-Null
	Start-Sleep -Milliseconds 1000
	$null = Invoke-TestCmd $portA (New-ContainerOpenCmd 's47b-open')
	Start-Sleep -Milliseconds 600
	$s0 = State 's47b-s0'
	# A real pick on the stone slot; read the state again after it.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-pick' 36 0 'pick')
	Start-Sleep -Milliseconds 500
	$s1 = State 's47b-s1'
	# Put the cursor away, then CLONE the stone slot (middle click, creative).
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-t1' 36 1 'throw')
	Start-Sleep -Milliseconds 250
	$inv = (Invoke-TestCmd $portA (New-InventoryCmd 's47b-inv-a')).result
	$clone = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-clone' 36 2 'clone')
	Start-Sleep -Milliseconds 500
	$sClone = State 's47b-sclone'
	$afterClone = (Invoke-TestCmd $portA (New-InventoryCmd 's47b-inv-clone')).result
	Write-Host ('S47b clone carried=' + ($afterClone.carried | ConvertTo-Json -Compress -Depth 3))
	# QUICK_CRAFT left drag: start on 36 (has a stack), add over 9,10, end -999.
	$null = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-qc-pick' 36 0 'pick')
	Start-Sleep -Milliseconds 250
	$qc0 = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-qc0' 9 0 'quick_craft')
	Start-Sleep -Milliseconds 250
	$qc1 = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-qc1' 10 1 'quick_craft')
	Start-Sleep -Milliseconds 250
	$qc2 = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-qc2' 11 1 'quick_craft')
	Start-Sleep -Milliseconds 250
	$qc3 = Invoke-TestCmd $portA (New-ContainerClickCmd 's47b-qc3' -999 2 'quick_craft')
	Start-Sleep -Milliseconds 500
	$sQc = State 's47b-sqc'
	$afterQc = (Invoke-TestCmd $portA (New-InventoryCmd 's47b-inv-qc')).result
	Write-Host ('S47b qc ok=' + $qc0.ok + ',' + $qc1.ok + ',' + $qc2.ok + ',' + $qc3.ok + ' carried=' + ($afterQc.carried | ConvertTo-Json -Compress -Depth 3))
	$document = [PSCustomObject]@{
		generated  = (Get-Date).ToString('o')
		scenario   = 's47b'
		stateBefore = $s0
		stateAfterPick = $s1
		stateBeforeClone = $sClone
		stateBeforeQc = $sQc
		cloneCarried = $afterClone.carried
		qcCarried = $afterQc.carried
	}
	$null = Write-S40Artifact 's47b' $document
	Add-Info $Result 'S47b artifact' (Join-Path $traceDir 's47b-samples.json')
	$null = Invoke-TestCmd $portA (New-SessionCmd 's47b-off' 'disconnect')
	Start-Sleep -Seconds 2
}

# --- S27b (Step 34a): the sky-light shape of the world ----------------------
# Stage 2 starts from measured vanilla sky light, not from memory. A and B
# read Level.getBrightness(SKY) at 45 probe cells of a fixture built on a flat
# platform at y=200: a sealed roof chamber (A), a 1x1 shaft open at the top
# (B), a chamber open at its east end (C), water/glass/leaves/ice over sealed
# 1x1 chambers (D), a slope block over a pocket (E), and two chambers whose
# roof holes sit on the x=160 and z=-32 chunk borders (F, G). A opens each one
# through the real client attack path (or places one stone on a base for the
# restart, H); every probe is read before the edits, after each edit, by a
# late-joining B, and (ours) by a fresh join after a restart on the same save.
# The same script runs on vanilla; the vanilla readings are the reference the
# stage-2 rules are checked against.
# Reads the named packet rows from a **live** trace: opens with share-write so
# the still-running mcproxy can keep appending (Шаг 37b).
function Read-S29TraceRows {
	param([string]$Path, [string[]]$Names)
	$lookup = @{}
	foreach ($n in $Names) { $lookup[[string]$n] = $true }
	$out = New-Object System.Collections.ArrayList
	if (-not (Test-Path -LiteralPath $Path)) { return $out }
	$stream = [System.IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite')
	try {
		$reader = New-Object System.IO.StreamReader($stream)
		try {
			while ($null -ne ($line = $reader.ReadLine())) {
				$want = $false
				foreach ($n in $Names) { if ($line.Contains(('"' + $n + '"'))) { $want = $true; break } }
				if (-not $want) { continue }
				try { $row = $line | ConvertFrom-Json } catch { continue }
				if ($lookup.ContainsKey([string]$row.name)) { $out.Add($row) | Out-Null }
			}
		} finally { $reader.Dispose() }
	} finally { $stream.Dispose() }
	return $out
}

# Reads an unsigned LEB128 VarInt from `$Bytes` at `$At` (Шаг 37b trace decode).
function Read-S29VarInt {
	param([byte[]]$Bytes, [ref]$At)
	[long]$value = 0
	$shift = 0
	while ($true) {
		$byte = [int]$Bytes[$At.Value]
		$At.Value += 1
		$value = $value -bor ([long]($byte -band 0x7f) -shl $shift)
		if (($byte -band 0x80) -eq 0) { return $value }
		$shift += 7
	}
}

# Decodes one `minecraft:set_time` payload (Шаг 37b).
function Read-S29SetTime {
	param([byte[]]$Bytes)
	$game_time = [BitConverter]::ToInt64((ConvertFrom-BigEndian $Bytes 0 8), 0)
	$at = 8
	$count = [int](Read-S29VarInt $Bytes ([ref]$at))
	$clocks = @()
	for ($i = 0; $i -lt $count; $i++) {
		$id = [int](Read-S29VarInt $Bytes ([ref]$at))
		$total = [int](Read-S29VarInt $Bytes ([ref]$at))
		$partial = [BitConverter]::ToSingle((ConvertFrom-BigEndian $Bytes $at 4), 0); $at += 4
		$rate = [BitConverter]::ToSingle((ConvertFrom-BigEndian $Bytes $at 4), 0); $at += 4
		$clocks += [PSCustomObject]@{ id = $id; total_ticks = $total; partial_tick = $partial; rate = $rate }
	}
	return [PSCustomObject]@{ game_time = $game_time; clocks = $clocks }
}

# S29 (Шаг 37b): the world clock on a live connection. Ours only.
function Invoke-S29 {
	param($Cfg, $Result)
	$ours = -not $isVanilla
	if (-not $ours) {
		Add-Check $Result 'S29: skipped on vanilla (the clock test is ours-only)' $false 'run with -Target ours'
		return
	}
	$portA = [int]$Cfg.controlPortA
	$nickA = [string]$Cfg.playerA
	$settle = if ($null -ne $Cfg.settleMs) { [int]$Cfg.settleMs } else { 800 }
	$waitMs = if ($null -ne $Cfg.ticks) { [int]$Cfg.ticks * 50 } else { 3000 }

	# Reads the clock the real client sees (the mod `time` command, Шаг 38b).
	$readTime = {
		param([string]$Tag)
		$json = "{`"id`":`"$Tag`",`"cmd`":`"time`"}"
		$r = (Invoke-TestCmd $portA $json).result
		[PSCustomObject]@{ game = [long]$r.gameTime; day = [long]$r.dayTime }
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	Start-Sleep -Milliseconds $settle
	$trace = Get-FreshTrace $watermark

	# The join packet still carries the two clocks (trace-level fact).
	if ($trace) {
		$rows = @(Read-S29TraceRows $trace.FullName @('minecraft:set_time'))
		$join = if ($rows.Count -gt 0) { Read-S29SetTime (ConvertFrom-TraceB64 $rows[0].b64) } else { $null }
		$joinClocks = if ($join) { @($join.clocks).Count } else { 0 }
		Add-Check $Result 'S29: the join carries set_time with two clocks' `
			($null -ne $join -and $joinClocks -eq 2) `
			("clocks={0} game_time={1}" -f $joinClocks, $(if ($join) { $join.game_time } else { 'none' }))
	} else {
		Add-Check $Result 'S29: the join trace exists' $false 'no proxy-conn file yet'
	}

	# 1) The client sees the clock move.
	$t0 = & $readTime 's29-time-0'
	Start-Sleep -Milliseconds $waitMs
	$t1 = & $readTime 's29-time-1'
	Add-Check $Result 'S29: the client sees the world age grow' ($t1.game -gt $t0.game) `
		("gameTime {0} -> {1}" -f $t0.game, $t1.game)
	Add-Check $Result 'S29: the client sees the day clock grow (advance_time on)' ($t1.day -gt $t0.day) `
		("dayTime {0} -> {1}" -f $t0.day, $t1.day)

	# 2) /time set day moves the client's day clock to 25000.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's29-set-day' '/time set day')
	$setOk = $false
	$t2 = $t1
	$deadline = (Get-Date).AddSeconds(4)
	while (-not $setOk -and (Get-Date) -lt $deadline) {
		$t2 = & $readTime 's29-time-2'
		if ($t2.day -ge 24000) { $setOk = $true } else { Start-Sleep -Milliseconds 200 }
	}
	Add-Check $Result 'S29: /time set day changes the client day clock' $setOk ("dayTime=$($t2.day)")

	# 3) /time add day moves it by another day.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's29-add-day' '/time add day')
	$addOk = $false
	$t3 = $t2
	$deadline = (Get-Date).AddSeconds(4)
	while (-not $addOk -and (Get-Date) -lt $deadline) {
		$t3 = & $readTime 's29-time-3'
		if ($t3.day -ge 49000) { $addOk = $true } else { Start-Sleep -Milliseconds 200 }
	}
	Add-Check $Result 'S29: /time add day moves the client day clock' $addOk ("dayTime=$($t3.day)")

	# 4) /time query gametime answers on the wire.
	$null = Invoke-TestCmd $portA (New-CommandCmd 's29-query' '/time query gametime')
	$queryFound = $false
	$deadline = (Get-Date).AddSeconds(4)
	while (-not $queryFound -and (Get-Date) -lt $deadline -and $trace) {
		foreach ($row in @(Read-S29TraceRows $trace.FullName @('minecraft:system_chat'))) {
			$text = [Text.Encoding]::ASCII.GetString((ConvertFrom-TraceB64 $row.b64))
			if ($text.Contains('commands.time.query.gametime')) { $queryFound = $true; break }
		}
		if (-not $queryFound) { Start-Sleep -Milliseconds 200 }
	}
	Add-Check $Result 'S29: /time query gametime answers' $queryFound ("found={0}" -f $queryFound)

	# 5) Restart with advance_time = false: the day clock freezes, the world
	#    age keeps growing, and the saved clock is not reset.
	$configPath = Join-Path $RunDir 'server-ours.toml'
	$configText = Get-Content -LiteralPath $configPath -Raw
	if ($configText -match '(?m)^\s*advance_time\s*=') {
		$configText = $configText -replace '(?m)^\s*advance_time\s*=.*$', 'advance_time = false'
	} else {
		$configText = $configText.TrimEnd() + "`nadvance_time = false`n"
	}
	Set-Content -LiteralPath $configPath -Value $configText -Encoding utf8

	$beforeRestart = $t3.game
	$null = Invoke-TestCmd $portA (New-SessionCmd 's29-leave' 'disconnect')
	Stop-Client $nickA
	Stop-OursServer 'graceful' 30 | Out-Null
	Restart-OursServer
	$watermark2 = Get-Date
	$null = Start-Client $nickA $portA $watermark2
	Start-Sleep -Milliseconds $settle
	$r0 = & $readTime 's29-time-4'
	Start-Sleep -Milliseconds $waitMs
	$r1 = & $readTime 's29-time-5'
	Add-Check $Result 'S29: the client clock survives a restart (not reset)' `
		($r0.game -ge $beforeRestart) ("before=$beforeRestart after=$($r0.game)")
	Add-Check $Result 'S29: advance_time=false freezes the day clock' `
		($r1.day -eq $r0.day) ("dayTime $($r0.day) -> $($r1.day)")
	Add-Check $Result 'S29: advance_time=false keeps the world age growing' `
		($r1.game -gt $r0.game) ("gameTime $($r0.game) -> $($r1.game)")
	Stop-Client $nickA
}

function Invoke-S27b {
	param($Cfg, $Result)
	$ours = -not $isVanilla
	$portA = [int]$Cfg.controlPortA
	$portB = [int]$Cfg.controlPortB
	$nickA = [string]$Cfg.playerA
	$nickB = [string]$Cfg.playerB
	$settle = [int]$Cfg.settleMs
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$prefix = if ($ours) { 'S27b ours' } else { 'S27b' }
	if ($ours -and -not $OursDevGeometry) {
		Add-Check $Result 'S27b ours: the fixture reached our store' $false `
			'pass -OursDevGeometry <file>: the runner writes the s27b commands before start'
		return
	}
	$standA = @($Cfg.standA)
	$standB = @($Cfg.standB)
	$probes = @($Cfg.probes)
	$steps = @($Cfg.steps)
	$points = @($probes | ForEach-Object {
			[PSCustomObject]@{ name = [string]$_.name; x = [int]$_.x; y = [int]$_.y; z = [int]$_.z }
		})
	$rows = New-Object System.Collections.ArrayList

	# Reads the probes on one client: name -> @{ sky; block }.
	function Read-S27bLight {
		param([int]$Port, [string]$Tag)
		$resp = Invoke-TestCmd $Port (New-LightCmd "s27b-$Tag" $points) 20000
		if (-not $resp.ok) { throw ("S27b light read failed on port {0}: {1}" -f $Port, $resp.error) }
		$map = [ordered]@{}
		foreach ($p in @($resp.result.points)) {
			$map[[string]$p.name] = [PSCustomObject]@{ sky = [int]$p.sky; block = [int]$p.block }
		}
		return $map
	}
	function Format-S27bLight {
		param($Reading, [string]$Layer = 'sky')
		if ($null -eq $Reading) { return '' }
		$parts = foreach ($key in @($Reading.Keys)) { "{0}={1}" -f $key, $Reading[$key].$Layer }
		return ($parts -join ' ')
	}
	function Add-S27bRow {
		param([string]$Step, $A, $B, [string]$Note = '')
		$rows.Add([PSCustomObject]@{
				step = $Step
				skyA = (Format-S27bLight $A 'sky')
				skyB = (Format-S27bLight $B 'sky')
				blockA = (Format-S27bLight $A 'block')
				note = $Note
			}) | Out-Null
	}
	function Get-S27bValue {
		param($Reading, [string]$Name)
		if ($null -eq $Reading -or -not $Reading.Contains($Name)) { return $null }
		return [int]$Reading[$Name].sky
	}
	function Set-S27bStand {
		param([int]$Port, [string]$Nick, $Stand, [string]$Tag)
		if ($ours) {
			$null = Invoke-TestCmd $Port (New-TpCmd "s27b-tp-$Tag" ([double]$Stand[0]) `
				([double]$Stand[1]) ([double]$Stand[2]) ([double]$Stand[3]) ([double]$Stand[4]))
		} else {
			$tp = [string]::Format($inv, "tp {0} {1} {2} {3} {4} {5}", $Nick, `
					[double]$Stand[0], [double]$Stand[1], [double]$Stand[2], [double]$Stand[3], [double]$Stand[4])
			Invoke-VanillaConsole $tp | Out-Null
		}
		Start-Sleep -Milliseconds 700
	}
	function Get-S27bBlock {
		param([int]$Port, [string]$Tag, [int]$X, [int]$Y, [int]$Z)
		$b = (Invoke-TestCmd $Port (New-BlockCmd "s27b-$Tag" $X $Y $Z)).result.block
		return [string]$b.id
	}
	# Places one item through the real client path: creative slot 36, hotbar1,
	# a crosshair check on the traced base and a use tap.
	function Add-S27bPlace {
		param([int]$Port, [string]$Tag, [string]$Item, $Stand, $AimBase)
		Set-S27bStand $Port $nickA $Stand "$Tag-stand"
		$null = Invoke-TestCmd $Port (New-CreativeCmd "s27b-$Tag-item" $Item 36)
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27b-$Tag-sel" 'hotbar1' 'tap')
		Start-Sleep -Milliseconds 300
		$aim = (Invoke-TestCmd $Port (New-ObserveCmd "s27b-$Tag-aim")).result
		$onBase = ($aim.hitType -eq 'BLOCK' -and $null -ne $aim.hitBlock -and
			[int]$aim.hitBlock.x -eq [int]$AimBase[0] -and [int]$aim.hitBlock.y -eq [int]$AimBase[1] -and
			[int]$aim.hitBlock.z -eq [int]$AimBase[2])
		Add-Check $Result ("{0} {1}: the crosshair is on the traced base" -f $prefix, $Tag) $onBase `
			("hit={0} ({1},{2},{3}) expected=({4},{5},{6})" -f $aim.hitType, $aim.hitBlock.x, $aim.hitBlock.y, `
				$aim.hitBlock.z, $AimBase[0], $AimBase[1], $AimBase[2])
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27b-$Tag-use" 'use' 'tap' 100)
		Start-Sleep -Milliseconds $settle
	}
	# Breaks the block under the crosshair in creative with one short tap (the
	# same 100 ms tap S27a uses so the 5-tick cooldown cannot chain).
	function Invoke-S27bBreak {
		param([int]$Port, [string]$Tag)
		$null = Invoke-TestCmd $Port (New-KeyCmd "s27b-$Tag-tap" 'attack' 'tap' 100)
		Start-Sleep -Milliseconds $settle
	}

	$watermark = Get-Date
	$null = Start-Client $nickA $portA $watermark
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	$playable = Wait-ClientPlayable $portA 60
	Add-Check $Result 'S27b: the loading screen is gone before the edits' $playable.playable `
		("reads={0}" -f $playable.reads)
	if ($ours) {
		$mode = (Invoke-TestCmd $portA (New-ObserveCmd 's27b-mode')).result.gameMode
		Add-Check $Result 'S27b ours: A is in creative' ($mode -eq 'creative') "mode=$mode"
	} else {
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickA) | Out-Null
		Invoke-VanillaConsole ("gamemode creative {0}" -f $nickB) | Out-Null
		Set-VanillaGamerule 'random_tick_speed' '0'
		Set-VanillaGamerule 'spawn_mobs' 'false'
		$fl = @($Cfg.forceload)
		if ($fl.Count -eq 4) {
			Invoke-VanillaConsole ("forceload add {0} {1} {2} {3}" -f $fl[0], $fl[1], $fl[2], $fl[3]) | Out-Null
		}
		Start-Sleep -Seconds 2
		foreach ($cmd in @($Cfg.geometry)) { Invoke-VanillaConsole $cmd | Out-Null }
		Start-Sleep -Seconds 2
	}
	Set-S27bStand $portA $nickA $standA 'a'
	Set-S27bStand $portB $nickB $standB 'b'
	$null = Wait-ObserverChunksStable $portA 30

	$beforeA = Read-S27bLight $portA 'before-a'
	$beforeB = Read-S27bLight $portB 'before-b'
	Add-S27bRow 'before (sealed fixture)' $beforeA $beforeB
	# Stage-2 rules read off the vanilla reference (step 34a). A sealed air cell
	# under the roof loses everything (sky 0); a cell open to the sky is 15; a
	# vertical air shaft open at the top loses nothing on the way down (15 all
	# the way), while a horizontal air run loses 1 per block. Glass (dampening
	# 0) passes sky unchanged; water, leaves and ice (dampening 1) lose 1 per
	# block vertically.
	$expectZero = @('a_center', 'a_x1', 'a_x2', 'a_z1', 'a_z2', 'e_pocket',
		'f_x0', 'f_x1', 'f_x2', 'f_x3', 'f_x4', 'f_x5', 'f_x6',
		'g_z0', 'g_z1', 'g_z2', 'g_z3', 'g_z4', 'g_z5', 'g_z6')
	$badZero = @($expectZero | Where-Object { (Get-S27bValue $beforeA $_) -ne 0 -or (Get-S27bValue $beforeB $_) -ne 0 })
	Add-Check $Result 'S27b: the sealed probe cells start at sky 0 on both clients' ($badZero.Count -eq 0) `
		("not zero on A/B: {0}" -f ($badZero -join ', '))
	$expectFull = @('a_above', 'b_above', 'c_open', 'd_water_top', 'f_out', 'g_out', 'h_probe')
	$badFull = @($expectFull | Where-Object { (Get-S27bValue $beforeA $_) -ne 15 -or (Get-S27bValue $beforeB $_) -ne 15 })
	Add-Check $Result 'S27b: the open cells above the fixture start at sky 15' ($badFull.Count -eq 0) `
		("not 15: {0}" -f ($badFull -join ', '))
	# Vertical shaft: air loses nothing downward, so every cell of the shaft is
	# 15 even five blocks below its open top.
	$shaftBad = @('b_bottom', 'b_low', 'b_mid', 'b_top', 'b_above' |
		Where-Object { (Get-S27bValue $beforeA $_) -ne 15 })
	Add-Check $Result 'S27b: a vertical air shaft open at the top is sky 15 all the way down' `
		($shaftBad.Count -eq 0) ("not 15: {0}" -f ($shaftBad -join ', '))
	# Horizontal run inside the east-open chamber C: 15 at the mouth, then -1
	# per block (c_1=14 c_2=13 c_4=11 c_6=9 c_8=7).
	$falloff = @{ c_open = 15; c_1 = 14; c_2 = 13; c_4 = 11; c_6 = 9; c_8 = 7 }
	$badFalloff = @($falloff.Keys | Where-Object { (Get-S27bValue $beforeA $_) -ne $falloff[$_] })
	Add-Check $Result 'S27b: an east-open chamber loses 1 sky per horizontal block' ($badFalloff.Count -eq 0) `
		("expected c_open=15 c_1=14 c_2=13 c_4=11 c_6=9 c_8=7, got {0}" -f (Format-S27bLight $beforeA))
	# Transparent roofs over a sealed 1x1 chamber.
	$transparent = @{
		d_glass = 15; d_glass_top = 15;
		d_water = 11; d_water_mid = 13; d_water_top = 15;
		d_leaves = 13; d_leaves_top = 14;
		d_ice = 13; d_ice_top = 14
	}
	$badTransparent = @($transparent.Keys | Where-Object { (Get-S27bValue $beforeA $_) -ne $transparent[$_] })
	Add-Check $Result 'S27b: glass passes sky, water/leaves/ice lose 1 per block' ($badTransparent.Count -eq 0) `
		("expected glass 15/15 water 11/13/15 leaves 13/14 ice 13/14, got {0}" -f (Format-S27bLight $beforeA))

	foreach ($step in $steps) {
		$name = [string]$step.name
		$target = @($step.target)
		$stand = @($step.stand)
		if ([string]$step.kind -eq 'place') {
			Add-S27bPlace $portA $name ([string]$step.item) $stand @($step.aimBase)
			$placed = Get-S27bBlock $portA "$name-a" $target[0] $target[1] $target[2]
			$placedB = Get-S27bBlock $portB "$name-b" $target[0] $target[1] $target[2]
			Add-Check $Result ("{0}: {1} placed the block" -f $prefix, $name) `
				($placed -eq 'minecraft:stone' -and $placedB -eq 'minecraft:stone') ("A=$placed B=$placedB")
		} else {
			Set-S27bStand $portA $nickA $stand "$name-stand"
			Invoke-S27bBreak $portA $name
			$broken = Get-S27bBlock $portA "$name-a" $target[0] $target[1] $target[2]
			$brokenB = Get-S27bBlock $portB "$name-b" $target[0] $target[1] $target[2]
			Add-Check $Result ("{0}: {1} opened the block" -f $prefix, $name) `
				($broken -eq 'minecraft:air' -and $brokenB -eq 'minecraft:air') ("A=$broken B=$brokenB")
		}
		$rowA = Read-S27bLight $portA "$name-a"
		$rowB = Read-S27bLight $portB "$name-b"
		Add-S27bRow $name $rowA $rowB
	}

	# A late joiner loads the chunks from the server and trusts the sky arrays
	# the server stored after the edits.
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27b-off-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3
	Stop-ClientByName $nickB
	Start-Sleep -Seconds 2
	$null = Start-Client $nickB $portB (Get-Date)
	$null = Wait-ObserverChunksStable $portB 30
	Set-S27bStand $portB $nickB $standB 'b-late'
	$lateB = Read-S27bLight $portB 'late-b'
	Add-S27bRow 'B reconnected after the edits (late join)' $null $lateB `
		'fresh client loads the chunk from the server'

	# Our server only: graceful stop + restart on the same save_dir, then a
	# fresh join reads the same cells (the stored light, not a recalculation).
	if ($ours) {
		try { $null = Invoke-TestCmd $portA (New-SessionCmd 's27b-off-a2' 'disconnect') } catch { }
		try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27b-off-b2' 'disconnect') } catch { }
		Start-Sleep -Seconds 3
		Stop-ClientByName $nickA
		Stop-ClientByName $nickB
		Start-Sleep -Seconds 2
		$stopped = Stop-OursServer -Mode graceful -TimeoutSec 30
		Add-Check $Result 'S27b ours: the server stops gracefully before the restart' `
			($stopped.exited -and $stopped.exitCode -eq 0) `
			("exit={0} code={1}" -f $stopped.exited, $stopped.exitCode)
		$null = Restart-OursServer
		$null = Start-Client $nickA $portA (Get-Date)
		$null = Wait-ObserverChunksStable $portA 30
		Set-S27bStand $portA $nickA $standA 'a-restart'
		$restartPersist = Get-S27bBlock $portA 'restart-h' 167 202 -46
		Add-Check $Result 'S27b ours: the placed stone survived the restart' `
			($restartPersist -eq 'minecraft:stone') ("cell=$restartPersist")
		$restartA = Read-S27bLight $portA 'restart-a'
		Add-S27bRow 'after server restart (fresh join)' $restartA $null 'same save_dir, new server generation'
	}

	try { $null = Invoke-TestCmd $portA (New-SessionCmd 's27b-off-final-a' 'disconnect') } catch { }
	try { $null = Invoke-TestCmd $portB (New-SessionCmd 's27b-off-final-b' 'disconnect') } catch { }
	Start-Sleep -Seconds 3

	# Wire evidence: how many block_update and light_update packets each trace
	# carried. Vanilla answers an edit with light_update; our server does not.
	$files = @(Get-NewTraceFiles $traceDir $watermark)
	$wire = New-Object System.Collections.ArrayList
	foreach ($trace in $files) {
		$counts = @{}
		foreach ($row in @(Read-TraceMatches $trace.FullName @('minecraft:block_update', 'minecraft:light_update', 'minecraft:section_blocks_update'))) {
			$key = [string]$row.name
			if (-not $counts.ContainsKey($key)) { $counts[$key] = 0 }
			$counts[$key]++
		}
		$wire.Add([PSCustomObject]@{
				trace = $trace.Name
				blockUpdate = [int]$counts['minecraft:block_update']
				lightUpdate = [int]$counts['minecraft:light_update']
				sectionBlocksUpdate = [int]$counts['minecraft:section_blocks_update']
			}) | Out-Null
	}

	$out = Join-Path $RunDir 's27b-light.json'
	[PSCustomObject]@{
		target = $Target
		probes = $probes
		steps = $steps
		rows = @($rows)
		wire = @($wire)
	} | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $out -Encoding utf8
	$script:s7Facts.Add(("S27b rows -> {0}" -f $out)) | Out-Null
}

$scenarioDir = Join-Path $here 'scenarios'
# Шаг 36a.2: report duplicate ids, dead and unknown fields as warnings only;
# a legacy run is never refused by the validator.
$script:scenarioWarnings = Invoke-ScenarioWarnings -ScenarioDir $scenarioDir
Write-Host ("scenario validation: {0} warning(s)" -f @($script:scenarioWarnings).Count)
$allResults = @()
try {
	Prepare-RunWorld
	$s16Requested = (($Scenarios -contains 's16a') -or ($Scenarios -contains 's16b') -or ($Scenarios -contains 's18'))
	# Step 26a: S22 must join both targets at the same fresh pose (the world
	# spawn), so its player root is per-run too - a shared save root replays
	# the previous run's teleport landing (inside a tree in run
	# 2026-11-21_1253) and makes ours and vanilla start in different places.
	$s22Requested = ($Scenarios -contains 's22')
	# Step 30a.3: the light probe joins the same zone on both targets, so our
	# server needs a fresh player save too - a shared save_dir would respawn the
	# probe player wherever an earlier run left them, not at the template spawn.
	$lightRequested = ($Scenarios -contains 'step30-light')
	# Step 32b: S27a restarts our server on the same save_dir, so it needs the
	# persistence root and a fresh player save (like the light probe).
	$s27aRequested = ($Scenarios -contains 's27a')
	# Step 34a: S27b also restarts our server on the same save_dir.
	$s27bRequested = ($Scenarios -contains 's27b')
	# Шаг 37b: S29 restarts our server on the same save_dir (the clock persists).
	$s29Requested = ($Scenarios -contains 's29')
	if (-not $isVanilla -and (($Scenarios -contains 's13') -or ($Scenarios -contains 's13-stop') -or ($Scenarios -contains 's13-gamemode') -or $s16Requested -or $s22Requested -or $lightRequested -or $s27aRequested -or $s27bRequested -or $s29Requested)) {
		# Шаг 19a: the player save root lives inside the run directory. The
		# gamemode variant reuses the directory of the preceding s13 run, so
		# its file (with the patched mode) is still there.
		if (-not $OursSaveDir) {
			if ((-not $s16Requested) -and (($Scenarios -contains 's13-gamemode') -or ($Scenarios -contains 's13-stop'))) {
				throw '-OursSaveDir is required for this scenario (point it at the s13 run save root)'
			}
			$OursSaveDir = Join-Path $RunDir 'save'
		}
		$saveFull = [IO.Path]::GetFullPath($OursSaveDir)
		foreach ($forbidden in @($templateWorldDir, (Join-Path $vanillaDir 'world'))) {
			$forbiddenFull = [IO.Path]::GetFullPath($forbidden)
			if ($saveFull.Equals($forbiddenFull, [StringComparison]::OrdinalIgnoreCase) -or
				$saveFull.StartsWith($forbiddenFull + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
				throw "refusing save_dir inside $forbidden (template/world is read-only)"
			}
		}
		if (-not $s16Requested -and $OursAutosaveTicks -lt 0) { $OursAutosaveTicks = 200 }
		if ($s16Requested) {
			if ($OursWorldAutosaveTicks -lt 0) { $OursWorldAutosaveTicks = 40 }
			if (-not $OursSaveIgnoreWorldMismatch) { $OursSaveIgnoreWorldMismatch = 'false' }
			if ($OursGameMode -lt 0) { $OursGameMode = 1 }
		}
		Write-Host ("save root: {0} (player autosave {1}, world autosave {2}, ignore mismatch '{3}')" -f `
			$OursSaveDir, $OursAutosaveTicks, $OursWorldAutosaveTicks, $OursSaveIgnoreWorldMismatch)
	}
	# Step 26b/30a: every s26b and s17 case places or toggles through the real
	# creative use path, so our server needs the same creative mode the vanilla
	# console grants. Kept outside the per-run save-dir block above: that block
	# only runs when s13/s16/s22/step30-light is requested, so running s26b or
	# s17 alone used to leave game_mode unset and every placement was rejected
	# in survival (step30-live-r1).
	if (-not $isVanilla -and (($Scenarios -contains 's26b') -or ($Scenarios -contains 's17') -or ($Scenarios -contains 's27a') -or ($Scenarios -contains 's27b'))) {
		if ($OursGameMode -lt 0) { $OursGameMode = 1 }
	}
	# Step 26a: S22 always needs the pad geometry on our server; default the
	# path inside the run directory when the caller did not pass one.
	# Step 26b: same for the s26b fixture (both ids in one file when combined).
	# Step 30a: S17 needs its setblock/fill fixture too; without it our run
	# stops at the "fixture blocks reached our store" check and reports a
	# harness error instead of a placement result (seen in step30-live-r2).
	if (-not $isVanilla -and (-not $OursDevGeometry) -and (($Scenarios -contains 's10') -or ($Scenarios -contains 's11') -or ($Scenarios -contains 's12') -or ($Scenarios -contains 's14') -or ($Scenarios -contains 's17') -or ($Scenarios -contains 's18') -or ($Scenarios -contains 's22') -or ($Scenarios -contains 's26b') -or ($Scenarios -contains 's27a') -or ($Scenarios -contains 's27b') -or ($Scenarios -contains 's50') -or ($Scenarios -contains 's51') -or ($Scenarios -contains 's52') -or ($Scenarios -contains 's53') -or ($Scenarios -contains 's54') -or ($Scenarios -contains 's55') -or ($Scenarios -contains 's56') -or ($Scenarios -contains 's57') -or ($Scenarios -contains 's58') -or ($Scenarios -contains 's67rt'))) {
		$OursDevGeometry = Join-Path $RunDir ("{0}-dev-geometry.txt" -f ($Scenarios -join '-'))
	}
	if (-not $isVanilla -and $OursDevGeometry -and (($Scenarios -contains 's10') -or ($Scenarios -contains 's11') -or ($Scenarios -contains 's12') -or ($Scenarios -contains 's14') -or ($Scenarios -contains 's17') -or ($Scenarios -contains 's18') -or ($Scenarios -contains 's22') -or ($Scenarios -contains 's26b') -or ($Scenarios -contains 's27a') -or ($Scenarios -contains 's27b') -or ($Scenarios -contains 's50') -or ($Scenarios -contains 's51') -or ($Scenarios -contains 's52') -or ($Scenarios -contains 's53') -or ($Scenarios -contains 's54') -or ($Scenarios -contains 's55') -or ($Scenarios -contains 's56') -or ($Scenarios -contains 's57') -or ($Scenarios -contains 's58') -or ($Scenarios -contains 's67rt'))) {
		Write-DevGeometryFile $OursDevGeometry
	}
	# Step 27b: fail fast on stale binaries, then fill a missing golden baseline
	# with a vanilla sub-run before our stand starts. A golden hit later needs
	# no vanilla server at all.
	$needed = @($mcproxyExe, $traceDumpExe)
	if (-not $isVanilla) { $needed += $serverExe }
	Assert-RunnerBinaries -Exes $needed -Release:$Release -Build:$Build
	if (-not $isVanilla -and -not $OursOnly) {
		$missingGolden = @()
		foreach ($id in $Scenarios) {
			if (-not (Test-GoldenCapable $id)) { continue }
			$parts = Get-GoldenKeyForScenario $id
			if ($RefreshGolden -or $null -eq (Read-Golden $GoldenDir $id $parts.key)) {
				if (-not $RefreshGolden) {
					# Шаг 61f: a miss must name what changed the key.
					$drift = Get-GoldenKeyDrift -GoldenDir $GoldenDir -ScenarioId $id -KeyParts $parts
					if ($drift) {
						Write-Host ("  golden: {0} {1}" -f $id, $drift)
						$script:s7Facts.Add(("golden {0}: {1}" -f $id, $drift)) | Out-Null
					}
				}
				$missingGolden += $id
			}
		}
		if ($RefreshGolden -or $missingGolden.Count -gt 0) {
			$producerDir = Join-Path $RunDir ('golden-producer-' + (Get-Date -Format 'HHmmss'))
			Write-Host ("golden: producing a vanilla baseline for {0} into {1}" -f ($missingGolden -join ','), $producerDir)
			$env:MINERUST_GOLDEN_PRODUCER = '1'
			try {
				$producerArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-Scenarios') +
					@($Scenarios) + @('-Target', 'vanilla', '-RunDir', $producerDir, '-GoldenDir', $GoldenDir)
				if ($RefreshGolden) { $producerArgs += '-RefreshGolden' }
				if ($VanillaGamerules) { $producerArgs += '-VanillaGamerules' }
				# The vanilla stand is shared by this producer run, so the
				# operator settings have to travel with it: s22 needs its
				# opLevel/playerA to teleport the client, and without them the
				# scenario check fails before the baseline is written.
				if ($null -ne $VanillaOpsLevel -and $VanillaOpsLevel -ge 0) {
					$producerArgs += @('-VanillaOpsLevel', ([string]$VanillaOpsLevel))
				}
				if ($VanillaOpsPlayer) {
					$producerArgs += @('-VanillaOpsPlayer', $VanillaOpsPlayer)
				}
				if ($Release) { $producerArgs += '-Release' }
				# A child process, not `& $PSCommandPath`: the producer ends
				# with `exit`, which must not terminate this run.
				& powershell.exe @producerArgs
				if ($LASTEXITCODE -ne 0) { throw "golden producer run failed ($LASTEXITCODE)" }
			} finally {
				Remove-Item Env:MINERUST_GOLDEN_PRODUCER -ErrorAction SilentlyContinue
			}
		}
	}
	Start-Stand
	if ($isVanilla -and $VanillaGamerules) {
		# Step 30a.1: the live run's vanilla settings. The console is ready as
		# soon as Start-Stand returns; the gamerules are logged as facts so the
		# summary can show they were applied.
		# Шаг 37a: correct 26.3 names, each set command verified by reading back.
		foreach ($rule in @(
				@{ Name = 'random_tick_speed'; Value = '0' },
				@{ Name = 'spawn_mobs'; Value = 'false' },
				@{ Name = 'immediate_respawn'; Value = 'true' })) {
			Set-VanillaGamerule $rule.Name $rule.Value
			$script:s7Facts.Add(("vanilla gamerule: {0}={1}" -f $rule.Name, $rule.Value)) | Out-Null
		}
	}
	# Step 49d: record one perf-baseline entry for our server after the run.
	# Recording only: no thresholds, no comparisons.
	function Write-PerfBaseline {
		param([string]$Scenario, [datetime]$Started, [string]$RunDir)
		if ($isVanilla -or -not $script:oursPid) { return }
		$end = Get-Date
		$proc = Get-Process -Id $script:oursPid -ErrorAction SilentlyContinue
		$rssEnd = if ($proc) { [double]$proc.WorkingSet64 } else { 0.0 }
		$cpuEnd = if ($proc) { [double]$proc.CPU } else { 0.0 }
		$rssStart = if ($script:perfStartRss) { [double]$script:perfStartRss } else { $rssEnd }
		$cpuStart = if ($null -ne $script:perfStartCpu) { [double]$script:perfStartCpu } else { $cpuEnd }
		$duration = ($end - $Started).TotalSeconds
		$cpuAvg = if ($duration -gt 0) { ($cpuEnd - $cpuStart) / $duration * 100.0 } else { 0.0 }
		$p50 = $null; $p99 = $null; $max = $null; $late = $null
		if ($script:oursLog -and (Test-Path -LiteralPath $script:oursLog)) {
			$line = Select-String -LiteralPath $script:oursLog -Pattern 'game tick' -ErrorAction SilentlyContinue | Select-Object -Last 1
			if ($line) {
				$plain = $line.Line -replace '\x1b\[[0-9;]*m', ''
				$m = [regex]::Match($plain, 'duration_p50_ms:\s*([0-9.]+)')
				if ($m.Success) { $p50 = [double]$m.Groups[1].Value }
				$m = [regex]::Match($plain, 'duration_p99_ms:\s*([0-9.]+)')
				if ($m.Success) { $p99 = [double]$m.Groups[1].Value }
				$m = [regex]::Match($plain, 'duration_max_ms:\s*([0-9.]+)')
				if ($m.Success) { $max = [double]$m.Groups[1].Value }
				$m = [regex]::Match($plain, 'late_ticks:\s*(\d+)')
				if ($m.Success) { $late = [int]$m.Groups[1].Value }
			}
		}
		$mrchunk = 0.0
		if ($OursSaveDir) {
			$chunkDir = Join-Path $OursSaveDir 'chunks'
			if (Test-Path -LiteralPath $chunkDir) {
				$sum = (Get-ChildItem -LiteralPath $chunkDir -Filter '*.mrchunk' -File -ErrorAction SilentlyContinue |
					Measure-Object -Property Length -Sum).Sum
				if ($sum) { $mrchunk = [double]$sum }
			}
		}
		$secondJoin = $null
		if ($script:oursLog -and (Test-Path -LiteralPath $script:oursLog)) {
			$joins = @(Select-String -LiteralPath $script:oursLog -Pattern 'joined the game' -ErrorAction SilentlyContinue)
			if ($joins.Count -ge 2) {
				$plain = $joins[1].Line -replace '\x1b\[[0-9;]*m', ''
				$m = [regex]::Match($plain, '\[(\d{2}):(\d{2}):(\d{2})\]')
				if ($m.Success) {
					$t = $Started.Date.AddHours([int]$m.Groups[1].Value).AddMinutes([int]$m.Groups[2].Value).AddSeconds([int]$m.Groups[3].Value)
					if ($t -lt $Started) { $t = $t.AddDays(1) }
					$secondJoin = [math]::Round(($t - $Started).TotalSeconds, 3)
				}
			}
		}
		$doc = [PSCustomObject]@{
			scenario = $Scenario
			started = $Started.ToString('o')
			duration_s = [math]::Round($duration, 3)
			rss_start_mb = [math]::Round($rssStart / 1MB, 3)
			rss_end_mb = [math]::Round($rssEnd / 1MB, 3)
			rss_peak_mb = [math]::Round(([math]::Max($rssStart, $rssEnd)) / 1MB, 3)
			cpu_start_s = [math]::Round($cpuStart, 3)
			cpu_end_s = [math]::Round($cpuEnd, 3)
			cpu_avg_pct = [math]::Round($cpuAvg, 3)
			tick_p50_ms = $p50
			tick_p99_ms = $p99
			tick_max_ms = $max
			late_ticks = $late
			second_client_join_s = $secondJoin
			mrchunk_bytes = [math]::Round($mrchunk, 0)
		}
		$path = Join-Path $RunDir 'perf-baseline.json'
		$list = @()
		if (Test-Path -LiteralPath $path) {
			try { $list = @(Get-Content -LiteralPath $path -Raw | ConvertFrom-Json) } catch { $list = @() }
		}
		$list = @($list) + $doc
		$list | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $path -Encoding UTF8
	}
	foreach ($id in $Scenarios) {
		# The scenario id in the file is authoritative: `s13-stop` must not be
		# picked by a prefix filter for `s13`.
		$file = Get-ScenarioFile $id
		if (-not $file) { throw "no scenario file for '$id' in $scenarioDir" }
		$cfg = Get-Content $file.FullName -Raw | ConvertFrom-Json
		Write-Host ("=== {0}: {1} ===" -f $cfg.id, $cfg.title)
		$result = [PSCustomObject]@{
			id      = $cfg.id
			title   = $cfg.title
			failed  = $false
			checks  = [System.Collections.ArrayList]@()
			traces  = @()
		}
		$before = Get-Date
		$script:perfStartRss = $null
		$script:perfStartCpu = $null
		if (-not $isVanilla -and $script:oursPid) {
			$perfProc = Get-Process -Id $script:oursPid -ErrorAction SilentlyContinue
			if ($perfProc) {
				$script:perfStartRss = [double]$perfProc.WorkingSet64
				$script:perfStartCpu = [double]$perfProc.CPU
			}
		}
		# Clients must be dead before a scenario starts and after it ends:
		# a leftover process keeps the natives dir locked (Remove-Item in
		# New-ClientLaunch fails) and sits on the server-list screen.
		Stop-ClientByName $cfg.playerA
		Stop-ClientByName $cfg.playerB
		Start-Sleep -Seconds 2
		switch ($cfg.id) {
			's1' { Invoke-S1 $cfg $result }
			's1b' { Invoke-S1b $cfg $result }
			's2' { Invoke-S2 $cfg $result }
			's3' { Invoke-S3 $cfg $result }
			's4' { Invoke-S4 $cfg $result }
			's5' { Invoke-S5 $cfg $result }
			's6' { Invoke-S6 $cfg $result }
			's7' { Invoke-S7 $cfg $result }
			's8' { Invoke-S8 $cfg $result }
			's9' { Invoke-S9 $cfg $result }
			's10' { Invoke-S10 $cfg $result }
			's11' { Invoke-S11 $cfg $result }
			's12' { Invoke-S12 $cfg $result }
			's14' { Invoke-S14 $cfg $result }
			's13' { Invoke-S13 $cfg $result }
			's13-stop' { Invoke-S13Stop $cfg $result }
			's13-gamemode' { Invoke-S13Gamemode $cfg $result }
			's15' { Invoke-S15 $cfg $result }
			's15b' { Invoke-S15 $cfg $result }
			's15c' { Invoke-S15 $cfg $result }
			's16a' { Invoke-S16a $cfg $result }
			's16b' { Invoke-S16b $cfg $result }
			's17' { Invoke-S17 $cfg $result }
			's18' { Invoke-S18 $cfg $result }
			's24a' { Invoke-S24a $cfg $result }
			's24b' { Invoke-S24b $cfg $result }
			's26b' { if ($Unified) { Invoke-UnifiedScenario -Legacy $cfg -LegacyPath $file.FullName -Result $result -LegacyRunner { Invoke-S26b $cfg $result } } else { Invoke-S26b $cfg $result } }
			's19' { Invoke-S19 $cfg $result }
			's20' { Invoke-S20 $cfg $result }
			's21' { Invoke-S21 $cfg $result }
			's21-nonop' { Invoke-S21 $cfg $result }
			's21-l2' { Invoke-S21 $cfg $result }
			's21-l4' { Invoke-S21 $cfg $result }
			's21-time' { Invoke-S21 $cfg $result }
			's24-tab' { Invoke-S24Tab $cfg $result }
			's22' { Invoke-S22 $cfg $result }
			'step30-light' { Invoke-Step30Light $cfg $result }
			's27a' { Invoke-S27a $cfg $result }
			's27b' { if ($Unified) { Invoke-UnifiedScenario -Legacy $cfg -LegacyPath $file.FullName -Result $result -LegacyRunner { Invoke-S27b $cfg $result } } else { Invoke-S27b $cfg $result } }
			's29' { Invoke-S29 $cfg $result }
			's30' { Invoke-S30 $cfg $result }
			's31' { Invoke-S31 $cfg $result }
			's32' { Invoke-S32 $cfg $result }
			's33' { Invoke-S33 $cfg $result }
			's59fall' { Invoke-S59fall $cfg $result }
			's63wear' { Invoke-S63wear $cfg $result }
			's64dmg' { Invoke-S64dmg $cfg $result }
			's34' { Invoke-S34 $cfg $result }
			's35' { Invoke-S35 $cfg $result }
			's36' { Invoke-S36 $cfg $result }
			's37' { Invoke-S37 $cfg $result }
			's46a' { Invoke-S46a $cfg $result }
			's46d' { Invoke-S46d $cfg $result }
			's47a' { Invoke-S47a $cfg $result }
			's47drop' { Invoke-S47drop $cfg $result }
			's47b' { Invoke-S47b $cfg $result }
			's48phys' { Invoke-S48phys $cfg $result }
			's48water' { Invoke-S48water $cfg $result }
			's48collide' { Invoke-S48collide $cfg $result }
			's48throw-q' { Invoke-S48throw $cfg $result 'q' }
			's48throw-all' { Invoke-S48throw $cfg $result 'all' }
			's48throw-move' { Invoke-S48throw $cfg $result 'move' }
			's48throw-death' { Invoke-S48throw $cfg $result 'death' }
			's48pickup' { Invoke-S48pickup $cfg $result }
			's48quickcraft' { Invoke-S48quickcraft $cfg $result }
			's48pickup2' { Invoke-S48pickup2 $cfg $result }
			's48merge' { Invoke-S48merge $cfg $result }
			's49vec' { Invoke-S49vec $cfg $result }
			's49fluid' { Invoke-S49fluid $cfg $result }
			's49soul' { Invoke-S49soul $cfg $result }
			's49window' { Invoke-S49window $cfg $result }
			's50vec' { Invoke-S50vec $cfg $result }
			's51drop' { Invoke-S51drop $cfg $result }
			's50' { Invoke-S50 $cfg $result }
			's54move' { Invoke-S54move $cfg $result }
			's54tick' { Invoke-S54tick $cfg $result }
			's51' { Invoke-S51 $cfg $result }
			's52' { Invoke-S52 $cfg $result }
			's53' { Invoke-S53 $cfg $result }
			's54' { Invoke-S54 $cfg $result }
			's55' { Invoke-S55 $cfg $result }
			's56' { Invoke-S56 $cfg $result }
			's57' { Invoke-S57 $cfg $result }
			's58' { Invoke-S58 $cfg $result }
			's67rt' { Invoke-S67rt $cfg $result }
			's76' { Invoke-S76 $cfg $result }

			default { throw "unknown scenario '$($cfg.id)'" }
		}
		Stop-ClientByName $cfg.playerA
		Stop-ClientByName $cfg.playerB
		Start-Sleep -Seconds 3
		Write-PerfBaseline -Scenario $cfg.id -Started $before -RunDir $RunDir
		# Step 27b: vanilla stores/refreshes the baseline, ours compares to it.
		if (-not $OursOnly -and (Test-GoldenCapable $cfg.id)) {
			$parts = Get-GoldenKeyForScenario $cfg.id
			if ($isVanilla) {
				# Step 30a: a vanilla run whose own checks failed is not a
				# reference. It used to be stored anyway, so a later ours run
				# compared against a broken baseline (s17 in
				# step30-live-r1: the client placed nothing and the artifact
				# recorded air). Refuse to record it and name the failing
				# checks instead.
				if ($result.failed) {
					$bad = @($result.checks | Where-Object { -not $_.pass } | Select-Object -First 5 |
						ForEach-Object { $_.name })
					$reason = "{0} check(s) failed: {1}" -f @($result.checks | Where-Object { -not $_.pass }).Count, ($bad -join '; ')
					Write-Host ("  golden: the vanilla baseline was not recorded ({0})" -f $reason)
					$script:s7Facts.Add(("golden {0}: not recorded ({1})" -f $cfg.id, $reason)) | Out-Null
				} else {
					$samplesName = Split-Path -Leaf (Get-GoldenArtifactPath $cfg.id $RunDir $traceDir)
					$cap = Invoke-GoldenCapture -ScenarioId $cfg.id -GoldenDir $GoldenDir -RunDir $RunDir `
						-TraceDir $traceDir -Target $Target -KeyParts $parts -SamplesName $samplesName -RefreshGolden:$RefreshGolden
					Write-Host ("  golden: {0} {1}" -f $cap.status, $cap.path)
					$script:s7Facts.Add(("golden {0}: {1} key={2}" -f $cfg.id, $cap.status, $parts.key)) | Out-Null
				}
			} else {
				$cmp = Invoke-GoldenCompare -ScenarioId $cfg.id -GoldenDir $GoldenDir -RunDir $RunDir `
					-TraceDir $traceDir -KeyParts $parts -Cases $Cases
				Write-Host ("  golden: {0} {1}" -f $cmp.status, $cmp.path)
				$script:s7Facts.Add(("golden {0}: {1} key={2} diffs={3}" -f $cfg.id, $cmp.status, $parts.key, @($cmp.diffs).Count)) | Out-Null
				foreach ($d in @($cmp.diffs)) { $script:s7Facts.Add("golden $($cfg.id): $d") | Out-Null }
				Add-Check $result ("golden: {0} matches the stored vanilla baseline" -f $cfg.id) `
					($cmp.status -eq 'hit' -and @($cmp.diffs).Count -eq 0) `
					("{0} {1} diff(s){2}" -f $cmp.status, @($cmp.diffs).Count,
						$(if (@($cmp.diffs).Count -gt 0) { ': ' + ((@($cmp.diffs) | Select-Object -First 8) -join ' | ') } else { '' }))
			}
		}
		$result.traces = @(Get-NewTraceFiles $traceDir $before | ForEach-Object { $_.Name })
		$allResults += $result
	}
} finally {
	if (-not $KeepStand) { Stop-Stand }
}

$allChecks = @($allResults | ForEach-Object { $_.checks })
# Assert vs INFO counts (Шаг 36a): only PASS/FAIL are real assertions.
$counts = [PSCustomObject]@{
	scenarios = @($allResults).Count
	asserts   = @($allChecks | Where-Object { $_.status -ne 'INFO' }).Count
	passed    = @($allChecks | Where-Object { $_.status -eq 'PASS' }).Count
	failed    = @($allChecks | Where-Object { $_.status -eq 'FAIL' }).Count
	info      = @($allChecks | Where-Object { $_.status -eq 'INFO' }).Count
}

$summary = [PSCustomObject]@{
	runDir    = $RunDir
	target    = $Target
	generated = (Get-Date).ToString('s')
	runStartedAt = $script:runStartedAt.ToString('o')
	durationSec = [Math]::Round(((Get-Date) - $script:runStartedAt).TotalSeconds, 1)
	worldAudit = Join-Path $RunDir 'world-audit.json'
	counts    = $counts
	schemaWarnings = @($script:scenarioWarnings)
	golden = [PSCustomObject]@{
		dir = $GoldenDir
		refresh = [bool]$RefreshGolden
		oursOnly = [bool]$OursOnly
		cases = @($Cases)
	}
	scenarios = $allResults
}
$summary | ConvertTo-Json -Depth 6 | Set-Content $summaryPath -Encoding utf8
$script:s7Facts | Set-Content $summaryTextPath -Encoding utf8
Write-Host "summary: $summaryTextPath"
Write-Host "summary: $summaryPath"
$failedCount = @($allResults | Where-Object { $_.failed }).Count
Write-Host ("{0} scenario(s) run, {1} with failed checks" -f $allResults.Count, $failedCount)
if ($failedCount -gt 0) { exit 1 }

