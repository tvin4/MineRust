# Shared client options writer (step 49a).
#
# Every MineRust test client must start with the master volume at 20 % and the
# music category at 0 %. The owner's Prism instances are NOT touched: this
# only edits the per-client gameDir/options.txt under %MINERUST_DATA%\clients.
#
# Key names and the 0.0..1.0 value range are taken from a real 26.3
# options.txt (soundCategory_master / soundCategory_music), not from memory.
# The writer updates or appends the two keys and keeps every other line, so
# renderDistance, simulationDistance and the onboarding clears survive.
#
# Overrides: -MasterVolume / -MusicVolume, or the environment variables
# MINERUST_MASTER_VOLUME / MINERUST_MUSIC_VOLUME (defaults 0.2 / 0.0).

function ConvertTo-ClientVolume {
	param([string]$Text, [string]$Name)
	$inv = [Globalization.CultureInfo]::InvariantCulture
	$value = 0.0
	if (-not [double]::TryParse($Text, [Globalization.NumberStyles]::Float, $inv, [ref]$value)) {
		throw "$Name must be a number in 0..1, got '$Text'"
	}
	return $value
}

function Assert-ClientVolume {
	param([double]$Value, [string]$Name)
	if ([double]::IsNaN($Value) -or [double]::IsInfinity($Value) -or $Value -lt 0.0 -or $Value -gt 1.0) {
		throw "$Name must be in 0..1, got '$Value'"
	}
}

function Format-ClientVolume {
	param([double]$Value)
	return $Value.ToString('0.0###', [Globalization.CultureInfo]::InvariantCulture)
}

# Updates (or appends) soundCategory_master and soundCategory_music in the
# given options.txt, preserving all other lines and the newline style.
function Set-ClientOptions {
	[CmdletBinding()]
	param(
		[Parameter(Mandatory = $true)][string]$Path,
		[Nullable[double]]$MasterVolume,
		[Nullable[double]]$MusicVolume,
		[switch]$Quiet
	)
	$inv = [Globalization.CultureInfo]::InvariantCulture
	if ($null -eq $MasterVolume) {
		$MasterVolume = if ($env:MINERUST_MASTER_VOLUME) {
			ConvertTo-ClientVolume $env:MINERUST_MASTER_VOLUME 'MINERUST_MASTER_VOLUME'
		} else { 0.2 }
	}
	if ($null -eq $MusicVolume) {
		$MusicVolume = if ($env:MINERUST_MUSIC_VOLUME) {
			ConvertTo-ClientVolume $env:MINERUST_MUSIC_VOLUME 'MINERUST_MUSIC_VOLUME'
		} else { 0.0 }
	}
	Assert-ClientVolume $MasterVolume 'MasterVolume'
	Assert-ClientVolume $MusicVolume 'MusicVolume'

	$full = [IO.Path]::GetFullPath($Path)
	$dir = [IO.Path]::GetDirectoryName($full)
	if ($dir -and -not (Test-Path -LiteralPath $dir)) {
		New-Item -ItemType Directory -Path $dir -Force | Out-Null
	}

	$exists = Test-Path -LiteralPath $full
	$raw = if ($exists) { [IO.File]::ReadAllText($full) } else { '' }
	$newline = if ($raw.Contains("`r`n")) { "`r`n" } elseif ($raw.Contains("`n")) { "`n" } else { [Environment]::NewLine }
	$hadTrailing = $raw.EndsWith("`n")
	$lines = if ($exists) {
		@([IO.File]::ReadAllLines($full))
	} else { @() }

	$updates = [ordered]@{
		'soundCategory_master' = (Format-ClientVolume $MasterVolume)
		'soundCategory_music'  = (Format-ClientVolume $MusicVolume)
	}
	foreach ($key in $updates.Keys) {
		$pattern = '^' + [regex]::Escape($key) + ':'
		$found = $false
		for ($i = 0; $i -lt $lines.Count; $i++) {
			if ($lines[$i] -match $pattern) {
				$lines[$i] = $key + ':' + $updates[$key]
				$found = $true
			}
		}
		if (-not $found) {
			$lines = @($lines) + ($key + ':' + $updates[$key])
		}
	}

	$text = ($lines -join $newline)
	if ($hadTrailing -or -not $exists) { $text += $newline }
	$utf8 = New-Object System.Text.UTF8Encoding($false)
	[IO.File]::WriteAllText($full, $text, $utf8)
	if (-not $Quiet) {
		Write-Host ("options: {0} master={1} music={2}" -f $full, $updates['soundCategory_master'], $updates['soundCategory_music'])
	}
	return [PSCustomObject]@{
		Path         = $full
		MasterVolume = $MasterVolume
		MusicVolume  = $MusicVolume
	}
}