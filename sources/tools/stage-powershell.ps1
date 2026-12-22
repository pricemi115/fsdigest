#!/usr/bin/env pwsh
# SPDX-License-Identifier: MIT OR Apache-2.0
#Requires -Version 5.1
<#
.SYNOPSIS
Assembles the publishable FsDigest PowerShell module from the module sources
and one fsdigest engine for each supported platform.

.DESCRIPTION
Copies the module manifest, module, format file and help from
sources/powershell/FsDigest, the license and notice files from the repository
root, and the engines from EngineDir into one folder named FsDigest, ready to
publish or to import. The module's tests are left out.

Before anything is written it checks that the manifest's ModuleVersion equals
the VERSION file, that every legal file exists, and that every engine is a
real executable for the platform its folder names: a Windows program for the
win-* platforms, a 64-bit macOS program for the osx-* platforms, and the right
CPU in each case. The module itself checks, when it loads, that the engine's
version is its own, so a stale engine is also caught by the first import.

The folder is built beside the output and moved into place only when complete,
so a failed run leaves no half-built module. An earlier staged module in the
output folder is replaced; any other existing folder is refused.

.PARAMETER EngineDir
[string] A folder holding one subfolder for each platform (win-x64, win-arm64,
osx-arm64, osx-x64), each with the engine: fsdigest.exe on Windows, fsdigest on
macOS.

.PARAMETER Output
[string] The module folder to create. Its name must be FsDigest. Defaults to
dist/powershell/FsDigest under the repository root.

.PARAMETER Rid
[string[]] The platforms to include. Defaults to all four.

.PARAMETER RepositoryRoot
[string] The repository root. Defaults to the folder two levels above this
script.

.INPUTS
None.

.OUTPUTS
None. A line says where the module was staged.

.EXAMPLE
pwsh sources/tools/stage-powershell.ps1 -EngineDir ./engines

Stages the module into dist/powershell/FsDigest using the engines in
./engines/win-x64, ./engines/win-arm64, ./engines/osx-arm64 and
./engines/osx-x64.

.EXAMPLE
pwsh sources/tools/stage-powershell.ps1 -EngineDir ./engines -Output /tmp/FsDigest

Stages the module into /tmp/FsDigest.

.NOTES
Throws, and exits non-zero, when any check fails. Windows PowerShell 5.1 and
PowerShell 7 both run it.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$EngineDir,

    [string]$Output,

    [ValidateSet('win-x64', 'win-arm64', 'osx-arm64', 'osx-x64')]
    [string[]]$Rid = @('win-x64', 'win-arm64', 'osx-arm64', 'osx-x64'),

    [string]$RepositoryRoot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not $RepositoryRoot) {
    $RepositoryRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
}
$RepositoryRoot = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($RepositoryRoot)
if (-not $Output) {
    $Output = [System.IO.Path]::Combine($RepositoryRoot, 'dist', 'powershell', 'FsDigest')
}
$Output = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($Output).TrimEnd('\', '/')
$EngineDir = $PSCmdlet.GetUnresolvedProviderPathFromPSPath($EngineDir)

$moduleDir = [System.IO.Path]::Combine($RepositoryRoot, 'sources', 'powershell', 'FsDigest')
$legalFiles = @('LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'THIRD-PARTY-NOTICES')
$moduleFiles = @('FsDigest.psd1', 'FsDigest.psm1', 'FsDigest.Format.ps1xml')

<#
.SYNOPSIS
Tells which platform an executable file was built for.

.DESCRIPTION
Reads the file's header. A Windows program (PE) says its CPU in the COFF
header; a 64-bit macOS program (Mach-O) says it near the start. Anything else,
including a universal macOS binary, is not recognised.

.PARAMETER Path
[string] The file to inspect.

.OUTPUTS
[string] win-x64, win-arm64, osx-arm64 or osx-x64, or $null when the file is
none of those.

.NOTES
Throws when the file cannot be read.
#>
function Get-EnginePlatform {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [string]$Path
    )

    $buffer = [byte[]]::new(4096)
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $count = $stream.Read($buffer, 0, $buffer.Length)
    }
    finally {
        $stream.Dispose()
    }

    if ($count -ge 64 -and $buffer[0] -eq 0x4D -and $buffer[1] -eq 0x5A) {
        $offset = [System.BitConverter]::ToInt32($buffer, 0x3C)
        if ($offset -ge 0 -and ($offset + 6) -le $count -and $buffer[$offset] -eq 0x50 -and $buffer[$offset + 1] -eq 0x45 -and $buffer[$offset + 2] -eq 0 -and $buffer[$offset + 3] -eq 0) {
            $machine = [System.BitConverter]::ToUInt16($buffer, $offset + 4)
            if ($machine -eq 0x8664) { return 'win-x64' }
            if ($machine -eq 0xAA64) { return 'win-arm64' }
        }
        return $null
    }
    if ($count -ge 8 -and $buffer[0] -eq 0xCF -and $buffer[1] -eq 0xFA -and $buffer[2] -eq 0xED -and $buffer[3] -eq 0xFE) {
        $cpu = [System.BitConverter]::ToUInt32($buffer, 4)
        if ($cpu -eq 0x0100000C) { return 'osx-arm64' }
        if ($cpu -eq 0x01000007) { return 'osx-x64' }
    }
    return $null
}

<#
.SYNOPSIS
Finds the engine for one platform and checks that it is built for it.

.PARAMETER Platform
[string] win-x64, win-arm64, osx-arm64 or osx-x64.

.OUTPUTS
[string] The full path of the engine file.

.NOTES
Throws when the file is missing, empty, or built for another platform.
#>
function Resolve-Engine {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [string]$Platform
    )

    $name = if ($Platform -like 'win-*') { 'fsdigest.exe' } else { 'fsdigest' }
    $path = [System.IO.Path]::Combine($EngineDir, $Platform, $name)
    if (-not [System.IO.File]::Exists($path)) {
        throw "No engine for ${Platform}: expected $path"
    }
    if ((Get-Item -LiteralPath $path).Length -eq 0) {
        throw "The engine for $Platform is empty: $path"
    }
    $built = Get-EnginePlatform -Path $path
    if ($built -ne $Platform) {
        $found = if ($built) { $built } else { 'not a recognised executable' }
        throw "The engine in the $Platform folder is $found, not $Platform ($path)"
    }
    $path
}

<#
.SYNOPSIS
Tells whether one folder is the same as, or inside, another.

.PARAMETER Child
[string] The full path that may be inside.

.PARAMETER Parent
[string] The full path that may contain it.

.OUTPUTS
[bool] True when Child equals Parent or lies below it. Case is ignored.
#>
function Test-PathInside {
    [CmdletBinding()]
    [OutputType([bool])]
    param(
        [Parameter(Mandatory)]
        [string]$Child,

        [Parameter(Mandatory)]
        [string]$Parent
    )

    $separators = [char[]]@([System.IO.Path]::DirectorySeparatorChar, [System.IO.Path]::AltDirectorySeparatorChar)
    $childPath = $Child.TrimEnd($separators)
    $parentPath = $Parent.TrimEnd($separators)
    if ($childPath.Equals($parentPath, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $true
    }
    $childPath.StartsWith($parentPath + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase) -or
        $childPath.StartsWith($parentPath + [System.IO.Path]::AltDirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)
}

$version = (Get-Content -LiteralPath ([System.IO.Path]::Combine($RepositoryRoot, 'VERSION')) -Raw).Trim()
$manifest = Import-PowerShellDataFile -LiteralPath ([System.IO.Path]::Combine($moduleDir, 'FsDigest.psd1'))
if ($manifest.ModuleVersion -ne $version) {
    throw "FsDigest.psd1 has ModuleVersion $($manifest.ModuleVersion) but VERSION is $version. Run tools/sync-version."
}

foreach ($file in $moduleFiles) {
    $path = [System.IO.Path]::Combine($moduleDir, $file)
    if (-not [System.IO.File]::Exists($path)) {
        throw "The module file $file is missing from $moduleDir"
    }
}
if (-not [System.IO.Directory]::Exists([System.IO.Path]::Combine($moduleDir, 'en-US'))) {
    throw "The en-US help folder is missing from $moduleDir"
}
foreach ($file in $legalFiles) {
    if (-not [System.IO.File]::Exists([System.IO.Path]::Combine($RepositoryRoot, $file))) {
        throw "The legal file $file is missing from $RepositoryRoot"
    }
}

$engines = [ordered]@{}
foreach ($platform in $Rid) {
    $engines[$platform] = Resolve-Engine -Platform $platform
}

if ([System.IO.Path]::GetFileName($Output) -cne 'FsDigest') {
    throw "The output folder must be named FsDigest, not '$([System.IO.Path]::GetFileName($Output))'."
}
$sourcesDir = [System.IO.Path]::Combine($RepositoryRoot, 'sources')
if ((Test-PathInside -Child $Output -Parent $sourcesDir) -or (Test-PathInside -Child $moduleDir -Parent $Output)) {
    throw "The output folder $Output overlaps the module sources; it was not touched."
}
if ([System.IO.Directory]::Exists($Output)) {
    $isEmpty = @(Get-ChildItem -LiteralPath $Output -Force).Count -eq 0
    $isStagedModule = [System.IO.File]::Exists([System.IO.Path]::Combine($Output, 'FsDigest.psd1'))
    if (-not ($isEmpty -or $isStagedModule)) {
        throw "$Output exists and is not a staged FsDigest module; it was not touched."
    }
}

$parent = Split-Path -Parent $Output
New-Item -ItemType Directory -Path $parent -Force | Out-Null
$work = [System.IO.Path]::Combine($parent, 'FsDigest.staging-' + [guid]::NewGuid().ToString('N'))
$previous = $null
try {
    New-Item -ItemType Directory -Path $work | Out-Null
    foreach ($file in $moduleFiles) {
        Copy-Item -LiteralPath ([System.IO.Path]::Combine($moduleDir, $file)) -Destination $work
    }
    Copy-Item -LiteralPath ([System.IO.Path]::Combine($moduleDir, 'en-US')) -Destination $work -Recurse
    foreach ($file in $legalFiles) {
        Copy-Item -LiteralPath ([System.IO.Path]::Combine($RepositoryRoot, $file)) -Destination $work
    }
    foreach ($platform in $engines.Keys) {
        $folder = [System.IO.Path]::Combine($work, 'bin', $platform)
        New-Item -ItemType Directory -Path $folder -Force | Out-Null
        Copy-Item -LiteralPath $engines[$platform] -Destination $folder
    }

    Test-ModuleManifest -Path ([System.IO.Path]::Combine($work, 'FsDigest.psd1')) | Out-Null

    if ([System.IO.Directory]::Exists($Output)) {
        $previous = $work + '.previous'
        Move-Item -LiteralPath $Output -Destination $previous
    }
    Move-Item -LiteralPath $work -Destination $Output
    if ($previous) {
        Remove-Item -LiteralPath $previous -Recurse -Force -ErrorAction SilentlyContinue
        if ([System.IO.Directory]::Exists($previous)) {
            Write-Warning "The earlier module could not be deleted and was left at $previous"
        }
    }
}
catch {
    if ($previous -and [System.IO.Directory]::Exists($previous) -and -not [System.IO.Directory]::Exists($Output)) {
        Move-Item -LiteralPath $previous -Destination $Output
    }
    if ([System.IO.Directory]::Exists($work)) {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
    throw
}

Write-Output "Staged FsDigest $version in $Output ($($engines.Keys -join ', '))"
