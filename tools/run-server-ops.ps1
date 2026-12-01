# Writes server-ops.toml from server.toml with an operator list.
#
# Why a generated config instead of editing server.toml: server.toml is the
# local, uncommitted file with the real paths from the user's game copy. The
# generated copy keeps every value and only replaces/inserts `ops`, so the
# operator list never leaks into the tracked example and the original file
# stays untouched (run-server.bat keeps working as before).
#
# A player name maps to the offline UUID the login and the player file use
# (step 25b), so the names here must match the ones run-two-clients.bat passes.

[CmdletBinding()]
param(
    # Player names that join as operator level 2.
    [string[]]$Nick = @('Alice', 'Bob')
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$source = Join-Path $repo 'server.toml'
$target = Join-Path $repo 'server-ops.toml'

if (-not (Test-Path -LiteralPath $source)) {
    throw "server.toml not found: $source"
}

$nicks = @(
    $Nick |
        ForEach-Object { $_.Split(',') } |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ }
)
if ($nicks.Count -eq 0) {
    throw 'at least one player name is required'
}

$items = ($nicks | ForEach-Object { '"' + $_ + '"' }) -join ', '
$text = Get-Content -LiteralPath $source -Raw
if ($text -match '(?m)^ops\s*=') {
    $text = $text -replace '(?m)^ops\s*=.*$', "ops = [$items]"
} else {
    $text = $text.TrimEnd() + "`r`nops = [$items]`r`n"
}

# UTF-8 without BOM: the Rust TOML reader rejects a BOM.
$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText($target, $text, $utf8)

Write-Host ("server-ops.toml: ops = [{0}]" -f $items)
Write-Host ("  source: {0}" -f $source)
Write-Host ("  target: {0}" -f $target)