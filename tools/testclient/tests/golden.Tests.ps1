# Plain PowerShell checks for tools/testclient/golden.ps1 (step 27b).
# No Pester: the existing runner tests use the same throw-on-failure style.
# Run: powershell -NoProfile -File tools\testclient\tests\golden.Tests.ps1
$ErrorActionPreference = 'Stop'

$toolDir = Split-Path -Parent $PSScriptRoot
. (Join-Path $toolDir 'golden.ps1')

function Assert-Equal {
	param($Actual, $Expected, [string]$What)
	if ($Actual -ne $Expected) {
		throw "$What`: got '$Actual' want '$Expected'"
	}
}

# SHA-256 of the empty string (FIPS 180-4) is a fixed known vector.
Assert-Equal (Get-GoldenSha256Text '') `
	'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855' 'sha256 empty'

# Canonical JSON: object keys are sorted, numbers are invariant.
Assert-Equal (ConvertTo-GoldenStable ([ordered]@{ b = 1; a = 2 })) '{"a":2,"b":1}' 'stable sorts keys'
Assert-Equal (ConvertTo-GoldenStable @{ y = @(1, 2) }) '{"y":[1,2]}' 'stable array'
Assert-Equal (ConvertTo-GoldenStable $null) 'null' 'stable null'
Assert-Equal (ConvertTo-GoldenStable $true) 'true' 'stable bool'

# --- s26b: identical facts match, a changed state is a diff -----------------
$goldS26b = [PSCustomObject]@{
	facts = @(
		[PSCustomObject]@{ name = 'stone'; initial = @{ a = 'air' }; after1 = @{ a = 'stone' }; after2 = $null }
	)
}
$oursS26b = [PSCustomObject]@{
	facts = @(
		[PSCustomObject]@{ name = 'stone'; initial = @{ a = 'air' }; after1 = @{ a = 'stone' }; after2 = $null }
	)
}
Assert-Equal @(Compare-GoldenCases -ScenarioId 's26b' -GoldenSamples $goldS26b -OursSamples $oursS26b).Count 0 's26b identical'
$oursS26b.facts[0].after1 = @{ a = 'dirt' }
$diffs = @(Compare-GoldenCases -ScenarioId 's26b' -GoldenSamples $goldS26b -OursSamples $oursS26b)
Assert-Equal $diffs.Count 1 's26b changed state is one diff'
if ($diffs[0] -notmatch 'stone after1') { throw "s26b diff does not name the case: $($diffs[0])" }

# -Cases selects one case and ignores the rest.
$oursS26b.facts[0].after1 = @{ a = 'stone' }
$two = [PSCustomObject]@{ facts = @(
		[PSCustomObject]@{ name = 'stone'; initial = @{}; after1 = @{ a = 'stone' }; after2 = $null }
		[PSCustomObject]@{ name = 'slab'; initial = @{}; after1 = @{ a = 'nope' }; after2 = $null }
	) }
Assert-Equal @(Compare-GoldenCases -ScenarioId 's26b' -GoldenSamples $two -OursSamples $two -Cases @('stone')).Count 0 'Cases filter skips others'

# --- s22: the last sample per phase is the compared value -------------------
$goldS22 = @(
	[PSCustomObject]@{ phase = 'initial'; loadedChunks = 473 }
	[PSCustomObject]@{ phase = 'far'; loadedChunks = 399 }
)
$oursS22 = @(
	[PSCustomObject]@{ phase = 'initial'; loadedChunks = 473 }
	[PSCustomObject]@{ phase = 'far'; loadedChunks = 399 }
)
Assert-Equal @(Compare-GoldenCases -ScenarioId 's22' -GoldenSamples $goldS22 -OursSamples $oursS22).Count 0 's22 identical'
$oursS22[1].loadedChunks = 380
$diffs = @(Compare-GoldenCases -ScenarioId 's22' -GoldenSamples $goldS22 -OursSamples $oursS22)
Assert-Equal $diffs.Count 1 's22 changed chunk count is one diff'

# --- key determinism and sensitivity ---------------------------------------
$temp = Join-Path $env:TEMP ('golden-test-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp -Force | Out-Null
try {
	$scenario = Join-Path $temp 's.json'
	Set-Content -LiteralPath $scenario -Value '{"id":"s26b"}' -Encoding utf8
	$jar = Join-Path $temp 'server.jar'
	[IO.File]::WriteAllBytes($jar, [byte[]](1, 2, 3, 4))
	$level = Join-Path $temp 'level.dat'
	[IO.File]::WriteAllBytes($level, [byte[]](9, 8, 7))
	$props = Join-Path $temp 'server.properties'
	Set-Content -LiteralPath $props -Encoding utf8 -Value @(
		'#Mon Nov 30 01:11:56 MSK 2026'
		'difficulty=easy'
		'gamemode=survival'
		'max-players=20'
	)

	$a = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props
	$b = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props
	Assert-Equal $a.key $b.key 'key is deterministic'
	Assert-Equal $a.key.Length 64 'key is sha256 hex'

	# A comment-only change (the timestamp header) must not change the key.
	Set-Content -LiteralPath $props -Encoding utf8 -Value @(
		'#Tue Dec 01 09:00:00 MSK 2026'
		'difficulty=easy'
		'gamemode=survival'
		'max-players=20'
	)
	$c = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props
	Assert-Equal $a.key $c.key 'comment timestamp does not change the key'

	# A behavioural property change must change the key.
	Set-Content -LiteralPath $props -Encoding utf8 -Value @(
		'difficulty=hard'
		'gamemode=survival'
		'max-players=20'
	)
	$d = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props
	if ($a.key -eq $d.key) { throw 'difficulty change did not change the key' }

	# Gamerule profile change must change the key.
	$e = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props -Profile 'random_tick_speed=3'
	if ($d.key -eq $e.key) { throw 'gamerule profile change did not change the key' }

	# The actual game_rules.dat must be part of the key (Шаг 37a): a constant
	# is no longer trusted, so editing the file changes the key.
	$rules = Join-Path $temp 'game_rules.dat'
	Set-Content -LiteralPath $rules -Encoding utf8 -Value 'rules-v1'
	$f = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props -GameRulesPath $rules
	Set-Content -LiteralPath $rules -Encoding utf8 -Value 'rules-v2'
	$g = Get-GoldenKey -ScenarioPath $scenario -ServerJar $jar -WorldDir $temp -ServerProperties $props -GameRulesPath $rules
	if ($f.key -eq $g.key) { throw 'game_rules.dat change did not change the key' }

	# --- store round trip ---------------------------------------------------
	$goldenDir = Join-Path $temp 'golden'
	$samples = Join-Path $temp 'samples.json'
	Set-Content -LiteralPath $samples -Encoding utf8 -Value '{"facts":[]}'
	$meta = New-GoldenMeta -ScenarioId 's26b' -SamplesName 's26b-samples.json' -KeyParts $a -Target 'vanilla' -RunDir $temp
	$dir = Write-Golden $goldenDir 's26b' $a.key $samples $meta
	if (-not (Test-Path -LiteralPath (Join-Path $dir 'meta.json'))) { throw 'meta.json not written' }
	if (-not (Test-Path -LiteralPath (Join-Path $dir 'samples.json'))) { throw 'samples.json not copied' }
	$read = Read-Golden $goldenDir 's26b' $a.key
	if ($null -eq $read) { throw 'Read-Golden missed a just-written baseline' }
	Assert-Equal $read.meta.key $a.key 'meta key round trip'
	Assert-Equal @($read.samples.facts).Count 0 'samples round trip'
	if ($null -ne (Read-Golden $goldenDir 's26b' 'deadbeef')) { throw 'Read-Golden invented a baseline' }
} finally {
	Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host 'Golden baseline tests passed.'
