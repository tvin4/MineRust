# tools/extract-light-fixture.ps1 - regenerate the step-30c light-mask fixture.
#
# The fixture (crates/parity/tests/fixtures/light_masks.json) holds numbers
# only: for a small set of chunks the four light masks and the two array
# counts, read from the owner's vanilla `level_chunk_with_light` recordings.
# The step-30c test (crates/parity/tests/light_mask_fixture.rs) rebuilds our
# wire light for the same chunks and compares against those numbers.
#
# The extraction itself is the Rust example `parity/examples/light_fixture.rs`
# (the trace decoder lives there); this script only points it at the default
# recordings under $env:MINERUST_DATA. Nothing here is game data for the repo:
# the vanilla traces stay the owner's files and are never committed.
#
# Usage:
#   .\extract-light-fixture.ps1                       # S22 r4, 24 chunks
#   .\extract-light-fixture.ps1 -Limit 32 -Trace a.jsonl,b.jsonl
[CmdletBinding()]
param(
	[int]$Limit = 24,
	[ValidateSet('debug', 'release')][string]$Profile = 'debug',
	[string]$Out = '',
	[string[]]$Trace = @()
)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
if (-not $Out) { $Out = Join-Path $repo 'crates\parity\tests\fixtures\light_masks.json' }
if ($Trace.Count -eq 0) {
	$Trace = @(
		"$env:MINERUST_DATA\autotests\step26a-vanilla-s22-r4\mcproxy\proxy-conn-1.jsonl"
	)
}
foreach ($path in $Trace) {
	if (-not (Test-Path -LiteralPath $path)) {
		throw "vanilla trace not found: $path (pass -Trace with your recording)"
	}
}

$releaseArg = if ($Profile -eq 'release') { @('--release') } else { @() }
Push-Location $repo
try {
	$args = @('run', '-q', '-p', 'parity') + $releaseArg + @(
		'--example', 'light_fixture', '--', $Out, '--limit', "$Limit"
	) + $Trace
	& cargo @args
	if ($LASTEXITCODE -ne 0) { throw "light_fixture example failed ($LASTEXITCODE)" }
} finally {
	Pop-Location
}
Write-Host "light fixture: $Out (limit $Limit, $($Trace.Count) trace(s))"
