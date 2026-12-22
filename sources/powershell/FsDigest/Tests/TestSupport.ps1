# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Shared helpers for the FsDigest Pester suites: locating the built engine,
# staging a copy of the module with that engine in bin/<rid>/, and building
# the fixture trees the golden cases use. Dot-source it from BeforeAll.

$script:SourcesDir = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($PSScriptRoot, '..', '..', '..'))
$script:ModuleDir = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($PSScriptRoot, '..'))

<#
.SYNOPSIS
Tells whether the tests run on Windows, on any PowerShell edition.

.OUTPUTS
[bool] True on Windows.
#>
function Test-OnWindows {
    [CmdletBinding()]
    [OutputType([bool])]
    param()
    [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Windows)
}

<#
.SYNOPSIS
Finds the freshest engine build to test.

.DESCRIPTION
Uses $env:FSDIGEST_TEST_CLI when set; otherwise the newer of the debug and
release builds under sources/target.

.OUTPUTS
[string] Full path of the engine.

.NOTES
Throws when no build exists, saying how to make one.
#>
function Get-TestCliPath {
    [CmdletBinding()]
    [OutputType([string])]
    param()

    if ($env:FSDIGEST_TEST_CLI) {
        return (Resolve-Path -LiteralPath $env:FSDIGEST_TEST_CLI).ProviderPath
    }
    $name = if (Test-OnWindows) { 'fsdigest.exe' } else { 'fsdigest' }
    $builds = foreach ($buildType in 'debug', 'release') {
        $candidate = Join-Path (Join-Path (Join-Path $script:SourcesDir 'target') $buildType) $name
        if (Test-Path -LiteralPath $candidate -PathType Leaf) { Get-Item -LiteralPath $candidate }
    }
    if (-not $builds) {
        throw "No fsdigest build found. Run: cargo build --manifest-path sources/Cargo.toml -p fsdigest"
    }
    ($builds | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}

<#
.SYNOPSIS
Names the bin/<rid> folder this machine's engine belongs in.

.OUTPUTS
[string] For example 'osx-arm64'.
#>
function Get-TestRid {
    [CmdletBinding()]
    [OutputType([string])]
    param()

    $cpu = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    $os = if (Test-OnWindows) { 'win' } else { 'osx' }
    "$os-$cpu"
}

<#
.SYNOPSIS
Copies the module to a scratch folder and puts an engine in its bin folder.

.PARAMETER Destination
[string] An existing folder to stage into.

.PARAMETER CliPath
[string] The engine to install. Defaults to the freshest build.

.OUTPUTS
[string] Path of the staged module manifest, ready for Import-Module.
#>
function New-StagedModule {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [string]$Destination,

        [string]$CliPath = (Get-TestCliPath)
    )

    $staged = Join-Path $Destination 'FsDigest'
    New-Item -ItemType Directory -Path $staged -Force | Out-Null
    foreach ($file in 'FsDigest.psd1', 'FsDigest.psm1', 'FsDigest.Format.ps1xml') {
        Copy-Item -LiteralPath (Join-Path $script:ModuleDir $file) -Destination $staged
    }
    Copy-Item -LiteralPath (Join-Path $script:ModuleDir 'en-US') -Destination $staged -Recurse
    $bin = Join-Path (Join-Path $staged 'bin') (Get-TestRid)
    New-Item -ItemType Directory -Path $bin -Force | Out-Null
    Copy-Item -LiteralPath $CliPath -Destination (Join-Path $bin ([System.IO.Path]::GetFileName($CliPath)))
    Join-Path $staged 'FsDigest.psd1'
}

<#
.SYNOPSIS
Creates a symbolic link whose target is stored exactly as given.

.DESCRIPTION
On Windows the link is made with mklink, because New-Item in Windows
PowerShell 5.1 resolves a relative target against the current folder and
rejects a target that does not exist yet. The link is a folder link when the
target, read relative to the link's own folder, is a folder, and a file link
otherwise. A dangling target therefore gives a file link. Elsewhere New-Item
does the work.

.PARAMETER Path
[string] The full path of the link to create.

.PARAMETER Target
[string] What the link points at, relative to the link's folder or absolute.

.NOTES
Throws when the link cannot be made, for example without the privilege to
create symbolic links.
#>
function New-TestSymlink {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Target
    )

    if (-not (Test-OnWindows)) {
        New-Item -ItemType SymbolicLink -Path $Path -Target $Target -ErrorAction Stop | Out-Null
        return
    }
    $native = $Target.Replace('/', '\')
    $resolved = [System.IO.Path]::Combine((Split-Path -Parent $Path), $native)
    $arguments = @('/c', 'mklink')
    if ([System.IO.Directory]::Exists($resolved)) { $arguments += '/D' }
    $arguments += @($Path, $native)
    $output = & cmd.exe @arguments 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "mklink failed for $Path -> $($Target): $output"
    }
}

<#
.SYNOPSIS
Tells whether this process can create symbolic links.

.OUTPUTS
[bool] True when a link could be made.
#>
function Test-CanSymlink {
    [CmdletBinding()]
    [OutputType([bool])]
    param()

    $probe = Join-Path ([System.IO.Path]::GetTempPath()) ("fsdigest-probe-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $probe | Out-Null
    try {
        [System.IO.File]::WriteAllText((Join-Path $probe 'target'), 'x')
        New-TestSymlink -Path (Join-Path $probe 'link') -Target 'target'
        $true
    }
    catch {
        $false
    }
    finally {
        Remove-Item -LiteralPath $probe -Recurse -Force
    }
}

<#
.SYNOPSIS
Tells whether a file can be made unreadable for the current user.

.OUTPUTS
[bool] False on Windows and for root.
#>
function Test-CanMakeUnreadable {
    [CmdletBinding()]
    [OutputType([bool])]
    param()
    -not (Test-OnWindows) -and ([Environment]::UserName -ne 'root')
}

<#
.SYNOPSIS
Produces the deterministic bytes a 'gen' manifest line asks for.

.DESCRIPTION
x = (x * 1664525 + 1013904223) mod 2^32, emitting the top byte of each new x,
starting from the seed. The same generator the Rust and Node tests use.

.PARAMETER Size
[int] Number of bytes.

.PARAMETER Seed
[uint32] Initial state.

.OUTPUTS
[byte[]] The bytes.
#>
function New-GeneratedData {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([byte[]])]
    param(
        [Parameter(Mandatory)][int]$Size,
        [Parameter(Mandatory)][uint32]$Seed
    )

    $bytes = [byte[]]::new($Size)
    [uint64]$x = $Seed
    for ($i = 0; $i -lt $Size; $i++) {
        $x = ($x * 1664525 + 1013904223) -band [uint64]4294967295
        $bytes[$i] = [byte]($x -shr 24)
    }
    , $bytes
}

<#
.SYNOPSIS
Expands the two escapes a manifest allows in text: \n and \\.

.PARAMETER Text
[string] The text as written in the manifest.

.OUTPUTS
[string] The text with the escapes expanded.
#>
function ConvertFrom-ManifestText {
    [CmdletBinding()]
    [OutputType([string])]
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Text)

    $builder = [System.Text.StringBuilder]::new()
    for ($i = 0; $i -lt $Text.Length; $i++) {
        if ($Text[$i] -ne '\') {
            [void]$builder.Append($Text[$i])
            continue
        }
        $i++
        if ($Text[$i] -eq 'n') { [void]$builder.Append("`n") }
        elseif ($Text[$i] -eq '\') { [void]$builder.Append('\') }
        else { throw "Unsupported manifest escape '\$($Text[$i])'." }
    }
    $builder.ToString()
}

<#
.SYNOPSIS
Builds a scratch folder holding every tree the golden cases refer to.

.DESCRIPTION
Copies the committed trees (without any .DS_Store) and applies
fixtures/test-trees.manifest: folders, files, symbolic links, then chmod
lines last. Symbolic links are skipped where the process cannot make them.

.OUTPUTS
[string] The scratch folder. Remove it with Remove-FixtureWork.
#>
function New-FixtureWork {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([string])]
    param()

    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("fsdigest-ps-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    $trees = Join-Path (Join-Path $script:SourcesDir 'fixtures') 'trees'
    Copy-Item -Path (Join-Path $trees '*') -Destination $work -Recurse -Force
    Get-ChildItem -LiteralPath $work -Recurse -Force -Filter '.DS_Store' | Remove-Item -Force

    $symlinks = Test-CanSymlink
    $chmods = [System.Collections.Generic.List[object]]::new()
    $manifest = Join-Path (Join-Path $script:SourcesDir 'fixtures') 'test-trees.manifest'
    foreach ($line in [System.IO.File]::ReadAllLines($manifest)) {
        if ($line.Trim() -eq '' -or $line.StartsWith('#')) { continue }
        $parts = $line.Split(' ')
        $full = Join-Path $work $parts[1]
        $parent = Split-Path -Parent $full
        switch ($parts[0]) {
            'dir' { New-Item -ItemType Directory -Path $full -Force | Out-Null }
            'file' {
                New-Item -ItemType Directory -Path $parent -Force | Out-Null
                if ($parts[2] -eq 'text') {
                    $text = ''
                    if ($parts.Length -gt 3) {
                        $text = ConvertFrom-ManifestText -Text ($parts[3..($parts.Length - 1)] -join ' ')
                    }
                    [System.IO.File]::WriteAllBytes($full, [System.Text.UTF8Encoding]::new($false).GetBytes($text))
                }
                else {
                    [System.IO.File]::WriteAllBytes($full, (New-GeneratedData -Size ([int]$parts[3]) -Seed ([uint32]$parts[4])))
                }
            }
            'symlink' {
                if ($symlinks) {
                    New-Item -ItemType Directory -Path $parent -Force | Out-Null
                    New-TestSymlink -Path $full -Target $parts[2]
                }
            }
            'chmod' { $chmods.Add(@($full, [Convert]::ToInt32($parts[2], 8))) }
            default { throw "Unknown manifest operation in: $line" }
        }
    }
    if (Test-CanMakeUnreadable) {
        foreach ($item in $chmods) {
            [System.IO.File]::SetUnixFileMode($item[0], [System.IO.UnixFileMode]$item[1])
        }
    }
    $work
}

<#
.SYNOPSIS
Deletes every link under a folder without following any of them.

.DESCRIPTION
Windows PowerShell 5.1 walks into folder links and junctions when it removes a
tree, so a link that loops would be followed until the path grows too long.
This walks with the .NET file-system calls instead, which list a link without
entering it, and removes only the links. A folder that cannot be listed, such
as one deeper than the path limit, is skipped; it holds no links.

.PARAMETER Path
[string] The folder to clean.
#>
function Remove-TestLink {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([void])]
    param([Parameter(Mandatory)][string]$Path)

    $pending = [System.Collections.Generic.Stack[string]]::new()
    $pending.Push($Path)
    while ($pending.Count -gt 0) {
        $folder = $pending.Pop()
        try {
            $entries = @([System.IO.DirectoryInfo]::new($folder).EnumerateFileSystemInfos())
        }
        catch {
            continue
        }
        foreach ($entry in $entries) {
            $isFolder = $entry -is [System.IO.DirectoryInfo]
            if (($entry.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                if ($isFolder) { [System.IO.Directory]::Delete($entry.FullName) } else { [System.IO.File]::Delete($entry.FullName) }
            }
            elseif ($isFolder) {
                $pending.Push($entry.FullName)
            }
        }
    }
}

<#
.SYNOPSIS
Deletes a folder from New-FixtureWork, including files made unreadable.

.PARAMETER Path
[string] The scratch folder.
#>
function Remove-FixtureWork {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper; not exported.')]
    [CmdletBinding()]
    [OutputType([void])]
    param([Parameter(Mandatory)][string]$Path)

    if (-not (Test-OnWindows)) {
        foreach ($item in Get-ChildItem -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue | Where-Object { -not $_.LinkType }) {
            $mode = if ($item.PSIsContainer) { [System.IO.UnixFileMode]::UserRead -bor [System.IO.UnixFileMode]::UserWrite -bor [System.IO.UnixFileMode]::UserExecute } else { [System.IO.UnixFileMode]::UserRead -bor [System.IO.UnixFileMode]::UserWrite }
            [System.IO.File]::SetUnixFileMode($item.FullName, $mode)
        }
    }
    else {
        Remove-TestLink -Path $Path
    }
    Remove-Item -LiteralPath $Path -Recurse -Force
}
