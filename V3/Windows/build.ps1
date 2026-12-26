param(
    [ValidateSet("test", "build", "release", "check", "dev")]
    [string]$Mode = "test"
)

$ErrorActionPreference = "Stop"
$vsVars = "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvarsall.bat"
if (-not (Test-Path $vsVars)) {
    throw "Visual Studio Build Tools vcvarsall.bat not found at: $vsVars"
}

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if ((Test-Path $cargoBin) -and -not ($env:PATH -split ';' | Where-Object { $_ -eq $cargoBin })) {
    $env:PATH = "$cargoBin;$env:PATH"
}

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

switch ($Mode) {
    "check" {
        npm run build
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo check --manifest-path src-tauri\Cargo.toml --tests"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo check --manifest-path src-tauri\Cargo.toml --features custom-protocol --tests"
        exit $LASTEXITCODE
    }
    "test" {
        npm run build
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo test --manifest-path src-tauri\Cargo.toml --features custom-protocol"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo check --manifest-path src-tauri\Cargo.toml --tests"
        exit $LASTEXITCODE
    }
    "build" {
        # Standalone debug executable with embedded ../dist frontend assets (no Vite dev server needed)
        npm run build
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo build --manifest-path src-tauri\Cargo.toml --features custom-protocol"
        exit $LASTEXITCODE
    }
    "release" {
        # Standalone release executable + Inno Setup 6 Windows Installer
        npm run build
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cmd /c "`"$vsVars`" x64 >nul && cargo build --manifest-path src-tauri\Cargo.toml --release --features custom-protocol"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
        if (Test-Path $iscc) {
            & $iscc (Join-Path $root "installer\GrabberV3.iss")
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        }
        exit 0
    }
    "dev" {
        # Live Vite HMR development mode (intentionally uses localhost:1420)
        cmd /c "`"$vsVars`" x64 >nul && npm run tauri:dev"
        exit $LASTEXITCODE
    }
}
