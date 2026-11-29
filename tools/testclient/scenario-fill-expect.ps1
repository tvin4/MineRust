<#
.SYNOPSIS
Fills the `expect` / `expectMid` fields of a testclient scenario from a vanilla
`*-samples.json` artefact.

.DESCRIPTION
`Invoke-*` scenario runners save `mcproxy/<scenario>-samples.json` with a
`facts` list (per case: `initial`, `after1`, `after2`, `taps`). This script
copies those captured states back into the scenario JSON, so a single vanilla
run both records and then validates the same case (see `problems.md`,
"сбор фактов через expect=null").

A case block runs from its `"name": "<case>"` field to the next `"name":
...` field, so multi-line case objects are handled. For a case with `taps >= 2`
the final state is `after2` and `expectMid` is `after1`; otherwise `expect` is
`after1` and `expectMid` stays `null`.

Only the `null` literals are replaced, so the rest of the file (formatting,
field order, indentation) is preserved.

.PARAMETER Scenario
Path to the scenario JSON to update (rewritten in place).

.PARAMETER Samples
Path to the `*-samples.json` produced by a vanilla run.

.PARAMETER DryRun
Print the rewritten text instead of writing the file.
#>
param(
    [Parameter(Mandatory)][string]$Scenario,
    [Parameter(Mandatory)][string]$Samples,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

$sampleJson = Get-Content -LiteralPath $Samples -Raw | ConvertFrom-Json
$raw = Get-Content -LiteralPath $Scenario -Raw

$filled = 0
$skipped = New-Object System.Collections.Generic.List[string]

foreach ($fact in @($sampleJson.facts)) {
    $name = [string]$fact.name
    $marker = '"name": "' + $name + '"'
    $start = $raw.IndexOf($marker)
    if ($start -lt 0) {
        $skipped.Add($name)
        continue
    }

    # The block is everything up to the next case's `"name":` marker.
    $nextMarker = $raw.IndexOf('"name": "', $start + $marker.Length)
    if ($nextMarker -lt 0) { $nextMarker = $raw.Length }
    $block = $raw.Substring($start, $nextMarker - $start)

    $taps = [int]$fact.taps
    $final = if ($taps -ge 2 -and $null -ne $fact.after2) { $fact.after2 } else { $fact.after1 }
    $newBlock = $block

    if ($null -ne $final) {
        $finalJson = ConvertTo-Json $final -Compress -Depth 8
        $newBlock = [regex]::Replace($newBlock, '"expect"\s*:\s*null', ('"expect": ' + $finalJson))
    }
    if ($taps -ge 2 -and $null -ne $fact.after1) {
        $midJson = ConvertTo-Json $fact.after1 -Compress -Depth 8
        $newBlock = [regex]::Replace($newBlock, '"expectMid"\s*:\s*null', ('"expectMid": ' + $midJson))
    }

    if ($newBlock -ne $block) {
        $raw = $raw.Substring(0, $start) + $newBlock + $raw.Substring($nextMarker)
        $filled++
    }
}

if ($DryRun) {
    $raw
} else {
    [System.IO.File]::WriteAllText((Resolve-Path -LiteralPath $Scenario), $raw, (New-Object System.Text.UTF8Encoding($false)))
}

"filled {0} case(s)" -f $filled
if ($skipped.Count -gt 0) {
    "no fact for: {0}" -f ($skipped -join ', ')
}