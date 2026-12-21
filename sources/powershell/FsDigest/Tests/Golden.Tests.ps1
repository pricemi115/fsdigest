# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Runs every golden case from fixtures/golden through the FsDigest module and
# checks the root digest, the report entries, the legacy CSV lines and the
# duplicate groups against what grumptech-fs-hasher v1.1.2 produced, plus
# the statuses fsdigest must report where it deliberately differs from v1.

[Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseDeclaredVarsMoreThanAssignments', '', Justification = 'Pester passes discovery variables to the tests.')]
param()

BeforeDiscovery {
    $goldenDir = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($PSScriptRoot, '..', '..', '..', 'fixtures', 'golden'))
    $cases = foreach ($file in Get-ChildItem -LiteralPath $goldenDir -Filter '*.json' | Sort-Object Name) {
        $doc = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8 | ConvertFrom-Json
        @{ Name = $doc.case; Doc = $doc }
    }
}

BeforeAll {
    . (Join-Path $PSScriptRoot 'TestSupport.ps1')

    $script:Work = New-FixtureWork
    $script:StageRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('fsdigest-stage-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $script:StageRoot | Out-Null
    Import-Module (New-StagedModule -Destination $script:StageRoot) -Force
    $script:Previous = Get-Location
    Set-Location -LiteralPath $script:Work
    $script:Prefix = ((Get-Location).ProviderPath -replace '\\', '/').TrimEnd('/') + '/'
    $script:CanSymlink = Test-CanSymlink
    $script:CanUnreadable = Test-CanMakeUnreadable

    <#
    .SYNOPSIS
    Reads a property that may be missing.

    .PARAMETER Object
    [object] The object, or $null.

    .PARAMETER Name
    [string] The property name.

    .OUTPUTS
    [object] The property's value, or nothing when the object or property is absent.
    #>
    function Get-Optional {
        param($Object, [string]$Name)
        if ($null -eq $Object) { return }
        $property = $Object.PSObject.Properties[$Name]
        if ($null -ne $property) { $property.Value }
    }

    <#
    .SYNOPSIS
    Shows a path or CSV line relative to the scratch folder, with forward slashes.

    .PARAMETER Text
    [string] Text holding paths under the scratch folder.

    .OUTPUTS
    [string] The text with the scratch folder prefix removed.
    #>
    function ConvertTo-Relative {
        param([string]$Text)
        (($Text -replace '\\', '/') -replace [regex]::Escape($script:Prefix), '')
    }

    <#
    .SYNOPSIS
    Drops a leading ./ and a trailing / from each comma-separated path.

    .DESCRIPTION
    The module passes full, normalized paths, so a golden written for './x' or
    'x/' reads 'x' here.

    .PARAMETER Text
    [string] One path, or several joined with commas.

    .OUTPUTS
    [string] The normalized text.
    #>
    function ConvertTo-Plain {
        param([string]$Text)
        $segments = foreach ($segment in $Text.Split(',')) { ($segment -replace '^\./', '') -replace '/$', '' }
        $segments -join ','
    }

    <#
    .SYNOPSIS
    Maps an entry kind to the golden files' one-letter tag.

    .PARAMETER Kind
    [string] Directory, File or Batch.

    .OUTPUTS
    [string] D, F or B.
    #>
    function Get-KindTag {
        param([string]$Kind)
        @{ Directory = 'D'; File = 'F'; Batch = 'B' }[$Kind]
    }

    <#
    .SYNOPSIS
    Writes an entry's status the way the goldens do, for example 'cycle (ancestor)'.

    .PARAMETER Entry
    [pscustomobject] An FsDigest.Entry.

    .OUTPUTS
    [string] The lower-case status, with the reason in brackets when there is one.
    #>
    function Get-StatusText {
        param($Entry)
        $text = $Entry.Status.ToLowerInvariant()
        if ($Entry.Reason) { $text = "$text ($($Entry.Reason))" }
        $text
    }
}

AfterAll {
    Remove-Module FsDigest -Force -ErrorAction SilentlyContinue
    Set-Location -LiteralPath $script:Previous
    Remove-FixtureWork -Path $script:Work
    Remove-Item -LiteralPath $script:StageRoot -Recurse -Force
}

Describe 'golden cases' {
    It 'finds the goldens' {
        @(Get-ChildItem -LiteralPath (Join-Path (Join-Path $script:SourcesDir 'fixtures') 'golden') -Filter '*.json').Count | Should -BeGreaterThan 29
    }

    It '<Name>' -ForEach $cases {
        $expect = Get-Optional -Object $Doc -Name 'fsdigestExpect'
        $requires = Get-Optional -Object $Doc -Name 'requires'
        if ($requires -eq 'symlinks' -and -not $script:CanSymlink) {
            Set-ItResult -Skipped -Because 'this process cannot create symlinks'
            return
        }
        if ($requires -eq 'unreadable' -and -not $script:CanUnreadable) {
            Set-ItResult -Skipped -Because 'a file cannot be made unreadable for this user'
            return
        }
        $sources = @($Doc.sources)
        if ((Get-Optional -Object $Doc -Name 'batch') -eq $true -and $sources.Count -eq 1) {
            Set-ItResult -Skipped -Because 'the command line cannot express a batch of one'
            return
        }

        if ($expect -and (Get-Optional -Object $expect -Name 'error') -eq 'path not found') {
            { Get-FsDigest -Path $sources -ErrorAction Stop } | Should -Throw -ErrorId 'FsDigest.not_found,*'
            return
        }
        if ($expect -and (Get-Optional -Object $expect -Name 'error') -eq 'unknown algorithm') {
            foreach ($algorithm in $Doc.results.PSObject.Properties.Name) {
                { Get-FsDigest -Path $sources -Algorithm $algorithm -ErrorAction Stop } | Should -Throw
            }
            return
        }

        foreach ($algorithm in $Doc.results.PSObject.Properties.Name) {
            $wanted = $Doc.results.$algorithm
            $label = "$Name/$algorithm"
            $result = Get-FsDigest -Path $sources -Algorithm $algorithm -ErrorAction SilentlyContinue

            if ((Get-Optional -Object $wanted -Name 'v1') -eq 'os-dependent') {
                $other = Get-Optional -Object $expect -Name 'digestEqualsCase'
                if ($other) {
                    $baseline = Get-Content -LiteralPath (Join-Path (Join-Path (Join-Path $script:SourcesDir 'fixtures') 'golden') "$other.json") -Raw | ConvertFrom-Json
                    $result.Digest | Should -BeExactly $baseline.results.$algorithm.digest -Because $label
                }
            }
            else {
                $wantedDigest = $wanted.digest
                if ($null -eq $wantedDigest) {
                    $result.Digest | Should -BeNullOrEmpty -Because "$label root digest"
                }
                else {
                    $result.Digest | Should -BeExactly $wantedDigest -Because "$label root digest"
                }

                $listed = @($result.Entries | Where-Object { $null -ne $_.LegacyCsv })
                $actualEntries = foreach ($entry in $listed) {
                    '{0}|{1}|{2}|{3}' -f (Get-KindTag $entry.Kind), $entry.Depth, (ConvertTo-Plain (ConvertTo-Relative $entry.Path)), $entry.Digest
                }
                $wantedEntries = foreach ($entry in $wanted.entries) {
                    '{0}|{1}|{2}|{3}' -f $entry.type, $entry.depth, (ConvertTo-Plain $entry.path), $entry.digest
                }
                ($actualEntries -join "`n") | Should -BeExactly ($wantedEntries -join "`n") -Because "$label entries"

                $actualCsv = foreach ($entry in $listed) {
                    $line = ConvertTo-Relative $entry.LegacyCsv
                    if ($line -match '^(\([DFB]\);> *)(.*);([^;]*)$') { '{0}{1};{2}' -f $Matches[1], (ConvertTo-Plain $Matches[2]), $Matches[3] } else { $line }
                }
                $wantedCsv = foreach ($entry in $wanted.entries) {
                    $digest = if ($null -eq $entry.digest) { 'undefined' } else { $entry.digest }
                    '({0});>{1}{2};{3}' -f $entry.type, (' ' * $entry.depth), (ConvertTo-Plain $entry.path), $digest
                }
                ($actualCsv -join "`n") | Should -BeExactly ($wantedCsv -join "`n") -Because "$label legacy CSV"

                $groups = @()
                if ($wanted.duplicates -is [array]) {
                    $groups = @($wanted.duplicates | Where-Object { $null -ne $_.digest })
                }
                $actualGroups = foreach ($group in $result.Duplicates) {
                    '{0}|{1}' -f $group.Digest, ((@($group.Paths) | ForEach-Object { ConvertTo-Plain (ConvertTo-Relative $_) }) -join ',')
                }
                $wantedGroups = foreach ($group in $groups) {
                    '{0}|{1}' -f $group.digest, ((@($group.paths) | ForEach-Object { ConvertTo-Plain $_ }) -join ',')
                }
                ($actualGroups -join "`n") | Should -BeExactly ($wantedGroups -join "`n") -Because "$label duplicates"
            }

            $statuses = Get-Optional -Object $expect -Name 'statuses'
            if ($statuses) {
                foreach ($property in $statuses.PSObject.Properties) {
                    $entry = $result.Entries | Where-Object { (ConvertTo-Relative $_.Path) -eq $property.Name }
                    $entry | Should -Not -BeNullOrEmpty -Because "$label has a node at $($property.Name)"
                    $text = Get-StatusText $entry
                    if ($property.Value -eq 'unreadable') {
                        $entry.Status | Should -Be 'Unreadable' -Because $label
                    }
                    else {
                        $text | Should -Be $property.Value -Because $label
                    }
                }
            }
        }
    }
}
