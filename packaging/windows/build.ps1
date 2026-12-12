# multi-viewer for Windows: one executable in a zip, checked by its self-test.
#
# Rust links its own code statically, and plotcore's C++ through plotcore-sys.
# +crt-static links the C runtime in too, and the cc crate reads the same flag and
# compiles plotcore with /MT to match. The executable then needs only what Windows
# itself provides (user32, opengl32 and the like), so nothing has to be deployed
# beside it and no Visual C++ redistributable has to be installed. The import check
# below holds it to that.
#
# opengl32.dll is delay-loaded: Windows loads it at the first GL call, not at start.
# Every desktop Windows has it, but Windows Server Core (GitLab's Windows runners) does
# not. Without delay-loading, the executable could not start there to run its headless
# self-test, which never calls GL.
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
    # cargo rustc: the extra linker arguments go to the executable alone, and the
    # dependencies stay the ones `cargo build` and `cargo test --release` share.
    Invoke-Native 'cargo rustc' {
        cargo rustc --release --locked -p multi-viewer --bin multi-viewer -- `
            -C link-arg=/DELAYLOAD:opengl32.dll -C link-arg=delayimp.lib
    }
} finally {
    Pop-Location
}
$exe = Join-Path $root 'target/release/multi-viewer.exe'

# The DLLs it imports at start (the delay-loaded ones are listed apart and not here).
# A Visual C++ runtime among them would be missing on a fresh Windows. A DLL missing
# here would stop the self-test with nothing but exit code 0xC0000135.
Write-Host '-- what it imports'
$vswhere = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
$dumpbin = & $vswhere -latest -products * -find 'VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe' |
    Select-Object -First 1
if (-not $dumpbin) {
    throw 'there is no dumpbin.exe in the Visual Studio build tools'
}
$lines = @(& $dumpbin /nologo /dependents $exe)
$start = [array]::IndexOf(($lines | ForEach-Object { $_.Trim() }), 'Image has the following dependencies:')
if ($start -lt 0) {
    throw "dumpbin printed no dependencies for $exe"
}
$imports = @()
foreach ($line in $lines[($start + 1)..($lines.Count - 1)]) {
    $name = $line.Trim()
    if ($name -match '\.dll$') {
        $imports += $name
    } elseif ($imports.Count -gt 0) {
        break
    }
}
$problems = @()
foreach ($dll in $imports) {
    if ($dll -match '^(vcruntime|msvcp|concrt|vccorlib|ucrtbase)|^api-ms-win-crt-') {
        $state = 'a C runtime DLL; +crt-static should have linked it in'
        $problems += $dll
    } elseif ($dll -match '^(api|ext)-ms-') {
        $state = 'API set'
    } elseif (Test-Path (Join-Path "$env:SystemRoot/System32" $dll)) {
        $state = 'Windows'
    } else {
        $state = 'MISSING on this machine'
        $problems += $dll
    }
    Write-Host ('  {0,-28} {1}' -f $dll, $state)
}
if ($problems.Count -gt 0) {
    throw "the executable imports what it cannot load here: $($problems -join ', ')"
}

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
exit 0
