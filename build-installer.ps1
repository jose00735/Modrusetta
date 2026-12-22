<#
.SYNOPSIS
    Builds Modrusetta's graphical installer for Windows, and the zip that holds it.
.DESCRIPTION
    Compiles Modrusetta and horizon-mod-porter, then packs both with Inno Setup into
    dist\Modrusetta-Setup-<version>.exe and dist\Modrusetta-<version>-windows-x64.zip.

    Needs Rust (https://rustup.rs) with the Visual Studio C++ build tools, Git, and Inno Setup 6.
.PARAMETER InstallTools
    Install Inno Setup with winget when it is missing.
.PARAMETER PorterRev
    The horizon-mod-porter commit to build.
.EXAMPLE
    .\build-installer.ps1 -InstallTools
#>
[CmdletBinding()]
param(
    [switch]$InstallTools,
    [string]$PorterRev = '05110bf4ffe0f90561143cbf4953b2f3a29c8338'
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Step($text) { Write-Host "`n== $text" -ForegroundColor DarkYellow }
function Run {
    $program, $rest = $args
    & $program @rest
    if ($LASTEXITCODE -ne 0) { throw "$program failed with exit code $LASTEXITCODE" }
}
function Find-Iscc {
    $onPath = Get-Command iscc -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe" |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}

Step 'Checking the tools'
foreach ($tool in 'cargo', 'git') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool isn't installed. Rust: https://rustup.rs  Git: https://git-scm.com" }
}
$iscc = Find-Iscc
if (-not $iscc -and $InstallTools) {
    Run winget install --id JRSoftware.InnoSetup --exact --silent --accept-package-agreements --accept-source-agreements
    $iscc = Find-Iscc
}
if (-not $iscc) { throw 'Inno Setup 6 is missing. Get it at https://jrsoftware.org/isdl.php, or run this script with -InstallTools.' }
$version = ([regex]'(?m)^version = "([^"]+)"').Match((Get-Content Cargo.toml -Raw)).Groups[1].Value
Write-Host "Modrusetta $version, Inno Setup at $iscc"

Step 'Modrusetta'
Run cargo build --release --locked

$porter = "build\porter-$($PorterRev.Substring(0, 10))"
if (Test-Path "$porter\horizon-mod-porter.exe") {
    Step 'horizon-mod-porter (already built)'
} else {
    Step 'horizon-mod-porter (about 10 minutes the first time)'
    # Built from a clone that is deleted afterwards. The porter compares the table in the folder it was built from with
    # the newest one online and files the differences as public GitHub issues; a clone left behind would grow old and
    # look like changes someone made.
    $clone = Join-Path ([IO.Path]::GetTempPath()) "porter-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
    $target = Join-Path $PSScriptRoot 'build\porter-target'
    try {
        Run git clone --quiet --config core.longpaths=true https://github.com/KubePixel/horizon-mod-porter $clone
        Run git -C $clone checkout --quiet $PorterRev
        Run cargo build --release --manifest-path "$clone\Cargo.toml" --target-dir $target
        New-Item -ItemType Directory -Force $porter | Out-Null
        Copy-Item "$clone\LICENSE" "$porter\LICENSE.txt"
        Copy-Item "$clone\THIRD-PARTY-NOTICES.md" "$porter\THIRD-PARTY-NOTICES.md"
        Copy-Item "$target\release\horizon-mod-porter.exe" $porter
    } finally {
        if (Test-Path $clone) { Remove-Item -Recurse -Force $clone }
    }
}

Step 'Files to install'
$stage = Join-Path $PSScriptRoot 'build\stage'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\engines", "$stage\licenses" | Out-Null
Copy-Item target\release\modrusetta.exe "$stage\Modrusetta.exe"
Copy-Item "$porter\horizon-mod-porter.exe" "$stage\engines"
Copy-Item "$porter\LICENSE.txt" "$stage\licenses\horizon-mod-porter-LGPL-3.0.txt"
Copy-Item "$porter\THIRD-PARTY-NOTICES.md" "$stage\licenses\horizon-mod-porter-notices.md"
Copy-Item THIRD-PARTY.md, licenses\* "$stage\licenses"
(Get-Content "$stage\licenses\THIRD-PARTY.md" -Raw).Replace('05110bf4ffe0f90561143cbf4953b2f3a29c8338', $PorterRev) | Set-Content -Encoding utf8 "$stage\licenses\THIRD-PARTY.md"

Step 'The installer'
$dist = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
Run $iscc /Q "/DAppVersion=$version" "/DStage=$stage" "/DDist=$dist" installer\modrusetta.iss
$setup = "$dist\Modrusetta-Setup-$version.exe"
$zip = "$dist\Modrusetta-$version-windows-x64.zip"
Compress-Archive -Force -Path $setup -DestinationPath $zip

Write-Host "`nInstaller: $setup"
Write-Host "Zip:       $zip"
