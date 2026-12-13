# tools/check-repo-hygiene.ps1 - fail if the git index contains files the
# repository must not carry.
#
# Checks (on the *index*, so it works before a commit):
#   * a tracked file larger than -MaxBytes (default 1 MiB);
#   * a forbidden binary/game/archive/decompiled-source extension (see
#     $script:ForbiddenExt; `.java` is banned — vanilla code stays in
#     `%MINERUST_DATA%\vanilla-src`, never in the repository);
#   * a forbidden directory segment at the repository root (reports/,
#     autotests/, golden/, clients/, save_dir/, target/, node_modules/,
#     graphify-out/, world-template/, vanilla-src/, specs/). The match is
#     anchored at the root, so `docs/reports/` (the step reports) is allowed;
#   * a root `server.toml` / `server-ops.toml`;
#   * a line matching a secret pattern (GitHub/AWS/Slack/private key/OpenAI).
#
# Exceptions live in tools/hygiene-allow.json: `paths` (regexes exempt from
# every check) and `extensions` (extensions removed from the forbidden list).
# Cross-platform: uses only git plumbing + PowerShell, no filesystem paths.
#
# Usage:
#   .\tools\check-repo-hygiene.ps1            # repo root, default allowlist
#   .\tools\check-repo-hygiene.ps1 -Root X -AllowFile Y
# Exit code: 0 clean, 1 violations found, 2 git/usage error.

[CmdletBinding()]
param(
	[string]$Root = '',
	[string]$AllowFile = '',
	[int64]$MaxBytes = 1MB
)

$ErrorActionPreference = 'Stop'

if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
if (-not (Test-Path -LiteralPath (Join-Path $Root '.git'))) {
	Write-Error "not a git repository: $Root"
	exit 2
}
if (-not $AllowFile) { $AllowFile = Join-Path $PSScriptRoot 'hygiene-allow.json' }

$allowPaths = @()
$allowExt = @()
if (Test-Path -LiteralPath $AllowFile) {
	try {
		$allow = Get-Content -LiteralPath $AllowFile -Raw | ConvertFrom-Json
		if ($null -ne $allow.paths) { $allowPaths = @($allow.paths) }
		if ($null -ne $allow.extensions) { $allowExt = @($allow.extensions) }
	} catch {
		Write-Error "cannot read allowlist ${AllowFile}: $_"
		exit 2
	}
}

function Test-AllowedPath {
	param([string]$Path)
	foreach ($pattern in $allowPaths) {
		if ($Path -match $pattern) { return $true }
	}
	return $false
}

# Extensions that must never be committed. Extend the allowlist instead of
# raising this list for a one-off binary.
$ForbiddenExt = @(
	'exe', 'dll', 'jar', 'zip', 'tar', 'gz', 'tgz', '7z', 'rar',
	'jsonl', 'mca', 'dat', 'nbt', 'pdb', 'class', 'so', 'dylib', 'bin',
	'java',
	'png', 'jpg', 'jpeg', 'gif', 'ico', 'mp3', 'ogg', 'wav', 'mp4',
	'woff', 'woff2'
) | Where-Object { $allowExt -notcontains $_ }

$ForbiddenDirs = '^(reports|autotests|golden|clients|save_dir|target|node_modules|graphify-out|world-template|vanilla-src|specs)(/|$)'
$ForbiddenRootFiles = '(^|/)server(-ops)?\.toml$'

$SecretPatterns = @(
	'ghp_[A-Za-z0-9]{20,}',
	'github_pat_[A-Za-z0-9_]{20,}',
	'gho_[A-Za-z0-9]{20,}',
	'AKIA[0-9A-Z]{16}',
	'-----BEGIN [A-Z ]*PRIVATE KEY-----',
	'xox[baprs]-[A-Za-z0-9-]{10,}',
	'sk-[A-Za-z0-9]{24,}'
)

# `git ls-files -s -z`: "mode hash stage<TAB>path<NUL>..." from the index.
$raw = & git -C $Root ls-files -s -z
if ($LASTEXITCODE -ne 0) {
	Write-Error "git ls-files failed in $Root"
	exit 2
}
$entries = New-Object System.Collections.Generic.List[object]
foreach ($record in ($raw -split "`0")) {
	if (-not $record) { continue }
	$tab = $record.IndexOf("`t")
	if ($tab -lt 0) { continue }
	$meta = $record.Substring(0, $tab)
	$path = $record.Substring($tab + 1)
	$fields = $meta -split ' '
	if ($fields.Count -lt 2) { continue }
	$entries.Add([pscustomobject]@{ Path = $path; Hash = $fields[1] })
}

# Blob sizes from the index (batch for speed).
$sizes = @{}
if ($entries.Count -gt 0) {
	$blobInput = ($entries | ForEach-Object { $_.Hash }) -join "`n"
	$output = @($blobInput | & git -C $Root cat-file --batch-check='%(objectsize)')
	if ($LASTEXITCODE -ne 0) {
		Write-Error "git cat-file failed in $Root"
		exit 2
	}
	for ($i = 0; $i -lt $entries.Count; $i++) {
		$sizes[$entries[$i].Path] = [int64]($output[$i].ToString().Trim())
	}
}

$violations = New-Object System.Collections.Generic.List[string]
foreach ($entry in $entries) {
	$path = $entry.Path
	if (Test-AllowedPath $path) { continue }
	$size = if ($sizes.ContainsKey($path)) { $sizes[$path] } else { 0 }
	if ($size -gt $MaxBytes) {
		$violations.Add(("size: {0} ({1} bytes > {2})" -f $path, $size, $MaxBytes))
	}
	$ext = [System.IO.Path]::GetExtension($path).TrimStart('.').ToLowerInvariant()
	if ($ext -and ($ForbiddenExt -contains $ext)) {
		$violations.Add(("extension: {0} (.{1})" -f $path, $ext))
	}
	if ($path -match $ForbiddenDirs) {
		$violations.Add(("directory: {0}" -f $path))
	}
	if ($path -match $ForbiddenRootFiles) {
		$violations.Add(("config: {0} (local server config must stay untracked)" -f $path))
	}
}

# Secret patterns over the index. `git grep --cached` exits 1 on no match.
$pattern = ($SecretPatterns -join '|')
$grep = $null
$prev = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$grep = & git -C $Root grep --cached -I -n -E $pattern -- . 2>$null
$ErrorActionPreference = $prev
if ($grep) {
	foreach ($line in @($grep)) {
		$path = ($line -split ':', 2)[0]
		if (Test-AllowedPath $path) { continue }
		$violations.Add(("secret: {0}" -f $line))
	}
}

if ($violations.Count -gt 0) {
	Write-Host ("repo hygiene: FAIL ({0} violation(s))" -f $violations.Count)
	foreach ($v in $violations) { Write-Host ("  {0}" -f $v) }
	exit 1
}

Write-Host ("repo hygiene: OK ({0} tracked files)" -f $entries.Count)
exit 0