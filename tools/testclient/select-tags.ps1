# tools/testclient/select-tags.ps1 - map a git diff to scenario tags (Шаг 62b).
#
# The impact map (impact-map.json) lists repo-relative code prefixes and the
# schema:2 scenario tags they touch. Without -Paths the script diffs the working
# tree (and the index) against -Base, so a run can be selected from what was
# actually edited:
#
#   powershell tools\testclient\select-tags.ps1                 # tags for HEAD diff
#   powershell tools\testclient\run-all.ps1 -Tags auto         # same, wired in
#   powershell tools\testclient\select-tags.ps1 -Paths a.rs,b.rs
#   powershell tools\testclient\select-tags.ps1 -SelfTest
#
# It prints a comma-separated tag list (possibly empty). It never edits files.
[CmdletBinding()]
param(
	[string[]]$Paths = @(),
	[string]$Base = 'HEAD',
	[switch]$SelfTest
)

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = (Resolve-Path (Join-Path $here '..\..')).Path
$mapPath = Join-Path $here 'impact-map.json'
if (-not (Test-Path -LiteralPath $mapPath)) { throw "impact map not found: $mapPath" }
$map = Get-Content -LiteralPath $mapPath -Raw | ConvertFrom-Json

function Get-TagsForPath {
	param([string]$Path)
	$p = $Path.Replace('\', '/')
	$tags = @()
	foreach ($rule in @($map.rules)) {
		if ($p.StartsWith([string]$rule.prefix, [StringComparison]::OrdinalIgnoreCase)) {
			$tags += @($rule.tags)
		}
	}
	return @($tags | Sort-Object -Unique)
}

if ($SelfTest) {
	$cases = @(
		@{ path = 'crates/net/src/game/dig.rs'; want = 'dig' },
		@{ path = 'crates/net/src/game/inventory.rs'; want = 'inventory' },
		@{ path = 'crates/net/src/game/block_drop.rs'; want = 'item' },
		@{ path = 'crates/net/src/game/commands.rs'; want = 'commands' },
		@{ path = 'crates/net/src/game/clock.rs'; want = 'clock' },
		@{ path = 'crates/net/src/game/placing.rs'; want = 'place' },
		@{ path = 'crates/net/src/game/entities.rs'; want = 'pose' },
		@{ path = 'crates/net/src/game/playerdata.rs'; want = 'save' },
		@{ path = 'tools/testclient/run-all.ps1'; want = '' }
	)
	$failed = 0
	foreach ($case in $cases) {
		$got = @(Get-TagsForPath $case.path)
		$want = if ($case.want) { @($case.want) } else { @() }
		$ok = (($got -join ',') -eq ($want -join ','))
		if (-not $ok) {
			$failed++
			Write-Host ("FAIL {0}: got=[{1}] want=[{2}]" -f $case.path, ($got -join ','), ($want -join ','))
		}
	}
	if ($failed -gt 0) { exit 1 }
	Write-Host ("select-tags self-test: {0} case(s) OK" -f $cases.Count)
	exit 0
}

if ($Paths.Count -eq 0) {
	$diff = @(& git -C $repo diff --name-only $Base 2>$null)
	$staged = @(& git -C $repo diff --cached --name-only 2>$null)
	$Paths = @($diff + $staged | Where-Object { $_ } | Sort-Object -Unique)
}
# `powershell -File script.ps1 -Paths a,b` passes one string; expand it.
$Paths = @($Paths | ForEach-Object { ([string]$_) -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })

$tags = @()
foreach ($path in $Paths) {
	$tags += @(Get-TagsForPath $path)
}
$tags = @($tags | Sort-Object -Unique)
$tags -join ','