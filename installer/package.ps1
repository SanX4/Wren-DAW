<#
.SYNOPSIS
Builds everything a Wren release offers for download, into target\dist\release:
the setup program, the portable zip and SHA256SUMS.txt.

.DESCRIPTION
Needs what an ASIO build needs (see the README) and Inno Setup 6.6 or newer.
The version comes from Cargo.toml.

.PARAMETER SkipBuild
Package the programs already in target\dist instead of building them again.
#>
[CmdletBinding()]
param([switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$utf8 = New-Object Text.UTF8Encoding $false

$cargoToml = [IO.File]::ReadAllText((Join-Path $repo 'Cargo.toml'))
if ($cargoToml -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"') { throw 'No version found in Cargo.toml.' }
$version = $Matches[1]

$compiler = @(
    (Get-Command iscc.exe -ErrorAction SilentlyContinue | ForEach-Object Source)
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $compiler) { throw 'Inno Setup was not found. Get it from https://jrsoftware.org/isdl.php' }

$target = 'x86_64-pc-windows-msvc'
$built = Join-Path $repo "target\dist\$target\release"

if (-not $SkipBuild) {
    # A program that needs no Visual C++ runtime, with the builder's folder
    # names kept out of it.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $before = $env:RUSTFLAGS
    $env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$cargoHome\registry\src=crates --remap-path-prefix=$repo=wren"
    Push-Location $repo
    try {
        cargo build --release -p ld-app --features asio --target $target --target-dir target\dist
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed.' }
    } finally {
        Pop-Location
        $env:RUSTFLAGS = $before
    }
}

$release = Join-Path $repo 'target\dist\release'
$stage = Join-Path $repo 'target\dist\stage'
$portableName = "Wren-$version-portable"
$files = Join-Path $stage $portableName
foreach ($folder in $release, $stage) {
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
}
New-Item -ItemType Directory -Force $release, $files | Out-Null

# Text files get Windows line endings, so every editor shows them properly.
function Copy-Text([string]$from, [string]$to) {
    $text = [IO.File]::ReadAllText($from).Replace('{VERSION}', $version)
    [IO.File]::WriteAllText($to, ($text -replace "`r?`n", "`r`n"), $utf8)
}
Copy-Item (Join-Path $built 'wren.exe'), (Join-Path $built 'wren-cli.exe') $files
Copy-Text (Join-Path $repo 'LICENSE') (Join-Path $files 'LICENSE.txt')
Copy-Text (Join-Path $repo 'THIRD-PARTY-LICENSES.txt') (Join-Path $files 'THIRD-PARTY-LICENSES.txt')
Copy-Text (Join-Path $PSScriptRoot 'README.txt') (Join-Path $files 'README.txt')

# The setup is made first: an installed copy must not carry portable.txt.
& $compiler /Qp "/DAppVersion=$version" "/DSourceDir=$files" "/DOutputDir=$release" (Join-Path $PSScriptRoot 'wren.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }

Copy-Text (Join-Path $PSScriptRoot 'portable.txt') (Join-Path $files 'portable.txt')
Compress-Archive -Path $files -DestinationPath (Join-Path $release "Wren-$version-windows-x64-portable.zip") -CompressionLevel Optimal

$sums = Get-ChildItem $release -File | Sort-Object Name | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
}
[IO.File]::WriteAllText((Join-Path $release 'SHA256SUMS.txt'), ($sums -join "`n") + "`n", $utf8)

Remove-Item $stage -Recurse -Force
Get-ChildItem $release | Select-Object Name, Length | Format-Table -AutoSize
Get-Content (Join-Path $release 'SHA256SUMS.txt')
