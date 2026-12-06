# tools/deslop - run the deslop-please architecture linter (step 27d).
#
# Informational only: prints module-cycle / tangle / field-leak /
# shallow-module / wide-directory / long-file findings and always exits 0.
# The checked-in baseline in tools/deslop-allow.json suppresses *existing*
# debt, so a run only surfaces new findings. -RefreshAllow re-snapshots it.
#
# The binary is not vendored (MIT, built from crates.io). Install it with
#   cargo install deslop-please --version 0.2.0 --locked --root <dir>
# and expose it through $env:DESLOP_PLEASE or PATH. The release page ships no
# Windows asset, so a source build is the supported path on this host.
param(
	[switch]$RefreshAllow,
	[string]$Crate,
	[switch]$Json
)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$allow = Join-Path $PSScriptRoot 'deslop-allow.json'

$exe = $env:DESLOP_PLEASE
if (-not $exe) {
	$local = "$env:MINERUST_DATA\deslop\bin\deslop-please.exe"
	if (Test-Path $local) {
		$exe = $local
	}
}
if (-not $exe) {
	$command = Get-Command deslop-please -ErrorAction SilentlyContinue
	if ($command) { $exe = $command.Source }
}
if (-not $exe) {
	Write-Warning ('deslop-please not found (set $env:DESLOP_PLEASE or PATH); ' +
		'build it with: cargo install deslop-please --version 0.2.0 --locked')
	exit 0
}

$arguments = @('--lang', 'rust')
if ($Crate) { $arguments += $Crate }
if ($RefreshAllow) {
	$arguments += @('--update-allow', $allow)
} else {
	$arguments += @('--allow', $allow)
	if ($Json) { $arguments += '--json' }
}

Push-Location $root
try {
	& $exe @arguments
	$code = $LASTEXITCODE
} finally {
	Pop-Location
}

Write-Host "deslop-please: informational only (tool exit $code is not enforced)."
exit 0