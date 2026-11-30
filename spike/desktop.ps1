# Throwaway: can this machine show a transparent window, take a screenshot and deliver a real click?
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$r = [ordered]@{ error = $null }
try {
  Add-Type -AssemblyName System.Windows.Forms
  Add-Type -AssemblyName System.Drawing
  Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx; public int dy; public uint data; public uint flags; public uint time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public MI mi; }
  [DllImport("user32.dll", SetLastError=true)] public static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern uint GetDpiForSystem();
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public static string Front() { var s = new StringBuilder(256); GetWindowText(GetForegroundWindow(), s, 256); return s.ToString(); }
  public static uint Click(int x, int y) {
    SetCursorPos(x, y);
    var i = new INPUT[2];
    i[0].mi.flags = 2; i[1].mi.flags = 4;
    return SendInput(2, i, Marshal.SizeOf(typeof(INPUT)));
  }
}
'@
  [void][W]::SetProcessDPIAware()
  function Pump([int]$ms) { $end = (Get-Date).AddMilliseconds($ms); while ((Get-Date) -lt $end) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10 } }
  $r.session = (Get-Process -Id $PID).SessionId
  $r.interactive = [Windows.Forms.SystemInformation]::UserInteractive
  $r.screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds.ToString()
  $r.dpi = [W]::GetDpiForSystem()
  $script:under = 0; $script:clicked = 0
  $bg = New-Object Windows.Forms.Form
  $bg.Text = 'probe-under'; $bg.StartPosition = 'Manual'; $bg.FormBorderStyle = 'None'
  $bg.Bounds = New-Object Drawing.Rectangle 100,100,600,400
  $bg.BackColor = [Drawing.Color]::Magenta; $bg.TopMost = $true
  $bg.Add_MouseDown({ $script:under++ })
  $bg.Show(); Pump 500
  $ov = New-Object Windows.Forms.Form
  $ov.Text = 'probe-overlay'; $ov.StartPosition = 'Manual'; $ov.FormBorderStyle = 'None'; $ov.ShowInTaskbar = $false
  $ov.Bounds = New-Object Drawing.Rectangle 200,150,400,200
  $ov.BackColor = [Drawing.Color]::Lime; $ov.TransparencyKey = [Drawing.Color]::Lime; $ov.TopMost = $true
  $b = New-Object Windows.Forms.Button
  $b.FlatStyle = 'Flat'; $b.FlatAppearance.BorderSize = 0; $b.BackColor = [Drawing.Color]::Blue
  $b.Bounds = New-Object Drawing.Rectangle 20,20,100,60
  $b.Add_Click({ $script:clicked++ })
  $ov.Controls.Add($b); $ov.Show($bg); $ov.BringToFront(); Pump 1000
  $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $s.Width, $s.Height
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($s.X, $s.Y, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path $Out 'desktop.png'))
  $r.pixel_transparent = $bmp.GetPixel(500, 300).Name   # expected ffff00ff (magenta shows through)
  $r.pixel_button = $bmp.GetPixel(270, 200).Name        # expected ff0000ff (blue)
  $r.front_before = [W]::Front()
  $r.sent_button = [W]::Click(270, 200); Pump 700
  $r.button_clicks = $script:clicked
  $r.sent_through = [W]::Click(500, 300); Pump 700
  $r.through_clicks = $script:under
  $r.front_after = [W]::Front()
  $r.screenshot_ok = ($r.pixel_transparent -eq 'ffff00ff' -and $r.pixel_button -eq 'ff0000ff')
  $r.click_ok = ($script:clicked -eq 1 -and $script:under -eq 1)
  $ov.Close(); $bg.Close()
} catch { $r.error = "$_ $($_.ScriptStackTrace)" }
$r | ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $Out 'desktop.json')
$r | ConvertTo-Json
