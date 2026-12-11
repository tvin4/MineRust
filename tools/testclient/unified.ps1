# Unified scenario format (schema:2), validator and converter (Шаг 36a/36c).
#
# This file is deliberately separate from run-scenario.ps1 so the legacy
# `Invoke-S*` code is not grown with the new format. It provides:
#   * Test-ScenarioSchema  - strict validation for schema>=2, warnings for legacy
#   * Invoke-ScenarioWarnings - duplicate ids, dead/unknown fields (warnings)
#   * ConvertTo-ScenarioV2 - offline legacy -> schema:2 conversion
#   * Get-UnifiedPlan / Test-UnifiedParity - plan builder and offline parity
#
# The live driver (`Invoke-UnifiedScenario`) is not implemented yet: it lands
# when a live GUI run is available to prove parity (see docs/TESTING-PLAN.md
# F1). Until then `Invoke-S*` stays the only live path.
#
# SOURCE: docs/TESTING.md §4 (schema:2), docs/TESTING-PLAN.md F1/F11.

# Top-level keys the legacy runner and the new driver know. Anything else is
# reported as an unknown field (warning; legacy is not refused).
$script:ScenarioKnownFields = @(
	'id', 'title', 'schema', 'tags', 'required', 'repeat', 'world', 'setup',
	'timeline', 'assert', 'oracle',
	'playerA', 'playerB', 'controlPortA', 'controlPortB', 'instanceA', 'instanceB',
	'settleMs', 'bCheckLimitMs', 'bCheckPollMs', 'joinTimeoutSec', 'ticks', 'turn', 'turns', 'degPerDelta',
	'deltaToleranceDeg', 'rotationToleranceDeg', 'airTaps', 'airGapMs', 'digHoldMs',
	'modes', 'poses', 'lookDown', 'attackHoldMs', 'safeSpawn', 'water', 'fallMs',
	'sprintMs', 'swimMs', 'baseY', 'platform', 'forceload', 'geometryRow',
	'geometries', 'programs', 'program', 'sampleEveryMs', 'standY', 'yaw', 'roofY',
	'roofFromZ', 'roofToZ', 'probeZ', 'openZ', 'cases', 'dynamicProbe', 'columnZ',
	'rows', 'kinds', 'holdMs', 'tapMs', 'digSettleMs', 'walkMs', 'lookDx', 'lookDy',
	'poseTolerance', 'rotationTolerance', 'targets', 'beforeAutosave', 'afterAutosave',
	'placements', 'menu', 'slotOps', 'messages', 'steps', 'opLevel', 'commands',
	'viewDistance', 'pollMs', 'settleTimeoutSec', 'insideTarget', 'farTarget',
	'farTarget2', 'walkTarget', 'forceloadBlocks', 'geometry', 'geometryNotes',
	'observerStand', 'requests', 'expectOutcome', 'fastLaunch', 'expectedKickText',
	'expectedDisconnectState', 'source', 'aimBase', 'opaqueCell', 'aimOpaqueBase',
	'standA', 'standB', 'opaqueStand', 'probes', 'layout', 'notes',
	'stackSize', 'columnX', 'out', 'target', 'afterMs', 'yaw', 'pitch', 'standZ'
)

# Fields that exist in a scenario file but are never read by the runner
# (audit in docs/TESTING.md §2.1). Keyed by scenario id prefix.
$script:ScenarioDeadFields = @{
	's1'                  = @('joinTimeoutSec')
	's20'                 = @('steps')
	's26b'                = @('observerStand')
	's16a'                = @('settleMs')
	's16b'                = @('settleMs')
	's22'                 = @('settleMs')
	's13-stop'            = @('rotationTolerance')
	's13-gamemode'        = @('poseTolerance', 'rotationTolerance')
}

# Returns the scenario files under a directory, parsed, as objects.
function Get-ScenarioObjects {
	param([Parameter(Mandatory)][string]$ScenarioDir)
	$out = @()
	foreach ($file in Get-ChildItem -Path $ScenarioDir -Filter '*.json' -File) {
		try {
			$cfg = Get-Content $file.FullName -Raw | ConvertFrom-Json
		} catch {
			$out += [PSCustomObject]@{ File = $file.FullName; Name = $file.Name; Cfg = $null; Error = $_.Exception.Message }
			continue
		}
		$out += [PSCustomObject]@{ File = $file.FullName; Name = $file.Name; Cfg = $cfg; Error = $null }
	}
	return $out
}

# Validates one scenario object. For schema>=2 the list is authoritative; for
# legacy it returns warnings only. Every message is a string with a prefix.
function Test-ScenarioSchema {
	param($Scenario, [switch]$Strict)
	$issues = [System.Collections.ArrayList]@()
	if ($null -eq $Scenario) { return @('error: scenario is null') }
	$schema = if ($null -ne $Scenario.schema) { [int]$Scenario.schema } else { 1 }
	if ($null -eq $Scenario.id -or [string]::IsNullOrWhiteSpace([string]$Scenario.id)) {
		$issues.Add('error: id is required') | Out-Null
	}
	if ($schema -ge 2) {
		if ($null -eq $Scenario.timeline -and $null -eq $Scenario.assert) {
			$issues.Add('error: schema:2 needs timeline and/or assert') | Out-Null
		}
		foreach ($step in @($Scenario.setup)) {
			if ($null -eq $step) { continue }
			add-step-issue $issues $step 'setup'
		}
		$previousAt = -1
		foreach ($step in @($Scenario.timeline)) {
			if ($null -eq $step) { continue }
			add-step-issue $issues $step 'timeline'
			if ($null -ne $step.at) {
				$at = [int]$step.at
				if ($at -lt $previousAt) { $issues.Add("error: timeline 'at' goes back ($at < $previousAt)") | Out-Null }
				$previousAt = $at
			}
		}
		foreach ($assert in @($Scenario.assert)) {
			if ($null -eq $assert) { continue }
			if (-not $assert.PSObject.Properties.Name.Contains('kind')) {
				$issues.Add('error: assert needs kind') | Out-Null
			}
			if (-not $assert.PSObject.Properties.Name.Contains('name')) {
				$issues.Add('error: assert needs name') | Out-Null
			}
		}
		$oracle = $Scenario.oracle
		if ($null -ne $oracle -and $oracle.PSObject.Properties.Name.Contains('kind')) {
			if (@('golden', 'inline', 'vanilla') -notcontains $oracle.kind) {
				$issues.Add("error: oracle kind '$($oracle.kind)' is not golden/inline/vanilla") | Out-Null
			}
		}
		if ($Strict -and $issues.Count -gt 0) {
			throw ($issues -join '; ')
		}
	}
	# Warnings apply to both schemas; they are returned with the same list.
	$name = [string]$Scenario.id
	foreach ($entry in $script:ScenarioDeadFields.GetEnumerator()) {
		if ($name -eq $entry.Key -or $name.StartsWith($entry.Key + '-')) {
			foreach ($field in $entry.Value) {
				if ($Scenario.PSObject.Properties.Name.Contains($field)) {
					$issues.Add("warn: '$field' is never read in $name") | Out-Null
				}
			}
		}
	}
	foreach ($prop in $Scenario.PSObject.Properties.Name) {
		if ($script:ScenarioKnownFields -notcontains $prop) {
			$issues.Add("warn: unknown field '$prop' in $name") | Out-Null
		}
	}
	return @($issues)
}

function add-step-issue {
	param($Issues, $Step, [string]$Where)
	if ($Where -eq 'timeline') {
		$hasAction = $Step.PSObject.Properties.Name.Contains('action')
		if (-not $hasAction) { $Issues.Add("error: timeline step '$($Step.name)' has no action") | Out-Null }
	}
}

# Scans a scenario directory and prints warnings; returns the warning list.
# Duplicate ids and bad schema are reported, never fatal (legacy run).
function Invoke-ScenarioWarnings {
	param([Parameter(Mandatory)][string]$ScenarioDir)
	$warnings = [System.Collections.ArrayList]@()
	$seen = @{}
	foreach ($entry in Get-ScenarioObjects -ScenarioDir $ScenarioDir) {
		if ($entry.Error) {
			$warnings.Add("warn: $($entry.Name) does not parse: $($entry.Error)") | Out-Null
			continue
		}
		$id = [string]$entry.Cfg.id
		if ([string]::IsNullOrWhiteSpace($id)) {
			$warnings.Add("warn: $($entry.Name) has no id") | Out-Null
			continue
		}
		if ($seen.ContainsKey($id)) {
			$warnings.Add("warn: duplicate id '$id' in $($entry.Name) and $($seen[$id])") | Out-Null
		} else {
			$seen[$id] = $entry.Name
		}
		foreach ($issue in (Test-ScenarioSchema -Scenario $entry.Cfg)) {
			$warnings.Add("$($entry.Name): $issue") | Out-Null
		}
	}
	foreach ($w in $warnings) { Write-Host "  [WARN] $w" }
	return @($warnings)
}

# Offline conversion of a legacy scenario to schema:2. Keeps every legacy key
# (so Invoke-S* still runs it) and adds world/setup/timeline/assert/oracle/tags.
# Only s27b and s26b are mapped; other ids pass through with schema=2 and a
# warning.
function ConvertTo-ScenarioV2 {
	param($Scenario)
	$id = [string]$Scenario.id
	$v2 = [ordered]@{
		id           = $id
		title        = $Scenario.title
		schema       = 2
		playerA      = $Scenario.playerA
		playerB      = $Scenario.playerB
		controlPortA = $Scenario.controlPortA
		controlPortB = $Scenario.controlPortB
		world        = [ordered]@{ clean = $true; saveDir = $true }
	}
	switch ($id) {
		's27b' {
			$v2.tags = @('light', 'sky')
			$v2.setup = @(@{ geometry = 's27b' })
			$timeline = @()
			$at = 0
			foreach ($step in @($Scenario.steps)) {
				$timeline += [ordered]@{
					at = $at; name = $step.name; actor = 'A'; action = $step.kind
					target = $step.target; stand = $step.stand; item = $step.item
					aimBase = $step.aimBase
				}
				$at += 20
			}
			$v2.timeline = $timeline
			$assert = @()
			foreach ($probe in @($Scenario.probes)) {
				$assert += [ordered]@{
					name = $probe.name; kind = 'light'; at = @($probe.x, $probe.y, $probe.z)
				}
			}
			$v2.assert = $assert
		}
		's26b' {
			$v2.tags = @('placing', 'stairs')
			$v2.setup = @(@{ geometry = 's26b' })
			$timeline = @()
			$assert = @()
			$at = 0
			foreach ($case in @($Scenario.cases)) {
				$timeline += [ordered]@{
					at = $at; name = $case.name; actor = 'A'; action = 'use'
					item = $case.place; target = $case.hit; stand = $case.stand
					taps = $case.taps
				}
				$assert += [ordered]@{
					name = $case.name; kind = 'block'; at = $case.hit
					initial = $case.initial; expect = $case.expect; expectMid = $case.expectMid
				}
				$at += 10
			}
			$v2.timeline = $timeline
			$v2.assert = $assert
		}
		default {
			Write-Warning "ConvertTo-ScenarioV2: no mapping for '$id'"
		}
	}
	$v2.oracle = [ordered]@{ kind = 'golden'; tolerance = 0 }
	return [PSCustomObject]$v2
}

# Converts a scenario file to `<scenarios>/v2/<name>.json`. -DryRun returns the
# object. The v2 files live in a subfolder so the legacy id lookup (which scans
# the top-level scenarios directory by id) never picks them up.
function ConvertTo-ScenarioV2File {
	param([Parameter(Mandatory)][string]$Path, [switch]$DryRun)
	$cfg = Get-Content $Path -Raw | ConvertFrom-Json
	$converted = ConvertTo-ScenarioV2 -Scenario $cfg
	if ($DryRun) { return $converted }
	$dir = Join-Path (Split-Path -Parent $Path) 'v2'
	New-Item -ItemType Directory -Path $dir -Force | Out-Null
	$out = Join-Path $dir (Split-Path -Leaf $Path)
	$converted | ConvertTo-Json -Depth 20 | Set-Content $out -Encoding utf8
	return $out
}
# Builds the executable plan of a schema:2 scenario as a plain list of
# operations. This is the bridge a live driver would execute; it is pure so it
# can be checked offline.
function Get-UnifiedPlan {
	param($Scenario)
	$plan = [System.Collections.ArrayList]@()
	foreach ($step in @($Scenario.setup)) {
		$plan.Add([PSCustomObject]@{ op = 'setup'; step = $step }) | Out-Null
	}
	$previousAt = 0
	foreach ($step in @($Scenario.timeline)) {
		$at = if ($null -ne $step.at) { [int]$step.at } else { $previousAt }
		$previousAt = $at
		$plan.Add([PSCustomObject]@{ op = 'timeline'; at = $at; action = $step.action; step = $step }) | Out-Null
	}
	$after = $null
	foreach ($assert in @($Scenario.assert)) {
		$plan.Add([PSCustomObject]@{ op = 'assert'; kind = $assert.kind; after = $assert.after; step = $assert }) | Out-Null
	}
	return @($plan)
}

# Offline parity check: the v2 timeline/assert must describe the same named
# steps as the legacy steps/cases/probes. Live verdict/value parity still needs
# a GUI run; this only proves the conversion did not drop or rename a step.
function Test-UnifiedParity {
	param($Legacy, $V2)
	$mismatches = [System.Collections.ArrayList]@()
	switch ([string]$Legacy.id) {
		's27b' {
			$legacyNames = @($Legacy.steps | ForEach-Object { $_.name })
			$probeNames = @($Legacy.probes | ForEach-Object { $_.name })
			$v2Names = @($V2.timeline | ForEach-Object { $_.name })
			$assertNames = @($V2.assert | ForEach-Object { $_.name })
		}
		's26b' {
			$legacyNames = @($Legacy.cases | ForEach-Object { $_.name })
			$probeNames = $legacyNames
			$v2Names = @($V2.timeline | ForEach-Object { $_.name })
			$assertNames = @($V2.assert | ForEach-Object { $_.name })
		}
		default { return @("no parity rule for '$($Legacy.id)'") }
	}
	if (($legacyNames -join '|') -ne ($v2Names -join '|')) {
		$mismatches.Add('timeline names differ from legacy steps/cases') | Out-Null
	}
	if (($probeNames -join '|') -ne ($assertNames -join '|')) {
		$mismatches.Add('assert names differ from legacy probes/cases') | Out-Null
	}
	return @($mismatches)
}

# Runs a schema:2 scenario live as a wrapper over the legacy Invoke-S* logic
# (Шаг 37e). Per the owner's decision the legacy logic is not rewritten: this
# validates the v2 document, proves its plan still matches the legacy steps,
# then runs the legacy function. The golden key is the legacy scenario file, so
# the run uses the same baseline. The two parity checks are the evidence.
function Invoke-UnifiedScenario {
	param($Legacy, [string]$LegacyPath, $Result, [scriptblock]$LegacyRunner)
	$id = [string]$Legacy.id
	$v2Path = Join-Path (Join-Path (Split-Path -Parent $LegacyPath) 'v2') (Split-Path -Leaf $LegacyPath)
	if (-not (Test-Path -LiteralPath $v2Path)) {
		Add-Check $Result "schema:2 $id`: the v2 document exists" $false $v2Path
		return
	}
	$v2 = Get-Content $v2Path -Raw | ConvertFrom-Json
	$issues = @(Test-ScenarioSchema -Scenario $v2 -Strict)
	Add-Check $Result "schema:2 $id`: the document is valid" ($issues.Count -eq 0) ($issues -join '; ')
	if ($issues.Count -gt 0) { return }
	$parity = @(Test-UnifiedParity -Legacy $Legacy -V2 $v2)
	Add-Check $Result "schema:2 $id`: the v2 plan matches the legacy steps" ($parity.Count -eq 0) ($parity -join '; ')
	if ($parity.Count -gt 0) { return }
	& $LegacyRunner
}
