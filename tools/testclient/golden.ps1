# tools/testclient/golden.ps1 - golden baselines for the scenario runner
# (step 27b).
#
# A golden baseline is the vanilla run's own sample artifact (the per-case
# facts the scenarios already write) plus metadata. It lives outside the
# repository, in $env:MINERUST_DATA\golden by default, and is keyed by the
# inputs that can change the observed world:
#
#   SHA-256( scenario file | server.jar | level.dat | settings profile )
#
# `spawn-protection` belongs to the profile because it decides whether S17 can
# place at all: the template spawn is (96,145,-32) and the first six S17 cells
# are inside the default 16-block square, where vanilla silently refuses the
# placement. The stand keeps it at 0 (step 31b; `docs/MECHANICS.md`), and the
# value is hashed so a change is a miss by construction.
#
# The settings profile is the stable projection of server.properties (only the
# world/behaviour keys, never the generated timestamp, management secret or
# ports) plus the gamerules the golden-relevant scenarios apply (mobs off,
# random ticks off, immediate respawn). The same key is computed for the
# vanilla run that creates the baseline and for the ours run that is compared
# against it, so a changed scenario, game version, world template or settings
# profile is a miss by construction.
#
# Nothing here touches the network or a server: the runner calls the capture
# hook after a vanilla run and the compare hook after an ours run.

$script:GoldenPropertyKeys = @(
	'difficulty', 'gamemode', 'force-gamemode', 'hardcore', 'level-seed', 'level-type',
	'generator-settings', 'generate-structures', 'view-distance', 'simulation-distance',
	'spawn-protection', 'pvp', 'allow-flight', 'online-mode', 'enable-command-block',
	'max-players'
)

# The gamerules the golden-relevant scenarios (s17, s22, s26b) apply on the
# vanilla stand. Kept as a constant string so the profile hash does not depend
# on which scenario happens to run first.
$script:GoldenGameruleProfile = 'immediate_respawn=true;spawn_mobs=false;random_tick_speed=0'

# Scenarios that write a per-case sample artifact the golden store understands.
$script:GoldenScenarios = @('s17', 's22', 's26b', 's24-tab')

function Test-GoldenCapable {
	param([string]$ScenarioId)
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }

	return ($script:GoldenScenarios -contains [string]$ScenarioId)
}

# The sample artifact a scenario writes, or $null when it is not golden-capable.
function Get-GoldenArtifactPath {
	param([string]$ScenarioId, [string]$RunDir, [string]$TraceDir)
	switch ([string]$ScenarioId) {
		's17' { return (Join-Path $TraceDir 's17-samples.json') }
		's26b' { return (Join-Path $TraceDir 's26b-samples.json') }
		's22' { return (Join-Path $RunDir 's22-client-chunks.json') }
		's24-tab' { return (Join-Path $TraceDir 's24-tab-samples.json') }
		default { return $null }
	}
}

# SHA-256 of a UTF-8 string as lowercase hex.
function Get-GoldenSha256Text {
	param([string]$Text)
	$sha = [Security.Cryptography.SHA256]::Create()
	try {
		$bytes = [Text.Encoding]::UTF8.GetBytes($Text)
		return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '').ToLowerInvariant()
	} finally { $sha.Dispose() }
}

# SHA-256 of a file as lowercase hex.
function Get-GoldenSha256File {
	param([string]$Path)
	$stream = [IO.File]::OpenRead($Path)
	try {
		$sha = [Security.Cryptography.SHA256]::Create()
		try {
			return ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
		} finally { $sha.Dispose() }
	} finally { $stream.Dispose() }
}

# Reads server.properties into a name -> value map, ignoring comments and
# blank lines. The file's header comment carries a timestamp, so it must never
# reach the key.
function Get-GoldenServerProperties {
	param([string]$Path)
	$map = @{}
	foreach ($line in @(Get-Content -LiteralPath $Path)) {
		$trim = $line.Trim()
		if (-not $trim -or $trim.StartsWith('#')) { continue }
		$eq = $trim.IndexOf('=')
		if ($eq -lt 1) { continue }
		$map[$trim.Substring(0, $eq)] = $trim.Substring($eq + 1)
	}
	return $map
}

# Stable hash of the settings profile: the selected server.properties keys, the
# canonical gamerule string and, when given, the actual `game_rules.dat` of the
# template (Шаг 37a). The file hash replaces trusting a constant.
function Get-GoldenProfileHash {
	param([string]$ServerPropertiesPath, [string]$Profile = '', [string]$GameRulesPath = '')
	if (-not $Profile) { $Profile = $script:GoldenGameruleProfile }
	$map = Get-GoldenServerProperties $ServerPropertiesPath
	$lines = New-Object System.Collections.ArrayList
	foreach ($key in ($script:GoldenPropertyKeys | Sort-Object)) {
		$value = if ($map.ContainsKey($key)) { [string]$map[$key] } else { '' }
		$lines.Add("$key=$value") | Out-Null
	}
	$lines.Add("gamerules=$Profile") | Out-Null
	if ($GameRulesPath -and (Test-Path -LiteralPath $GameRulesPath)) {
		$lines.Add("game_rules_file=$(Get-GoldenSha256File $GameRulesPath)") | Out-Null
	}
	return Get-GoldenSha256Text ($lines -join "`n")
}

# Computes the golden key and its components. `WorldDir` is the template world
# (its level.dat is the stable input, not the run copy the server rewrites).
# `GameRulesPath` is the template's `data/minecraft/game_rules.dat` (Шаг 37a).
function Get-GoldenKey {
	param(
		[string]$ScenarioPath,
		[string]$ServerJar,
		[string]$WorldDir,
		[string]$ServerProperties,
		[string]$Profile = '',
		[string]$GameRulesPath = ''
	)
	if (-not (Test-Path -LiteralPath $ScenarioPath)) { throw "golden: no scenario file at $ScenarioPath" }
	if (-not (Test-Path -LiteralPath $ServerJar)) { throw "golden: no server.jar at $ServerJar" }
	$levelDat = Join-Path $WorldDir 'level.dat'
	if (-not (Test-Path -LiteralPath $levelDat)) { throw "golden: no level.dat at $levelDat" }
	if (-not (Test-Path -LiteralPath $ServerProperties)) { throw "golden: no server.properties at $ServerProperties" }
	$scenario = Get-GoldenSha256File $ScenarioPath
	$jar = Get-GoldenSha256File $ServerJar
	$level = Get-GoldenSha256File $levelDat
	$profileHash = Get-GoldenProfileHash $ServerProperties $Profile $GameRulesPath
	$key = Get-GoldenSha256Text ("{0}`n{1}`n{2}`n{3}" -f $scenario, $jar, $level, $profileHash)
	return [PSCustomObject]@{
		key = $key
		scenario = $scenario
		jar = $jar
		level = $level
		profile = $profileHash
	}
}

# Names the component that changed against the newest existing baseline of the
# scenario (Шаг 61f). Returns '' when there is no earlier baseline or nothing
# differs. A golden key must not change without a visible reason.
function Get-GoldenKeyDrift {
	param([string]$GoldenDir, [string]$ScenarioId, $KeyParts)
	$root = Join-Path $GoldenDir $ScenarioId
	if (-not (Test-Path -LiteralPath $root)) { return '' }
	$meta = @(Get-ChildItem -LiteralPath $root -Directory -ErrorAction SilentlyContinue |
		ForEach-Object { Join-Path $_.FullName 'meta.json' } |
		Where-Object { Test-Path -LiteralPath $_ } |
		ForEach-Object {
			[PSCustomObject]@{
				time = (Get-Item -LiteralPath $_).LastWriteTime
				meta = (Get-Content -LiteralPath $_ -Raw | ConvertFrom-Json)
			}
		} |
		Sort-Object -Property time -Descending)
	if ($meta.Count -eq 0) { return '' }
	$previous = $meta[0].meta
	$changed = New-Object System.Collections.ArrayList
	if ([string]$previous.scenarioSha256 -ne [string]$KeyParts.scenario) {
		$changed.Add('scenario (JSON/parameters)') | Out-Null
	}
	if ([string]$previous.serverJarSha256 -ne [string]$KeyParts.jar) {
		$changed.Add('server.jar (game version)') | Out-Null
	}
	if ([string]$previous.levelDatSha256 -ne [string]$KeyParts.level) {
		$changed.Add('level.dat (world template/seed)') | Out-Null
	}
	if ([string]$previous.profileSha256 -ne [string]$KeyParts.profile) {
		$changed.Add('server.properties/game_rules (profile)') | Out-Null
	}
	if ($changed.Count -eq 0) { return '' }
	return ('key changed: ' + ($changed -join ', '))
}

# Directory of one baseline: <GoldenDir>\<ScenarioId>\<Key>.
function Get-GoldenPath {
	param([string]$GoldenDir, [string]$ScenarioId, [string]$Key)
	return (Join-Path (Join-Path $GoldenDir $ScenarioId) $Key)
}

# Reads a baseline; $null when either metadata or samples is missing.
function Read-Golden {
	param([string]$GoldenDir, [string]$ScenarioId, [string]$Key)
	$dir = Get-GoldenPath $GoldenDir $ScenarioId $Key
	$metaPath = Join-Path $dir 'meta.json'
	$samplesPath = Join-Path $dir 'samples.json'
	if (-not (Test-Path -LiteralPath $metaPath) -or -not (Test-Path -LiteralPath $samplesPath)) {
		return $null
	}
	return [PSCustomObject]@{
		dir = $dir
		meta = (Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json)
		samples = (Get-Content -LiteralPath $samplesPath -Raw | ConvertFrom-Json)
	}
}

# Writes a baseline by copying the vanilla sample artifact and the metadata.
function Write-Golden {
	param(
		[string]$GoldenDir,
		[string]$ScenarioId,
		[string]$Key,
		[string]$SamplesPath,
		$Meta
	)
	$dir = Get-GoldenPath $GoldenDir $ScenarioId $Key
	New-Item -ItemType Directory -Path $dir -Force | Out-Null
	Copy-Item -LiteralPath $SamplesPath -Destination (Join-Path $dir 'samples.json') -Force
	$Meta | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $dir 'meta.json') -Encoding utf8
	return $dir
}

# Canonical JSON of any value: object keys are sorted and numbers use the
# invariant culture, so property order or a comma decimal separator cannot
# turn an otherwise equal fact into a diff.
function ConvertTo-GoldenStable {
	param($Value)
	if ($null -eq $Value) { return 'null' }
	if ($Value -is [string]) { return '"' + $Value.Replace('\', '\\').Replace('"', '\"') + '"' }
	if ($Value -is [bool]) { return $(if ($Value) { 'true' } else { 'false' }) }
	if ($Value -is [System.Collections.IDictionary]) {
		$pairs = New-Object System.Collections.ArrayList
		foreach ($key in @($Value.Keys | ForEach-Object { [string]$_ } | Sort-Object)) {
			$pairs.Add((ConvertTo-GoldenStable $key) + ':' + (ConvertTo-GoldenStable $Value[$key])) | Out-Null
		}
		return '{' + ($pairs -join ',') + '}'
	}
	if ($Value -is [System.Collections.IEnumerable]) {
		$items = New-Object System.Collections.ArrayList
		foreach ($item in $Value) { $items.Add((ConvertTo-GoldenStable $item)) | Out-Null }
		return '[' + ($items -join ',') + ']'
	}
	if ($Value -is [ValueType]) {
		return $Value.ToString([Globalization.CultureInfo]::InvariantCulture)
	}
	$names = @($Value.PSObject.Properties.Name | Sort-Object)
	$pairs = New-Object System.Collections.ArrayList
	foreach ($name in $names) {
		$pairs.Add((ConvertTo-GoldenStable $name) + ':' + (ConvertTo-GoldenStable $Value.$name)) | Out-Null
	}
	return '{' + ($pairs -join ',') + '}'
}

# True when a golden fact actually carries a field. Older baselines may predate
# a field the scenario now writes; comparing it as `null` would report noise.
function Test-GoldenField {
	param($Fact, [string]$Field)
	return (@($Fact.PSObject.Properties.Name) -contains $Field)
}

# Compares the observable per-case facts of an ours sample artifact against a
# golden one. Returns a list of human-readable differences (empty = match).
#
# Only fields the scenarios treat as authoritative are compared: block states
# and selected items for S17/S26b, the last loaded-chunk count per phase for
# S22. Times, sequence numbers and wire blobs are excluded: they are either
# nondeterministic or covered by the ack-by-sequence check elsewhere.
function Compare-GoldenCases {
	param(
		[string]$ScenarioId,
		$GoldenSamples,
		$OursSamples,
		[string[]]$Cases = @()
	)
	$diffs = New-Object System.Collections.ArrayList
	$wanted = @{}
	foreach ($name in @($Cases)) { $wanted[[string]$name] = $true }
	$selected = {
		param($name)
		return ($wanted.Count -eq 0 -or $wanted.ContainsKey([string]$name))
	}
	switch ([string]$ScenarioId) {
		's26b' {
			$gold = @{}
			foreach ($fact in @($GoldenSamples.facts)) { $gold[[string]$fact.name] = $fact }
			foreach ($fact in @($OursSamples.facts)) {
				$name = [string]$fact.name
				if (-not (& $selected $name)) { continue }
				if (-not $gold.ContainsKey($name)) {
					$diffs.Add("${name}: missing in golden") | Out-Null
					continue
				}
				foreach ($field in @('initial', 'after1', 'after2')) {
					if (-not (Test-GoldenField $gold[$name] $field)) { continue }
					$want = ConvertTo-GoldenStable $gold[$name].$field
					$got = ConvertTo-GoldenStable $fact.$field
					if ($want -ne $got) { $diffs.Add("$name ${field}: got=$got want=$want") | Out-Null }
				}
			}
		}
		's17' {
			$gold = @{}
			foreach ($fact in @($GoldenSamples.cases)) { $gold[[string]$fact.name] = $fact }
			foreach ($fact in @($OursSamples.cases)) {
				$name = [string]$fact.name
				if (-not (& $selected $name)) { continue }
				if (-not $gold.ContainsKey($name)) {
					$diffs.Add("${name}: missing in golden") | Out-Null
					continue
				}
				# `selectedSlot` is deliberately excluded: the ours branch runs the
				# creative-menu add + hotbar key path (24a) while vanilla does not, so
				# the client's hotbar slot legitimately differs. It is UI state, not
				# server behaviour. (Шаг 37.)
				foreach ($field in @('beforeA', 'afterA', 'beforeB', 'afterB', 'propertiesA', 'propertiesB', 'heldCount', 'expectedState', 'stateA', 'stateB')) {
					if (-not (Test-GoldenField $gold[$name] $field)) { continue }
					$want = ConvertTo-GoldenStable $gold[$name].$field
					$got = ConvertTo-GoldenStable $fact.$field
					if ($want -ne $got) { $diffs.Add("$name ${field}: got=$got want=$want") | Out-Null }
				}
			}
		}
		's22' {
			$gold = @{}
			foreach ($sample in @($GoldenSamples)) { $gold[[string]$sample.phase] = [int]$sample.loadedChunks }
			$ours = @{}
			foreach ($sample in @($OursSamples)) { $ours[[string]$sample.phase] = [int]$sample.loadedChunks }
			foreach ($phase in $gold.Keys) {
				if (-not (& $selected $phase)) { continue }
				if (-not $ours.ContainsKey($phase)) {
					$diffs.Add("${phase} loadedChunks: missing in ours") | Out-Null
					continue
				}
				# The client's loaded-chunk count is a streaming, timing-dependent
				# number, not a protocol contract (Шаг 37): a few percent of drift is
				# expected while chunks stream after a teleport, a large one is a
				# regression (e.g. a broken view distance). Allow max(12, 5 %).
				$slack = [Math]::Max(12, [int]($gold[$phase] * 0.05))
				if ([Math]::Abs($gold[$phase] - $ours[$phase]) -gt $slack) {
					$diffs.Add("${phase} loadedChunks: got=$($ours[$phase]) want=$($gold[$phase]) (slack $slack)") | Out-Null
				}
			}
		}
		's24-tab' {
			# Step 33a: `matches` is compared as an unordered set where our
			# answer is meant to be the vanilla one: the exact pairs
			# (`/time set `, `/gamemode `) and every first-argument `/tp`
			# request (`/tp ` and `/tp <prefix>`, i.e. the token has no
			# trailing space). `/tp <name> ` and `/gamemode creative ` are
			# second-argument cases: recorded in the artifact, not compared.
			# `/g` is a literal prefix over our deliberate tree subset, so its
			# list is allowed to differ and only start/length are compared.
			$exactMatches = @('/time set ', '/gamemode ')
			# Recorded only: our `/gamemode` stops at the mode (the optional
			# `<target>` is separate debt), so this second-argument answer is
			# not compared.
			$recordOnly = @('/gamemode creative ')
			$gold = @{}
			foreach ($req in @($GoldenSamples.requests)) { $gold[[string]$req.text] = $req }
			foreach ($req in @($OursSamples.requests)) {
				$name = [string]$req.text
				if (-not (& $selected $name)) { continue }
				if ($recordOnly -contains $name) { continue }
				if (-not $gold.ContainsKey($name)) {
					$diffs.Add("${name}: missing in golden") | Out-Null
					continue
				}
				$g = $gold[$name]
				foreach ($field in @('start', 'length')) {
					if (-not (Test-GoldenField $g $field)) { continue }
					$want = ConvertTo-GoldenStable $g.$field
					$got = ConvertTo-GoldenStable $req.$field
					if ($want -ne $got) { $diffs.Add("${name} ${field}: got=$got want=$want") | Out-Null }
				}
				$setCompared = ($exactMatches -contains $name) -or ($name -eq '/tp ') -or ($name -match '^/tp \S+$')
				if ($setCompared) {
					$wantMatches = @($g.matches | Sort-Object)
					$gotMatches = @($req.matches | Sort-Object)
					if (($wantMatches -join '|') -ne ($gotMatches -join '|')) {
						$diffs.Add("${name} matches: got=[$($gotMatches -join ',')] want=[$($wantMatches -join ',')]") | Out-Null
					}
				}
			}
		}
		default { $diffs.Add("${ScenarioId}: no golden comparison for this scenario") | Out-Null }
	}
	return $diffs
}

# Builds the metadata written next to a baseline.
function New-GoldenMeta {
	param(
		[string]$ScenarioId,
		[string]$SamplesName,
		$KeyParts,
		[string]$Target,
		[string]$RunDir,
		[string]$GameruleProfile = ''
	)
	if (-not $GameruleProfile) { $GameruleProfile = $script:GoldenGameruleProfile }
	return [PSCustomObject]@{
		scenario = [string]$ScenarioId
		samples = [string]$SamplesName
		key = [string]$KeyParts.key
		scenarioSha256 = [string]$KeyParts.scenario
		serverJarSha256 = [string]$KeyParts.jar
		levelDatSha256 = [string]$KeyParts.level
		profileSha256 = [string]$KeyParts.profile
		gamerules = [string]$GameruleProfile
		target = [string]$Target
		runDir = [string]$RunDir
		generated = (Get-Date).ToString('o')
	}
}

# After a vanilla run: store the artifact on a miss, or overwrite it when
# -RefreshGolden was passed. A hit without refresh keeps the existing baseline.
# Returns @{ status; path } where status is hit | miss | wrote | refresh | skip.
function Invoke-GoldenCapture {
	param(
		[string]$ScenarioId,
		[string]$GoldenDir,
		[string]$RunDir,
		[string]$TraceDir,
		[string]$Target,
		$KeyParts,
		[string]$SamplesName,
		[switch]$RefreshGolden
	)
	$samples = Get-GoldenArtifactPath $ScenarioId $RunDir $TraceDir
	if (-not $samples -or -not (Test-Path -LiteralPath $samples)) {
		return [PSCustomObject]@{ status = 'skip'; path = $null }
	}
	$existing = Read-Golden $GoldenDir $ScenarioId $KeyParts.key
	if ($existing -and -not $RefreshGolden) {
		return [PSCustomObject]@{ status = 'hit'; path = $existing.dir }
	}
	$meta = New-GoldenMeta -ScenarioId $ScenarioId -SamplesName $SamplesName -KeyParts $KeyParts -Target $Target -RunDir $RunDir
	$dir = Write-Golden $GoldenDir $ScenarioId $KeyParts.key $samples $meta
	$status = if ($existing) { 'refresh' } else { 'wrote' }
	return [PSCustomObject]@{ status = $status; path = $dir }
}

# After an ours run: load the baseline for the same key and compare. Returns
# @{ status; path; diffs } where status is hit | miss.
function Invoke-GoldenCompare {
	param(
		[string]$ScenarioId,
		[string]$GoldenDir,
		[string]$RunDir,
		[string]$TraceDir,
		$KeyParts,
		[string[]]$Cases = @()
	)
	$golden = Read-Golden $GoldenDir $ScenarioId $KeyParts.key
	if (-not $golden) {
		return [PSCustomObject]@{ status = 'miss'; path = (Get-GoldenPath $GoldenDir $ScenarioId $KeyParts.key); diffs = @() }
	}
	$samples = Get-GoldenArtifactPath $ScenarioId $RunDir $TraceDir
	if (-not $samples -or -not (Test-Path -LiteralPath $samples)) {
		return [PSCustomObject]@{
			status = 'miss'
			path = $golden.dir
			diffs = @("$ScenarioId`: the ours run wrote no sample artifact to compare")
		}
	}
	$ours = Get-Content -LiteralPath $samples -Raw | ConvertFrom-Json
	$diffs = Compare-GoldenCases -ScenarioId $ScenarioId -GoldenSamples $golden.samples -OursSamples $ours -Cases $Cases
	return [PSCustomObject]@{ status = 'hit'; path = $golden.dir; diffs = @($diffs) }
}
