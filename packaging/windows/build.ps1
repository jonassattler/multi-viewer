# multi-viewer for Windows: one executable in a zip, checked by its self-test.
#
# Rust links its own code statically, and plotcore's C++ through plotcore-sys.
# +crt-static links the C runtime in too, and the cc crate reads the same flag and
# compiles plotcore with /MT to match. The executable then needs only what Windows
# itself provides (user32, opengl32 and the like), so nothing has to be deployed
# beside it and no Visual C++ redistributable has to be installed.
#
# Needs cargo and the MSVC build tools. Runs under Windows PowerShell 5.1 and pwsh.
#
# Usage: powershell -File packaging/windows/build.ps1 <output-dir>

param(
    [Parameter(Mandatory)] [string] $OutDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Windows PowerShell 5.1, the shell GitLab's Windows runners use, turns a native
# command's stderr into error records when its own output is redirected. Under 'Stop'
# that would end the script at cargo's first progress line, so the exit code decides.
function Invoke-Native([string] $What, [scriptblock] $Command) {
    $ErrorActionPreference = 'Continue'
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$What failed with exit code $LASTEXITCODE"
    }
}

$root = (Resolve-Path "$PSScriptRoot/../..").Path
$cargoToml = Get-Content "$root/Cargo.toml" -Raw
$version = [regex]::Match($cargoToml, '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"').Groups[1].Value

Write-Host "multi-viewer $version -> $OutDir"

$env:RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $root
try {
    Invoke-Native 'cargo build' { cargo build --release --locked -p multi-viewer }
} finally {
    Pop-Location
}
$exe = Join-Path $root 'target/release/multi-viewer.exe'

Write-Host '-- it runs its self-test'
Invoke-Native 'the self-test' { & $exe --self-test (Join-Path $root 'testdata/generated') }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$stage = Join-Path $OutDir 'multi-viewer'
if (Test-Path $stage) {
    Remove-Item -Recurse -Force $stage
}
New-Item -ItemType Directory $stage | Out-Null
Copy-Item $exe $stage

$zip = Join-Path $OutDir "multi-viewer-$version-windows-x86_64.zip"
if (Test-Path $zip) {
    Remove-Item -Force $zip
}
Compress-Archive -Path $stage -DestinationPath $zip
Remove-Item -Recurse -Force $stage
Write-Host ('wrote {0} ({1:N1} MB)' -f $zip, ((Get-Item $zip).Length / 1MB))
