Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStream,Windows.Storage.Streams,ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap,Windows.Graphics.Imaging,ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine,Windows.Foundation,ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrResult,Windows.Foundation,ContentType=WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1
$ocr = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
if (-not $ocr) { throw 'Windows OCR has no language available' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class QaWindow {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int mode);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
}
'@
function Complete-Async($Operation, [Type]$ResultType) {
    $task = $asTask.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    $task.Wait()
    $task.Result
}
function Read-Frame([string]$File) {
    $fileObject = Complete-Async ([Windows.Storage.StorageFile]::GetFileFromPathAsync($File)) ([Windows.Storage.StorageFile])
    $stream = Complete-Async ($fileObject.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    try {
        $decoder = Complete-Async ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
        $softwareBitmap = Complete-Async ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
        try { Complete-Async ($ocr.RecognizeAsync($softwareBitmap)) ([Windows.Media.Ocr.OcrResult]) }
        finally { $softwareBitmap.Dispose() }
    } finally { $stream.Dispose() }
}
function Get-Frame([string]$Name) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [System.Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $file = Join-Path $PWD "evidence/$Name.png"
    try {
        $g.CopyFromScreen($bounds.Location,[System.Drawing.Point]::Empty,$bounds.Size)
        $bitmap.Save($file,[System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $g.Dispose(); $bitmap.Dispose() }
    Read-Frame $file
}
function Click-Word($Frame, [string]$Label) {
    $word = $Frame.Lines | ForEach-Object { $_.Words } | Where-Object { $_.Text -eq $Label } | Select-Object -First 1
    if (-not $word) { throw "Could not find button $Label in $($Frame.Text)" }
    $r = $word.BoundingRect
    [QaWindow]::SetCursorPos([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)) | Out-Null
    [QaWindow]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [QaWindow]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
}
function Test-NativeWindow($Process) {
    [QaWindow]::ShowWindowAsync($Process.MainWindowHandle,3) | Out-Null
    [QaWindow]::SetForegroundWindow($Process.MainWindowHandle) | Out-Null
    $ws = New-Object -ComObject WScript.Shell
    for ($i=0; $i -lt 45; $i++) {
        Start-Sleep -Seconds 2
        $frame = Get-Frame 'windows-desktop'
        if ($frame.Text -match 'Welcome to (Windows Subsystem for Linux|WSL)') {
            $welcome = [QaWindow]::FindWindow($null, 'Welcome to Windows Subsystem for Linux')
            if ($welcome -ne [IntPtr]::Zero) {
                [QaWindow]::PostMessage($welcome, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
            }
            $ws.AppActivate($Process.Id) | Out-Null
            continue
        }
        if ($frame.Text -match 'Star podbag') { Click-Word $frame 'Skip'; continue }
        if ($frame.Text -match 'Save disk space') { Click-Word $frame 'now'; continue }
        if ($frame.Text -match 'Migrate|Training' -and $frame.Text -match 'Settings|Containers') { break }
    }
    if ($i -ge 45) { throw "No readable Podbag workspace: $($frame.Text)" }
    if (-not $ws.AppActivate($Process.Id)) { throw 'Could not focus the installed Desktop window' }
    $ws.SendKeys('^,')
    for ($i=0; $i -lt 15; $i++) {
        Start-Sleep -Seconds 2
        $frame = Get-Frame 'windows-settings'
        if ($frame.Text -match 'Language') {
            $frame.Text | Set-Content 'evidence/windows-settings.txt'
            Write-Output 'Ctrl+, opened Settings and Windows OCR read Language'
            return
        }
    }
    throw "Settings was not visible after Ctrl+comma: $($frame.Text)"
}
