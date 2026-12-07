# Turn the mouse wheel over a point in Ferry's window without the real mouse.
# Coordinates are screenshot coordinates; Notches is negative to scroll down.
# Development aid, like click.ps1.
param(
    [string]$ProcessName = "ferry",
    [Parameter(Mandatory = $true)][int]$X,
    [Parameter(Mandatory = $true)][int]$Y,
    [int]$Notches = -3
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class FerryWheel {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[FerryWheel]::SetProcessDPIAware() | Out-Null

$p = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output "no-window"; exit 1 }
$h = $p.MainWindowHandle

$r = New-Object FerryWheel+RECT
[FerryWheel]::GetWindowRect($h, [ref]$r) | Out-Null
$sx = $r.Left + $X
$sy = $r.Top + $Y
$pt = New-Object FerryWheel+POINT
$pt.X = $sx; $pt.Y = $sy
[FerryWheel]::ScreenToClient($h, [ref]$pt) | Out-Null

# Hover first, as a real pointer would have.
$client = [IntPtr](($pt.Y -shl 16) -bor ($pt.X -band 0xFFFF))
[FerryWheel]::PostMessage($h, 0x0200, [IntPtr]0, $client) | Out-Null
Start-Sleep -Milliseconds 60

$screen = [IntPtr]((($sy -band 0xFFFF) -shl 16) -bor ($sx -band 0xFFFF))
$step = if ($Notches -lt 0) { -120 } else { 120 }
for ($i = 0; $i -lt [Math]::Abs($Notches); $i++) {
    [FerryWheel]::PostMessage($h, 0x020A, [IntPtr]([int64]($step -shl 16)), $screen) | Out-Null
    Start-Sleep -Milliseconds 50
}
Write-Output "wheel $Notches at client $($pt.X),$($pt.Y)"
