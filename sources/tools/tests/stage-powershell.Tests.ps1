# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests for tools/stage-powershell.ps1, which assembles the publishable
# FsDigest module from the module sources and one engine per platform. The
# script runs in a child process, as CI runs it. Engines for platforms other
# than this machine's are stand-ins with valid executable headers; this
# machine's engine is a real build.

[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'Pester passes discovery variables to the tests.')]
param()

BeforeAll {
    . ([System.IO.Path]::Combine((Split-Path -Parent (Split-Path -Parent $PSScriptRoot)), 'powershell', 'FsDigest', 'Tests', 'TestSupport.ps1'))

    $script:Script = Join-Path (Join-Path $script:SourcesDir 'tools') 'stage-powershell.ps1'
    $script:Repo = Split-Path -Parent $script:SourcesDir
    $script:Shell = (Get-Process -Id $PID).Path
    $script:HostRid = Get-TestRid
    $script:Scratch = Join-Path ([System.IO.Path]::GetTempPath()) ('fsdigest-stage-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $script:Scratch | Out-Null

    <#
    .SYNOPSIS
    Makes a stand-in Windows executable header.

    .PARAMETER Path
    [string] The file to write.

    .PARAMETER Machine
    [uint16] The CPU field: 0x8664 for x64, 0xAA64 for arm64.

    .NOTES
    Throws when the file cannot be written.
    #>
    function New-FakePe {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param([string]$Path, [uint16]$Machine)
        $bytes = [byte[]]::new(256)
        $bytes[0] = 0x4D
        $bytes[1] = 0x5A
        $bytes[0x3C] = 0x80
        $bytes[0x80] = 0x50
        $bytes[0x81] = 0x45
        $bytes[0x84] = [byte]($Machine -band 0xFF)
        $bytes[0x85] = [byte]($Machine -shr 8)
        [System.IO.File]::WriteAllBytes($Path, $bytes)
    }

    <#
    .SYNOPSIS
    Makes a stand-in 64-bit macOS executable header.

    .PARAMETER Path
    [string] The file to write.

    .PARAMETER CpuType
    [uint32] The CPU field: 0x0100000C for arm64, 0x01000007 for x86-64.

    .NOTES
    Throws when the file cannot be written.
    #>
    function New-FakeMacho {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param([string]$Path, [uint32]$CpuType)
        $bytes = [byte[]]::new(64)
        $bytes[0] = 0xCF
        $bytes[1] = 0xFA
        $bytes[2] = 0xED
        $bytes[3] = 0xFE
        for ($i = 0; $i -lt 4; $i++) {
            $bytes[4 + $i] = [byte](($CpuType -shr (8 * $i)) -band 0xFF)
        }
        [System.IO.File]::WriteAllBytes($Path, $bytes)
    }

    <#
    .SYNOPSIS
    Puts an engine for one platform into an engine folder.

    .PARAMETER Directory
    [string] The engine folder.

    .PARAMETER Rid
    [string] The platform: win-x64, win-arm64, osx-arm64 or osx-x64.

    .NOTES
    Uses the real engine for this machine's platform and a stand-in header
    for the others. Throws when the folder cannot be written.
    #>
    function Add-Engine {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param([string]$Directory, [string]$Rid)
        $folder = Join-Path $Directory $Rid
        New-Item -ItemType Directory -Path $folder -Force | Out-Null
        $name = if ($Rid -like 'win-*') { 'fsdigest.exe' } else { 'fsdigest' }
        $target = Join-Path $folder $name
        if ($Rid -eq $script:HostRid) {
            Copy-Item -LiteralPath (Get-TestCliPath) -Destination $target
            return
        }
        switch ($Rid) {
            'win-x64' { New-FakePe -Path $target -Machine 0x8664 }
            'win-arm64' { New-FakePe -Path $target -Machine 0xAA64 }
            'osx-arm64' { New-FakeMacho -Path $target -CpuType 0x0100000C }
            'osx-x64' { New-FakeMacho -Path $target -CpuType 0x01000007 }
        }
    }

    <#
    .SYNOPSIS
    Makes an engine folder holding all four platforms.

    .OUTPUTS
    [string] The engine folder.
    #>
    function New-EngineDir {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param()
        $dir = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        foreach ($rid in 'win-x64', 'win-arm64', 'osx-arm64', 'osx-x64') {
            Add-Engine -Directory $dir -Rid $rid
        }
        $dir
    }

    <#
    .SYNOPSIS
    Runs the staging script in a child process.

    .PARAMETER Argument
    [string[]] The script's arguments.

    .OUTPUTS
    [pscustomobject] With ExitCode (int) and Text (everything the script wrote).
    #>
    function Invoke-Stage {
        param([string[]]$Argument)
        $ErrorActionPreference = 'Continue'
        $text = & $script:Shell -NoProfile -File $script:Script @Argument 2>&1 | Out-String
        [pscustomobject]@{ ExitCode = $LASTEXITCODE; Text = $text }
    }

    <#
    .SYNOPSIS
    Lists the files under a folder, relative and with forward slashes.

    .PARAMETER Path
    [string] The folder.

    .OUTPUTS
    [string[]] Sorted relative paths.
    #>
    function Get-RelativeFile {
        param([string]$Path)
        $root = (Resolve-Path -LiteralPath $Path).ProviderPath.TrimEnd('\', '/')
        @(Get-ChildItem -LiteralPath $Path -Recurse -File | ForEach-Object { $_.FullName.Substring($root.Length + 1).Replace('\', '/') } | Sort-Object)
    }
}

AfterAll {
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $script:Scratch) { Remove-FixtureWork -Path $script:Scratch }
}

Describe 'stage-powershell' {
    It 'stages the module files, the legal files and one engine per platform, and nothing else' {
        $engines = New-EngineDir
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)
        $run.ExitCode | Should -Be 0 -Because $run.Text
        $expected = @(
            'FsDigest.Format.ps1xml'
            'FsDigest.psd1'
            'FsDigest.psm1'
            'LICENSE-APACHE'
            'LICENSE-MIT'
            'NOTICE'
            'THIRD-PARTY-NOTICES'
            'bin/osx-arm64/fsdigest'
            'bin/osx-x64/fsdigest'
            'bin/win-arm64/fsdigest.exe'
            'bin/win-x64/fsdigest.exe'
            'en-US/about_FsDigest.help.txt'
        )
        Get-RelativeFile -Path $out | Should -Be @($expected | Sort-Object)
    }

    It 'stages a module that imports and hashes with its bundled engine' {
        $engines = New-EngineDir
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'
        (Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)).ExitCode | Should -Be 0
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        Import-Module (Join-Path $out 'FsDigest.psd1') -Force
        (Get-FsDigest -Path (Join-Path (Join-Path (Join-Path $script:SourcesDir 'fixtures') 'trees') 'sample')).Digest |
            Should -BeExactly 'DDFD566C785BC239259C1371D4FD88F4CABFE601E1D89B23156410BD13051F8F'
        Remove-Module FsDigest -Force
    }

    It 'prints where the module was staged' {
        $engines = New-EngineDir
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)
        $run.Text | Should -BeLike "*Staged FsDigest*$out*"
    }

    It 'refuses when a platform has no engine, naming it' {
        $engines = New-EngineDir
        Remove-Item -LiteralPath (Join-Path $engines 'win-arm64') -Recurse -Force
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*win-arm64*'
        Test-Path -LiteralPath $out | Should -BeFalse
    }

    It 'refuses an engine built for the wrong operating system' {
        $engines = New-EngineDir
        $folder = Join-Path $engines 'win-x64'
        Remove-Item -LiteralPath $folder -Recurse -Force
        New-Item -ItemType Directory -Path $folder | Out-Null
        New-FakeMacho -Path (Join-Path $folder 'fsdigest.exe') -CpuType 0x01000007
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*win-x64*'
    }

    It 'refuses an engine built for the wrong CPU' {
        $engines = New-EngineDir
        $folder = Join-Path $engines 'osx-x64'
        Remove-Item -LiteralPath $folder -Recurse -Force
        New-Item -ItemType Directory -Path $folder | Out-Null
        New-FakeMacho -Path (Join-Path $folder 'fsdigest') -CpuType 0x0100000C
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*osx-x64*'
    }

    It 'refuses a file that is not an executable' {
        $engines = New-EngineDir
        $folder = Join-Path $engines 'win-arm64'
        [System.IO.File]::WriteAllText((Join-Path $folder 'fsdigest.exe'), 'not a program')
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*win-arm64*'
    }

    It 'refuses an unknown platform name' {
        $engines = New-EngineDir
        $run = Invoke-Stage -Argument @('-EngineDir', $engines, '-Rid', 'linux-x64', '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*linux-x64*'
    }

    It 'refuses when the manifest version is not the repository VERSION' {
        $repo = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        $module = Join-Path (Join-Path (Join-Path $repo 'sources') 'powershell') 'FsDigest'
        New-Item -ItemType Directory -Path $module -Force | Out-Null
        foreach ($file in 'FsDigest.psd1', 'FsDigest.psm1', 'FsDigest.Format.ps1xml') {
            Copy-Item -LiteralPath (Join-Path $script:ModuleDir $file) -Destination $module
        }
        Copy-Item -LiteralPath (Join-Path $script:ModuleDir 'en-US') -Destination $module -Recurse
        foreach ($file in 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'THIRD-PARTY-NOTICES') {
            Copy-Item -LiteralPath (Join-Path $script:Repo $file) -Destination $repo
        }
        [System.IO.File]::WriteAllText((Join-Path $repo 'VERSION'), "9.9.9`n")
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-RepositoryRoot', $repo, '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*9.9.9*'
    }

    It 'refuses a missing legal file' {
        $repo = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        $module = Join-Path (Join-Path (Join-Path $repo 'sources') 'powershell') 'FsDigest'
        New-Item -ItemType Directory -Path $module -Force | Out-Null
        foreach ($file in 'FsDigest.psd1', 'FsDigest.psm1', 'FsDigest.Format.ps1xml') {
            Copy-Item -LiteralPath (Join-Path $script:ModuleDir $file) -Destination $module
        }
        Copy-Item -LiteralPath (Join-Path $script:ModuleDir 'en-US') -Destination $module -Recurse
        Copy-Item -LiteralPath (Join-Path $script:Repo 'VERSION') -Destination $repo
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-RepositoryRoot', $repo, '-Output', (Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'))
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*LICENSE-MIT*'
    }

    It 'replaces an earlier staged module completely' {
        $engines = New-EngineDir
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'FsDigest'
        (Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)).ExitCode | Should -Be 0
        [System.IO.File]::WriteAllText((Join-Path $out 'stale.txt'), 'old')
        (Invoke-Stage -Argument @('-EngineDir', $engines, '-Output', $out)).ExitCode | Should -Be 0
        Test-Path -LiteralPath (Join-Path $out 'stale.txt') | Should -BeFalse
        Test-Path -LiteralPath (Join-Path $out 'FsDigest.psd1') | Should -BeTrue
    }

    It 'does not delete a folder that is not a staged module' {
        $parent = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        $out = Join-Path $parent 'FsDigest'
        New-Item -ItemType Directory -Path $out -Force | Out-Null
        [System.IO.File]::WriteAllText((Join-Path $out 'precious.txt'), 'keep')
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-Output', $out)
        $run.ExitCode | Should -Not -Be 0
        [System.IO.File]::ReadAllText((Join-Path $out 'precious.txt')) | Should -Be 'keep'
    }

    It 'refuses an output folder that is the module sources, and leaves them alone' {
        $repo = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        $module = Join-Path (Join-Path (Join-Path $repo 'sources') 'powershell') 'FsDigest'
        New-Item -ItemType Directory -Path $module -Force | Out-Null
        foreach ($file in 'FsDigest.psd1', 'FsDigest.psm1', 'FsDigest.Format.ps1xml') {
            Copy-Item -LiteralPath (Join-Path $script:ModuleDir $file) -Destination $module
        }
        Copy-Item -LiteralPath (Join-Path $script:ModuleDir 'en-US') -Destination $module -Recurse
        New-Item -ItemType Directory -Path (Join-Path $module 'Tests') | Out-Null
        [System.IO.File]::WriteAllText((Join-Path (Join-Path $module 'Tests') 'keep.txt'), 'keep')
        foreach ($file in 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'THIRD-PARTY-NOTICES', 'VERSION') {
            Copy-Item -LiteralPath (Join-Path $script:Repo $file) -Destination $repo
        }
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-RepositoryRoot', $repo, '-Output', $module)
        $run.ExitCode | Should -Not -Be 0
        $run.Text | Should -BeLike '*overlaps*'
        [System.IO.File]::ReadAllText((Join-Path (Join-Path $module 'Tests') 'keep.txt')) | Should -Be 'keep'
    }

    It 'refuses an output folder whose name differs from FsDigest only in case' {
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'fsdigest'
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-Output', $out)
        $run.ExitCode | Should -Not -Be 0
        Test-Path -LiteralPath $out | Should -BeFalse
    }

    It 'refuses an output folder that is not named FsDigest' {
        $out = Join-Path (Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))) 'somewhere'
        $run = Invoke-Stage -Argument @('-EngineDir', (New-EngineDir), '-Output', $out)
        $run.ExitCode | Should -Not -Be 0
        Test-Path -LiteralPath $out | Should -BeFalse
    }
}
