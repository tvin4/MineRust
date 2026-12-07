# tools/generate-recipes.ps1
#
# Extracts the recipe and item-tag data packs from the owner's server jar into
# one report outside the repository (reports/recipes.json). Recipes and item
# tags are *data* (the datapack), not code: the server must know the 2x2 recipes
# and the tag contents (e.g. #minecraft:planks) to match a crafting grid the
# same way vanilla does. Nothing is copied into the repository.
#
# The recipe JSON is embedded verbatim (this script does not parse it: some
# shaped recipes have both "I" and "i" keys, which PowerShell's case-insensitive
# ConvertFrom-Json rejects, and the Rust side has a case-sensitive JSON reader).
#
# Usage:
#   powershell -File tools/generate-recipes.ps1
#   powershell -File tools/generate-recipes.ps1 -ServerJar <path> -Out <path>
[CmdletBinding()]
param(
	[string]$ServerJar = '',
	[string]$Out = ''
)
$ErrorActionPreference = 'Stop'

if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $ServerJar) { $ServerJar = Join-Path $env:MINERUST_DATA 'server.jar' }
if (-not $Out) { $Out = Join-Path (Join-Path $env:MINERUST_DATA 'reports') 'recipes.json' }

Add-Type -AssemblyName System.IO.Compression.FileSystem

# Resolve a bootstrapper to the real server jar in versions/ (the bootstrapper
# only carries version.json + libraries).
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
Write-Host "recipes: reading $realJar"

$zip = [System.IO.Compression.ZipFile]::OpenRead($realJar)
try {
	$sb = New-Object System.Text.StringBuilder
	[void]$sb.Append('{"source":"data/minecraft/recipe/*.json and data/minecraft/tags/item/*.json from ')
	[void]$sb.Append([IO.Path]::GetFileName($realJar))
	[void]$sb.Append('"')
	$recipeCount = 0
	$tagCount = 0
	[void]$sb.Append(',"recipes":{')
	$first = $true
	foreach ($entry in $zip.Entries) {
		if ($entry.FullName -notmatch '^data/minecraft/recipe/(.+)\.json$') { continue }
		$key = 'minecraft:' + $Matches[1]
		$reader = New-Object System.IO.StreamReader($entry.Open())
		try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
		if (-not $first) { [void]$sb.Append(',') }
		$first = $false
		[void]$sb.Append('"' + $key + '":' + $text)
		$recipeCount++
	}
	[void]$sb.Append('},"tags":{')
	$first = $true
	foreach ($entry in $zip.Entries) {
		if ($entry.FullName -notmatch '^data/minecraft/tags/item/(.+)\.json$') { continue }
		$key = 'minecraft:' + $Matches[1]
		$reader = New-Object System.IO.StreamReader($entry.Open())
		try { $text = $reader.ReadToEnd() } finally { $reader.Dispose() }
		if (-not $first) { [void]$sb.Append(',') }
		$first = $false
		[void]$sb.Append('"' + $key + '":' + $text)
		$tagCount++
	}
	[void]$sb.Append('}}')
} finally {
	$zip.Dispose()
}

New-Item -ItemType Directory -Path (Split-Path -Parent $Out) -Force | Out-Null
[IO.File]::WriteAllText($Out, $sb.ToString(), (New-Object Text.UTF8Encoding($false)))
Write-Host ("recipes: {0} recipes, {1} item tags -> {2} ({3} bytes)" -f $recipeCount, $tagCount, $Out, (Get-Item $Out).Length)
