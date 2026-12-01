@echo off
setlocal
rem Start the MineRust server with operator rights (level 2) for the players
rem that tools\run-two-clients.bat launches (Alice and Bob by default).
rem
rem Use this to test command autocomplete and Tab suggestions in a real
rem client: a non-operator's command tree is almost empty, so Tab shows
rem nothing useful. Operator level 2 unlocks /gamemode, /tp, /time set and
rem /say (level 3+ commands such as /op stay hidden, like vanilla).
rem
rem Usage: run-server-ops.bat [nick1] [nick2] ...
rem   nick - offline player names that join as op level 2 (default Alice Bob)
rem
rem The script never edits server.toml: it writes a generated server-ops.toml
rem next to it (gitignored) with the same settings plus `ops = [...]`, then
rem starts the server with `--config server-ops.toml`.
rem ASCII only: keep this file readable under any console code page.

cd /d "%~dp0.."

if not exist "server.toml" (
    echo.
    echo server.toml was not found in:
    echo   %CD%
    echo Copy server.example.toml to server.toml and fill in the paths from
    echo YOUR copy of the game; tools\run-server.bat prints the expected
    echo fields when the file is missing.
    echo.
    pause
    exit /b 1
)

set "NICKS=%*"
if "%NICKS%"=="" set "NICKS=Alice Bob"
rem PowerShell reads an array parameter from `-Nick Alice,Bob`, not from
rem space-separated words, so turn the spaces into commas for the call.
set "OPS_ARG=%NICKS: =,%"

echo Writing server-ops.toml with ops: %NICKS%
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0run-server-ops.ps1" -Nick %OPS_ARG%
if errorlevel 1 (
    echo.
    echo Failed to write server-ops.toml; see the error above.
    pause
    exit /b 1
)

echo.
echo Starting the MineRust server (release) with operator rights ...
echo   config: server-ops.toml
echo   join at: localhost:25565
echo   clients: run tools\run-two-clients.bat in another window
echo   in game: type "/" or a prefix, then Tab, to check suggestions
echo.
cargo run -p server --release -- --config server-ops.toml
echo.
echo The MineRust server has stopped.
pause