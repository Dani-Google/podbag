param(
    [Parameter(Mandatory)]
    [ValidateSet('x64', 'arm64')]
    [string] $Architecture
)

$ErrorActionPreference = 'Stop'
if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant() -ne $Architecture) {
    throw "Expected a native $Architecture Windows runner."
}
$appInstaller = Get-AppxPackage Microsoft.DesktopAppInstaller
if (-not $appInstaller -or $appInstaller.Version -lt [version]'1.28.0.0') {
    $release = 'https://github.com/microsoft/winget-cli/releases/download/v1.29.380'
    $bootstrap = Join-Path $env:RUNNER_TEMP 'winget-package'
    New-Item -ItemType Directory $bootstrap | Out-Null
    $bundle = Join-Path $bootstrap 'Microsoft.DesktopAppInstaller_8wekyb3d8bbwe.msixbundle'
    $archive = Join-Path $bootstrap 'DesktopAppInstaller_Dependencies.zip'
    Invoke-WebRequest "$release/$(Split-Path -Leaf $bundle)" -OutFile $bundle
    Invoke-WebRequest "$release/$(Split-Path -Leaf $archive)" -OutFile $archive
    Expand-Archive $archive -DestinationPath $bootstrap
    $dependencies = @(Get-ChildItem (Join-Path $bootstrap $Architecture) -File -Filter '*.appx' |
        Select-Object -ExpandProperty FullName)
    if ($dependencies.Count -ne 3) { throw 'Missing App Installer dependencies.' }
    Add-AppxPackage -Path $bundle -DependencyPath $dependencies -ForceApplicationShutdown
    $appInstaller = Get-AppxPackage Microsoft.DesktopAppInstaller
}
$winget = Join-Path $appInstaller.InstallLocation 'winget.exe'

function Invoke-WinGet {
    param([string[]] $ArgumentList)
    & $winget @ArgumentList
    if ($LASTEXITCODE -ne 0) { throw "WinGet exited $LASTEXITCODE ($ArgumentList)." }
}

Invoke-WinGet @('--version')
Invoke-WinGet @('settings', '--enable', 'LocalManifestFiles')
$manifests = Join-Path $PSScriptRoot 'manifests'
foreach ($package in @('Podbag', 'PodbagDesktop')) {
    $manifest = Join-Path $manifests $package
    Invoke-WinGet @('validate', '--manifest', $manifest)
    Write-Host "WinGet validated SteelCrab.$package on $Architecture"
    Invoke-WinGet @('install', '--manifest', $manifest, '--silent',
        '--disable-interactivity', '--accept-package-agreements', '--accept-source-agreements')
    if ($package -eq 'Podbag') {
        $engine = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\podbag.exe'
    } else {
        $desktop = Join-Path $env:ProgramFiles 'Podbag Desktop\podbag-desktop.exe'
        if (-not (Test-Path $desktop)) { throw 'The desktop executable is missing.' }
        $engine = Join-Path (Split-Path $desktop) 'podbag.exe'
    }
    $version = & $engine --version
    if ($LASTEXITCODE -ne 0 -or $version.Trim() -ne 'podbag 0.5.2') {
        throw "Unexpected engine version: $version"
    }
    Write-Host "WinGet installed SteelCrab.$package on $Architecture | $version"
}
