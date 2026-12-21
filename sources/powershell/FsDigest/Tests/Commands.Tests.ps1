# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests for the commands that work on a result Get-FsDigest already returned:
# Find-FsDigestDuplicate and Export-FsDigestReport, and for the help that
# ships with the module. The legacy CSV export is compared byte for byte with
# what the engine itself writes for --format csv-legacy.

[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'Pester passes discovery variables to the tests.')]
param()

BeforeDiscovery {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')
}

BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')

    $script:Roots = [System.Collections.Generic.List[string]]::new()
    $script:Previous = Get-Location
    $script:Work = New-FixtureWork
    $script:Roots.Add($script:Work)

    $stage = Join-Path ([System.IO.Path]::GetTempPath()) ('fsdigest-ps-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    $script:Roots.Add($stage)
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    Import-Module (New-StagedModule -Destination $stage) -Force
    Set-Location -LiteralPath $script:Work

    <#
    .SYNOPSIS
    Reads what the engine writes for --format csv-legacy.

    .PARAMETER Path
    [string] The file or folder to hash, as a full path.

    .OUTPUTS
    [string] The engine's standard output.

    .NOTES
    Throws when the engine cannot be started.
    #>
    function Get-EngineLegacyCsv {
        param([string]$Path)
        InModuleScope -ModuleName FsDigest -Parameters @{ Target = $Path } -ScriptBlock {
            $process = Start-FsDigestProcess -Argument @('--format', 'csv-legacy', '--', $Target)
            try {
                $text = $process.StandardOutput.ReadToEnd()
                $process.WaitForExit()
                $text
            }
            finally {
                $process.Dispose()
            }
        }
    }
}

AfterAll {
    Set-Location -LiteralPath $script:Previous
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    foreach ($root in $script:Roots) {
        if (Test-Path -LiteralPath $root) { Remove-FixtureWork -Path $root }
    }
}

Describe 'Find-FsDigestDuplicate' {
    BeforeAll {
        $script:Sample = Get-FsDigest -Path 'sample'
    }

    It 'lists the groups the engine found, without passthrough pairs' {
        $groups = @(Find-FsDigestDuplicate -InputObject $script:Sample)
        $groups.Count | Should -Be 3
        $groups | ForEach-Object { $_.PSObject.TypeNames[0] | Should -Be 'FsDigest.Duplicate' }
        @($groups | Where-Object Passthrough).Count | Should -Be 0
        $groups[0].Digest | Should -BeExactly '45967652B9AA242A1EC07B816B6A8C8BD3ECEA35A9EA1FC7ADCCD569F23B3AFF'
        @($groups[0].Paths).Count | Should -Be 2
    }

    It 'adds passthrough pairs when asked' {
        $groups = @(Find-FsDigestDuplicate -InputObject $script:Sample -IncludePassthrough)
        $groups.Count | Should -Be 4
        @($groups | Where-Object Passthrough).Count | Should -Be 1
        $groups.Count | Should -Be @($script:Sample.Duplicates).Count
    }

    It 'takes the result from the pipeline' {
        @($script:Sample | Find-FsDigestDuplicate).Count | Should -Be 3
        @(Get-FsDigest -Path 'sample' | Find-FsDigestDuplicate -IncludePassthrough).Count | Should -Be 4
    }

    It 'handles several results sent down the pipeline' {
        $both = @(Get-FsDigest -Path 'sample'), @(Get-FsDigest -Path 'sample')
        @($both | ForEach-Object { $_ } | Find-FsDigestDuplicate).Count | Should -Be 6
    }

    It 'emits nothing when there are no duplicates' {
        $single = Get-FsDigest -Path 'sample/folder-a/folder-b/bacon_ipsum.txt'
        @(Find-FsDigestDuplicate -InputObject $single).Count | Should -Be 0
    }

    It 'accepts a list of results, even a list of one' {
        @(Find-FsDigestDuplicate -InputObject @($script:Sample)).Count | Should -Be 3
        @(Find-FsDigestDuplicate -InputObject @($script:Sample, $script:Sample)).Count | Should -Be 6
        { Find-FsDigestDuplicate -InputObject @($script:Sample, 'sample') -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidInput,*'
    }

    It 'refuses an object that is not a result' {
        { Find-FsDigestDuplicate -InputObject 'sample' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidInput,*'
        { [pscustomobject]@{ Duplicates = @() } | Find-FsDigestDuplicate -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidInput,*'
    }
}

Describe 'Export-FsDigestReport' {
    BeforeAll {
        $script:Sample = Get-FsDigest -Path 'sample'
        $script:Out = Join-Path $script:Work 'out'
        New-Item -ItemType Directory -Path $script:Out | Out-Null
    }

    Context 'LegacyCsv' {
        It 'matches the engine byte for byte' {
            $file = Join-Path $script:Out 'sample.csv'
            Export-FsDigestReport -InputObject $script:Sample -Format LegacyCsv -Path $file
            $expected = [System.Text.UTF8Encoding]::new($false).GetBytes((Get-EngineLegacyCsv -Path $script:Sample.Path[0]))
            $actual = [System.IO.File]::ReadAllBytes($file)
            $actual.Length | Should -BeGreaterThan 100
            [System.Convert]::ToBase64String($actual) | Should -BeExactly ([System.Convert]::ToBase64String($expected))
        }

        It 'has no byte-order mark, no carriage returns and ends with a newline' {
            $file = Join-Path $script:Out 'plain.csv'
            Export-FsDigestReport -InputObject $script:Sample -Format LegacyCsv -Path $file
            $bytes = [System.IO.File]::ReadAllBytes($file)
            $bytes[0] | Should -Not -Be 0xEF
            $bytes -contains 13 | Should -BeFalse
            $bytes[$bytes.Length - 1] | Should -Be 10
        }

        It 'matches the engine for non-ASCII names' {
            $unicode = Get-FsDigest -Path 'unicode'
            $file = Join-Path $script:Out 'unicode.csv'
            Export-FsDigestReport -InputObject $unicode -Format LegacyCsv -Path $file
            $expected = [System.Text.UTF8Encoding]::new($false).GetBytes((Get-EngineLegacyCsv -Path $unicode.Path[0]))
            [System.Convert]::ToBase64String(([System.IO.File]::ReadAllBytes($file))) | Should -BeExactly ([System.Convert]::ToBase64String($expected))
        }

        It 'leaves out nodes v1 would not list' -Skip:(-not (Test-CanSymlink)) {
            $loop = Get-FsDigest -Path 'link-cycle' -ErrorAction SilentlyContinue
            $file = Join-Path $script:Out 'loop.csv'
            Export-FsDigestReport -InputObject $loop -Format LegacyCsv -Path $file
            $listed = @($loop.Entries | Where-Object { $null -ne $_.LegacyCsv }).Count
            @([System.IO.File]::ReadAllLines($file)).Count | Should -Be $listed
            $listed | Should -BeLessThan @($loop.Entries).Count
        }
    }

    Context 'Csv' {
        It 'writes one row per entry with named columns' {
            $file = Join-Path $script:Out 'sample-entries.csv'
            Export-FsDigestReport -InputObject $script:Sample -Format Csv -Path $file
            $rows = @(Import-Csv -LiteralPath $file -Encoding UTF8)
            $rows.Count | Should -Be @($script:Sample.Entries).Count
            @($rows[0].PSObject.Properties.Name) | Should -Be @('Kind', 'Path', 'Depth', 'Size', 'Digest', 'Status', 'Reason')
            $rows[0].Kind | Should -Be 'Directory'
            $rows[0].Digest | Should -BeExactly $script:Sample.Digest
            $rows[0].Status | Should -Be 'Ok'
        }

        It 'writes a missing digest as an empty field, in UTF-8 without a byte-order mark' {
            $empty = Get-FsDigest -Path 'empty-dir'
            $file = Join-Path $script:Out 'empty.csv'
            Export-FsDigestReport -InputObject $empty -Format Csv -Path $file
            @(Import-Csv -LiteralPath $file -Encoding UTF8)[0].Digest | Should -BeNullOrEmpty
            ([System.IO.File]::ReadAllBytes($file))[0] | Should -Be 34
        }
    }

    Context 'Json' {
        It 'writes the result, its entries and its duplicates' {
            $file = Join-Path $script:Out 'sample.json'
            Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file
            $json = Get-Content -LiteralPath $file -Raw -Encoding UTF8 | ConvertFrom-Json
            $json.Algorithm | Should -Be 'SHA256'
            $json.Digest | Should -BeExactly $script:Sample.Digest
            $json.Files | Should -Be $script:Sample.Files
            $json.Directories | Should -Be $script:Sample.Directories
            $json.Bytes | Should -Be $script:Sample.Bytes
            $json.Unreadable | Should -Be 0
            $json.ElapsedMs | Should -Be ([long]$script:Sample.Elapsed.TotalMilliseconds)
            @($json.Entries).Count | Should -Be @($script:Sample.Entries).Count
            @($json.Duplicates).Count | Should -Be @($script:Sample.Duplicates).Count
            @($json.Duplicates[0].Paths).Count | Should -Be 2
            $json.Entries[0].LegacyCsv | Should -Be $script:Sample.Entries[0].LegacyCsv
            $json.Entries[0].Kind | Should -Be 'Directory'
        }

        It 'keeps a one-element list a list' {
            $single = Get-FsDigest -Path 'sample/folder-a/folder-b/bacon_ipsum.txt'
            $file = Join-Path $script:Out 'single.json'
            Export-FsDigestReport -InputObject $single -Format Json -Path $file
            $text = Get-Content -LiteralPath $file -Raw -Encoding UTF8
            $text | Should -Match '"Entries":\s*\['
            $text | Should -Match '"Path":\s*\['
            $text | Should -Match '"Duplicates":\s*\[\s*\]'
        }
    }

    Context 'writing the file' {
        It 'resolves a relative path from the PowerShell location' {
            Export-FsDigestReport -InputObject $script:Sample -Format Json -Path 'out/relative.json'
            Test-Path -LiteralPath (Join-Path $script:Out 'relative.json') | Should -BeTrue
        }

        It 'takes -LiteralPath exactly, brackets and all' {
            $file = Join-Path $script:Out 'odd[1].json'
            Export-FsDigestReport -InputObject $script:Sample -Format Json -LiteralPath $file
            Test-Path -LiteralPath $file | Should -BeTrue
        }

        It 'refuses a wildcard in -Path' {
            { Export-FsDigestReport -InputObject $script:Sample -Format Json -Path 'out/*.json' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidPath,*'
        }

        It 'replaces an existing file unless -NoClobber is given' {
            $file = Join-Path $script:Out 'clobber.json'
            [System.IO.File]::WriteAllText($file, 'old')
            { Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file -NoClobber -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.FileExists,*'
            [System.IO.File]::ReadAllText($file) | Should -Be 'old'
            Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file
            [System.IO.File]::ReadAllText($file) | Should -Not -Be 'old'
        }

        It 'writes nothing with -WhatIf' {
            $file = Join-Path $script:Out 'whatif.json'
            Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file -WhatIf
            Test-Path -LiteralPath $file | Should -BeFalse
        }

        It 'returns the file with -PassThru and nothing otherwise' {
            $file = Join-Path $script:Out 'passthru.json'
            @(Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file).Count | Should -Be 0
            $item = Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file -PassThru
            $item | Should -BeOfType [System.IO.FileInfo]
            $item.FullName | Should -Be (Get-Item -LiteralPath $file).FullName
        }

        It 'stops with FsDigest.WriteFailed and returns nothing when the file cannot be written' -Skip:(-not (Test-CanMakeUnreadable)) {
            $file = Join-Path $script:Out 'locked.json'
            [System.IO.File]::WriteAllText($file, 'keep')
            [System.IO.File]::SetAttributes($file, [System.IO.FileAttributes]::ReadOnly)
            try {
                $returned = $null
                $thrown = $null
                try { $returned = Export-FsDigestReport -InputObject $script:Sample -Format Json -Path $file -PassThru -ErrorAction Stop } catch { $thrown = $_ }
                $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.WriteFailed,*'
                $thrown.CategoryInfo.Category | Should -Be 'WriteError'
                $returned | Should -BeNullOrEmpty
                $thrown.Exception.Message | Should -Not -BeLike '*Exception calling*'
                [System.IO.File]::ReadAllText($file) | Should -Be 'keep'
            }
            finally {
                [System.IO.File]::SetAttributes($file, [System.IO.FileAttributes]::Normal)
            }
        }

        It 'ends every Csv row with a carriage return and line feed' {
            $file = Join-Path $script:Out 'endings.csv'
            Export-FsDigestReport -InputObject $script:Sample -Format Csv -Path $file
            $text = [System.IO.File]::ReadAllText($file)
            $text.EndsWith("`r`n") | Should -BeTrue
            ([regex]::Matches($text, "(?<!`r)`n")).Count | Should -Be 0
        }

        It 'reports a missing folder' {
            $thrown = $null
            try { Export-FsDigestReport -InputObject $script:Sample -Format Json -Path 'no-such-folder/x.json' -ErrorAction Stop } catch { $thrown = $_ }
            $thrown.FullyQualifiedErrorId | Should -BeLike 'FsDigest.not_found,*'
            $thrown.CategoryInfo.Category | Should -Be 'ObjectNotFound'
        }

        It 'refuses a path that is not in the file system' {
            { Export-FsDigestReport -InputObject $script:Sample -Format Json -LiteralPath 'Env:/x' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.NotFileSystem,*'
        }

        It 'refuses a folder as the file' {
            { Export-FsDigestReport -InputObject $script:Sample -Format Json -Path 'out' -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidPath,*'
        }
    }

    Context 'input' {
        It 'takes the result from the pipeline' {
            $file = Join-Path $script:Out 'piped.json'
            $script:Sample | Export-FsDigestReport -Format Json -Path $file
            Test-Path -LiteralPath $file | Should -BeTrue
        }

        It 'refuses an object that is not a result' {
            { Export-FsDigestReport -InputObject 'sample' -Format Json -Path (Join-Path $script:Out 'bad.json') -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.InvalidInput,*'
        }

        It 'writes one result per file, and refuses two before writing anything' {
            $file = Join-Path $script:Out 'two.json'
            { $script:Sample, $script:Sample | Export-FsDigestReport -Format Json -Path $file -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.TooManyResults,*'
            { Export-FsDigestReport -InputObject @($script:Sample, $script:Sample) -Format Json -Path $file -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.TooManyResults,*'
            Test-Path -LiteralPath $file | Should -BeFalse
        }

        It 'accepts a list of one result' {
            $file = Join-Path $script:Out 'list-of-one.json'
            Export-FsDigestReport -InputObject @($script:Sample) -Format Json -Path $file
            Test-Path -LiteralPath $file | Should -BeTrue
        }

        It 'refuses an unknown format' {
            { Export-FsDigestReport -InputObject $script:Sample -Format Xml -Path (Join-Path $script:Out 'x.xml') } | Should -Throw
        }
    }
}

Describe 'help' {
    It 'exports the three commands' {
        @((Get-Module FsDigest).ExportedFunctions.Keys | Sort-Object) | Should -Be @('Export-FsDigestReport', 'Find-FsDigestDuplicate', 'Get-FsDigest')
    }

    It 'has a synopsis, a description, parameter help and two examples for <Name>' -ForEach @(
        @{ Name = 'Get-FsDigest' }
        @{ Name = 'Find-FsDigestDuplicate' }
        @{ Name = 'Export-FsDigestReport' }
    ) {
        $help = Get-Help -Name $Name -Full
        $help.Synopsis | Should -Not -BeNullOrEmpty
        $help.Synopsis | Should -Not -BeLike "$Name*"
        $help.Description | Should -Not -BeNullOrEmpty
        @($help.examples.example).Count | Should -BeGreaterOrEqual 2
        foreach ($parameter in (Get-Command $Name).Parameters.Values | Where-Object { $_.Name -notin [System.Management.Automation.PSCmdlet]::CommonParameters -and $_.Name -notin [System.Management.Automation.PSCmdlet]::OptionalCommonParameters }) {
            $entry = @($help.parameters.parameter | Where-Object name -eq $parameter.Name)
            $entry.Count | Should -Be 1 -Because "$Name has help for -$($parameter.Name)"
            ($entry[0].description | Out-String).Trim() | Should -Not -BeNullOrEmpty -Because "-$($parameter.Name) of $Name is described"
        }
    }

    It 'has the about_FsDigest topic' {
        $topic = Get-Help -Name about_FsDigest
        ($topic | Out-String) | Should -Match 'SHA256'
        ($topic | Out-String) | Should -Match 'LegacyCsv'
    }
}
