# tools/testclient/probe-oracle.ps1 - one command series on the vanilla stand for
# the world-state oracle (Шаг 76b/76e).
#
# Starts the owner's vanilla server jar in $VanillaDir, waits for "Done (",
# optionally copies a base world into `$VanillaDir\world` first, writes a short
# series of console commands (forceload, setblock, fill, tick freeze/step,
# save-all flush) and stops it. The caller snapshots the world with
# `world-snapshot` after the flush and diffs the files.
#
# Storage policy (class B, research data): the run directory and its world copy
# live under %MINERUST_DATA%; the world is written by the vanilla server
# itself. Nothing is written into the repository.
#
# Usage:
#   powershell -File tools/testclient/probe-oracle.ps1 -VanillaDir <dir> -WorldSource <template> -Series blocks
#   powershell -File tools/testclient/probe-oracle.ps1 -VanillaDir <dir> -Series none
[CmdletBinding()]
param(
	[string]$VanillaDir = 'E:\MineRust-data\vanilla',
	[string]$Jar = '',
	[string]$WorldSource = '',
	[ValidateSet('none', 'blocks', 'shapes')]
	[string]$Series = 'blocks',
	[int]$TimeoutSec = 180
)
$ErrorActionPreference = 'Stop'
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

$jar = if ($Jar) { $Jar } else {
	$candidates = @(
		(Join-Path $env:MINERUST_DATA 'server.jar'),
		(Get-ChildItem -LiteralPath (Join-Path $VanillaDir 'versions') -Recurse -File -Filter 'server-*.jar' -ErrorAction SilentlyContinue |
			Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName)
	) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
	$candidates | Select-Object -First 1
}
if (-not $jar) { throw "no server jar under $VanillaDir" }

if ($WorldSource) {
	if (-not (Test-Path -LiteralPath $WorldSource)) { throw "no base world at $WorldSource" }
	$target = Join-Path $VanillaDir 'world'
	if (Test-Path -LiteralPath $target) { Remove-Item -LiteralPath $target -Recurse -Force }
	& robocopy $WorldSource $target /E /NFL /NDL /NJH /NJS /NP | Out-Null
	if ($LASTEXITCODE -ge 8) { throw "robocopy failed with $LASTEXITCODE" }
	Write-Host ("probe-oracle: base world copied from {0}" -f $WorldSource)
}
$log = Join-Path (Join-Path $VanillaDir 'logs') 'latest.log'
if (-not (Test-Path (Join-Path $VanillaDir 'logs'))) { New-Item -ItemType Directory -Path (Join-Path $VanillaDir 'logs') | Out-Null }
if (Test-Path -LiteralPath $log) { Remove-Item -LiteralPath $log -Force -ErrorAction SilentlyContinue }

$info = New-Object System.Diagnostics.ProcessStartInfo
$info.FileName = 'java'
$info.Arguments = "-Xmx1G -jar `"$jar`" nogui"
$info.WorkingDirectory = $VanillaDir
$info.UseShellExecute = $false
$info.RedirectStandardInput = $true
$info.RedirectStandardOutput = $true
$info.RedirectStandardError = $true
$process = New-Object System.Diagnostics.Process
$process.StartInfo = $info
if (-not $process.Start()) { throw 'could not start the vanilla server' }
$process.BeginOutputReadLine()
$process.BeginErrorReadLine()
try {
	$deadline = (Get-Date).AddSeconds($TimeoutSec)
	$ready = $false
	while ((Get-Date) -lt $deadline) {
		if ((Test-Path -LiteralPath $log) -and
			(Select-String -Path $log -Pattern 'Done \(' -Quiet -ErrorAction SilentlyContinue)) {
			$ready = $true
			break
		}
		if ($process.HasExited) { throw "vanilla exited during startup (code $($process.ExitCode))" }
		Start-Sleep -Milliseconds 300
	}
	if (-not $ready) { throw "vanilla did not report Done within $TimeoutSec s" }

	# Random ticks off: the oracle compares the command series, not the grass
	# the vanilla world would decay while the server runs (Шаг 77c).
	$commands = @('forceload add 96 -60 128 -40', 'gamerule random_tick_speed 0')
	if ($Series -eq 'blocks') {
		$commands += @(
			'setblock 100 210 -50 minecraft:stone',
			'fill 102 210 -50 105 210 -50 minecraft:oak_planks',
			'tick freeze',
			'tick step 2'
		)
	}
	if ($Series -eq 'shapes') {
		$commands += @(
			'setblock 100 210 -50 minecraft:stone',
			'fill 102 210 -50 105 210 -50 minecraft:oak_planks',
			'setblock 106 210 -50 minecraft:oak_fence',
			'setblock 107 210 -50 minecraft:oak_fence',
			'setblock 108 210 -50 minecraft:oak_fence_gate[facing=north]',
			'setblock 109 210 -50 minecraft:oak_stairs[facing=east,half=bottom]',
			'setblock 110 210 -50 minecraft:oak_stairs[facing=west,half=bottom]',
			'tick freeze',
			'tick step 2'
		)
	}
	$commands += 'save-all flush'
	foreach ($command in $commands) {
		$process.StandardInput.WriteLine($command)
		$process.StandardInput.Flush()
		Start-Sleep -Milliseconds 400
	}
	Start-Sleep -Seconds 2
	$process.StandardInput.WriteLine('stop')
	$process.StandardInput.Flush()
	if (-not $process.WaitForExit(120000)) {
		$process.Kill()
		throw 'vanilla did not stop within 120 s'
	}
	Write-Host ("probe-oracle: series={0} done, log {1}" -f $Series, $log)
} finally {
	if (-not $process.HasExited) { $process.Kill() }
}