# tools/generate-block-tags.ps1
#
# Extracts the block tags from the owner's server jar into one report outside
# the repository (reports/block_tags.json). Block tags are *data* (the
# datapack), not code: which tool a block wants (`#minecraft:mineable/pickaxe`
# and friends) must come from the jar, not from a name heuristic.
#
# Storage policy: the report is regenerated from the jar on demand and lives
# under $env:MINERUST_DATA\reports (never committed). Nothing is copied into
# the repository; only the tag files' JSON text is embedded verbatim.
#
# Usage:
#   powershell -File tools/generate-block-tags.ps1
#   powershell -File tools/generate-block-tags.ps1 -ServerJar <path> -Out <path>
[CmdletBinding()]
param(
	[string]$ServerJar = '',
	[string]$Out = ''
)
$ErrorActionPreference = 'Stop'

if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $ServerJar) { $ServerJar = Join-Path $env:MINERUST_DATA 'server.jar' }
if (-not $Out) { $Out = Join-Path (Join-Path $env:MINERUST_DATA 'reports') 'block_tags.json' }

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
Write-Host "block tags: reading $realJar"

$zip = [System.IO.Compression.ZipFile]::OpenRead($realJar)
try {
	$sb = New-Object System.Text.StringBuilder
	[void]$sb.Append('{"source":"data/minecraft/tags/block/*.json from ')
	[void]$sb.Append([IO.Path]::GetFileName($realJar))
	[void]$sb.Append('","tags":{')
	$first = $true
	$count = 0
	foreach ($entry in $zip.Entries) {
		if ($entry.FullName -notmatch '^data/minecraft/tags/block/(.+)\.json$') { continue }
		$key = 'minecraft:' + $Matches[1]
		$reader = New-Object System.IO.StreamReader($entry.Open())
		try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
		if (-not $first) { [void]$sb.Append(',') }
		$first = $false
		[void]$sb.Append('"' + $key + '":' + $text)
		$count++
	}
	[void]$sb.Append('}}')
} finally {
	$zip.Dispose()
}

New-Item -ItemType Directory -Path (Split-Path -Parent $Out) -Force | Out-Null
[IO.File]::WriteAllText($Out, $sb.ToString(), (New-Object Text.UTF8Encoding($false)))
Write-Host ("block tags: {0} tag file(s) -> {1} ({2} bytes)" -f $count, $Out, (Get-Item $Out).Length)