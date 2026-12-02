# Build the Podbag Desktop installer with a pinned WiX, from the workspace's release
# binaries, and check the identity that upgrades earlier installs:
#   desktop/windows/build-msi.ps1 -Arch x86_64|aarch64 [-App EXE] [-Engine EXE] [-Out MSI]
# It needs the .NET SDK (for the wix tool), cargo, and Go 1.26.7 for ARM64 Kind.
param(
    [Parameter(Mandatory)][ValidateSet('x86_64', 'aarch64')][string]$Arch,
    [string]$App = 'target/release/podbag-desktop.exe',
    [string]$Engine = 'target/windows-engine/podbag.exe',
    [string]$Out = "target/msi/podbag-desktop-$Arch-windows.msi"
)
$ErrorActionPreference = 'Stop'
$wixVersion = '6.0.2'
. "$PSScriptRoot/msi.ps1"
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Push-Location $root
try {
    Assert-PeMachine $App $Arch
    Assert-PeMachine $Engine $Arch
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
    $version = ($metadata.packages | Where-Object name -eq 'podbag-desktop').version

    $kindVersion = (Get-Content 'desktop/kind/version' -Raw).Trim()
    $kindDir = New-Item -ItemType Directory -Force "target/windows-kind/$Arch"
    $kind = Join-Path $kindDir.FullName 'kind.exe'
    if ($Arch -eq 'x86_64') {
        $asset = 'kind-windows-amd64'
        $pins = @(Get-Content 'desktop/kind/checksums.txt' | Where-Object { $_ -match "  $asset$" })
        if ($pins.Count -ne 1) { throw "Expected one pinned checksum for $asset" }
        $expectedHash = ($pins[0] -split '\s+')[0]
        Invoke-WebRequest -Uri "https://github.com/kubernetes-sigs/kind/releases/download/$kindVersion/$asset" -OutFile $kind
        if ((Get-FileHash -Algorithm SHA256 $kind).Hash -ne $expectedHash) {
            throw "Kind checksum does not match for $asset"
        }
    } else {
        # The upstream release has no Windows ARM64 asset. Build the same tagged Go module.
        $env:GOBIN = $kindDir.FullName
        $env:CGO_ENABLED = '0'
        $env:GOTOOLCHAIN = 'local'
        go install "sigs.k8s.io/kind@$kindVersion"
        if ($LASTEXITCODE -ne 0) { throw "Cannot build Kind $kindVersion" }
    }
    Assert-PeMachine $kind $Arch
    & $kind version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot run the packaged Kind' }

    $tools = Join-Path $root 'target/wix'
    $wix = Join-Path $tools 'wix.exe'
    if (!(Test-Path $wix)) {
        dotnet tool install wix --version $wixVersion --tool-path $tools
        if ($LASTEXITCODE -ne 0) { throw 'Cannot install WiX' }
    }
    $have = (& $wix --version) -replace '\+.*$', ''
    if ($have -ne $wixVersion) { throw "Want WiX $wixVersion, found $have in $tools" }
    $ui = "WixToolset.UI.wixext/$wixVersion"
    & $wix extension add -g $ui
    if ($LASTEXITCODE -ne 0) { throw "Cannot add $ui" }

    New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
    $platform = @{ x86_64 = 'x64'; aarch64 = 'arm64' }[$Arch]
    & $wix build (Join-Path $PSScriptRoot 'podbag-desktop.wxs') `
        -arch $platform -ext $ui `
        -d "Version=$version" `
        -d "App=$((Resolve-Path $App).Path)" `
        -d "Engine=$((Resolve-Path $Engine).Path)" `
        -d "Kind=$kind" `
        -d "KindLicense=$(Join-Path $root 'desktop/kind/LICENSE')" `
        -d "Icon=$(Join-Path $root 'desktop/icons/icon.ico')" `
        -o $Out
    if ($LASTEXITCODE -ne 0) { throw 'wix build failed' }

    # The values that make Windows Installer replace an earlier install in place.
    $want = [ordered]@{
        UpgradeCode    = $PodbagUpgradeCode
        ProductName    = 'Podbag Desktop'
        Manufacturer   = 'SteelCrab'
        ProductVersion = $version
        ALLUSERS       = '1'
    }
    foreach ($name in $want.Keys) {
        $value = Get-MsiProperty $Out $name
        if ($value -ne $want[$name]) { throw "$name is '$value', want '$($want[$name])'" }
    }
    # The earlier Tauri MSIs register as language neutral.
    $upgrade = @(Get-MsiRows $Out "SELECT ``UpgradeCode``, ``VersionMax``, ``Language``, ``Attributes`` FROM ``Upgrade`` WHERE ``ActionProperty`` = 'WIX_UPGRADE_DETECTED'")
    if ($upgrade.Count -ne 1) { throw 'Expected one MSI upgrade rule' }
    $upgradeCode, $maxVersion, $language, $attributes = $upgrade[0] -split "`t"
    if ($upgradeCode -ne $PodbagUpgradeCode -or $maxVersion -ne $version -or
        $language -ne '' -or (([int]$attributes -band 512) -eq 0)) {
        throw "Upgrade rule must also replace language-neutral installs up to and including $version. Found $upgrade"
    }
    $template = Get-MsiTemplate $Out
    $wantTemplate = @{ x86_64 = 'x64;1033'; aarch64 = 'Arm64;1033' }[$Arch]
    if ($template -ne $wantTemplate) { throw "The platform is '$template', want '$wantTemplate'" }
    $dir = Get-MsiRows $Out "SELECT ``Directory_Parent``, ``DefaultDir`` FROM ``Directory`` WHERE ``Directory`` = 'INSTALLDIR'"
    if ($dir -notmatch "^ProgramFiles64Folder`t(.*\|)?Podbag Desktop$") { throw "INSTALLDIR is '$dir'" }
    $files = @(Get-MsiRows $Out "SELECT ``FileName``, ``Component_`` FROM ``File``" |
        ForEach-Object { ($_ -split "`t")[0] -replace '^.*\|', '' } | Sort-Object)
    $requiredFiles = 'kind-LICENSE.txt', 'podbag-desktop.exe', 'podbag-kind.exe', 'podbag.exe'
    if (Compare-Object $requiredFiles $files) { throw "The files are $($files -join ', ')" }
    Write-Output "Built $Out ($version, $template)"
} finally {
    Pop-Location
}
