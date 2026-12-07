# tools/test-cleanup-data.ps1
#
# Verifies the path protection of tools/cleanup-data.ps1 (Шаг 44.0): a target
# path is accepted, and the never-delete paths (world template, golden,
# reports, a working world) plus a path outside both roots are refused.
# Runs the self-test in-process (no nested powershell) so the result is
# deterministic under run-all's redirected child process.
$ErrorActionPreference = 'Stop'
$cleanupScript = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'cleanup-data.ps1'
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
$global:CleanupSelfTestOk = $null
& $cleanupScript -SelfTest
if ($global:CleanupSelfTestOk -ne $true) {
	Write-Error 'cleanup-data self-test failed'
	exit 1
}
Write-Host 'test-cleanup-data: OK'
