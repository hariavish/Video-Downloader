@echo off
REM 1) build frontend bundle -> index.html  2) compile Grabber.exe  3) build Inno Setup installer
call npm run build || (echo Frontend build failed & pause & exit /b 1)
deno compile -A --no-terminal --icon icon.ico --include index.html --output Grabber.exe server.ts || (echo Compile failed & pause & exit /b 1)
set ISCC=%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe
if not exist "%ISCC%" set ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe
if not exist "%ISCC%" (echo Inno Setup 6 not found. Install it, then open installer.iss and press Compile. & pause & exit /b 1)
"%ISCC%" installer.iss && echo. && echo DONE: Output\Grabber-Setup-2.0.exe
pause
