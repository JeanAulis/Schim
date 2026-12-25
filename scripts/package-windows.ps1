<#
.SYNOPSIS
    Build and package Schim Windows release artifacts (x64 and/or arm64).

.DESCRIPTION
    Builds schim-app for x86_64-pc-windows-msvc (x64) and/or aarch64-pc-windows-msvc (arm64),
    creates a portable .zip archive and an Inno Setup installer (.exe) per architecture,
    and writes a SHA256SUMS.txt file matching the shasum -a 256 format used on macOS.

    Debug symbols (.pdb) and Cargo intermediate build artifacts are never packaged.

.EXAMPLE
    .\scripts\package-windows.ps1
    Builds and packages both x64 and arm64 using the version in Cargo.toml into dist/windows.

.EXAMPLE
    .\scripts\package-windows.ps1 -Version 0.6.0 -Arch x64
    Builds and packages only x64 for version 0.6.0.

.EXAMPLE
    .\scripts\package-windows.ps1 -Arch arm64 -BinaryPath target\aarch64-pc-windows-msvc\release\schim-app.exe
    Packages an already-built arm64 executable without re-running cargo build.
#>

[CmdletBinding()]
param(
    [string]$Version = '',

    [ValidateSet('x64', 'arm64', 'all')]
    [string]$Arch = 'all',

    [string]$OutDir = 'dist/windows',

    [string]$BinaryPath = '',

    [switch]$SkipBuild,

    [switch]$SkipInstaller,

    [switch]$NoLocked,

    [string]$IsccPath = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Join-PathSegments {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Base,
        [Parameter(Mandatory = $true)]
        [string[]]$Segments
    )
    $result = $Base
    foreach ($segment in $Segments) {
        $result = Join-Path $result $segment
    }
    return $result
}

function Resolve-PackageVersion {
    param(
        [string]$RequestedVersion,
        [string]$RepoRoot
    )
    if (-not [string]::IsNullOrWhiteSpace($RequestedVersion)) {
        return $RequestedVersion.Trim().TrimStart('v', 'V')
    }

    Push-Location $RepoRoot
    try {
        $metaLines = & cargo metadata --no-deps --format-version 1
        if ($LASTEXITCODE -ne 0) {
            throw "cargo metadata failed with exit code $LASTEXITCODE"
        }
        $meta = ($metaLines -join "`n") | ConvertFrom-Json
        $pkg = $meta.packages | Where-Object { $_.name -eq 'schim-app' } | Select-Object -First 1
        if (-not $pkg -or [string]::IsNullOrWhiteSpace($pkg.version)) {
            throw 'Could not resolve schim-app version from cargo metadata.'
        }
        return $pkg.version.Trim()
    }
    finally {
        Pop-Location
    }
}

function ConvertTo-NumericVersion {
    param([Parameter(Mandatory = $true)][string]$SemVer)
    if ($SemVer -cnotmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$') {
        throw "Invalid SemVer version '$SemVer'. Expected format like 0.6.0, 1.0.0-alpha.1, or 2.0.0-canary.20261225."
    }
    foreach ($index in 1..3) {
        $segment = [uint64]$Matches[$index]
        if ($segment -gt 65535) {
            throw "Version component '$segment' in '$SemVer' exceeds the Windows PE / Inno Setup VersionInfoVersion 16-bit limit (0..65535)."
        }
    }
    # Keep the 4th segment at 0 so large prerelease identifiers (e.g. canary.20261225)
    # never overflow the Windows 16-bit (0..65535) PE version field limit.
    return "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"
}

function Resolve-IsccExecutable {
    param([string]$ExplicitPath)

    if (-not [string]::IsNullOrWhiteSpace($ExplicitPath)) {
        if (-not (Test-Path -LiteralPath $ExplicitPath -PathType Leaf)) {
            throw "Inno Setup compiler not found at specified -IsccPath: $ExplicitPath"
        }
        return (Resolve-Path -LiteralPath $ExplicitPath).Path
    }

    foreach ($cmdName in @('iscc.exe', 'iscc')) {
        $cmd = Get-Command $cmdName -ErrorAction SilentlyContinue
        if ($cmd -and $cmd.Source) {
            return $cmd.Source
        }
    }

    $candidates = @()
    $pf86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    $pf = [Environment]::GetEnvironmentVariable('ProgramFiles')
    $localAppData = [Environment]::GetEnvironmentVariable('LOCALAPPDATA')

    if ($pf86) {
        $candidates += Join-PathSegments -Base $pf86 -Segments @('Inno Setup 6', 'ISCC.exe')
    }
    if ($pf) {
        $candidates += Join-PathSegments -Base $pf -Segments @('Inno Setup 6', 'ISCC.exe')
    }
    if ($localAppData) {
        $candidates += Join-PathSegments -Base $localAppData -Segments @('Programs', 'Inno Setup 6', 'ISCC.exe')
    }

    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return $candidate
        }
    }

    throw (
        "Inno Setup 6 compiler (ISCC.exe) was not found. " +
        "Install it via 'choco install innosetup -y' or 'winget install JRSoftware.InnoSetup', " +
        "pass -IsccPath, or use -SkipInstaller to build only portable .zip archives."
    )
}

function New-PortableZip {
    param(
        [Parameter(Mandatory = $true)][string]$StageDir,
        [Parameter(Mandatory = $true)][string]$ZipPath
    )
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    if (Test-Path -LiteralPath $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force
    }
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $StageDir,
        $ZipPath,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $true
    )
}

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$IssPath = Join-PathSegments -Base $PSScriptRoot -Segments @('windows', 'Schim.iss')

if (-not [string]::IsNullOrWhiteSpace($BinaryPath) -and $Arch -eq 'all') {
    throw '-BinaryPath can only be used with a single -Arch (x64 or arm64), not -Arch all.'
}

$ResolvedVersion = Resolve-PackageVersion -RequestedVersion $Version -RepoRoot $RepoRoot
$NumericVersion = ConvertTo-NumericVersion -SemVer $ResolvedVersion

$OutPath = if ([System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir
} else {
    Join-Path $RepoRoot $OutDir
}
New-Item -ItemType Directory -Path $OutPath -Force | Out-Null
$OutPath = (Resolve-Path -LiteralPath $OutPath).Path

$ArchSpecs = @{
    x64 = @{
        Name         = 'x64'
        Target       = 'x86_64-pc-windows-msvc'
        InnoAllowed  = 'x64compatible'
        Inno64Bit    = 'x64compatible'
    }
    arm64 = @{
        Name         = 'arm64'
        Target       = 'aarch64-pc-windows-msvc'
        InnoAllowed  = 'arm64'
        Inno64Bit    = 'arm64'
    }
}

$SelectedArchs = if ($Arch -eq 'all') { @('x64', 'arm64') } else { @($Arch) }

$Iscc = $null
if (-not $SkipInstaller) {
    if (-not (Test-Path -LiteralPath $IssPath -PathType Leaf)) {
        throw "Inno Setup script not found: $IssPath"
    }
    $Iscc = Resolve-IsccExecutable -ExplicitPath $IsccPath
    Write-Host "Using Inno Setup compiler: $Iscc"
}

$RequiredDocs = @('LICENSE', 'README.md', 'README.en.md')
foreach ($doc in $RequiredDocs) {
    $docPath = Join-Path $RepoRoot $doc
    if (-not (Test-Path -LiteralPath $docPath -PathType Leaf)) {
        throw "Required package file not found: $docPath"
    }
}

$StageRoot = Join-Path $OutPath '.staging'
if (Test-Path -LiteralPath $StageRoot) {
    Remove-Item -LiteralPath $StageRoot -Recurse -Force
}
New-Item -ItemType Directory -Path $StageRoot -Force | Out-Null

$ProducedFiles = New-Object System.Collections.Generic.List[string]

try {
    foreach ($archName in $SelectedArchs) {
        $spec = $ArchSpecs[$archName]
        $target = $spec.Target
        Write-Host "`n==> Packaging Schim $ResolvedVersion for Windows $archName ($target)"

        $exePath = $null
        if (-not [string]::IsNullOrWhiteSpace($BinaryPath)) {
            if (-not (Test-Path -LiteralPath $BinaryPath -PathType Leaf)) {
                throw "Specified -BinaryPath does not exist: $BinaryPath"
            }
            $exePath = (Resolve-Path -LiteralPath $BinaryPath).Path
        }
        else {
            if (-not $SkipBuild) {
                $rustupCmd = Get-Command rustup -ErrorAction SilentlyContinue
                if ($rustupCmd) {
                    $installedTargets = @(& rustup target list --installed)
                    if ($LASTEXITCODE -eq 0 -and ($installedTargets -notcontains $target)) {
                        throw (
                            "Rust target '$target' is not installed. " +
                            "Run 'rustup target add $target' (and ensure MSVC $archName build tools are installed in Visual Studio)."
                        )
                    }
                }

                $cargoArgs = @('build', '--release')
                if (-not $NoLocked) {
                    $cargoArgs += '--locked'
                }
                $cargoArgs += @('-p', 'schim-app', '--target', $target)

                Write-Host "Running: cargo $($cargoArgs -join ' ')"
                Push-Location $RepoRoot
                try {
                    & cargo @cargoArgs
                    if ($LASTEXITCODE -ne 0) {
                        throw "cargo build failed for target '$target' with exit code $LASTEXITCODE"
                    }
                }
                finally {
                    Pop-Location
                }
            }

            $expectedExe = Join-PathSegments -Base $RepoRoot -Segments @('target', $target, 'release', 'schim-app.exe')
            if (-not (Test-Path -LiteralPath $expectedExe -PathType Leaf)) {
                throw "Compiled binary not found at $expectedExe"
            }
            $exePath = (Resolve-Path -LiteralPath $expectedExe).Path
        }

        $exeInfo = Get-Item -LiteralPath $exePath
        if ($exeInfo.Length -le 0) {
            throw "Executable is empty: $exePath"
        }

        # 1. Portable .zip archive
        $bundleDirName = "Schim-$ResolvedVersion-windows-$archName"
        $archStageDir = Join-Path $StageRoot $bundleDirName
        New-Item -ItemType Directory -Path $archStageDir -Force | Out-Null

        Copy-Item -LiteralPath $exePath -Destination (Join-Path $archStageDir 'Schim.exe') -Force
        foreach ($doc in $RequiredDocs) {
            Copy-Item -LiteralPath (Join-Path $RepoRoot $doc) -Destination (Join-Path $archStageDir $doc) -Force
        }

        # Guard against accidentally packaging debug symbols or build intermediates.
        $forbidden = @(
            Get-ChildItem -LiteralPath $archStageDir -Recurse -File | Where-Object {
                $_.Extension -in @('.pdb', '.d', '.lib', '.exp', '.ilk')
            }
        )
        if ($forbidden.Count -gt 0) {
            $forbiddenList = ($forbidden | ForEach-Object { $_.FullName }) -join ', '
            throw "Forbidden debug/intermediate files detected in staging dir: $forbiddenList"
        }

        $zipName = "$bundleDirName.zip"
        $zipPath = Join-Path $OutPath $zipName
        New-PortableZip -StageDir $archStageDir -ZipPath $zipPath
        $ProducedFiles.Add($zipPath)
        Write-Host "Created portable archive: $zipPath"

        # 2. Inno Setup installer (.exe)
        if (-not $SkipInstaller) {
            $setupBase = "Schim-$ResolvedVersion-windows-$archName-setup"
            $setupPath = Join-Path $OutPath "$setupBase.exe"
            if (Test-Path -LiteralPath $setupPath) {
                Remove-Item -LiteralPath $setupPath -Force
            }

            $repoRootArg = $RepoRoot.TrimEnd('\', '/')
            $outPathArg = $OutPath.TrimEnd('\', '/')
            $isccArgs = @(
                '/Q',
                "/DAppVersion=$ResolvedVersion",
                "/DNumericVersion=$NumericVersion",
                "/DArch=$archName",
                "/DArchAllowed=$($spec.InnoAllowed)",
                "/DArch64BitMode=$($spec.Inno64Bit)",
                "/DSourceExe=$exePath",
                "/DRepoRoot=$repoRootArg",
                "/DOutputDir=$outPathArg",
                "/DOutputBaseFilename=$setupBase",
                $IssPath
            )

            Write-Host "Running Inno Setup compiler for $setupBase.exe ..."
            & $Iscc @isccArgs
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC.exe failed for $archName with exit code $LASTEXITCODE"
            }
            if (-not (Test-Path -LiteralPath $setupPath -PathType Leaf)) {
                throw "Expected installer was not produced: $setupPath"
            }
            $ProducedFiles.Add($setupPath)
            Write-Host "Created installer: $setupPath"
        }
    }
}
finally {
    if (Test-Path -LiteralPath $StageRoot) {
        Remove-Item -LiteralPath $StageRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# 3. Write SHA256SUMS.txt covering all Windows artifacts for this version in OutPath.
$artifactPattern = "Schim-$ResolvedVersion-windows-*"
$artifactsToHash = @(
    Get-ChildItem -LiteralPath $OutPath -File -Filter $artifactPattern |
        Where-Object { $_.Extension -in @('.exe', '.zip') } |
        Sort-Object -Property @{ Expression = { $_.Name } }
)

if ($artifactsToHash.Count -eq 0) {
    throw "No release artifacts found in $OutPath matching $artifactPattern"
}

$checksumLines = New-Object System.Collections.Generic.List[string]
Write-Host "`n==> Summary ($OutPath)"
foreach ($item in $artifactsToHash) {
    $hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $checksumLines.Add("$hash  $($item.Name)")
    $sizeMiB = [Math]::Round($item.Length / 1MB, 2)
    Write-Host ("  {0,-48} {1,7:N2} MiB ({2} bytes)  {3}" -f $item.Name, $sizeMiB, $item.Length, $hash)
}

$sumsPath = Join-Path $OutPath 'SHA256SUMS.txt'
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($sumsPath, (($checksumLines -join "`n") + "`n"), $utf8NoBom)
Write-Host "OK: $sumsPath"
