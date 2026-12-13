# tools/similarity-check.ps1 - reference report: shared token n-grams between
# our code and the locally decompiled vanilla sources (Шаг 66c).
#
# NOT a gate: it is a tripwire for accidentally copied vanilla code. It prints
# a one-line summary (and writes a report) and always exits 0 unless it cannot
# read an input.
#
# Method: both sides are normalised (line/block comments, string and char
# literals removed) and tokenised into identifier/number runs. Every window of
# -N (default 12) consecutive tokens of a vanilla `.java` file is hashed into a
# set; the same windows of our `crates/**/*.rs` are looked up. A shared window
# of >= 12 tokens across two languages is a strong signal of copied logic.
#
# Storage policy (class B, research data): nothing is copied into the
# repository; the report is written under $env:MINERUST_DATA (default path) and
# is regenerated on demand. `vanilla-src` itself is class C (never deleted).
#
# Usage:
#   powershell -File tools/similarity-check.ps1
#   powershell -File tools/similarity-check.ps1 -VanillaSrc <dir> -N 12
[CmdletBinding()]
param(
	[string]$VanillaSrc = '',
	[string]$Out = '',
	[int]$N = 12
)
$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
if (-not $env:MINERUST_DATA) { $env:MINERUST_DATA = 'E:\MineRust-data' }
if (-not $VanillaSrc) { $VanillaSrc = Join-Path $env:MINERUST_DATA 'vanilla-src' }
if (-not $Out) { $Out = Join-Path $env:MINERUST_DATA 'similarity-report.txt' }

if (-not (Test-Path -LiteralPath $VanillaSrc -PathType Container)) {
	Write-Host ("similarity: no vanilla-src at {0}; 0 vanilla files compared (see tools/vanilla-src.ps1)" -f $VanillaSrc)
	exit 0
}

# FNV-1a over the joined window; a long key keeps collisions negligible.
#
# The hash runs in C# (compiled once by Add-Type): PowerShell promotes an
# overflowing `uint64` multiplication to `double`, which made the first
# PowerShell version of this file fail on the first long window. C# arithmetic
# wraps, as FNV-1a needs.
Add-Type -TypeDefinition @'
public static class MinerustNgram {
    public static ulong[] Hashes(string[] tokens, int n) {
        int count = tokens.Length - n + 1;
        if (count <= 0) return new ulong[0];
        ulong[] result = new ulong[count];
        for (int i = 0; i < count; i++) {
            ulong h = 14695981039346656037UL;
            for (int k = 0; k < n; k++) {
                string token = tokens[i + k];
                for (int c = 0; c < token.Length; c++) {
                    h = (h ^ (ulong)token[c]) * 1099511628211UL;
                }
                h = (h ^ 1UL) * 1099511628211UL;
            }
            result[i] = h;
        }
        return result;
    }
}
'@

function Get-Tokens {
	param([string]$Text)
	# Drop block then line comments, then string and char literals.
	$t = [regex]::Replace($Text, '/\*.*?\*/', ' ', 'Singleline')
	$t = [regex]::Replace($t, '//[^\r\n]*', ' ')
	$t = [regex]::Replace($t, '"(\\.|[^"\\])*"', ' ', 'Singleline')
	$t = [regex]::Replace($t, "'(\\.|[^'\\])*'", ' ')
	return [string[]]@([regex]::Matches($t, '[A-Za-z_][A-Za-z0-9_]*|[0-9]+') | ForEach-Object { $_.Value })
}

# 1) Vanilla side: every N-gram hash.
$vanilla = [System.Collections.Generic.HashSet[uint64]]::new()
$vanillaFiles = @(Get-ChildItem -LiteralPath $VanillaSrc -Recurse -File -Filter '*.java' -ErrorAction SilentlyContinue)
foreach ($file in $vanillaFiles) {
	$tokens = Get-Tokens ([System.IO.File]::ReadAllText($file.FullName))
	foreach ($hash in [MinerustNgram]::Hashes($tokens, $N)) { [void]$vanilla.Add($hash) }
}

# 2) Our side: look up each N-gram.
$matches = New-Object System.Collections.Generic.List[object]
$ourFiles = @(Get-ChildItem -LiteralPath (Join-Path $repo 'crates') -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue)
foreach ($file in $ourFiles) {
	$tokens = Get-Tokens ([System.IO.File]::ReadAllText($file.FullName))
	$hashes = [MinerustNgram]::Hashes($tokens, $N)
	$hits = 0
	for ($i = 0; $i -lt $hashes.Length; $i++) {
		if ($vanilla.Contains($hashes[$i])) {
			$hits++
			if ($hits -le 3) {
				$matches.Add([pscustomobject]@{
						file   = $file.FullName
						token  = $i
						sample = ($tokens[$i..($i + $N - 1)] -join ' ')
					}) | Out-Null
			}
		}
	}
}

$lines = New-Object System.Collections.Generic.List[string]
$lines.Add(("similarity report: vanilla files={0}, our files={1}, N={2}" -f $vanillaFiles.Count, $ourFiles.Count, $N))
foreach ($m in $matches) { $lines.Add(("match: {0} (token {1}): {2}" -f $m.file, $m.token, $m.sample)) }
[IO.File]::WriteAllLines($Out, $lines)

Write-Host ("similarity: {0} shared n-gram(s) in our code; report {1}" -f $matches.Count, $Out)
exit 0