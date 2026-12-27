param([switch]$Offline)
$ErrorActionPreference='Stop'
Push-Location -LiteralPath $PSScriptRoot
$oldLib=$env:LIB
$oldSqlite=$env:SQLITE3_LIB_DIR
$savedFlags=$env:CARGO_ENCODED_RUSTFLAGS
try {
    # Strip machine-specific paths from compiler diagnostics embedded in binaries.
    $sep=[char]31
    $encoded=if ($savedFlags) {$savedFlags} elseif ($env:RUSTFLAGS) {($env:RUSTFLAGS -split '\s+') -join $sep}
    $cargoRoot=if ($env:CARGO_HOME) {$env:CARGO_HOME} else {Join-Path $HOME '.cargo'}
    $remap=@("--remap-path-prefix=$HOME=/home/builder","--remap-path-prefix=$cargoRoot=/cargo","--remap-path-prefix=$PSScriptRoot=/flames")
    if ($encoded) { $remap=@($encoded)+$remap }
    $env:CARGO_ENCODED_RUSTFLAGS=$remap -join $sep
    $sdk=Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\Lib\*\um\x64\winsqlite3.lib" | Sort-Object FullName -Descending | Select-Object -First 1
    if (!$sdk) { throw "Install a Windows 10 or 11 SDK with the x64 Windows SQLite import library." }
    $target=if($env:CARGO_TARGET_DIR){$env:CARGO_TARGET_DIR}else{Join-Path $PSScriptRoot 'target'}
    $env:SQLITE3_LIB_DIR=Join-Path $target "windows-sqlite"
    New-Item -ItemType Directory -Force -Path $env:SQLITE3_LIB_DIR | Out-Null
    Copy-Item -LiteralPath $sdk.FullName -Destination (Join-Path $env:SQLITE3_LIB_DIR "sqlite3.lib")
    $um=$sdk.Directory.FullName
    $ucrt=Join-Path $sdk.Directory.Parent.Parent.FullName "ucrt\x64"
    $runtime=Get-ChildItem -Path "$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\lib\x64\msvcrt.lib","$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\lib\onecore\x64\msvcrt.lib" -ErrorAction SilentlyContinue | Select-Object -First 1
    $env:LIB="$env:SQLITE3_LIB_DIR;$oldLib;$um;$ucrt"
    if ($runtime){ $env:LIB="$env:LIB;$($runtime.Directory.FullName)" }
    $flags=@('--locked','--release')
    if($Offline){$flags+='--offline'}
    cargo build @flags
    if($LASTEXITCODE){throw 'Release build failed'}
    cargo test @flags
    if($LASTEXITCODE){throw 'Unit tests failed'}
    Copy-Item -LiteralPath (Join-Path $target 'release\flames.exe') -Destination (Join-Path $PSScriptRoot 'flames.exe')
    .\flames.exe --version
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS=$savedFlags
    $env:LIB=$oldLib
    $env:SQLITE3_LIB_DIR=$oldSqlite
    Pop-Location
}
