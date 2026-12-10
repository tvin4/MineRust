# tools/generate-loot-tables.ps1
#
# Extracts every `data/minecraft/loot_table/**/*.json` from the owner's real
# server jar into one report outside the repository
# (%MINERUST_DATA%\reports\loot_tables.json). Loot tables are data (the
# datapack), not code: the drop table of a block is read from here, never
# guessed. Nothing is copied into the repository.
#
# Usage:
#   powershell -File tools/generate-loot-tables.ps1
#   powershell -File tools/generate-loot-tables.ps1 -ServerJar <path> -Out <path>
#
# Retention (AGENTS.md, step 44.0): %MINERUST_DATA%\reports\loot_tables.json is
# class C — never deleted by tools/cleanup-data.ps1 (reports hold generated data
# the server needs). The script writes only that one file; it reads the owner's
# server jar and copies nothing into the repository. Re-run this script (or
# tools/generate-recipes.ps1 -Refresh) after a game update to regenerate it.
[CmdletBinding()]
param(
	[string]$ServerJar = '',
	[string]$Out = ''
)
$ErrorActionPreference = 'Stop'

if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $ServerJar) { $ServerJar = Join-Path $env:MINERUST_DATA 'server.jar' }
if (-not $Out) { $Out = Join-Path (Join-Path $env:MINERUST_DATA 'reports') 'loot_tables.json' }

Add-Type -AssemblyName System.IO.Compression.FileSystem

function Resolve-RealServerJar {
	param([string]$Path)
	$roots = @((Split-Path -Parent $Path), $env:MINERUST_DATA, (Join-Path $env:MINERUST_DATA 'vanilla'))
	foreach ($root in $roots) {
		$versionsDir = Join-Path $root 'versions'
		if (-not (Test-Path -LiteralPath $versionsDir)) { continue }
		$candidate = Get-ChildItem -LiteralPath $versionsDir -Recurse -File -Filter 'server-*.jar' |
			Sort-Object Length -Descending | Select-Object -First 1
		if ($candidate) { return $candidate.FullName }
	}
	return $Path
}

$realJar = Resolve-RealServerJar $ServerJar
Write-Host "loot: reading $realJar"

$zip = [System.IO.Compression.ZipFile]::OpenRead($realJar)
try {
	$sb = New-Object System.Text.StringBuilder
	[void]$sb.Append('{"source":"data/minecraft/loot_table/*.json from ')
	[void]$sb.Append([IO.Path]::GetFileName($realJar))
	[void]$sb.Append('","lootTables":{')
	$first = $true
	$count = 0
	foreach ($entry in $zip.Entries) {
		if ($entry.FullName -notmatch '^data/minecraft/loot_table/(.+)\.json$') { continue }
		$key = 'minecraft:' + $Matches[1]
		$reader = New-Object System.IO.StreamReader($entry.Open())
		try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
		if (-not $first) { [void]$sb.Append(',') }
		$first = $false
		[void]$sb.Append('"' + $key + '":' + $text)
		$count++
	}
	[void]$sb.Append('}}')
	[IO.File]::WriteAllText($Out, $sb.ToString(), (New-Object Text.UTF8Encoding($false)))
	Write-Host "loot: wrote $count tables to $Out"
} finally {
	$zip.Dispose()
}