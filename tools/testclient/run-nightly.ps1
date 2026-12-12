# tools/testclient/run-nightly.ps1 - the nightly run-all -Full (Шаг 62d).
#
# The owner's task: schedule this once a night with the Windows Task Scheduler
# and read <RunDir>\summary-all.md in the morning. It never deletes data; the
# usual run-all retention handles the old run directories.
#
# One-time registration (elevated PowerShell, paths are examples):
#   $here = 'E:\projects\MineRust\tools\testclient'
#   schtasks /Create /TN "MineRust nightly" /SC DAILY /ST 03:00 /RL HIGHEST ^
#     /TR "powershell -NoProfile -ExecutionPolicy Bypass -File $here\run-nightly.ps1"
# Dry-run the plan without starting anything:
#   powershell -NoProfile -ExecutionPolicy Bypass -File run-nightly.ps1 -DryRun
[CmdletBinding()]
param(
	[string]$RunDir = '',
	[switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $RunDir) {
	$RunDir = Join-Path (Join-Path $env:MINERUST_DATA 'autotests\run-all') `
		('nightly-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
}
$args = @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
	'-File', (Join-Path $here 'run-all.ps1'), '-Full', '-RunDir', $RunDir)
if ($DryRun) { $args += '-DryRun' }
Write-Host ("nightly: run-all -Full -> {0}" -f $RunDir)
& powershell.exe @args
$code = $LASTEXITCODE
Write-Host ("nightly: exit {0}; summary {1}" -f $code, (Join-Path $RunDir 'summary-all.md'))
exit $code