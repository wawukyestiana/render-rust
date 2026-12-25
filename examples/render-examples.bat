@echo off
cd /d "%~dp0"
set "Q=%1"
if "%Q%"=="" set "Q=medium"
..\render-rust.exe breakdown-car.json video breakdown-car.mp4 --quality %Q%
..\render-rust.exe breakdown-motor.json video breakdown-motor.mp4 --quality %Q%
..\render-rust.exe vertical-captions.json video vertical-captions.mp4 --size 1080x1920 --quality %Q%
if errorlevel 1 pause
