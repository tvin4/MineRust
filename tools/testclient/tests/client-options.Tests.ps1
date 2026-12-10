# Plain PowerShell checks for tools/testclient/client-options.ps1 (step 49a).
# No Pester: the runner tests use the same throw-on-failure style.
# Run: powershell -NoProfile -File tools\testclient\tests\client-options.Tests.ps1
$ErrorActionPreference = 'Stop'

$toolDir = Split-Path -Parent $PSScriptRoot
. (Join-Path $toolDir 'client-options.ps1')

function Assert-Equal {
	param($Actual, $Expected, [string]$What)
	if ($Actual -ne $Expected) {
		throw "$What`: got '$Actual' want '$Expected'"
	}
}

$root = Join-Path ([IO.Path]::GetTempPath()) ('minerust-options-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
try {
	# 1. Fresh file: created with both keys, no BOM.
	$p1 = Join-Path $root 'fresh\options.txt'
	$null = Set-ClientOptions -Path $p1 -Quiet
	$t1 = [IO.File]::ReadAllText($p1)
	if ($t1 -notmatch '(?m)^soundCategory_master:0\.2\r?$') { throw 'fresh master 0.2 missing' }
	if ($t1 -notmatch '(?m)^soundCategory_music:0\.0\r?$') { throw 'fresh music 0.0 missing' }
	$bytes = [IO.File]::ReadAllBytes($p1)
	if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
		throw 'options.txt must not start with a UTF-8 BOM'
	}

	# 2. Existing other keys survive; old values are replaced, not duplicated.
	$p2 = Join-Path $root 'existing\options.txt'
	New-Item -ItemType Directory -Path (Split-Path -Parent $p2) | Out-Null
	$src = @(
		'version:5023'
		'renderDistance:12'
		'simulationDistance:8'
		'lang:ru_ru'
		'soundCategory_master:1.0'
		'soundCategory_music:1.0'
		'pauseOnLostFocus:false'
	) -join "`r`n"
	[IO.File]::WriteAllText($p2, $src + "`r`n")
	$null = Set-ClientOptions -Path $p2 -MasterVolume 0.35 -MusicVolume 0.05 -Quiet
	$t2 = [IO.File]::ReadAllText($p2)
	foreach ($k in @('renderDistance:12', 'simulationDistance:8', 'lang:ru_ru', 'pauseOnLostFocus:false')) {
		if ($t2 -notmatch ('(?m)^' + [regex]::Escape($k) + '\r?$')) { throw "existing key lost: $k" }
	}
	if ($t2 -notmatch '(?m)^soundCategory_master:0\.35\r?$') { throw 'existing master not updated' }
	if ($t2 -notmatch '(?m)^soundCategory_music:0\.05\r?$') { throw 'existing music not updated' }
	Assert-Equal ([regex]::Matches($t2, '(?m)^soundCategory_master:').Count) 1 'master duplicate'
	Assert-Equal ([regex]::Matches($t2, '(?m)^soundCategory_music:').Count) 1 'music duplicate'

	# 3. Missing keys are appended and the other lines are untouched.
	$p3 = Join-Path $root 'append\options.txt'
	New-Item -ItemType Directory -Path (Split-Path -Parent $p3) | Out-Null
	[IO.File]::WriteAllText($p3, "renderDistance:10`nsoundCategory_master:0.9`n")
	$null = Set-ClientOptions -Path $p3 -MasterVolume 0.2 -MusicVolume 0.0 -Quiet
	$t3 = [IO.File]::ReadAllText($p3)
	if ($t3 -notmatch '(?m)^renderDistance:10\r?$') { throw 'append lost renderDistance' }
	if ($t3 -notmatch '(?m)^soundCategory_music:0\.0\r?$') { throw 'append music missing' }
	Assert-Equal ([regex]::Matches($t3, '(?m)^soundCategory_master:').Count) 1 'append master duplicate'

	# 4. Environment overrides are used when parameters are absent.
	$p4 = Join-Path $root 'env\options.txt'
	$oldM = $env:MINERUST_MASTER_VOLUME
	$oldU = $env:MINERUST_MUSIC_VOLUME
	try {
		$env:MINERUST_MASTER_VOLUME = '0.4'
		$env:MINERUST_MUSIC_VOLUME = '0.1'
		$null = Set-ClientOptions -Path $p4 -Quiet
		$t4 = [IO.File]::ReadAllText($p4)
		if ($t4 -notmatch '(?m)^soundCategory_master:0\.4\r?$') { throw 'env master 0.4 missing' }
		if ($t4 -notmatch '(?m)^soundCategory_music:0\.1\r?$') { throw 'env music 0.1 missing' }
	} finally {
		$env:MINERUST_MASTER_VOLUME = $oldM
		$env:MINERUST_MUSIC_VOLUME = $oldU
	}

	# 5. Invalid parameters throw.
	foreach ($bad in @(-0.1, 1.1, [double]::NaN)) {
		$threw = $false
		try { $null = Set-ClientOptions -Path (Join-Path $root 'bad\options.txt') -MasterVolume $bad -Quiet }
		catch { $threw = $true }
		if (-not $threw) { throw "invalid MasterVolume $bad was accepted" }
	}

	# 6. Invalid environment value throws.
	$p6 = Join-Path $root 'badenv\options.txt'
	try {
		$env:MINERUST_MASTER_VOLUME = 'loud'
		$threw = $false
		try { $null = Set-ClientOptions -Path $p6 -Quiet } catch { $threw = $true }
		if (-not $threw) { throw 'invalid MINERUST_MASTER_VOLUME was accepted' }
	} finally {
		$env:MINERUST_MASTER_VOLUME = $null
	}

	# 7. Newline style is preserved (LF stays LF).
	$p7 = Join-Path $root 'lf\options.txt'
	New-Item -ItemType Directory -Path (Split-Path -Parent $p7) | Out-Null
	[IO.File]::WriteAllText($p7, "renderDistance:10`n")
	$null = Set-ClientOptions -Path $p7 -Quiet
	$t7 = [IO.File]::ReadAllText($p7)
	if ($t7.Contains("`r`n")) { throw 'LF file gained CRLF' }

	# 8. Formatting: 0 -> 0.0, 1 -> 1.0, 0.25 -> 0.25.
	$p8 = Join-Path $root 'fmt\options.txt'
	$null = Set-ClientOptions -Path $p8 -MasterVolume 0 -MusicVolume 0.25 -Quiet
	$t8 = [IO.File]::ReadAllText($p8)
	if ($t8 -notmatch '(?m)^soundCategory_master:0\.0\r?$') { throw 'zero master not formatted 0.0' }
	if ($t8 -notmatch '(?m)^soundCategory_music:0\.25\r?$') { throw 'music 0.25 not preserved' }

	Write-Host 'client-options tests: OK'
} finally {
	Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}