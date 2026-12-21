# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Development-only PowerShell modules: the test framework and the linter. They
# are never part of the shipped FsDigest module and are not listed in its
# manifest. The keys follow the PowerShell Gallery resource-file format that
# Install-PSResource -RequiredResourceFile reads, so a global install also
# works. tools/setup-powershell-dev.ps1 saves exactly these versions into the
# git-ignored .tools folder beside this file. A version must be pinned as
# '[x.y.z]'.
@{
    Pester           = @{ version = '[6.3.0]'; repository = 'PSGallery' }
    PSScriptAnalyzer = @{ version = '[1.25.0]'; repository = 'PSGallery' }
}
