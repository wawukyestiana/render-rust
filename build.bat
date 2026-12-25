@echo off
REM Builds render-rust.exe into this folder.
REM Needs Rust (https://rustup.rs) with either the MSVC toolchain or the GNU toolchain plus MinGW.
REM Put the bin folder of a portable MinGW (for example WinLibs) in MINGW_BIN if it is not on PATH.
if defined MINGW_BIN set "PATH=%MINGW_BIN%;%PATH%"
cd /d "%~dp0"
cargo build --release %*
if errorlevel 1 exit /b 1
copy /y target\release\render-rust.exe render-rust.exe >nul
