# SPDX-License-Identifier: MIT OR Apache-2.0
#
# FsDigest: PowerShell wrapper around the bundled fsdigest command-line
# engine.
#
# The module holds no hashing, combining, sorting or duplicate-finding logic.
# It starts the engine that ships beside it (bin/<rid>/fsdigest[.exe]), reads
# the JSON-lines report the engine writes, and turns each record into a typed
# PowerShell object. Every digest, status and duplicate group therefore comes
# from the Rust engine, identical on every platform.
#
# It runs on Windows PowerShell 5.1 and PowerShell 7.6 or newer, so the code
# avoids syntax and .NET members that 5.1 lacks.

Set-StrictMode -Version Latest

$script:ModuleVersion = (Import-PowerShellDataFile -LiteralPath (Join-Path $PSScriptRoot 'FsDigest.psd1')).ModuleVersion
$script:JsonOptions = @{}
if ((Get-Command -Name ConvertFrom-Json).Parameters.ContainsKey('DateKind')) {
    # PowerShell 7 would otherwise turn a file named like a timestamp into a DateTime.
    $script:JsonOptions.DateKind = 'String'
}

<#
.SYNOPSIS
Chooses the bundled engine build that matches this operating system and CPU.

.DESCRIPTION
Detects the platform with RuntimeInformation, which exists on both Windows
PowerShell 5.1 and PowerShell 7 (5.1 has no $IsWindows variable).

.OUTPUTS
[pscustomobject] With Rid (string, for example 'osx-arm64') and FileName
(string, 'fsdigest' or 'fsdigest.exe').

.NOTES
Throws when no engine is bundled for the platform (Linux, 32-bit and others).
#>
function Get-FsDigestPlatform {
    [CmdletBinding()]
    [OutputType([pscustomobject])]
    param()

    $os = $null
    foreach ($candidate in 'Windows', 'OSX') {
        if ([System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::$candidate)) {
            $os = $candidate
        }
    }
    $cpu = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()

    $rid = switch ("$os/$cpu") {
        'Windows/X64' { 'win-x64' }
        'Windows/Arm64' { 'win-arm64' }
        'OSX/X64' { 'osx-x64' }
        'OSX/Arm64' { 'osx-arm64' }
        default { $null }
    }
    if (-not $rid) {
        throw "FsDigest bundles its engine for Windows and macOS on x64 and Arm64 only; this platform is $([System.Runtime.InteropServices.RuntimeInformation]::OSDescription) ($cpu)."
    }

    $fileName = 'fsdigest'
    if ($os -eq 'Windows') {
        $fileName = 'fsdigest.exe'
    }
    [pscustomobject]@{ Rid = $rid; FileName = $fileName }
}

<#
.SYNOPSIS
Finds the bundled engine and makes sure it can be run.

.DESCRIPTION
Looks for bin/<rid>/fsdigest[.exe] beside the module. On macOS it restores
the execute permission when packaging dropped it.

.OUTPUTS
[string] The full path of the engine.

.NOTES
Throws when the file is missing, naming the path it looked for, or when the
execute permission cannot be restored.
#>
function Resolve-FsDigestCli {
    [CmdletBinding()]
    [OutputType([string])]
    param()

    $platform = Get-FsDigestPlatform
    $path = Join-Path (Join-Path (Join-Path $PSScriptRoot 'bin') $platform.Rid) $platform.FileName
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "The fsdigest engine for $($platform.Rid) was not found at '$path'. Reinstall the FsDigest module."
    }

    if ($platform.Rid -like 'osx-*') {
        $execute = [System.IO.UnixFileMode]::UserExecute
        $mode = [System.IO.File]::GetUnixFileMode($path)
        if (($mode -band $execute) -eq 0) {
            [System.IO.File]::SetUnixFileMode($path, $mode -bor $execute)
        }
    }
    (Resolve-Path -LiteralPath $path).ProviderPath
}

<#
.SYNOPSIS
Joins arguments into one Windows command line.

.DESCRIPTION
Windows PowerShell 5.1 runs on .NET Framework, whose ProcessStartInfo has no
ArgumentList, so the command line is built by hand with the rules that
CommandLineToArgvW and the C runtime use to split it again: an argument is
wrapped in double quotes when it is empty or holds a space, tab, newline,
vertical tab or quote; every quote inside is escaped with a backslash; and
backslashes that come before a quote, or before the closing quote, are doubled.

.PARAMETER Argument
[string[]] The arguments, one element each. Empty strings are kept.

.OUTPUTS
[string] The command line, without the program name.
#>
function ConvertTo-WindowsCommandLine {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [AllowEmptyString()]
        [string[]]$Argument
    )

    $quoted = foreach ($text in $Argument) {
        if ($text.Length -gt 0 -and $text.IndexOfAny([char[]]@(' ', "`t", "`n", "`v", '"')) -lt 0) {
            $text
            continue
        }
        $builder = [System.Text.StringBuilder]::new()
        $slash = [char]92
        [void]$builder.Append('"')
        $backslashes = 0
        foreach ($char in $text.ToCharArray()) {
            if ($char -eq $slash) {
                $backslashes++
            }
            elseif ($char -eq '"') {
                [void]$builder.Append($slash, ($backslashes * 2) + 1).Append('"')
                $backslashes = 0
            }
            else {
                [void]$builder.Append($slash, $backslashes).Append($char)
                $backslashes = 0
            }
        }
        [void]$builder.Append($slash, $backslashes * 2).Append('"')
        $builder.ToString()
    }
    $quoted -join ' '
}

<#
.SYNOPSIS
Makes text from an untrusted source safe to show on a terminal.

.DESCRIPTION
File names can hold control characters, line and paragraph separators and
text-direction overrides, which can move the cursor, run terminal commands
or disguise a name. Each such character is replaced with a visible \u{hex}
escape. The engine does this for its own text; this keeps the module's
messages equally safe after the engine's output is decoded.

.PARAMETER Text
[string] The text to make safe. May be empty.

.OUTPUTS
[string] The text with control, format and separator characters escaped.
#>
function ConvertTo-SafeText {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [AllowNull()]
        [AllowEmptyString()]
        [string]$Text
    )

    if ([string]::IsNullOrEmpty($Text)) {
        return ''
    }
    $builder = [System.Text.StringBuilder]::new($Text.Length)
    foreach ($char in $Text.ToCharArray()) {
        $category = [char]::GetUnicodeCategory($char).ToString()
        if ($category -in 'Control', 'Format', 'LineSeparator', 'ParagraphSeparator') {
            [void]$builder.Append('\u{').Append(([int]$char).ToString('x')).Append('}')
        }
        else {
            [void]$builder.Append($char)
        }
    }
    $builder.ToString()
}

<#
.SYNOPSIS
Stops an engine process that may already have finished, and waits for it.

.PARAMETER Process
[System.Diagnostics.Process] The process to stop.

.NOTES
Does not throw when the process exits on its own between the check and the
kill: on .NET Framework that race raises InvalidOperationException, which
would otherwise replace the error that caused the stop.
#>
function Stop-FsDigestProcess {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Private helper that stops the engine this module started; it is not exported.')]
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory)]
        [System.Diagnostics.Process]$Process
    )

    try {
        if (-not $Process.HasExited) {
            $Process.Kill()
        }
        $Process.WaitForExit()
    }
    catch [System.ComponentModel.Win32Exception] {
        Write-Verbose "The fsdigest engine could not be stopped because it was exiting: $($_.Exception.Message)"
    }
    catch [System.InvalidOperationException] {
        Write-Verbose "The fsdigest engine had already exited: $($_.Exception.Message)"
    }
}

<#
.SYNOPSIS
Starts the engine with redirected output and returns the running process.

.PARAMETER Argument
[string[]] The engine's command-line arguments.

.PARAMETER CliPath
[string] Full path of the engine to start. Defaults to the module's own engine.

.OUTPUTS
[System.Diagnostics.Process] The started process. The caller must dispose it.

.NOTES
Standard output and standard error are read as UTF-8 without a byte-order mark,
which is how the engine writes them. Throws when the engine cannot be started,
for example when the command line is longer than the operating system allows.
#>
function Start-FsDigestProcess {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Private helper that starts the module engine and is not exported.')]
    [CmdletBinding()]
    [OutputType([System.Diagnostics.Process])]
    param(
        [Parameter(Mandatory)]
        [string[]]$Argument,

        [string]$CliPath = $script:CliPath
    )

    $info = [System.Diagnostics.ProcessStartInfo]::new($CliPath)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $utf8 = [System.Text.UTF8Encoding]::new($false)
    $info.StandardOutputEncoding = $utf8
    $info.StandardErrorEncoding = $utf8
    if ($null -ne $info.PSObject.Properties['ArgumentList']) {
        foreach ($item in $Argument) {
            $info.ArgumentList.Add($item)
        }
    }
    else {
        $info.Arguments = ConvertTo-WindowsCommandLine -Argument $Argument
    }

    $process = [System.Diagnostics.Process]::new()
    $process.StartInfo = $info
    try {
        [void]$process.Start()
    }
    catch {
        $process.Dispose()
        throw "Could not start the fsdigest engine at '$CliPath': $($_.Exception.Message)"
    }
    $process
}

<#
.SYNOPSIS
Asks an engine for its version.

.PARAMETER CliPath
[string] Full path of the engine to ask.

.OUTPUTS
[string] The engine's version, for example '0.1.0'.

.NOTES
Throws when the engine cannot be started, when the engine does not answer in 30 seconds or prints something
other than 'fsdigest <version> (build <build>)'.
#>
function Get-FsDigestCliVersion {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [string]$CliPath
    )

    $process = Start-FsDigestProcess -Argument @('--version') -CliPath $CliPath
    try {
        $null = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(30000)) {
            throw "'$CliPath --version' did not finish in 30 seconds."
        }
        $line = $process.StandardOutput.ReadToEnd().Trim()
    }
    finally {
        Stop-FsDigestProcess -Process $process
        $process.Dispose()
    }
    if ($line -notmatch '^fsdigest (\S+) \(build [^)]*\)$') {
        throw "'$CliPath --version' printed an unexpected answer: '$line'."
    }
    $Matches[1]
}

<#
.SYNOPSIS
Builds an error record for a failed engine run.

.PARAMETER Code
[string] The engine's error code, such as 'not_found', or a module error name
such as 'EngineFailed' when the engine gave none.

.PARAMETER Message
[string] The text of the error. Control characters in it are escaped.

.PARAMETER TargetObject
[object] What the error is about, normally a path. May be $null.

.OUTPUTS
[System.Management.Automation.ErrorRecord] With ErrorId 'FsDigest.<code>'.
#>
function New-FsDigestErrorRecord {
    [Diagnostics.CodeAnalysis.SuppressMessageAttribute('PSUseShouldProcessForStateChangingFunctions', '', Justification = 'Builds an object in memory and changes no state.')]
    [CmdletBinding()]
    [OutputType([System.Management.Automation.ErrorRecord])]
    param(
        [Parameter(Mandatory)]
        [string]$Code,

        [Parameter(Mandatory)]
        [string]$Message,

        [AllowNull()]
        [object]$TargetObject
    )

    $category = 'NotSpecified'
    $Message = ConvertTo-SafeText -Text $Message
    $exception = [System.InvalidOperationException]::new($Message)
    switch ($Code) {
        'not_found' {
            $category = 'ObjectNotFound'
            $exception = [System.IO.FileNotFoundException]::new($Message)
        }
        'usage' {
            $category = 'InvalidArgument'
            $exception = [System.ArgumentException]::new($Message)
        }
        'InvalidInput' {
            $category = 'InvalidArgument'
            $exception = [System.ArgumentException]::new($Message)
        }
        'InvalidPath' {
            $category = 'InvalidArgument'
            $exception = [System.ArgumentException]::new($Message)
        }
        'TooManyResults' {
            $category = 'InvalidOperation'
        }
        'FileExists' {
            $category = 'ResourceExists'
            $exception = [System.IO.IOException]::new($Message)
        }
        'WriteFailed' {
            $category = 'WriteError'
            $exception = [System.IO.IOException]::new($Message)
        }
        'io' {
            $category = 'ReadError'
            $exception = [System.IO.IOException]::new($Message)
        }
        'too_large' { $category = 'LimitsExceeded' }
        'Unreadable' { $category = 'ReadError' }
        'Cycle' { $category = 'InvalidOperation' }
        'cancelled' { $category = 'OperationStopped' }
    }
    [System.Management.Automation.ErrorRecord]::new($exception, "FsDigest.$Code", $category, $TargetObject)
}

<#
.SYNOPSIS
Shows one engine progress record with Write-Progress.

.PARAMETER Record
[pscustomobject] A parsed 'progress' record with files_done, files_total,
bytes_done and bytes_total.
#>
function Write-FsDigestProgress {
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory)]
        [pscustomobject]$Record
    )

    $percent = 0
    if ($Record.bytes_total -gt 0) {
        $percent = [int][Math]::Min(100, [Math]::Floor(100 * $Record.bytes_done / $Record.bytes_total))
    }
    elseif ($Record.files_total -gt 0) {
        $percent = [int][Math]::Min(100, [Math]::Floor(100 * $Record.files_done / $Record.files_total))
    }
    $status = '{0} of {1} files read' -f $Record.files_done, $Record.files_total
    Write-Progress -Activity 'Hashing files' -Status $status -PercentComplete $percent
}

<#
.SYNOPSIS
Runs the engine and collects everything it reports.

.DESCRIPTION
Reads standard output and standard error together, one line at a time, so
neither pipe can fill and stall the engine. Each standard-output line is a
JSON record; each standard-error line is a progress update, an error record
(a batch with several unusable roots writes one for each), or stray text. The engine is killed if this function stops early, for
example on Ctrl+C, so no process is left behind.

.PARAMETER Argument
[string[]] The engine's command-line arguments.

.OUTPUTS
[pscustomobject] With Records (the parsed standard-output records, in order),
ErrorRecords (the engine's error records in order, empty if none), StderrText (any
standard-error lines that were not records) and ExitCode (int).

.NOTES
Throws when the engine cannot be started or prints a line that is not JSON on
standard output; the engine is stopped first. A standard-error line that is
not a progress or error record is kept in StderrText.
#>
function Invoke-FsDigestCli {
    [CmdletBinding()]
    [OutputType([pscustomobject])]
    param(
        [Parameter(Mandatory)]
        [string[]]$Argument
    )

    $json = $script:JsonOptions
    $records = [System.Collections.Generic.List[object]]::new()
    $stray = [System.Collections.Generic.List[string]]::new()
    $errorRecords = [System.Collections.Generic.List[System.Management.Automation.ErrorRecord]]::new()
    $process = Start-FsDigestProcess -Argument $Argument
    try {
        $outTask = $process.StandardOutput.ReadLineAsync()
        $errTask = $process.StandardError.ReadLineAsync()
        while ($null -ne $outTask -or $null -ne $errTask) {
            $waiting = [System.Collections.Generic.List[System.Threading.Tasks.Task]]::new()
            if ($null -ne $outTask) { $waiting.Add($outTask) }
            if ($null -ne $errTask) { $waiting.Add($errTask) }
            [void][System.Threading.Tasks.Task]::WaitAny($waiting.ToArray(), 200)

            if ($null -ne $outTask -and $outTask.IsCompleted) {
                $line = $outTask.Result
                if ($null -eq $line) {
                    $outTask = $null
                }
                else {
                    $records.Add((ConvertFrom-Json -InputObject $line @json))
                    $outTask = $process.StandardOutput.ReadLineAsync()
                }
            }
            if ($null -ne $errTask -and $errTask.IsCompleted) {
                $line = $errTask.Result
                if ($null -eq $line) {
                    $errTask = $null
                }
                else {
                    $record = $null
                    if ($line.StartsWith('{')) {
                        try { $record = ConvertFrom-Json -InputObject $line @json } catch { $record = $null }
                    }
                    $kind = if ($null -ne $record) { $record.PSObject.Properties['type'] } else { $null }
                    if ($null -ne $kind -and $record.type -eq 'progress') {
                        Write-FsDigestProgress -Record $record
                    }
                    elseif ($null -ne $kind -and $record.type -eq 'error') {
                        $errorRecords.Add((New-FsDigestErrorRecord -Code $record.code -Message $record.message -TargetObject $record.path))
                    }
                    else {
                        $stray.Add($line)
                    }
                    $errTask = $process.StandardError.ReadLineAsync()
                }
            }
        }
        $process.WaitForExit()
        [pscustomobject]@{
            Records      = $records.ToArray()
            ErrorRecords = $errorRecords.ToArray()
            StderrText   = $stray -join [Environment]::NewLine
            ExitCode     = $process.ExitCode
        }
    }
    finally {
        Stop-FsDigestProcess -Process $process
        $process.Dispose()
        Write-Progress -Activity 'Hashing files' -Completed
    }
}

<#
.SYNOPSIS
Turns the engine's JSON records into a FsDigest.Result object.

.PARAMETER Record
[object[]] The records from Invoke-FsDigestCli: a header, entries, duplicate
groups and a summary.

.PARAMETER Path
[string[]] The paths that were hashed, for the result's Path property.

.OUTPUTS
[pscustomobject] Typed FsDigest.Result, holding FsDigest.Entry and
FsDigest.Duplicate objects.

.NOTES
Throws when the records hold no header or no summary, which means the engine
stopped before it finished its report, or when the report schema is not 1. Record types and fields this module
does not know are ignored, as the engine's contract allows.
#>
function ConvertTo-FsDigestResult {
    [CmdletBinding()]
    [OutputType([pscustomobject])]
    param(
        [Parameter(Mandatory)]
        [object[]]$Record,

        [Parameter(Mandatory)]
        [string[]]$Path
    )

    $kinds = @{ file = 'File'; dir = 'Directory'; batch = 'Batch' }
    $statuses = @{ ok = 'Ok'; unreadable = 'Unreadable'; cycle = 'Cycle'; skipped = 'Skipped' }
    $header = $null
    $summary = $null
    $entries = [System.Collections.Generic.List[object]]::new()
    $duplicates = [System.Collections.Generic.List[object]]::new()

    foreach ($item in $Record) {
        switch ($item.type) {
            'header' { $header = $item }
            'summary' { $summary = $item }
            'entry' {
                $kind = if ($kinds.ContainsKey($item.kind)) { $kinds[$item.kind] } else { $item.kind }
                $status = if ($statuses.ContainsKey($item.status)) { $statuses[$item.status] } else { $item.status }
                $entries.Add([pscustomobject]@{
                        PSTypeName = 'FsDigest.Entry'
                        Kind       = $kind
                        Path       = $item.path
                        Depth      = [int]$item.depth
                        Size       = [long]$item.size
                        Digest     = $item.digest
                        Status     = $status
                        Reason     = $item.reason
                        LegacyCsv  = $item.legacy_csv
                    })
            }
            'duplicate' {
                $duplicates.Add([pscustomobject]@{
                        PSTypeName  = 'FsDigest.Duplicate'
                        Digest      = $item.digest
                        Paths       = [string[]]@($item.paths)
                        Passthrough = [bool]$item.passthrough
                    })
            }
        }
    }
    if ($null -eq $header -or $null -eq $summary) {
        throw 'The fsdigest engine stopped before it finished its report.'
    }
    if ([int]$header.schema -ne 1) {
        throw "The fsdigest engine wrote report schema $($header.schema); this module reads schema 1."
    }

    [pscustomobject]@{
        PSTypeName  = 'FsDigest.Result'
        Path        = $Path
        Algorithm   = ([string]$header.algorithm).ToUpperInvariant()
        Digest      = $summary.root_digest
        Files       = [long]$summary.files
        Directories = [long]$summary.dirs
        Bytes       = [long]$summary.bytes
        Unreadable  = [long]$summary.unreadable
        Elapsed     = [TimeSpan]::FromMilliseconds([double]$summary.elapsed_ms)
        Entries     = $entries.ToArray()
        Duplicates  = $duplicates.ToArray()
    }
}

<#
.SYNOPSIS
Reports a problem with one item without ending the pipeline.

.DESCRIPTION
Writes the record as a non-terminating error, so the next piped item is still
hashed. When the caller asked for errors to stop (ErrorActionPreference of
Stop), it ends the command instead, as the built-in cmdlets do.

.PARAMETER Cmdlet
[System.Management.Automation.PSCmdlet] The running command, for $PSCmdlet.

.PARAMETER Record
[System.Management.Automation.ErrorRecord] The problem to report.

.PARAMETER StopOnError
[switch] Make the problem terminating.

.NOTES
Throws a terminating error when StopOnError is set.
#>
function Write-FsDigestProblem {
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory)]
        [System.Management.Automation.PSCmdlet]$Cmdlet,

        [Parameter(Mandatory)]
        [System.Management.Automation.ErrorRecord]$Record,

        [switch]$StopOnError
    )

    if ($StopOnError) {
        $Cmdlet.ThrowTerminatingError($Record)
    }
    $Cmdlet.WriteError($Record)
}

<#
.SYNOPSIS
Turns the paths a caller gave into full file-system paths for the engine.

.DESCRIPTION
PowerShell's current location is not the process's working directory, and
paths may use PowerShell-only forms (drives such as Temp:, provider prefixes,
'~', wildcards). Resolving here means the engine always receives a plain,
absolute path.

.PARAMETER Cmdlet
[System.Management.Automation.PSCmdlet] The calling command, whose session
supplies the current location and drives.

.PARAMETER Path
[string[]] Paths as the caller typed or piped them.

.PARAMETER Literal
[switch] Take each path as written, with no wildcard expansion.

.OUTPUTS
[string[]] Full paths. A path that does not exist is returned as is, so the
engine reports it as not found.

.NOTES
Throws a terminating error when a path is not in the file system. A wildcard
that matches nothing is reported with Write-FsDigestProblem, and the function
returns $null so the caller skips this item. PowerShell drives created in a local scope are
not visible here; use a global drive or a real path.
#>
function Resolve-FsDigestInput {
    [CmdletBinding()]
    [OutputType([string[]])]
    param(
        [Parameter(Mandatory)]
        [System.Management.Automation.PSCmdlet]$Cmdlet,

        [Parameter(Mandatory)]
        [string[]]$Path,

        [switch]$Literal,

        [switch]$StopOnError
    )

    $full = [System.Collections.Generic.List[string]]::new()
    foreach ($item in $Path) {
        $provider = $null
        $drive = $null
        if (-not $Literal -and [System.Management.Automation.WildcardPattern]::ContainsWildcardCharacters($item)) {
            $matched = @($Cmdlet.GetResolvedProviderPathFromPSPath($item, [ref]$provider))
            if ($matched.Count -eq 0) {
                Write-FsDigestProblem -Cmdlet $Cmdlet -StopOnError:$StopOnError -Record (New-FsDigestErrorRecord -Code 'not_found' -Message "Cannot find path '$item' because it does not exist." -TargetObject $item)
                return $null
            }
            foreach ($found in $matched) {
                $full.Add($found)
            }
        }
        else {
            $plain = $item
            if (-not $Literal) {
                $plain = [System.Management.Automation.WildcardPattern]::Unescape($item)
            }
            $full.Add($Cmdlet.SessionState.Path.GetUnresolvedProviderPathFromPSPath($plain, [ref]$provider, [ref]$drive))
        }
        if ($provider.Name -ne 'FileSystem') {
            $record = New-FsDigestErrorRecord -Code 'NotFileSystem' -Message "'$item' is not a file-system path." -TargetObject $item
            $Cmdlet.ThrowTerminatingError($record)
        }
    }
    , $full.ToArray()
}

$script:CliPath = Resolve-FsDigestCli
$script:CommandLineLimit = [int]::MaxValue
if ((Get-FsDigestPlatform).Rid -like 'win-*') {
    # Windows refuses command lines near 32,767 characters; stay clear of it.
    $script:CommandLineLimit = 30000
}
$script:CliVersion = Get-FsDigestCliVersion -CliPath $script:CliPath
if ($script:CliVersion -ne $script:ModuleVersion) {
    throw "FsDigest $script:ModuleVersion found fsdigest engine $script:CliVersion at '$script:CliPath'. The module and its engine must have the same version; reinstall FsDigest."
}

<#
.SYNOPSIS
Computes the content digest of files and folders.

.DESCRIPTION
Runs the bundled fsdigest engine and returns one FsDigest.Result object for
each call. The result holds the root digest, totals, an Entries collection
with the digest and status of every file and folder, and the Duplicates the
engine found.

A file's digest is the hash of its bytes. A folder's digest combines the
digests of everything inside it, so names, folder structure and the order of
files never change a digest: a renamed or moved copy hashes the same, and a
folder with nothing readable inside has no digest (Digest is $null). This is
the rule of grumptech-fs-hasher version 1. Digests are uppercase hexadecimal.

Symbolic links are followed, and a link back into its own folder is reported
with Status 'Cycle' instead of being followed forever.

Several values given to -Path or -LiteralPath in one call are hashed together
as a batch, with one digest for all of them. Paths arriving from the pipeline
are hashed one at a time, so Get-ChildItem | Get-FsDigest returns one result
per item.

A file or folder that cannot be read does not stop the run: it is listed with
Status 'Unreadable' and the reason, left out of its folder's digest, and
reported as a non-terminating error with ErrorId FsDigest.Unreadable. Links
that loop report FsDigest.Cycle the same way. Use -ErrorAction and
-ErrorVariable as usual.

A path that does not exist, or a wildcard that matches nothing, is a
non-terminating error with ErrorId FsDigest.not_found; a path that exists but
cannot be used (a link to nowhere, a folder that cannot be listed) is
FsDigest.io. Nothing is returned for that call, and the next piped item is
still hashed. A path that vanishes between Get-ChildItem and Get-FsDigest
therefore does not stop the pipeline. If several paths of one batch cannot be
used, the batch has no result (a digest of only some of the paths would be a
different digest) and there is one error for each unusable path.

A fatal problem, such as bad usage, is a terminating error whose ErrorId is
FsDigest.<code>. Use -ErrorAction Stop to make every problem terminating.
Problems the module finds itself have PascalCase ids: FsDigest.NotFileSystem,
FsDigest.PathListTooLong and FsDigest.EngineFailed. Text from file names is
shown with control characters escaped as \u{hex}.

.PARAMETER Path
[string[]] The files and folders to hash. Wildcards are allowed; escape a
literal bracket with a backtick or use -LiteralPath. Relative paths are taken
from the current PowerShell location. Several values form a batch. The paths
are passed to the engine as full paths, so reports show full paths.

.PARAMETER LiteralPath
[string[]] The files and folders to hash, with no wildcard expansion. Accepts
the PSPath or FullName property of piped objects.

.PARAMETER Algorithm
[string] MD5, SHA1, SHA224, SHA256, SHA384 or SHA512. The default is SHA256.

.INPUTS
[string] Paths, hashed one result per item.

[System.IO.FileSystemInfo] Files and folders from Get-ChildItem or Get-Item,
hashed one result per item.

.OUTPUTS
FsDigest.Result. Path, Algorithm, Digest, Files, Directories, Bytes,
Unreadable, Elapsed, Entries (FsDigest.Entry: Kind, Path, Depth, Size, Digest,
Status, Reason, LegacyCsv) and Duplicates (FsDigest.Duplicate: Digest, Paths,
Passthrough).

.EXAMPLE
Get-FsDigest -Path C:\Photos

Hashes the whole Photos folder and returns one result with its digest.

.EXAMPLE
(Get-FsDigest -Path ./report.pdf -Algorithm SHA512).Digest

Prints the SHA-512 digest of one file.

.EXAMPLE
Get-FsDigest -Path ./a.txt, ./b.txt, ./Notes

Hashes the three items together as a batch and returns one combined digest.

.EXAMPLE
Get-ChildItem -Directory | Get-FsDigest | Select-Object Digest, Files, Directories

Hashes each folder separately.

.EXAMPLE
$result = Get-FsDigest -Path ~/Documents -ErrorVariable problems -ErrorAction SilentlyContinue
$result.Entries | Where-Object Status -eq 'Unreadable'

Keeps going past unreadable files and lists them afterwards.

.NOTES
The engine is bundled in the module, so no other installation is needed.
Progress is shown with Write-Progress unless $ProgressPreference (or
-ProgressAction) is 'SilentlyContinue'. A caller's $ErrorActionPreference of
'Stop' also turns unreadable files and looping links into terminating errors.

Every path is passed to the engine as a full path, so Path, Entries and
Duplicates show full paths, and each LegacyCsv line is exactly what
grumptech-fs-hasher v1.1.2 wrote when given the same full path.

On Windows the paths of one call must fit in a command line of about 30,000
characters; a longer list fails with FsDigest.PathListTooLong. PowerShell
drives created in a local scope are not visible to the module; use a global
drive or a real path.

.LINK
https://github.com/pricemi115/fsdigest
#>
function Get-FsDigest {
    [CmdletBinding(DefaultParameterSetName = 'Path')]
    [OutputType('FsDigest.Result')]
    param(
        [Parameter(ParameterSetName = 'Path', Mandatory, Position = 0, ValueFromPipeline)]
        [ValidateNotNullOrEmpty()]
        [string[]]$Path,

        [Parameter(ParameterSetName = 'LiteralPath', Mandatory, ValueFromPipelineByPropertyName)]
        [Alias('PSPath', 'FullName')]
        [ValidateNotNullOrEmpty()]
        [string[]]$LiteralPath,

        [ValidateSet('MD5', 'SHA1', 'SHA224', 'SHA256', 'SHA384', 'SHA512')]
        [string]$Algorithm = 'SHA256'
    )

    process {
        $stopOnError = (-not $PSBoundParameters.ContainsKey('ErrorAction')) -and ($PSCmdlet.GetVariableValue('ErrorActionPreference') -eq 'Stop')

        if ($PSCmdlet.ParameterSetName -eq 'LiteralPath') {
            $targets = Resolve-FsDigestInput -Cmdlet $PSCmdlet -Path $LiteralPath -Literal -StopOnError:$stopOnError
        }
        else {
            $targets = Resolve-FsDigestInput -Cmdlet $PSCmdlet -Path $Path -StopOnError:$stopOnError
        }
        if ($null -eq $targets) {
            return
        }

        # A module function sees the module's preference variables, not the caller's.
        $progressMode = $ProgressPreference
        if (-not $PSBoundParameters.ContainsKey('ProgressAction')) {
            $progressMode = $PSCmdlet.GetVariableValue('ProgressPreference')
            $ProgressPreference = $progressMode
        }
        $arguments = @('--alg', $Algorithm.ToLowerInvariant(), '--format', 'jsonl', '--dups')
        if ($progressMode -ne 'SilentlyContinue') {
            $arguments += '--progress'
        }
        $arguments += '--'
        $arguments += $targets

        $length = 0
        foreach ($argument in $arguments) {
            $length += $argument.Length + 3
        }
        if ($length -gt $script:CommandLineLimit) {
            $message = "The $(@($targets).Count) paths are too long to pass to the engine in one command line ($length characters; the limit is $($script:CommandLineLimit)). Hash fewer paths at once."
            $PSCmdlet.ThrowTerminatingError((New-FsDigestErrorRecord -Code 'PathListTooLong' -Message $message -TargetObject $null))
        }

        $run = Invoke-FsDigestCli -Argument $arguments
        $engineErrors = @($run.ErrorRecords)
        if ($engineErrors.Count -gt 0) {
            $fatal = $null
            foreach ($engineError in $engineErrors) {
                if (@('FsDigest.not_found', 'FsDigest.io') -contains $engineError.FullyQualifiedErrorId) {
                    Write-FsDigestProblem -Cmdlet $PSCmdlet -StopOnError:$stopOnError -Record $engineError
                }
                elseif ($null -eq $fatal) {
                    $fatal = $engineError
                }
            }
            if ($null -ne $fatal) {
                $PSCmdlet.ThrowTerminatingError($fatal)
            }
            return
        }
        $summaries = @($run.Records | Where-Object { $_.type -eq 'summary' })
        if ($summaries.Count -eq 0) {
            $detail = "The fsdigest engine exited with code $($run.ExitCode) without a report."
            if ($run.StderrText) {
                $detail = "$detail $($run.StderrText)"
            }
            $PSCmdlet.ThrowTerminatingError((New-FsDigestErrorRecord -Code 'EngineFailed' -Message $detail -TargetObject $null))
        }

        $result = ConvertTo-FsDigestResult -Record $run.Records -Path $targets
        foreach ($entry in $result.Entries) {
            $problem = $null
            if ($entry.Status -eq 'Unreadable') {
                $problem = New-FsDigestErrorRecord -Code 'Unreadable' -Message "Cannot read '$($entry.Path)': $($entry.Reason)." -TargetObject $entry.Path
            }
            elseif ($entry.Status -eq 'Cycle') {
                $problem = New-FsDigestErrorRecord -Code 'Cycle' -Message "'$($entry.Path)' is a link that loops ($($entry.Reason)) and was not followed." -TargetObject $entry.Path
            }
            if ($null -ne $problem) {
                Write-FsDigestProblem -Cmdlet $PSCmdlet -StopOnError:$stopOnError -Record $problem
            }
        }
        $result
    }
}

<#
.SYNOPSIS
Checks that an object is an FsDigest result and stops the command if not.

.PARAMETER Cmdlet
[System.Management.Automation.PSCmdlet] The running command, for $PSCmdlet.

.PARAMETER InputObject
[object] What the caller passed.

.NOTES
Throws a terminating FsDigest.InvalidInput error when the object is not an
FsDigest.Result, as returned by Get-FsDigest.
#>
function Assert-FsDigestResult {
    [CmdletBinding()]
    [OutputType([void])]
    param(
        [Parameter(Mandatory)]
        [System.Management.Automation.PSCmdlet]$Cmdlet,

        [AllowNull()]
        [object]$InputObject
    )

    if ($null -ne $InputObject -and $InputObject.PSObject.TypeNames -contains 'FsDigest.Result') {
        return
    }
    $record = New-FsDigestErrorRecord -Code 'InvalidInput' -Message 'The input is not a result from Get-FsDigest. Pipe or pass the output of Get-FsDigest.' -TargetObject $InputObject
    $Cmdlet.ThrowTerminatingError($record)
}

<#
.SYNOPSIS
Turns a path for a report file into a full, checked, native path.

.DESCRIPTION
Relative paths are taken from the PowerShell location. The file need not exist,
but its folder must, and the path must be in the file system and must not name
a folder.

.PARAMETER Cmdlet
[System.Management.Automation.PSCmdlet] The running command, for $PSCmdlet.

.PARAMETER Path
[string] The path as the caller typed it.

.PARAMETER Literal
[switch] Take the path exactly, without wildcard handling.

.OUTPUTS
[string] The full path.

.NOTES
Throws a terminating error when the path has a wildcard (without Literal), is
not in the file system, names a folder, or has a folder that does not exist.
#>
function Resolve-FsDigestOutputPath {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [System.Management.Automation.PSCmdlet]$Cmdlet,

        [Parameter(Mandatory)]
        [string]$Path,

        [switch]$Literal
    )

    $plain = $Path
    if (-not $Literal) {
        if ([System.Management.Automation.WildcardPattern]::ContainsWildcardCharacters($Path)) {
            $record = New-FsDigestErrorRecord -Code 'InvalidPath' -Message "'$Path' has a wildcard character. Use -LiteralPath for a file name that contains one." -TargetObject $Path
            $Cmdlet.ThrowTerminatingError($record)
        }
        $plain = [System.Management.Automation.WildcardPattern]::Unescape($Path)
    }
    $provider = $null
    $drive = $null
    $full = $Cmdlet.SessionState.Path.GetUnresolvedProviderPathFromPSPath($plain, [ref]$provider, [ref]$drive)
    if ($provider.Name -ne 'FileSystem') {
        $Cmdlet.ThrowTerminatingError((New-FsDigestErrorRecord -Code 'NotFileSystem' -Message "'$Path' is not a file-system path." -TargetObject $Path))
    }
    if ([System.IO.Directory]::Exists($full)) {
        $Cmdlet.ThrowTerminatingError((New-FsDigestErrorRecord -Code 'InvalidPath' -Message "'$Path' is a folder; give the name of a file." -TargetObject $Path))
    }
    $folder = [System.IO.Path]::GetDirectoryName($full)
    if (-not [string]::IsNullOrEmpty($folder) -and -not [System.IO.Directory]::Exists($folder)) {
        $Cmdlet.ThrowTerminatingError((New-FsDigestErrorRecord -Code 'not_found' -Message "Cannot find the folder '$folder' because it does not exist." -TargetObject $folder))
    }
    $full
}

<#
.SYNOPSIS
Builds the text of a report from a result.

.DESCRIPTION
LegacyCsv is the entries' own LegacyCsv lines, each followed by a line feed,
exactly as the engine's csv-legacy format writes them. Csv is one row per entry
with the columns Kind, Path, Depth, Size, Digest, Status and Reason, separated
by commas and ending each row with a carriage return and line feed. Json holds
the result's properties, with the elapsed time as ElapsedMs, and every list as
a list even when it has one item.

.PARAMETER Result
[pscustomobject] An FsDigest.Result.

.PARAMETER Format
[string] LegacyCsv, Csv or Json.

.OUTPUTS
[string] The report text.
#>
function ConvertTo-FsDigestReportText {
    [CmdletBinding()]
    [OutputType([string])]
    param(
        [Parameter(Mandatory)]
        [pscustomobject]$Result,

        [Parameter(Mandatory)]
        [ValidateSet('LegacyCsv', 'Csv', 'Json')]
        [string]$Format
    )

    switch ($Format) {
        'LegacyCsv' {
            $builder = [System.Text.StringBuilder]::new()
            foreach ($entry in $Result.Entries) {
                if ($null -ne $entry.LegacyCsv) {
                    [void]$builder.Append($entry.LegacyCsv).Append("`n")
                }
            }
            $builder.ToString()
        }
        'Csv' {
            $rows = $Result.Entries | Select-Object -Property Kind, Path, Depth, Size, Digest, Status, Reason
            (($rows | ConvertTo-Csv -NoTypeInformation -Delimiter ',') -join "`r`n") + "`r`n"
        }
        'Json' {
            $entries = foreach ($entry in $Result.Entries) {
                [ordered]@{
                    Kind      = $entry.Kind
                    Path      = $entry.Path
                    Depth     = $entry.Depth
                    Size      = $entry.Size
                    Digest    = $entry.Digest
                    Status    = $entry.Status
                    Reason    = $entry.Reason
                    LegacyCsv = $entry.LegacyCsv
                }
            }
            $duplicates = foreach ($group in $Result.Duplicates) {
                [ordered]@{
                    Digest      = $group.Digest
                    Paths       = @($group.Paths)
                    Passthrough = $group.Passthrough
                }
            }
            $document = [ordered]@{
                Path        = @($Result.Path)
                Algorithm   = $Result.Algorithm
                Digest      = $Result.Digest
                Files       = $Result.Files
                Directories = $Result.Directories
                Bytes       = $Result.Bytes
                Unreadable  = $Result.Unreadable
                ElapsedMs   = [long]$Result.Elapsed.TotalMilliseconds
                Entries     = @($entries)
                Duplicates  = @($duplicates)
            }
            (ConvertTo-Json -InputObject $document -Depth 5) -replace "`r`n", "`n"
        }
    }
}

<#
.SYNOPSIS
Lists the duplicate groups in a result from Get-FsDigest.

.DESCRIPTION
Emits the duplicate groups the engine found in a result: nodes, files or
folders, that have the same digest. The engine does the grouping, so the
groups are the same on every platform.

A folder whose only child with a digest is one item always has the same digest
as that item, which makes a trivial group (a "passthrough" pair). Those are hidden unless
-IncludePassthrough is given.

.PARAMETER InputObject
[pscustomobject] A result from Get-FsDigest. May come from the pipeline.

.PARAMETER IncludePassthrough
[switch] Also emit groups where a folder only repeats its single child.

.INPUTS
FsDigest.Result, from Get-FsDigest.

.OUTPUTS
FsDigest.Duplicate. Digest, Paths (the full paths that share it) and
Passthrough.

.EXAMPLE
Get-FsDigest -Path ~/Pictures | Find-FsDigestDuplicate

Lists the files and folders under Pictures that are exact copies of each other.

.EXAMPLE
$result = Get-FsDigest -Path C:\Data
Find-FsDigestDuplicate -InputObject $result -IncludePassthrough | Format-List

Includes the trivial groups where a folder holds one item, and shows each
group as a list.

.EXAMPLE
Get-FsDigest -Path D:\Backups | Find-FsDigestDuplicate | ForEach-Object { $_.Paths | Select-Object -Skip 1 }

Lists every copy except the first of each group, which are the ones to review
for deletion.

.NOTES
Paths are full paths, as in the result. Nothing is emitted when there are no
duplicates. A value that is not a result from Get-FsDigest is a terminating
error, FsDigest.InvalidInput.

.LINK
Get-FsDigest
#>
function Find-FsDigestDuplicate {
    [CmdletBinding()]
    [OutputType('FsDigest.Duplicate')]
    param(
        [Parameter(Mandatory, Position = 0, ValueFromPipeline)]
        [AllowNull()]
        [object]$InputObject,

        [switch]$IncludePassthrough
    )

    process {
        $results = @($InputObject)
        if ($results.Count -eq 0) {
            Assert-FsDigestResult -Cmdlet $PSCmdlet -InputObject $null
        }
        foreach ($result in $results) {
            Assert-FsDigestResult -Cmdlet $PSCmdlet -InputObject $result
            foreach ($group in $result.Duplicates) {
                if ($IncludePassthrough -or -not $group.Passthrough) {
                    $group
                }
            }
        }
    }
}

<#
.SYNOPSIS
Writes a result from Get-FsDigest to a file as LegacyCsv, Csv or Json.

.DESCRIPTION
LegacyCsv writes the report grumptech-fs-hasher v1.1.2 wrote: one line for
each file and folder it listed, in the engine's order, with a line feed after
every line. The lines are exactly the engine's own, so the file is the same
bytes as 'fsdigest --format csv-legacy' for the same path. Nodes v1 never
listed (links that loop, links to nowhere, skipped items) are not in it.

Csv writes one row for each entry with the columns Kind, Path, Depth, Size,
Digest, Status and Reason. A missing digest is an empty field.

Json writes the result's properties (Path, Algorithm, Digest, Files,
Directories, Bytes, Unreadable, ElapsedMs, Entries and Duplicates), with each
entry's LegacyCsv line.

Every file is UTF-8 without a byte-order mark. An existing file is replaced
unless -NoClobber is given.

.PARAMETER InputObject
[pscustomobject] A result from Get-FsDigest. May come from the pipeline. One
result is written to one file.

.PARAMETER Format
[string] LegacyCsv, Csv or Json.

.PARAMETER Path
[string] The file to write. Relative paths are taken from the current
PowerShell location. Wildcards are not allowed. The file's folder must exist.

.PARAMETER LiteralPath
[string] The file to write, with no wildcard handling.

.PARAMETER NoClobber
[switch] Do not replace an existing file.

.PARAMETER PassThru
[switch] Return the file that was written as a FileInfo.

.INPUTS
FsDigest.Result, from Get-FsDigest.

.OUTPUTS
None, or System.IO.FileInfo with -PassThru.

.EXAMPLE
Get-FsDigest -Path C:\Photos | Export-FsDigestReport -Format LegacyCsv -Path photos.csv

Writes the same report grumptech-fs-hasher produced for the Photos folder.

.EXAMPLE
$result = Get-FsDigest -Path ~/Documents
Export-FsDigestReport -InputObject $result -Format Json -Path docs.json -NoClobber

Saves the whole result as JSON, and fails instead of replacing docs.json.

.EXAMPLE
Get-FsDigest -Path D:\Data | Export-FsDigestReport -Format Csv -Path data.csv -PassThru | Invoke-Item

Writes one row per file and folder, then opens the file.

.NOTES
Paths in the report are the full paths Get-FsDigest passed to the engine, so
LegacyCsv matches v1 byte for byte when v1 was given the same full path. The
command supports -WhatIf and -Confirm. A value that is not a result from
Get-FsDigest is FsDigest.InvalidInput; more than one result for the same call
is FsDigest.TooManyResults, found before anything is written; an existing file
with -NoClobber is FsDigest.FileExists; a file that cannot be written is
FsDigest.WriteFailed, and no object is returned for it.

Every field in the Csv report is quoted by PowerShell 5.1, but only the fields
that need it are in PowerShell 7, and 5.1 writes a missing value as an empty
quoted string; both are valid CSV. No Csv field can start with = + - or @, so a
spreadsheet will not take one for a formula: paths are full paths and the other
columns are words, numbers or hexadecimal.

.LINK
Get-FsDigest
#>
function Export-FsDigestReport {
    [CmdletBinding(DefaultParameterSetName = 'Path', SupportsShouldProcess)]
    [OutputType([void], [System.IO.FileInfo])]
    param(
        [Parameter(Mandatory, ValueFromPipeline)]
        [AllowNull()]
        [object]$InputObject,

        [Parameter(Mandatory)]
        [ValidateSet('LegacyCsv', 'Csv', 'Json')]
        [string]$Format,

        [Parameter(ParameterSetName = 'Path', Mandatory, Position = 0)]
        [ValidateNotNullOrEmpty()]
        [string]$Path,

        [Parameter(ParameterSetName = 'LiteralPath', Mandatory)]
        [Alias('PSPath')]
        [ValidateNotNullOrEmpty()]
        [string]$LiteralPath,

        [switch]$NoClobber,

        [switch]$PassThru
    )

    begin {
        $results = [System.Collections.Generic.List[object]]::new()
    }

    process {
        $items = @($InputObject)
        if ($items.Count -eq 0) {
            Assert-FsDigestResult -Cmdlet $PSCmdlet -InputObject $null
        }
        foreach ($item in $items) {
            Assert-FsDigestResult -Cmdlet $PSCmdlet -InputObject $item
            $results.Add($item)
        }
        if ($results.Count -gt 1) {
            $record = New-FsDigestErrorRecord -Code 'TooManyResults' -Message 'Export-FsDigestReport writes one result to one file. Run it once for each result.' -TargetObject $null
            $PSCmdlet.ThrowTerminatingError($record)
        }
    }

    end {
        if ($results.Count -eq 0) {
            return
        }

        if ($PSCmdlet.ParameterSetName -eq 'LiteralPath') {
            $full = Resolve-FsDigestOutputPath -Cmdlet $PSCmdlet -Path $LiteralPath -Literal
        }
        else {
            $full = Resolve-FsDigestOutputPath -Cmdlet $PSCmdlet -Path $Path
        }

        $text = ConvertTo-FsDigestReportText -Result $results[0] -Format $Format
        if ($Format -eq 'Json') {
            $text = "$text`n"
        }
        $bytes = [System.Text.UTF8Encoding]::new($false).GetBytes($text)
        if (-not $PSCmdlet.ShouldProcess($full, "Write the $Format report")) {
            return
        }

        $mode = if ($NoClobber) { [System.IO.FileMode]::CreateNew } else { [System.IO.FileMode]::Create }
        $opened = $false
        try {
            $stream = [System.IO.FileStream]::new($full, $mode, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
            $opened = $true
            try {
                $stream.Write($bytes, 0, $bytes.Length)
            }
            finally {
                $stream.Dispose()
            }
        }
        catch {
            $cause = $_.Exception
            if ($null -ne $cause.InnerException) {
                $cause = $cause.InnerException
            }
            if ($opened) {
                # The file is ours and incomplete; leaving it would look like a finished report.
                try { [System.IO.File]::Delete($full) } catch { Write-Verbose "Could not remove the incomplete file '$full': $($_.Exception.Message)" }
            }
            if (-not $opened -and $NoClobber -and $cause -is [System.IO.IOException] -and [System.IO.File]::Exists($full)) {
                $record = New-FsDigestErrorRecord -Code 'FileExists' -Message "The file '$full' already exists and -NoClobber was given." -TargetObject $full
            }
            else {
                $record = New-FsDigestErrorRecord -Code 'WriteFailed' -Message "Cannot write '$full': $($cause.Message)" -TargetObject $full
            }
            $PSCmdlet.ThrowTerminatingError($record)
        }
        if ($PassThru) {
            Get-Item -LiteralPath $full
        }
    }
}

Export-ModuleMember -Function 'Get-FsDigest', 'Find-FsDigestDuplicate', 'Export-FsDigestReport'
