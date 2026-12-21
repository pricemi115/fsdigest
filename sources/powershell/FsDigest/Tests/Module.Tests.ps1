# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests for what the FsDigest module itself does, apart from the digests the
# engine computes: finding the engine, the version check, command-line
# quoting, path handling, the objects it returns, error mapping, and leaving
# no engine process behind. Fake engines (shell scripts) stand in for the real
# one where a test needs a failure the real one cannot produce on demand; those
# tests run on macOS and Linux.

[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'Pester passes discovery variables to the tests.')]
param()

BeforeDiscovery {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
    $onWindows = Test-OnWindows
    $quotingCases = @(
        @{ Name = 'plain word'; Arguments = @('abc'); Expected = 'abc' }
        @{ Name = 'empty string'; Arguments = @(''); Expected = '""' }
        @{ Name = 'space'; Arguments = @('a b'); Expected = '"a b"' }
        @{ Name = 'tab'; Arguments = @("a`tb"); Expected = "`"a`tb`"" }
        @{ Name = 'embedded quote'; Arguments = @('a"b'); Expected = '"a\"b"' }
        @{ Name = 'trailing backslash, no space'; Arguments = @('C:\dir\'); Expected = 'C:\dir\' }
        @{ Name = 'trailing backslash, space'; Arguments = @('C:\my dir\'); Expected = '"C:\my dir\\"' }
        @{ Name = 'backslash before quote'; Arguments = @('a\"b'); Expected = '"a\\\"b"' }
        @{ Name = 'two backslashes before quote'; Arguments = @('a\\"b'); Expected = '"a\\\\\"b"' }
        @{ Name = 'backslashes inside, space'; Arguments = @('C:\a b\c'); Expected = '"C:\a b\c"' }
        @{ Name = 'unicode with space'; Arguments = @("caf$([char]0xE9) $([char]0x6587)"); Expected = "`"caf$([char]0xE9) $([char]0x6587)`"" }
        @{ Name = 'double dash'; Arguments = @('--'); Expected = '--' }
        @{ Name = 'newline'; Arguments = @("a`nb"); Expected = "`"a`nb`"" }
        @{ Name = 'vertical tab'; Arguments = @("a`vb"); Expected = "`"a`vb`"" }
        @{ Name = 'a lone quote'; Arguments = @('"'); Expected = '"\""' }
        @{ Name = 'quote then backslash'; Arguments = @('a"\'); Expected = '"a\"\\"' }
        @{ Name = 'two trailing backslashes, space'; Arguments = @('C:\a b\\'); Expected = '"C:\a b\\\\"' }
        @{ Name = 'several arguments'; Arguments = @('--alg', 'sha256', '--', 'a b'); Expected = '--alg sha256 -- "a b"' }
    )
}

BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')

    $script:Version = (Get-Content -LiteralPath (Join-Path (Split-Path -Parent $script:SourcesDir) 'VERSION') -Raw).Trim()
    $script:Roots = [System.Collections.Generic.List[string]]::new()

    <#
    .SYNOPSIS
    Makes an empty scratch folder that AfterAll deletes.

    .OUTPUTS
    [string] The folder's full path.

    .NOTES
    Throws when the folder cannot be created.
    #>
    function Initialize-ScratchFolder {
        $path = Join-Path ([System.IO.Path]::GetTempPath()) ('fsdigest-ps-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $path | Out-Null
        $script:Roots.Add($path)
        $path
    }

    <#
    .SYNOPSIS
    Writes a shell script that stands in for the engine.

    .PARAMETER Directory
    [string] Existing folder to write the script into, as 'fsdigest'.

    .PARAMETER Body
    [string] Shell commands to run for every call except --version.

    .PARAMETER Version
    [string] What --version reports. Defaults to the repository VERSION.

    .OUTPUTS
    [string] The script's full path.
    #>
    function Initialize-FakeCli {
        param([string]$Directory, [string]$Body, [string]$Version = $script:Version)
        $path = Join-Path $Directory 'fsdigest'
        $text = "#!/bin/sh`nif [ `"`$1`" = `"--version`" ]; then echo `"fsdigest $Version (build fake)`"; exit 0; fi`n$Body`n"
        [System.IO.File]::WriteAllText($path, $text, [System.Text.UTF8Encoding]::new($false))
        [System.IO.File]::SetUnixFileMode($path, [System.IO.UnixFileMode]'UserRead,UserWrite,UserExecute')
        $path
    }

    <#
    .SYNOPSIS
    Stages the module with an engine and imports it, replacing any loaded copy.

    .PARAMETER Cli
    [string] Engine to stage. Defaults to the freshest build.

    .OUTPUTS
    [string] The staged module manifest's path.

    .NOTES
    Throws when the module fails to import.
    #>
    function Import-Staged {
        param([string]$Cli)
        $stage = Initialize-ScratchFolder
        if ($Cli) { $manifest = New-StagedModule -Destination $stage -CliPath $Cli } else { $manifest = New-StagedModule -Destination $stage }
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        Import-Module $manifest -Force
        $manifest
    }

    $script:ValidRun = @'
echo '{"type":"header","schema":1,"version":"x","algorithm":"sha256","mode":"legacy","future_field":1}'
echo '{"type":"future_record","anything":true}'
echo '{"type":"entry","kind":"file","path":"/x/a.txt","depth":0,"size":3,"digest":"AB","status":"ok","reason":null,"legacy_csv":"(F);>/x/a.txt;AB","future_field":2}'
echo '{"type":"summary","root_digest":"AB","files":1,"dirs":0,"bytes":3,"unreadable":0,"elapsed_ms":7}'
'@
}

AfterAll {
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    foreach ($root in $script:Roots) {
        if (Test-Path -LiteralPath $root) { Remove-FixtureWork -Path $root }
    }
}

Describe 'Windows command-line quoting' {
    BeforeAll {
        Import-Staged | Out-Null
    }

    It 'quotes <Name>' -ForEach $quotingCases {
        $actual = InModuleScope -ModuleName FsDigest -Parameters @{ Arguments = $Arguments } -ScriptBlock {
            ConvertTo-WindowsCommandLine -Argument $Arguments
        }
        $actual | Should -BeExactly $Expected
    }
}

Describe 'engine lookup and version check' {
    It 'uses the engine in bin/<rid> beside the module' {
        $manifest = Import-Staged
        $expected = Join-Path (Join-Path (Join-Path (Split-Path -Parent $manifest) 'bin') (Get-TestRid)) ([System.IO.Path]::GetFileName((Get-TestCliPath)))
        $actual = InModuleScope -ModuleName FsDigest -ScriptBlock { $script:CliPath }
        $actual | Should -BeExactly $expected
    }

    It 'fails to import when the engine is missing' {
        $stage = Initialize-ScratchFolder
        $manifest = New-StagedModule -Destination $stage
        Remove-Item -LiteralPath (Join-Path (Split-Path -Parent $manifest) 'bin') -Recurse -Force
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        { Import-Module $manifest -Force -ErrorAction Stop } | Should -Throw '*was not found*'
    }

    It 'fails to import when the engine has a different version' {
        $manifest = New-StagedModule -Destination (Initialize-ScratchFolder)
        $text = Get-Content -LiteralPath $manifest -Raw
        Set-Content -LiteralPath $manifest -Value ($text -replace "ModuleVersion\s*=\s*'[^']*'", "ModuleVersion = '9.9.9'") -NoNewline
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        { Import-Module $manifest -Force -ErrorAction Stop } | Should -Throw "*FsDigest 9.9.9 found fsdigest engine $($script:Version)*"
    }

    It 'fails to import when the engine answers --version with something else' -Skip:$onWindows {
        $directory = Initialize-ScratchFolder
        $cli = Join-Path $directory 'fsdigest'
        [System.IO.File]::WriteAllText($cli, "#!/bin/sh`necho hello`n")
        [System.IO.File]::SetUnixFileMode($cli, [System.IO.UnixFileMode]'UserRead,UserWrite,UserExecute')
        $manifest = New-StagedModule -Destination (Initialize-ScratchFolder) -CliPath $cli
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        { Import-Module $manifest -Force -ErrorAction Stop } | Should -Throw '*unexpected answer*'
    }

    It 'restores a lost execute permission' -Skip:$onWindows {
        $stage = Initialize-ScratchFolder
        $manifest = New-StagedModule -Destination $stage
        $engine = Join-Path (Join-Path (Join-Path (Split-Path -Parent $manifest) 'bin') (Get-TestRid)) 'fsdigest'
        [System.IO.File]::SetUnixFileMode($engine, [System.IO.UnixFileMode]'UserRead,UserWrite')
        Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
        Import-Module $manifest -Force
        ([System.IO.File]::GetUnixFileMode($engine) -band [System.IO.UnixFileMode]::UserExecute) | Should -Not -Be 0
    }

    It 'reports the module version from the manifest, the same as VERSION' {
        $manifest = Import-Staged
        (Import-PowerShellDataFile -Path $manifest).ModuleVersion | Should -BeExactly $script:Version
    }
}

Describe 'stopping an engine that already finished' {
    BeforeAll {
        Import-Staged | Out-Null
    }

    It 'does not throw' {
        InModuleScope -ModuleName FsDigest -ScriptBlock {
            $process = Start-FsDigestProcess -Argument @('--version')
            try {
                $process.WaitForExit()
                { Stop-FsDigestProcess -Process $process } | Should -Not -Throw
            }
            finally {
                $process.Dispose()
            }
        }
    }
}

Describe 'text safe for a terminal' {
    BeforeAll {
        Import-Staged | Out-Null
    }

    It 'escapes <Name>' -ForEach @(
        @{ Name = 'an escape character'; Text = "a$([char]27)[2Jb"; Expected = 'a\u{1b}[2Jb' }
        @{ Name = 'a newline'; Text = "a`nb"; Expected = 'a\u{a}b' }
        @{ Name = 'a right-to-left override'; Text = "a$([char]0x202E)b"; Expected = 'a\u{202e}b' }
        @{ Name = 'a line separator'; Text = "a$([char]0x2028)b"; Expected = 'a\u{2028}b' }
        @{ Name = 'nothing in plain text'; Text = "plain caf$([char]0xE9) C:\x"; Expected = "plain caf$([char]0xE9) C:\x" }
        @{ Name = 'an empty string'; Text = ''; Expected = '' }
    ) {
        $actual = InModuleScope -ModuleName FsDigest -Parameters @{ Text = $Text } -ScriptBlock { ConvertTo-SafeText -Text $Text }
        $actual | Should -BeExactly $Expected
    }
}

Describe 'Get-FsDigest results' {
    BeforeAll {
        $script:Work = New-FixtureWork
        Import-Staged | Out-Null
        $script:Previous = Get-Location
        Set-Location -LiteralPath $script:Work
        $script:Prefix = ((Get-Location).ProviderPath -replace '\\', '/').TrimEnd('/') + '/'
        $script:Fixtures = Join-Path $script:SourcesDir 'fixtures'
    }

    AfterAll {
        Set-Location -LiteralPath $script:Previous
        Remove-FixtureWork -Path $script:Work
    }

    It 'returns typed objects that match the checked-in CLI report' {
        $lines = Get-Content -LiteralPath (Join-Path (Join-Path $script:Fixtures 'cli') 'sample-sha256-dups.jsonl') -Encoding UTF8 | ForEach-Object { $_ | ConvertFrom-Json }
        $result = Get-FsDigest -Path sample -Algorithm SHA256

        $result.PSObject.TypeNames[0] | Should -Be 'FsDigest.Result'
        $result.Algorithm | Should -Be 'SHA256'
        $summary = $lines | Where-Object type -eq 'summary'
        $result.Digest | Should -BeExactly $summary.root_digest
        $result.Files | Should -Be $summary.files
        $result.Directories | Should -Be $summary.dirs
        $result.Bytes | Should -Be $summary.bytes
        $result.Unreadable | Should -Be 0
        $result.Elapsed | Should -BeOfType [TimeSpan]

        $wanted = @($lines | Where-Object type -eq 'entry')
        $result.Entries.Count | Should -Be $wanted.Count
        for ($i = 0; $i -lt $wanted.Count; $i++) {
            $actual = $result.Entries[$i]
            $actual.PSObject.TypeNames[0] | Should -Be 'FsDigest.Entry'
            $actual.Kind | Should -Be @{ file = 'File'; dir = 'Directory'; batch = 'Batch' }[$wanted[$i].kind]
            $actual.Path.Replace($script:Prefix, '') | Should -BeExactly $wanted[$i].path
            $actual.Depth | Should -Be $wanted[$i].depth
            $actual.Size | Should -Be $wanted[$i].size
            $actual.Digest | Should -BeExactly $wanted[$i].digest
            $actual.Status | Should -Be 'Ok'
            $actual.Reason | Should -BeNullOrEmpty
            $actual.LegacyCsv.Replace($script:Prefix, '') | Should -BeExactly $wanted[$i].legacy_csv
        }

        $groups = @($lines | Where-Object type -eq 'duplicate')
        $result.Duplicates.Count | Should -Be $groups.Count
        $result.Duplicates[0].PSObject.TypeNames[0] | Should -Be 'FsDigest.Duplicate'
        $result.Duplicates[0].Digest | Should -BeExactly $groups[0].digest
        $result.Duplicates[0].Passthrough | Should -Be $groups[0].passthrough
        @($result.Duplicates[0].Paths).Count | Should -Be @($groups[0].paths).Count
    }

    It 'has no digest for a folder with nothing readable inside' {
        $result = Get-FsDigest -Path empty-dir
        $result.Digest | Should -BeNullOrEmpty
        $result.Entries[0].Digest | Should -BeNullOrEmpty
        $result.Entries[0].LegacyCsv | Should -Match ';undefined$'
    }

    It 'shows readable default views' {
        $result = Get-FsDigest -Path sample
        (Get-FormatData -TypeName 'FsDigest.Result') | Should -Not -BeNullOrEmpty
        (Get-FormatData -TypeName 'FsDigest.Entry') | Should -Not -BeNullOrEmpty
        (Get-FormatData -TypeName 'FsDigest.Duplicate') | Should -Not -BeNullOrEmpty
        $text = ($result | Format-Table | Out-String -Width 400)
        $text | Should -Match $result.Digest
        $text | Should -Match 'SHA256'
        ($result.Entries | Format-Table | Out-String -Width 400) | Should -Match 'Directory'
        ($result.Duplicates | Format-Table | Out-String -Width 400) | Should -Match $result.Duplicates[0].Digest
    }

    It 'rejects an unknown algorithm' {
        { Get-FsDigest -Path sample -Algorithm CRC32 } | Should -Throw
    }

    It 'keeps going past an unreadable file and reports it as a non-terminating error' -Skip:(-not (Test-CanMakeUnreadable)) {
        $result = Get-FsDigest -Path unreadable -ErrorVariable problems -ErrorAction SilentlyContinue
        $result.Unreadable | Should -Be 1
        $problems.Count | Should -Be 1
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.Unreadable,*'
        $problems[0].CategoryInfo.Category | Should -Be 'ReadError'
        $problems[0].TargetObject | Should -BeLike '*unreadable/secret.txt'
        ($result.Entries | Where-Object Status -eq 'Unreadable').Reason | Should -Not -BeNullOrEmpty
    }

    It 'reports a link that loops without following it' -Skip:(-not (Test-CanSymlink)) {
        $result = Get-FsDigest -Path link-cycle -ErrorVariable problems -ErrorAction SilentlyContinue
        $problems.FullyQualifiedErrorId | Should -BeLike 'FsDigest.Cycle,*'
        ($result.Entries | Where-Object Status -eq 'Cycle').Reason | Should -Be 'ancestor'
    }

    It 'keeps a file name that looks like a timestamp as text' -Skip:$onWindows {
        $name = '2020-01-01T10:00:00Z'
        [System.IO.File]::WriteAllText((Join-Path $script:Work $name), 'x')
        $result = Get-FsDigest -LiteralPath "./$name"
        $result.Entries[0].Path | Should -BeOfType [string]
        $result.Entries[0].Path | Should -BeLike "*$name"
    }
}

Describe 'Get-FsDigest paths' {
    BeforeAll {
        $script:Work = New-FixtureWork
        Import-Staged | Out-Null
        $script:Previous = Get-Location
        Set-Location -LiteralPath $script:Work
    }

    AfterAll {
        Set-Location -LiteralPath $script:Previous
        Remove-FixtureWork -Path $script:Work
    }

    It 'takes relative paths from the PowerShell location, not the process directory' {
        $savedDirectory = [System.Environment]::CurrentDirectory
        try {
            [System.Environment]::CurrentDirectory = [System.IO.Path]::GetTempPath()
            (Get-FsDigest -Path sample).Entries[0].Kind | Should -Be 'Directory'
        }
        finally {
            [System.Environment]::CurrentDirectory = $savedDirectory
        }
    }

    It 'hashes several paths given together as one batch' {
        $result = Get-FsDigest -Path 'sample/folder-c', 'sample/folder-a'
        @($result).Count | Should -Be 1
        $result.Entries[0].Kind | Should -Be 'Batch'
        @($result.Path).Count | Should -Be 2
    }

    It 'hashes each piped string separately' {
        $results = @('sample/folder-c', 'sample/folder-a' | Get-FsDigest)
        $results.Count | Should -Be 2
        $results[0].Entries[0].Kind | Should -Be 'Directory'
    }

    It 'hashes each piped item from Get-ChildItem separately' {
        $results = @(Get-ChildItem -LiteralPath 'sample/folder-a' -Directory | Get-FsDigest)
        $results.Count | Should -Be 2
        $results[0].Digest | Should -BeExactly $results[1].Digest
    }

    It 'expands wildcards in -Path into a batch' {
        $result = Get-FsDigest -Path 'sample/folder-[ac]'
        $result.Entries[0].Kind | Should -Be 'Batch'
    }

    It 'reports a wildcard that matches nothing as not found' {
        { Get-FsDigest -Path 'sample/none-*' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.not_found,*'
        Get-FsDigest -Path 'sample/none-*' -ErrorVariable problems -ErrorAction SilentlyContinue | Should -BeNullOrEmpty
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
    }

    It 'takes -LiteralPath exactly, brackets and all' -Skip:$onWindows {
        New-Item -ItemType Directory -Path (Join-Path $script:Work 'odd[1]') | Out-Null
        [System.IO.File]::WriteAllText((Join-Path (Join-Path $script:Work 'odd[1]') 'f.txt'), 'x')
        (Get-FsDigest -LiteralPath 'odd[1]').Files | Should -Be 1
        { Get-FsDigest -Path 'odd[1]' -ErrorAction Stop } | Should -Throw
    }

    It 'unescapes a bracket written with a backtick in -Path' -Skip:$onWindows {
        New-Item -ItemType Directory -Path (Join-Path $script:Work 'esc[2]') | Out-Null
        [System.IO.File]::WriteAllText((Join-Path (Join-Path $script:Work 'esc[2]') 'f.txt'), 'x')
        (Get-FsDigest -Path 'esc`[2`]').Files | Should -Be 1
    }

    It 'shows a hostile path with its control characters escaped' -Skip:$onWindows {
        $name = "gone$([char]27)[2J"
        $thrown = $null
        try { Get-FsDigest -LiteralPath "./$name" -ErrorAction Stop } catch { $thrown = $_ }
        $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
        $thrown.Exception.Message | Should -Not -Match ([string][char]27)
        $thrown.Exception.Message | Should -BeLike '*\u{1b}*'
        $thrown.TargetObject | Should -Match ([string][char]27)
    }

    It 'refuses a path list longer than the command-line limit' {
        $original = InModuleScope -ModuleName FsDigest -ScriptBlock { $script:CommandLineLimit }
        InModuleScope -ModuleName FsDigest -ScriptBlock { $script:CommandLineLimit = 20 }
        try {
            { Get-FsDigest -Path 'sample/folder-a', 'sample/folder-c' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.PathListTooLong,*'
            { Get-FsDigest -Path 'sample/folder-a' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.PathListTooLong,*'
        }
        finally {
            InModuleScope -ModuleName FsDigest -Parameters @{ Original = $original } -ScriptBlock { $script:CommandLineLimit = $Original }
        }
    }

    It 'accepts a PowerShell drive' {
        New-PSDrive -Name FsDigestTest -PSProvider FileSystem -Root $script:Work -Scope Global | Out-Null
        try {
            (Get-FsDigest -Path 'FsDigestTest:/sample').Digest | Should -BeExactly (Get-FsDigest -Path 'sample').Digest
        }
        finally {
            Remove-PSDrive -Name FsDigestTest -Scope Global
        }
    }

    It 'refuses a path that is not in the file system' {
        { Get-FsDigest -LiteralPath 'Env:/PATH' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.NotFileSystem,*'
    }

    It 'turns a missing path into an FsDigest.not_found error' {
        $thrown = $null
        try { Get-FsDigest -Path 'no-such-folder' -ErrorAction Stop } catch { $thrown = $_ }
        $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
        $thrown.CategoryInfo.Category | Should -Be 'ObjectNotFound'
        $thrown.TargetObject | Should -BeLike '*no-such-folder'
    }

    It 'reports a missing path without stopping and returns nothing' {
        $result = Get-FsDigest -Path 'no-such-folder' -ErrorVariable problems -ErrorAction SilentlyContinue
        @($result).Count | Should -Be 0
        $problems.Count | Should -Be 1
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
    }

    It 'keeps hashing the next piped item after one has vanished' {
        $results = @('no-such-folder', 'sample/folder-a', 'also-missing', 'sample/folder-c') |
            Get-FsDigest -ErrorVariable problems -ErrorAction SilentlyContinue
        $results.Count | Should -Be 2
        $problems.Count | Should -Be 2
        $results[0].Path | Should -BeLike '*folder-a'
        $results[1].Path | Should -BeLike '*folder-c'
    }

    It 'reports every unusable path of a batch, in the order given, and returns nothing' {
        $result = Get-FsDigest -Path 'gone-1', 'sample/folder-a', 'gone-2', 'sample/folder-c' -ErrorVariable problems -ErrorAction SilentlyContinue
        @($result).Count | Should -Be 0
        $problems.Count | Should -Be 2
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
        $problems[0].TargetObject | Should -BeLike '*gone-1'
        $problems[1].TargetObject | Should -BeLike '*gone-2'
    }

    It 'reports a link to nowhere as FsDigest.io and keeps the pipeline going' -Skip:(-not (Test-CanSymlink)) {
        New-Item -ItemType SymbolicLink -Path (Join-Path $script:Work 'dangling') -Target (Join-Path $script:Work 'nowhere') | Out-Null
        $results = @('dangling', 'sample/folder-a') | Get-FsDigest -ErrorVariable problems -ErrorAction SilentlyContinue
        @($results).Count | Should -Be 1
        $problems.Count | Should -Be 1
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.io,*'
        $problems[0].CategoryInfo.Category | Should -Be 'ReadError'
        $problems[0].TargetObject | Should -BeLike '*dangling'
    }

    It 'stops at a missing path when the caller sets ErrorActionPreference to Stop' {
        $emitted = [System.Collections.Generic.List[object]]::new()
        {
            $ErrorActionPreference = 'Stop'
            'sample/folder-a', 'no-such-folder', 'sample/folder-c' | Get-FsDigest | ForEach-Object { $emitted.Add($_) }
        } | Should -Throw -ErrorId 'FsDigest.not_found,*'
        $emitted.Count | Should -Be 1
        $emitted[0].Path | Should -BeLike '*folder-a'
    }

    It 'gives no result and one error when one path of a batch is missing' {
        $result = Get-FsDigest -Path 'sample/folder-a', 'no-such-folder', 'sample/folder-c' -ErrorVariable problems -ErrorAction SilentlyContinue
        @($result).Count | Should -Be 0
        $problems.Count | Should -Be 1
        $problems[0].TargetObject | Should -BeLike '*no-such-folder'
    }

    It 'shows progress when the caller allows it' {
        Mock -ModuleName FsDigest Write-Progress {}
        $ProgressPreference = 'Continue'
        (Get-FsDigest -Path 'large-file').Files | Should -Be 2
        Should -Invoke -ModuleName FsDigest Write-Progress -ParameterFilter { -not $Completed } -Times 1
    }

    It 'shows no progress when the caller turns it off' {
        Mock -ModuleName FsDigest Write-Progress {}
        $ProgressPreference = 'SilentlyContinue'
        (Get-FsDigest -Path 'large-file').Files | Should -Be 2
        Should -Invoke -ModuleName FsDigest Write-Progress -ParameterFilter { -not $Completed } -Times 0 -Exactly
    }
}

Describe 'progress text' {
    BeforeAll {
        Import-Staged | Out-Null
    }

    It 'reports percent from bytes' {
        Mock -ModuleName FsDigest Write-Progress {}
        InModuleScope -ModuleName FsDigest -ScriptBlock {
            Write-FsDigestProgress -Record ([pscustomobject]@{ files_done = 1; files_total = 4; bytes_done = 50; bytes_total = 200 })
        }
        Should -Invoke -ModuleName FsDigest Write-Progress -ParameterFilter { $PercentComplete -eq 25 -and $Status -eq '1 of 4 files read' }
    }

    It 'falls back to file counts when there are no bytes' {
        Mock -ModuleName FsDigest Write-Progress {}
        InModuleScope -ModuleName FsDigest -ScriptBlock {
            Write-FsDigestProgress -Record ([pscustomobject]@{ files_done = 2; files_total = 4; bytes_done = 0; bytes_total = 0 })
        }
        Should -Invoke -ModuleName FsDigest Write-Progress -ParameterFilter { $PercentComplete -eq 50 }
    }
}

Describe 'engine failures and contract tolerance' -Skip:$onWindows {
    BeforeAll {
        <#
        .SYNOPSIS
        Imports the module staged with a fake engine that runs the given commands.

        .PARAMETER Body
        [string] Shell commands the fake engine runs for every call except --version.

        .NOTES
        Remembers the staged manifest in $script:FakeManifest. Throws when the
        module fails to import.
        #>
        function Use-Fake {
            param([string]$Body)
            $cli = Initialize-FakeCli -Directory (Initialize-ScratchFolder) -Body $Body
            $manifest = New-StagedModule -Destination (Initialize-ScratchFolder) -CliPath $cli
            Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
            Import-Module $manifest -Force
            $script:FakeManifest = $manifest
        }
        $script:Anywhere = Initialize-ScratchFolder
    }

    It 'ignores record types and fields it does not know' {
        Use-Fake -Body $script:ValidRun
        $result = Get-FsDigest -Path $script:Anywhere
        $result.Digest | Should -Be 'AB'
        $result.Entries.Count | Should -Be 1
        $result.Elapsed.TotalMilliseconds | Should -Be 7
    }

    It 'reports every error record the engine writes' {
        Use-Fake -Body "echo '{`"type`":`"error`",`"code`":`"not_found`",`"message`":`"one`",`"path`":`"p1`"}' >&2; echo '{`"type`":`"error`",`"code`":`"io`",`"message`":`"two`",`"path`":`"p2`"}' >&2; exit 2"
        $result = Get-FsDigest -Path $script:Anywhere -ErrorVariable problems -ErrorAction SilentlyContinue
        @($result).Count | Should -Be 0
        $problems.Count | Should -Be 2
        $problems[0].FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
        $problems[1].FullyQualifiedErrorId | Should -BeLike 'FsDigest.io,*'
    }

    It 'ends the command for an error that is not about one root' {
        Use-Fake -Body "echo '{`"type`":`"error`",`"code`":`"not_found`",`"message`":`"one`",`"path`":`"p1`"}' >&2; echo '{`"type`":`"error`",`"code`":`"too_large`",`"message`":`"big`",`"path`":null}' >&2; exit 2"
        { Get-FsDigest -Path $script:Anywhere -ErrorAction SilentlyContinue } | Should -Throw -ErrorId 'FsDigest.too_large,*'
    }

    It 'refuses a report schema it does not know' {
        Use-Fake -Body ($script:ValidRun -replace '"schema":1', '"schema":2')
        { Get-FsDigest -Path $script:Anywhere -ErrorAction Stop } | Should -Throw '*schema 2*'
    }

    It 'stops at an unreadable file when the caller sets ErrorActionPreference to Stop' {
        $unreadable = $script:ValidRun -replace '"status":"ok","reason":null', '"status":"unreadable","reason":"permission denied"'
        Use-Fake -Body $unreadable
        {
            $ErrorActionPreference = 'Stop'
            Get-FsDigest -Path $script:Anywhere
        } | Should -Throw -ErrorId 'FsDigest.Unreadable,*'
        (Get-FsDigest -Path $script:Anywhere -ErrorAction SilentlyContinue).Unreadable | Should -Be 0
    }

    It 'survives a standard-error line that is JSON but not a record' {
        Use-Fake -Body "echo '{}' >&2; echo '[1]' >&2; $($script:ValidRun)"
        (Get-FsDigest -Path $script:Anywhere).Digest | Should -Be 'AB'
    }

    It 'maps an engine error record to FsDigest.<code>' {
        Use-Fake -Body "echo '{`"type`":`"error`",`"code`":`"too_large`",`"message`":`"too many`",`"path`":null}' >&2; exit 2"
        $thrown = $null
        try { Get-FsDigest -Path $script:Anywhere -ErrorAction Stop } catch { $thrown = $_ }
        $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.too_large,*'
        $thrown.CategoryInfo.Category | Should -Be 'LimitsExceeded'
        $thrown.Exception.Message | Should -Be 'too many'
    }

    It 'reports an engine that died without a report' {
        Use-Fake -Body 'echo oops >&2; exit 2'
        $thrown = $null
        try { Get-FsDigest -Path $script:Anywhere -ErrorAction Stop } catch { $thrown = $_ }
        $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.EngineFailed,*'
        $thrown.Exception.Message | Should -BeLike '*code 2*oops*'
    }

    It 'reports a report that stops early' {
        Use-Fake -Body "echo '{`"type`":`"header`",`"schema`":1,`"version`":`"x`",`"algorithm`":`"sha256`",`"mode`":`"legacy`"}'; echo '{`"type`":`"summary`",`"root_digest`":null,`"files`":0,`"dirs`":0,`"bytes`":0,`"unreadable`":0,`"elapsed_ms`":0}' | head -c 0"
        { Get-FsDigest -Path $script:Anywhere -ErrorAction Stop } | Should -Throw '*without a report*'
    }

    It 'kills the engine when a run is cut short' {
        $pidFile = Join-Path (Initialize-ScratchFolder) 'pid'
        $progress = '{"type":"progress","files_done":0,"files_total":1,"bytes_done":0,"bytes_total":1}'
        Use-Fake -Body "echo `$`$ > '$pidFile'; echo '$progress' >&2; exec sleep 300"
        Mock -ModuleName FsDigest Write-Progress { throw 'cut short' } -ParameterFilter { -not $Completed }
        Mock -ModuleName FsDigest Write-Progress {} -ParameterFilter { $Completed }

        { Get-FsDigest -Path $script:Anywhere -ErrorAction Stop } | Should -Throw '*cut short*'

        $enginePid = [int](Get-Content -LiteralPath $pidFile -Raw).Trim()
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while ((Get-Process -Id $enginePid -ErrorAction SilentlyContinue) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 50 }
        Get-Process -Id $enginePid -ErrorAction SilentlyContinue | Should -BeNullOrEmpty
    }
}
