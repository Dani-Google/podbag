$ErrorActionPreference = 'Stop'
$cli = (Resolve-Path 'packaged/downloads/podbag-x86_64-windows.exe').Path
$msi = (Resolve-Path 'packaged/downloads/podbag-desktop-x86_64-windows.msi').Path
$env:PODBAG_UI_DIR = Join-Path $env:RUNNER_TEMP 'podbag-qa-ui'
$env:PODBAG_NO_UPDATE_CHECK = '1'
# The runner starts with no WSL distributions. Its first-run tutorial covers the
# application's window when Podbag registers its WSL2 distribution.
$wslSettings = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Lxss'
if (-not (Test-Path $wslSettings)) { New-Item -Path $wslSettings | Out-Null }
New-ItemProperty -Path $wslSettings -Name OOBEComplete -PropertyType DWord -Value 1 -Force | Out-Null
function Invoke-CLI([string[]]$Arguments) {
    $output = (& $cli @Arguments | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "podbag $Arguments failed with $LASTEXITCODE" }
    return $output
}
$version = Invoke-CLI @('--version')
if ($version -ne "podbag $($env:QA_TAG.Substring(1))") { throw "Unexpected CLI version $version" }
Write-Output $version
$modulePath = (Resolve-Path 'dev/qa/macos/training/volume-persistence.podbag').Path
$installed = Invoke-CLI @('lab', 'install', $modulePath)
if ($installed -notmatch 'Installed') { throw $installed }
$moduleFile = Join-Path $env:PODBAG_UI_DIR "tutorials/volume-persistence.json"
if (-not (Test-Path $moduleFile -PathType Leaf)) { throw "Installed module file is missing" }
Write-Output $installed
$list = Invoke-CLI @('lab', 'list')
if ($list -notmatch 'volume-persistence') { throw 'The installed module is missing' }
$removed = Invoke-CLI @('lab', 'remove', 'volume-persistence')
if ($removed -notmatch 'Module removed') { throw $removed }
if (Test-Path $moduleFile) { throw "Removing the module left its file behind" }
Write-Output $removed
$install = Start-Process msiexec.exe -ArgumentList "/i `"$msi`" /qn /norestart" -Wait -PassThru
if ($install.ExitCode -notin @(0,3010)) { throw "MSI exit $($install.ExitCode)" }
$window = Start-Process (Join-Path $env:ProgramFiles 'Podbag Desktop/podbag-desktop.exe') -PassThru
try {
    for ($i=0; $i -lt 90; $i++) {
        $window.Refresh()
        if ($window.HasExited) { throw "Desktop exited with $($window.ExitCode)" }
        if ($window.MainWindowHandle -ne 0) { break }
        Start-Sleep -Seconds 1
    }
    if ($window.MainWindowHandle -eq 0) { throw 'Desktop did not open a native window' }
    Write-Output "Desktop window title: $($window.MainWindowTitle)"
    . (Join-Path $PSScriptRoot 'windows-window.ps1')
    Test-NativeWindow $window
} finally { if (-not $window.HasExited) { $window.CloseMainWindow() | Out-Null } }
