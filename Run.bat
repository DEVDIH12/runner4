@echo off
rem Author: DEVUV
chcp 65001 >nul
cd /d "%~dp0"
title Runner 4.0

if not exist "target\release\runner4.exe" (
    where cargo >nul 2>nul
    if errorlevel 1 (
        echo Rust not found. Install it: winget install Rustlang.Rustup
        pause
        exit /b 1
    )
    echo Building Runner 4.0, the first time takes a minute...
    cargo build --release
    if errorlevel 1 (
        pause
        exit /b 1
    )
)

where ffmpeg >nul 2>nul
if errorlevel 1 if not exist "ffmpeg.exe" (
    echo ffmpeg not found. Install it: winget install Gyan.FFmpeg
    echo or put ffmpeg.exe next to this bat file.
    pause
)

mode con cols=214 lines=62 >nul 2>nul
"target\release\runner4.exe"
