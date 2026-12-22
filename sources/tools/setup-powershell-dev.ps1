#!/usr/bin/env pwsh
# SPDX-License-Identifier: MIT OR Apache-2.0
#Requires -Version 7.4
<#
.SYNOPSIS
Installs the PowerShell development tools (Pester and PSScriptAnalyzer) into
sources/powershell/.tools.

.DESCRIPTION
Reads sources/powershell/requirements.psd1 and saves each module at its pinned
version from the PowerShell Gallery into the git-ignored .tools folder. Nothing
is installed system-wide and no administrator rights are needed. Modules that
are already present at the pinned version are skipped, so running it again is
safe. Needs PowerShell 7.4 or newer, which includes the PSResourceGet module.

.INPUTS
None.

.OUTPUTS
None. Progress is written to the output stream.

.EXAMPLE
pwsh sources/tools/setup-powershell-dev.ps1

Installs or refreshes the pinned tools, then prints what is ready.

.NOTES
Run tools/test-powershell.ps1 afterwards to lint and test the module.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$powershellDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'powershell'
$toolsDir = Join-Path $powershellDir '.tools'
$requirements = Import-PowerShellDataFile -Path (Join-Path $powershellDir 'requirements.psd1')

<#
.SYNOPSIS
Extracts the exact version from a pinned requirement such as '[6.3.0]'.

.PARAMETER Pin
[string] The version pin from requirements.psd1. Only the exact form
'[x.y.z]' is accepted, so every machine gets identical tools.

.OUTPUTS
[string] The bare version, for example '6.3.0'.

.NOTES
Throws when the pin is a range or a bare version.
#>
function ConvertTo-ExactVersion {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [string]$Pin
    )
    if ($Pin -notmatch '^\[(\d+\.\d+\.\d+)\]$') {
        throw "Version '$Pin' must be pinned exactly, as '[x.y.z]'."
    }
    return $Matches[1]
}

New-Item -ItemType Directory -Path $toolsDir -Force | Out-Null

foreach ($name in $requirements.Keys | Sort-Object) {
    $entry = $requirements[$name]
    $version = ConvertTo-ExactVersion -Pin $entry.version
    $manifest = Join-Path $toolsDir $name $version "$name.psd1"

    if (Test-Path -LiteralPath $manifest) {
        Write-Output "$name $version already present"
        continue
    }

    Write-Output "Saving $name $version from $($entry.repository)"
    Save-PSResource -Name $name -Version $version -Repository $entry.repository `
        -Path $toolsDir -TrustRepository

    if (-not (Test-Path -LiteralPath $manifest)) {
        throw "$name $version was not saved to $toolsDir."
    }
}

Write-Output "Development tools are ready in $toolsDir"
