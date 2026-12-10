@echo off
REM 1) compile the app   2) build the installer.  Run from this folder.
deno compile -A --no-terminal --icon icon.ico --include index.html --output VideoDownloader.exe server.ts || (echo Compile failed & pause & exit /b 1)
set ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe
if not exist "%ISCC%" set ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe
if not exist "%ISCC%" (echo Inno Setup 6 not found. Install it, then open installer.iss and press Compile. & pause & exit /b 1)
"%ISCC%" installer.iss && echo. && echo DONE: Output\VideoDownloader-Setup-1.0.exe
pause
