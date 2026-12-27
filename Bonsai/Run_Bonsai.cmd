@echo off
setlocal
chcp 65001 >nul
title Flames - Bonsai live search
set "PLAY_ENV=%FLAMES_VENV%"
if not defined PLAY_ENV if exist "%~dp0..\.venv\Scripts\python.exe" set "PLAY_ENV=%~dp0..\.venv"
if not defined PLAY_ENV if exist "%USERPROFILE%\Desktop\Play\env\Scripts\python.exe" set "PLAY_ENV=%USERPROFILE%\Desktop\Play\env"
if not defined PLAY_ENV set "PLAY_ENV=%VIRTUAL_ENV%"
if not exist "%PLAY_ENV%\Scripts\activate.bat" (
  echo Create .venv in the Flames folder or set FLAMES_VENV. See Bonsai\README.md.
  pause
  exit /b 1
)
call "%PLAY_ENV%\Scripts\activate.bat"
if errorlevel 1 exit /b 1
"%PLAY_ENV%\Scripts\python.exe" -X utf8 -u "%~dp0ask.py" %*
if errorlevel 1 (
  pause
  exit /b 1
)
endlocal
