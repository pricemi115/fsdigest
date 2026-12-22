# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Module manifest for FsDigest. ModuleVersion is stamped from the repository's
# VERSION file by tools/sync-version; do not edit it by hand.
@{
    RootModule            = 'FsDigest.psm1'
    ModuleVersion         = '0.1.1'
    GUID                  = '363a57da-cb34-4990-8b9a-7021c804a149'
    Author                = 'Michael Price (GrumpTech)'
    CompanyName           = 'GrumpTech'
    Copyright             = '(c) Michael Price (GrumpTech). MIT OR Apache-2.0.'
    Description           = 'Content digests for files and folders, computed by the bundled fsdigest engine. Names and folder structure never change a digest, so a renamed or moved copy hashes the same.'
    PowerShellVersion     = '5.1'
    CompatiblePSEditions  = @('Desktop', 'Core')
    FunctionsToExport     = @('Get-FsDigest', 'Find-FsDigestDuplicate', 'Export-FsDigestReport')
    CmdletsToExport       = @()
    VariablesToExport     = @()
    AliasesToExport       = @()
    FormatsToProcess      = @('FsDigest.Format.ps1xml')
    PrivateData           = @{
        PSData = @{
            Tags         = @('hash', 'digest', 'checksum', 'duplicates', 'files', 'folders', 'PSEdition_Desktop', 'PSEdition_Core', 'Windows', 'MacOS')
            LicenseUri   = 'https://github.com/pricemi115/fsdigest/blob/main/LICENSE-MIT'
            ProjectUri   = 'https://github.com/pricemi115/fsdigest'
            ReleaseNotes = 'https://github.com/pricemi115/fsdigest/blob/main/CHANGELOG.md'
        }
    }
}
