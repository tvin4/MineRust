# tools/vanilla-src.ps1 - decompile the owner's game jars into
# %MINERUST_DATA%\vanilla-src (Шаг 66a).
#
# The vanilla sources are a LOCAL source of RULES only (owner decision,
# 13.12.2026): conditions, formulas, constants, order and edge cases may be
# read there, but no fragment, `.java` file or long vanilla-identifier sequence
# ever enters the repository, the documents, a commit or the chat. The result is
# confirmed by the oracle/golden/traces; a rule taken from the code without such
# confirmation is marked `unverified` (see AGENTS.md, WORKFLOW.md, SOURCES.md).
#
# Storage policy (class C once it exists, research data; class B while absent):
# `vanilla-src` is generated on demand and lives under $env:MINERUST_DATA
# (never in the repository; `.gitignore` and `check-repo-hygiene.ps1` reject it
# in the index). It is never deleted automatically; removing it is the owner's
# decision.
#
# The decompiler is NOT bundled and this script NEVER downloads one. It first
# looks for a local jar; without one it stops and names what to install:
#   * Vineflower (Apache-2.0) - https://github.com/Vineflower/vineflower/releases
#   * CFR (MIT)              - https://www.benf.org/other/cfr/
#
# Usage:
#   powershell -File tools/vanilla-src.ps1                         # report what is missing
#   powershell -File tools/vanilla-src.ps1 -Decompiler <jar>       # decompile
#   powershell -File tools/vanilla-src.ps1 -Decompiler <jar> -ClientJar <jar>
[CmdletBinding()]
param(
	[string]$ServerJar = '',
	[string]$ClientJar = '',
	[string]$Decompiler = '',
	[string]$Out = ''
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem | Out-Null

if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $ServerJar) { $ServerJar = Join-Path $env:MINERUST_DATA 'server.jar' }
if (-not $Out) { $Out = Join-Path $env:MINERUST_DATA 'vanilla-src' }

function Find-Decompiler {
	param([string]$Explicit)
	if ($Explicit) { if (Test-Path -LiteralPath $Explicit) { return $Explicit } else { return $null } }
	if ($env:MINERUST_VANILLA_DECOMPILER -and (Test-Path -LiteralPath $env:MINERUST_VANILLA_DECOMPILER)) {
		return $env:MINERUST_VANILLA_DECOMPILER
	}
	$hit = Get-ChildItem -LiteralPath $env:MINERUST_DATA -Recurse -File -Filter '*.jar' -ErrorAction SilentlyContinue |
		Where-Object { $_.Name -match 'vineflower|quiltflower|cfr|fernflower|procyon' } |
		Select-Object -First 1
	if ($hit) { return $hit.FullName }
	return $null
}

$decompilerJar = Find-Decompiler -Explicit $Decompiler
if (-not $decompilerJar) {
	Write-Host 'vanilla-src: no offline decompiler found; nothing was downloaded.'
	Write-Host '  install one (open licence), then re-run with -Decompiler <jar>:'
	Write-Host '    * Vineflower (Apache-2.0): https://github.com/Vineflower/vineflower/releases'
	Write-Host '    * CFR (MIT):               https://www.benf.org/other/cfr/'
	Write-Host ("  expected output directory: {0}" -f $Out)
	exit 3
}

if (-not (Test-Path -LiteralPath $ServerJar)) { throw "server jar not found: $ServerJar" }

function Expand-BundlerJar {
	param([string]$Jar, [string]$TempDir)
	# A Mojang bundler carries the real server jar under META-INF/versions/*/.
	New-Item -ItemType Directory -Path $TempDir -Force | Out-Null
	$zip = [System.IO.Compression.ZipFile]::OpenRead($Jar)
	try {
		$inner = $zip.Entries | Where-Object { $_.FullName -match '^META-INF/versions/.*/server-.*\.jar$' } |
			Sort-Object Length -Descending | Select-Object -First 1
		if (-not $inner) { return $Jar }
		$dest = Join-Path $TempDir 'server-inner.jar'
		[System.IO.Compression.ZipFileExtensions]::ExtractToFile($inner, $dest, $true)
		return $dest
	} finally { $zip.Dispose() }
}

$java = (Get-Command java -ErrorAction SilentlyContinue).Source
if (-not $java) { throw 'java not found on PATH; install a JDK to run the decompiler' }

New-Item -ItemType Directory -Path $Out -Force | Out-Null
$temp = Join-Path ([IO.Path]::GetTempPath()) ('minerust-vanilla-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp -Force | Out-Null
try {
	$realServer = Expand-BundlerJar -Jar $ServerJar -TempDir $temp
	Write-Host ("vanilla-src: decompiling {0} -> {1}" -f $realServer, $Out)
	& $java -jar $decompilerJar $realServer $Out
	if ($LASTEXITCODE -ne 0) { throw "decompiler failed on the server jar (code $LASTEXITCODE)" }
	if ($ClientJar) {
		if (-not (Test-Path -LiteralPath $ClientJar)) { throw "client jar not found: $ClientJar" }
		$clientOut = Join-Path $Out 'client'
		New-Item -ItemType Directory -Path $clientOut -Force | Out-Null
		& $java -jar $decompilerJar $ClientJar $clientOut
		if ($LASTEXITCODE -ne 0) { throw "decompiler failed on the client jar (code $LASTEXITCODE)" }
	}
} finally {
	Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}
# The search index: every decompiled source path, sorted. `rg` searches the
# directory itself; the index makes the tree browsable without a walk.
$index = Join-Path $env:MINERUST_DATA 'vanilla-src.index.txt'
Get-ChildItem -LiteralPath $Out -Recurse -File -Filter '*.java' -ErrorAction SilentlyContinue |
	ForEach-Object { $_.FullName.Substring($Out.Length).TrimStart('\', '/') } |
	Sort-Object | Set-Content -LiteralPath $index -Encoding utf8
Write-Host ("vanilla-src: index -> {0}" -f $index)
Write-Host ("vanilla-src: done -> {0} (local only; never commit it)" -f $Out)