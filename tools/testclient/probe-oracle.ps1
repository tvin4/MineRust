# tools/testclient/probe-oracle.ps1 - one command series on the vanilla stand for
# the world-state oracle (Шаг 76b).
#
# Starts the owner's vanilla server jar in $VanillaDir, waits for "Done (",
# writes a short series of console commands (forceload, setblock, fill,
# tick freeze/step, save-all flush) and stops it. The caller snapshots the
# world with `world-snapshot` before and after and diffs the two files.
#
# Storage policy (class B, research data): the world under $VanillaDir is
# written by the vanilla server itself (it is the living stand world); logs
# stay under its own `logs/`. Nothing is written into the repository.
#
# Usage:
#   powershell -File tools/testclient/probe-oracle.ps1
[CmdletBinding()]
param(
	[string]$VanillaDir = 'E:\MineRust-data\vanilla',
	[string]$Jar = '',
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
$log = Join-Path (Join-Path $VanillaDir 'logs') 'latest.log'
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

	$commands = @(
		'forceload add 96 -60 128 -40',
		'setblock 100 210 -50 minecraft:stone',
		'fill 102 210 -50 105 210 -50 minecraft:oak_planks',
		'setblock 100 210 -50 minecraft:dirt',
		'tick freeze',
		'tick step 5',
		'save-all flush'
	)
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
	Write-Host ("probe-oracle: series done, log {0}" -f $log)
} finally {
	if (-not $process.HasExited) { $process.Kill() }
}