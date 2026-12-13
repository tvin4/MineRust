# tools/test-check-repo-hygiene.ps1 - positive and negative examples for
# tools/check-repo-hygiene.ps1.
#
# Builds throwaway git repositories under the temp directory, stages one file
# per case, runs the checker in a child process and asserts the exit code and
# message. Nothing here touches the real repository.
#
# Usage:  .\tools\test-check-repo-hygiene.ps1
# Exit:   0 all cases pass, 1 a case failed.

[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$checker = Join-Path $PSScriptRoot 'check-repo-hygiene.ps1'
if (-not (Test-Path -LiteralPath $checker)) {
	throw "checker not found: $checker"
}

$tempBase = Join-Path ([System.IO.Path]::GetTempPath()) ('minerust-hygiene-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempBase | Out-Null
$script:failed = 0

function New-TestRepo {
	param([string]$Name)
	$dir = Join-Path $tempBase $Name
	New-Item -ItemType Directory -Path $dir | Out-Null
	& git -C $dir init -q
	& git -C $dir config user.email 'test@example.com'
	& git -C $dir config user.name 'test'
	return $dir
}

function Invoke-Check {
	param([string]$Root, [string]$AllowFile = '')
	$psExe = (Get-Process -Id $PID).Path
	$cli = @('-NoProfile')
	if ($env:OS -eq 'Windows_NT') { $cli += @('-ExecutionPolicy', 'Bypass') }
	$cli += @('-File', $checker, '-Root', $Root)
	if ($AllowFile) { $cli += @('-AllowFile', $AllowFile) }
	$out = (& $psExe @cli 2>&1 | Out-String)
	return [pscustomobject]@{ Exit = $LASTEXITCODE; Out = $out }
}

function Assert-Case {
	param([string]$Name, $Result, [int]$Want, [string]$Contains = '')
	$ok = ($Result.Exit -eq $Want)
	if ($ok -and $Contains) { $ok = $Result.Out.Contains($Contains) }
	if ($ok) {
		Write-Host ("PASS {0}" -f $Name)
	} else {
		Write-Host ("FAIL {0} (exit={1}, want={2}, contains='{3}')" -f $Name, $Result.Exit, $Want, $Contains)
		Write-Host $Result.Out
		$script:failed++
	}
}

try {
	# 1. clean repository: allowed text file.
	$d = New-TestRepo 'clean'
	Set-Content -LiteralPath (Join-Path $d 'good.txt') -Value 'hello'
	& git -C $d add -A
	Assert-Case 'clean repository passes' (Invoke-Check $d) 0 'repo hygiene: OK'

	# 2. forbidden extension.
	$d = New-TestRepo 'ext'
	[System.IO.File]::WriteAllBytes((Join-Path $d 'game.jar'), [byte[]](1, 2, 3))
	& git -C $d add -A
	Assert-Case 'forbidden extension fails' (Invoke-Check $d) 1 'extension:'

	# 3. oversized file (txt is not a forbidden extension, so this is size only).
	$d = New-TestRepo 'big'
	[System.IO.File]::WriteAllBytes((Join-Path $d 'big.txt'), [byte[]]::new(1150000))
	& git -C $d add -A
	Assert-Case 'oversized file fails' (Invoke-Check $d) 1 'size:'

	# 4. secret pattern.
	$d = New-TestRepo 'secret'
	Set-Content -LiteralPath (Join-Path $d 'leak.rs') -Value 'const TOKEN: &str = "ghp_0123456789abcdefghij0123456789";'
	& git -C $d add -A
	Assert-Case 'secret pattern fails' (Invoke-Check $d) 1 'secret:'

	# 5. forbidden directory.
	$d = New-TestRepo 'dir'
	New-Item -ItemType Directory -Path (Join-Path $d 'reports') | Out-Null
	Set-Content -LiteralPath (Join-Path $d 'reports/blocks.json') -Value '{}'
	& git -C $d add -A
	Assert-Case 'forbidden directory fails' (Invoke-Check $d) 1 'directory:'

	# 5b. a nested `docs/reports/` is allowed (the step reports live there; the
	# root-only match must not flag it).
	$d = New-TestRepo 'docsreports'
	New-Item -ItemType Directory -Path (Join-Path $d 'docs/reports') | Out-Null
	Set-Content -LiteralPath (Join-Path $d 'docs/reports/step-99.md') -Value '# report'
	& git -C $d add -A
	Assert-Case 'nested docs/reports passes' (Invoke-Check $d) 0 'repo hygiene: OK'

	# 6. local server config.
	$d = New-TestRepo 'config'
	Set-Content -LiteralPath (Join-Path $d 'server.toml') -Value 'listen = "0.0.0.0:25565"'
	& git -C $d add -A
	Assert-Case 'root server.toml fails' (Invoke-Check $d) 1 'config:'

	# 7. allowlist exception permits an otherwise-forbidden extension.
	$d = New-TestRepo 'allow'
	New-Item -ItemType Directory -Path (Join-Path $d 'assets') | Out-Null
	[System.IO.File]::WriteAllBytes((Join-Path $d 'assets/logo.png'), [byte[]](137, 80, 78, 71))
	& git -C $d add -A
	$allow = Join-Path $tempBase 'allow.json'
	Set-Content -LiteralPath $allow -Value '{ "paths": ["^assets/logo\\.png$"], "extensions": [] }'
	Assert-Case 'allowlisted path passes' (Invoke-Check $d $allow) 0 'repo hygiene: OK'

	# 8. `* .java` (vanilla source) is a forbidden extension (Шаг 66b).
	$d = New-TestRepo 'javasrc'
	Set-Content -LiteralPath (Join-Path $d 'Block.java') -Value 'class Block {}'
	& git -C $d add -A
	Assert-Case 'java source fails' (Invoke-Check $d) 1 'extension:'

	# 9. a root `vanilla-src/` directory is forbidden (Шаг 66b).
	$d = New-TestRepo 'vanillasrc'
	New-Item -ItemType Directory -Path (Join-Path $d 'vanilla-src') | Out-Null
	Set-Content -LiteralPath (Join-Path $d 'vanilla-src/readme.txt') -Value 'local only'
	& git -C $d add -A
	Assert-Case 'vanilla-src directory fails' (Invoke-Check $d) 1 'directory:'
} finally {
	Remove-Item -LiteralPath $tempBase -Recurse -Force -ErrorAction SilentlyContinue
}

if ($script:failed -gt 0) {
	Write-Host ("repo hygiene test: FAIL ({0} case(s))" -f $script:failed)
	exit 1
}
Write-Host 'repo hygiene test: OK'
exit 0