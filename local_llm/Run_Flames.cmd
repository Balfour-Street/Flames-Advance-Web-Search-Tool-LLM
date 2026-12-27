@echo off
setlocal
chcp 65001 >nul
title Flames - local LLM live search
set "PY_ENV=%FLAMES_VENV%"
if not defined PY_ENV if exist "%~dp0..\.venv\Scripts\python.exe" set "PY_ENV=%~dp0..\.venv"
if not defined PY_ENV set "PY_ENV=%VIRTUAL_ENV%"
if not defined PY_ENV if exist "%~dp0.venv-path" set /p "PY_ENV="<"%~dp0.venv-path"
if not exist "%PY_ENV%\Scripts\activate.bat" (
  echo Create .venv in the Flames folder or set FLAMES_VENV. See local_llm\README.md.
  pause
  exit /b 1
)
call "%PY_ENV%\Scripts\activate.bat"
if errorlevel 1 exit /b 1
"%PY_ENV%\Scripts\python.exe" -X utf8 -u "%~dp0ask.py" %*
if errorlevel 1 (
  pause
  exit /b 1
)
endlocal
