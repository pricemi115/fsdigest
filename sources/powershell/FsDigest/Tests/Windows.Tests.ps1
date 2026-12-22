# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Cases that only Windows can produce: a file with the hidden attribute, a path
# longer than 260 characters, a directory junction and a junction that loops,
# a file the access-control list denies, and the real Windows command-line
# parser reading back what the module built. Every case is skipped on other
# systems. Where a case compares digests it compares two folders built here, so
# nothing depends on a hash computed by the test itself.

[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'Pester passes discovery variables to the tests.')]
param()

BeforeDiscovery {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $notWindows = -not (Test-OnWindows)
    $roundTripCases = @(
        @{ Name = 'plain word'; Arguments = @('abc') }
        @{ Name = 'empty string'; Arguments = @('') }
        @{ Name = 'space'; Arguments = @('C:\my dir\file name.txt') }
        @{ Name = 'trailing backslash with space'; Arguments = @('C:\my dir\') }
        @{ Name = 'trailing backslash without space'; Arguments = @('C:\dir\') }
        @{ Name = 'backslashes before an embedded quote'; Arguments = @('a\\"b c') }
        @{ Name = 'a lone quote'; Arguments = @('"') }
        @{ Name = 'several arguments'; Arguments = @('--alg', 'sha256', '--', 'a b', '', 'C:\x y\\') }
        @{ Name = 'unicode with space'; Arguments = @("caf$([char]0xE9) $([char]0x6587)") }
    )
}

BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')

    $script:Scratch = Join-Path ([System.IO.Path]::GetTempPath()) ('fsdigest-win-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $script:Scratch | Out-Null
    Import-Module (New-StagedModule -Destination $script:Scratch) -Force

    <#
    .SYNOPSIS
    Makes a new empty folder inside the scratch folder.

    .OUTPUTS
    [string] The folder's full path.
    #>
    function New-Work {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param()
        $path = Join-Path $script:Scratch ([guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $path | Out-Null
        $path
    }

    <#
    .SYNOPSIS
    Writes a small text file.

    .PARAMETER Path
    [string] The file to write.

    .PARAMETER Text
    [string] Its content, written as UTF-8 without a byte order mark.
    #>
    function Set-TestFile {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param([string]$Path, [string]$Text)
        [System.IO.File]::WriteAllText($Path, $Text, [System.Text.UTF8Encoding]::new($false))
    }

    <#
    .SYNOPSIS
    Splits a Windows command line the way programs written in C see it.

    .PARAMETER CommandLine
    [string] A full command line, program name first.

    .OUTPUTS
    [string[]] The arguments after the program name.

    .NOTES
    Calls CommandLineToArgvW in shell32, the splitter that programs built
    with the C runtime agree with for every line the module produces. Throws
    when the call fails.
    #>
    function Split-WindowsCommandLine {
        param([string]$CommandLine)
        if (-not ('FsDigestTest.NativeMethods' -as [type])) {
            Add-Type -Namespace FsDigestTest -Name NativeMethods -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("shell32.dll", SetLastError = true, CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
public static extern System.IntPtr CommandLineToArgvW(string commandLine, out int count);
[System.Runtime.InteropServices.DllImport("kernel32.dll")]
public static extern System.IntPtr LocalFree(System.IntPtr memory);
'@
        }
        $count = 0
        $list = [FsDigestTest.NativeMethods]::CommandLineToArgvW($CommandLine, [ref]$count)
        if ($list -eq [System.IntPtr]::Zero) { throw 'CommandLineToArgvW failed.' }
        try {
            for ($i = 1; $i -lt $count; $i++) {
                [System.Runtime.InteropServices.Marshal]::PtrToStringUni([System.Runtime.InteropServices.Marshal]::ReadIntPtr($list, $i * [System.IntPtr]::Size))
            }
        }
        finally {
            [void][FsDigestTest.NativeMethods]::LocalFree($list)
        }
    }

    <#
    .SYNOPSIS
    Runs icacls and ignores what it prints.

    .PARAMETER Argument
    [string[]] The arguments to icacls.

    .NOTES
    Never throws, whatever the caller's ErrorActionPreference; icacls writes
    progress to standard error, which Windows PowerShell 5.1 turns into errors
    when the preference is Stop.
    #>
    function Invoke-AclTool {
        param([string[]]$Argument)
        $ErrorActionPreference = 'Continue'
        & icacls.exe @Argument 2>&1 | Out-Null
    }

    <#
    .SYNOPSIS
    Makes a directory junction.

    .PARAMETER Path
    [string] The full path of the junction to create.

    .PARAMETER Target
    [string] The full path of the folder it points at.

    .NOTES
    Throws when mklink fails.
    #>
    function New-Junction {
        [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Test helper.')]
        param([string]$Path, [string]$Target)
        $output = & cmd.exe /c mklink /J $Path $Target 2>&1
        if ($LASTEXITCODE -ne 0) { throw "mklink /J failed: $output" }
    }
}

AfterAll {
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    if ((Test-OnWindows) -and (Test-Path -LiteralPath $script:Scratch)) {
        Remove-TestLink -Path $script:Scratch
        Invoke-AclTool -Argument @($script:Scratch, '/reset', '/t', '/c', '/q')
        Remove-Item -LiteralPath $script:Scratch -Recurse -Force -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $script:Scratch) {
            $ErrorActionPreference = 'Continue'
            & cmd.exe /c rd /s /q ('\\?\' + $script:Scratch) 2>&1 | Out-Null
        }
    }
    elseif (Test-Path -LiteralPath $script:Scratch) {
        Remove-Item -LiteralPath $script:Scratch -Recurse -Force
    }
}

Describe 'hidden files' -Skip:$notWindows {
    It 'counts a file with the hidden attribute like any other' {
        $dir = New-Work
        Set-TestFile -Path (Join-Path $dir 'a.txt') -Text 'alpha'
        Set-TestFile -Path (Join-Path $dir 'b.txt') -Text 'bravo'
        $before = (Get-FsDigest -LiteralPath $dir).Digest
        $hidden = Join-Path $dir 'b.txt'
        [System.IO.File]::SetAttributes($hidden, [System.IO.File]::GetAttributes($hidden) -bor [System.IO.FileAttributes]::Hidden)
        $result = Get-FsDigest -LiteralPath $dir
        $result.Digest | Should -BeExactly $before
        $result.Files | Should -Be 2
        @($result.Entries.Path | Where-Object { $_ -like '*/b.txt' }).Count | Should -Be 1
    }

    It 'counts a hidden folder and a system file' {
        $dir = New-Work
        Set-TestFile -Path (Join-Path $dir 'a.txt') -Text 'alpha'
        $folder = Join-Path $dir 'secret'
        New-Item -ItemType Directory -Path $folder | Out-Null
        Set-TestFile -Path (Join-Path $folder 'c.txt') -Text 'charlie'
        $system = Join-Path $dir 'sys.dat'
        Set-TestFile -Path $system -Text 'delta'
        $before = (Get-FsDigest -LiteralPath $dir).Digest
        [System.IO.File]::SetAttributes($folder, [System.IO.FileAttributes]::Directory -bor [System.IO.FileAttributes]::Hidden)
        [System.IO.File]::SetAttributes($system, [System.IO.FileAttributes]::Hidden -bor [System.IO.FileAttributes]::System)
        $result = Get-FsDigest -LiteralPath $dir
        $result.Digest | Should -BeExactly $before
        $result.Files | Should -Be 3
    }
}

Describe 'long paths' -Skip:$notWindows {
    It 'hashes a file whose full path is longer than 260 characters' {
        $short = New-Work
        $long = New-Work
        Set-TestFile -Path (Join-Path $short 'deep.txt') -Text 'deep'
        $deep = $long
        while ($deep.Length -lt 300) {
            $deep = Join-Path $deep ('segment-' + ('x' * 40))
        }
        [System.IO.Directory]::CreateDirectory('\\?\' + $deep) | Out-Null
        Set-TestFile -Path ('\\?\' + (Join-Path $deep 'deep.txt')) -Text 'deep'
        $result = Get-FsDigest -LiteralPath $long
        $result.Unreadable | Should -Be 0
        $result.Files | Should -Be 1
        $result.Digest | Should -BeExactly (Get-FsDigest -LiteralPath $short).Digest
        ($result.Entries | Where-Object Kind -eq 'File').Path.Length | Should -BeGreaterThan 260
    }

    It 'takes a root that is itself longer than 260 characters' {
        $long = New-Work
        $deep = $long
        while ($deep.Length -lt 300) {
            $deep = Join-Path $deep ('segment-' + ('y' * 40))
        }
        [System.IO.Directory]::CreateDirectory('\\?\' + $deep) | Out-Null
        Set-TestFile -Path ('\\?\' + (Join-Path $deep 'deep.txt')) -Text 'deep'
        $result = Get-FsDigest -LiteralPath $deep
        $result.Files | Should -Be 1
        $result.Digest | Should -Not -BeNullOrEmpty
    }
}

Describe 'directory junctions' -Skip:$notWindows {
    It 'follows a junction as the engine follows a symbolic link' {
        $withJunction = New-Work
        $withCopy = New-Work
        Set-TestFile -Path (Join-Path $withJunction 'real.txt') -Text 'same'
        New-Item -ItemType Directory -Path (Join-Path $withJunction 'real') | Out-Null
        Set-TestFile -Path (Join-Path (Join-Path $withJunction 'real') 'x.txt') -Text 'inside'
        New-Junction -Path (Join-Path $withJunction 'alias') -Target (Join-Path $withJunction 'real')
        Set-TestFile -Path (Join-Path $withCopy 'real.txt') -Text 'same'
        foreach ($name in 'real', 'alias') {
            New-Item -ItemType Directory -Path (Join-Path $withCopy $name) | Out-Null
            Set-TestFile -Path (Join-Path (Join-Path $withCopy $name) 'x.txt') -Text 'inside'
        }
        $result = Get-FsDigest -LiteralPath $withJunction
        $result.Digest | Should -BeExactly (Get-FsDigest -LiteralPath $withCopy).Digest
        $result.Files | Should -Be 3
    }

    It 'reports a junction that loops back to its own folder without following it' {
        $dir = New-Work
        Set-TestFile -Path (Join-Path $dir 'a.txt') -Text 'alpha'
        New-Junction -Path (Join-Path $dir 'again') -Target $dir
        $result = Get-FsDigest -LiteralPath $dir -ErrorVariable problems -ErrorAction SilentlyContinue
        $problems.FullyQualifiedErrorId | Should -BeLike 'FsDigest.Cycle,*'
        ($result.Entries | Where-Object Status -eq 'Cycle').Reason | Should -Be 'ancestor'
        $result.Files | Should -Be 1
    }

    It 'reports a junction whose target was deleted as an error and keeps going' {
        $dir = New-Work
        Set-TestFile -Path (Join-Path $dir 'a.txt') -Text 'alpha'
        $gone = Join-Path $dir 'gone'
        New-Item -ItemType Directory -Path $gone | Out-Null
        New-Junction -Path (Join-Path $dir 'orphan') -Target $gone
        Remove-Item -LiteralPath $gone -Force
        $result = Get-FsDigest -LiteralPath $dir -ErrorVariable problems -ErrorAction SilentlyContinue
        $result.Files | Should -Be 1
        $problems.Count | Should -BeGreaterThan 0
        $result.Unreadable | Should -BeGreaterThan 0
    }
}

Describe 'files the access-control list denies' -Skip:$notWindows {
    It 'reports a file this user may not read and keeps going' {
        $dir = New-Work
        Set-TestFile -Path (Join-Path $dir 'open.txt') -Text 'open'
        $locked = Join-Path $dir 'locked.txt'
        Set-TestFile -Path $locked -Text 'locked'
        $account = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        Invoke-AclTool -Argument @($locked, '/deny', "*${account}:(R)")
        $denied = $false
        try {
            [System.IO.File]::OpenRead($locked).Dispose()
        }
        catch [System.UnauthorizedAccessException] {
            $denied = $true
        }
        if (-not $denied) {
            Set-ItResult -Skipped -Because 'this account can read a file that its ACL denies'
            return
        }
        $result = Get-FsDigest -LiteralPath $dir -ErrorVariable problems -ErrorAction SilentlyContinue
        $result.Unreadable | Should -Be 1
        $result.Files | Should -Be 1
        $problems.Count | Should -Be 1
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.Unreadable,*'
        $problems[0].TargetObject | Should -BeLike '*locked.txt'
        ($result.Entries | Where-Object Status -eq 'Unreadable').Reason | Should -Not -BeNullOrEmpty
    }
}

Describe 'the Windows command-line parser' -Skip:$notWindows {
    It 'reads back <Name> exactly as given' -ForEach $roundTripCases {
        $line = InModuleScope -ModuleName FsDigest -Parameters @{ Arguments = $Arguments } -ScriptBlock {
            ConvertTo-WindowsCommandLine -Argument $Arguments
        }
        $actual = @(Split-WindowsCommandLine -CommandLine ('program ' + $line))
        $actual.Count | Should -Be $Arguments.Count
        for ($i = 0; $i -lt $Arguments.Count; $i++) {
            $actual[$i] | Should -BeExactly $Arguments[$i]
        }
    }

    It 'hashes a folder whose name has spaces and ends in a backslash when given with one' {
        $dir = Join-Path (New-Work) 'folder with spaces'
        New-Item -ItemType Directory -Path $dir | Out-Null
        Set-TestFile -Path (Join-Path $dir 'a.txt') -Text 'alpha'
        $plain = Get-FsDigest -LiteralPath $dir
        $plain.Files | Should -Be 1
        $plain.Digest | Should -Not -BeNullOrEmpty
        (Get-FsDigest -LiteralPath ($dir + '\')).Digest | Should -BeExactly $plain.Digest
    }

    It 'hashes a file whose name holds characters that need no quoting but are not ASCII' {
        $dir = New-Work
        $name = "caf$([char]0xE9)-$([char]0x6587).txt"
        Set-TestFile -Path (Join-Path $dir $name) -Text 'alpha'
        $result = Get-FsDigest -LiteralPath (Join-Path $dir $name)
        $result.Files | Should -Be 1
        $result.Digest | Should -Not -BeNullOrEmpty
    }
}
