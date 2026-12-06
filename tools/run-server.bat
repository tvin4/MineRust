@echo off
if not defined MINERUST_DATA set "MINERUST_DATA=E:\MineRust-data"
setlocal
rem Start the MineRust server from the repository root.
rem ASCII only: keep this file readable under any console code page.

cd /d "%~dp0.."

if not exist "server.toml" (
    echo.
    echo server.toml was not found in:
    echo   %CD%
    echo.
    echo Copy server.example.toml to server.toml and fill in the paths from
    echo YOUR copy of the game. Example for a %MINERUST_DATA% install:
    echo.
    echo   listen = "0.0.0.0:25565"
    echo   client_jar = "%MINERUST_DATA%\client.jar"
    echo   packets_report = "%MINERUST_DATA%\reports\packets.json"
    echo   registries_report = "%MINERUST_DATA%\reports\registries.json"
    echo   blocks_report = "%MINERUST_DATA%\reports\blocks.json"
    echo   world_dir = "%MINERUST_DATA%\world-template"
    echo   vanilla_server_jar = "%MINERUST_DATA%\server.jar"
    echo   vanilla_server_dir = "%MINERUST_DATA%\vanilla"
    echo.
    echo The reports are produced from the client jar by
    echo tools\generate-reports.ps1. See server.example.toml for every field.
    echo.
    echo Optional: collision_report = "...\reports\collision.json" enables the
    echo forced crouch/crawl; without it a crawling player looks standing to
    echo the other clients.
    echo.
    pause
    exit /b 1
)

echo Starting the MineRust server (release build) ...
cargo run -p server --release
echo.
echo The MineRust server has stopped.
echo Tip: tools\run-server-logged.bat keeps this console in logs\server-*.log.
pause
