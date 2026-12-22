#!/usr/bin/env pwsh
# SPDX-License-Identifier: MIT OR Apache-2.0
#Requires -Version 5.1
<#
.SYNOPSIS
Lints and tests the FsDigest PowerShell module and the repository's own
PowerShell scripts.

.DESCRIPTION
Puts the tools that tools/setup-powershell-dev.ps1 saved into
sources/powershell/.tools first on the module path, then runs two checks:
PSScriptAnalyzer over the module folder and every script in sources/tools
(any warning or error fails the run), and the Pester suites in
sources/powershell/FsDigest/Tests and sources/tools/tests. The module and its
tests are skipped until they exist. Exits with a non-zero code when either
check fails.

Runs in Windows PowerShell 5.1 and PowerShell 7, so the same suites can be run
under each edition; the tools themselves must already have been saved, which
needs PowerShell 7.4 or newer.

.PARAMETER SkipLint
[switch] Run the Pester suites only. For a second run under another edition,
where the linter's answer would be the same.

.INPUTS
None.

.OUTPUTS
None. Results are written to the output stream and the exit code.

.EXAMPLE
pwsh sources/tools/test-powershell.ps1

Runs the linter and the Pester suites.

.EXAMPLE
powershell.exe -File sources\tools\test-powershell.ps1 -SkipLint

Runs only the Pester suites, under Windows PowerShell 5.1.

.NOTES
Run tools/setup-powershell-dev.ps1 first on a new machine.
#>
[CmdletBinding()]
param(
    [switch]$SkipLint
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$sourcesDir = Split-Path -Parent $PSScriptRoot
$toolsDir = [System.IO.Path]::Combine($sourcesDir, 'powershell', '.tools')
$moduleDir = [System.IO.Path]::Combine($sourcesDir, 'powershell', 'FsDigest')
$testsDir = Join-Path $moduleDir 'Tests'
$scriptTestsDir = Join-Path $PSScriptRoot 'tests'

if (-not (Test-Path -LiteralPath $toolsDir)) {
    throw "Development tools are missing. Run: pwsh sources/tools/setup-powershell-dev.ps1"
}
$env:PSModulePath = $toolsDir + [IO.Path]::PathSeparator + $env:PSModulePath

Import-Module PSScriptAnalyzer -ErrorAction Stop
Import-Module Pester -ErrorAction Stop

$failed = $false

$lintTargets = @(Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.ps1' -File)
if (Test-Path -LiteralPath $moduleDir) {
    $lintTargets += Get-Item -LiteralPath $moduleDir
}
if (Test-Path -LiteralPath $scriptTestsDir) {
    $lintTargets += Get-Item -LiteralPath $scriptTestsDir
}
if ($SkipLint) {
    $lintTargets = @()
}

foreach ($target in $lintTargets) {
    $findings = @(Invoke-ScriptAnalyzer -Path $target.FullName -Recurse -Severity Warning, Error)
    foreach ($finding in $findings) {
        Write-Output ('{0}:{1} [{2}] {3}' -f $finding.ScriptName, $finding.Line, $finding.RuleName, $finding.Message)
    }
    if ($findings.Count -gt 0) {
        $failed = $true
    }
}
if ($SkipLint) {
    Write-Output 'PSScriptAnalyzer: skipped'
}
elseif (-not $failed) {
    Write-Output "PSScriptAnalyzer: clean ($($lintTargets.Count) targets)"
}

if (Test-Path -LiteralPath $testsDir) {
    $config = New-PesterConfiguration
    $config.Run.Path = @($testsDir)
    if (Test-Path -LiteralPath $scriptTestsDir) {
        $config.Run.Path = @($testsDir, $scriptTestsDir)
    }
    $config.Run.PassThru = $true
    $config.Output.Verbosity = 'Detailed'
    $result = Invoke-Pester -Configuration $config
    if ($result.FailedCount -gt 0 -or $result.Result -ne 'Passed') {
        $failed = $true
    }
}
else {
    Write-Output 'Pester: no suites yet'
}

if ($failed) {
    exit 1
}
