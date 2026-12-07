# Type text into Ferry's window (whatever has the focus inside it) without
# using the real keyboard. With -Enter, press Enter afterwards.
# Development aid, like click.ps1.
param(
    [string]$ProcessName = "ferry",
    [string]$Text = "",
    [switch]$Enter
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class FerryType {
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
}
"@

$p = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit 1 }
$h = $p.MainWindowHandle

$WM_KEYDOWN = 0x0100; $WM_KEYUP = 0x0101; $WM_CHAR = 0x0102
foreach ($c in $Text.ToCharArray()) {
    [FerryType]::PostMessage($h, $WM_CHAR, [IntPtr][int]$c, [IntPtr]1) | Out-Null
    Start-Sleep -Milliseconds 8
}
if ($Enter) {
    Start-Sleep -Milliseconds 80
    [FerryType]::PostMessage($h, $WM_KEYDOWN, [IntPtr]0x0D, [IntPtr]0x001C0001) | Out-Null
    Start-Sleep -Milliseconds 40
    [FerryType]::PostMessage($h, $WM_KEYUP, [IntPtr]0x0D, [IntPtr]0xC01C0001) | Out-Null
}
Write-Output "typed $($Text.Length) characters"
