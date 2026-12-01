# Installs the real Utter, uses it like an agent and a person would, and removes it.
#
# Only for GitHub's throwaway Windows: it writes into the user's folder (.claude, .codex, Utter's
# settings) and moves the mouse. Processes are stopped by the ids it started, never by name.
#
#   smoke.ps1 -Installer <setup.exe> -Out <folder> -Desktop yes|partial|no [-Build <commit>]
#
# <Out>/results.json: every check is `pass`, `fail` or `not_checked` (only the desktop ones, and
# only where the desktop cannot be used), with a note. Any `fail` or missing check: exit code 1.
param(
  [Parameter(Mandatory)][string]$Installer,
  [Parameter(Mandatory)][string]$Out,
  [ValidateSet('yes', 'partial', 'no')][string]$Desktop = 'no',
  [string]$Build = ''
)
if ($env:GITHUB_ACTIONS -ne 'true') {
  Write-Host 'This script changes files in the user folder: it runs only on GitHub Actions.'
  exit 2
}
$ErrorActionPreference = 'Stop'

$Always = 'install', 'start', 'hooks', 'events', 'permission_pending', 'second_start', 'restart', 'idle', 'uninstall'
$OnDesktop = 'shots', 'click_through', 'hover', 'hover_time', 'allow', 'quick_click', 'open', 'fullscreen', 'card_then_fullscreen', 'text_size'
$Results = [ordered]@{}
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path

$Claude = "$env:USERPROFILE\.claude\settings.json"
$Codex = "$env:USERPROFILE\.codex\hooks.json"
$Copy = "$env:USERPROFILE\.utter\bin\utter-agent.exe"
$Logs = "$env:LOCALAPPDATA\app.utter.desktop\logs"
$Log = "$Logs\utter.log"
$Uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Utter'
$script:Utter = $null
$script:Dir = $null
$script:Children = @()

# ---------- Small tools ----------

function Check([string]$Name, [scriptblock]$Body) {
  Write-Host "== $Name"
  try {
    $note = & $Body
    $Results[$Name] = [ordered]@{ result = 'pass'; note = "$($note | Select-Object -Last 1)" }
  } catch {
    $Results[$Name] = [ordered]@{ result = 'fail'; note = "$_ (line $($_.InvocationInfo.ScriptLineNumber))" }
  }
  Write-Host "   $($Results[$Name].result): $($Results[$Name].note)"
}

function Assert($Ok, [string]$What) { if (-not $Ok) { throw $What } }

# Waits while the test windows (if any) go on working.
function Pause-For([int]$Ms) {
  $end = [DateTime]::UtcNow.AddMilliseconds($Ms)
  do {
    if ($script:Forms) { [Windows.Forms.Application]::DoEvents() }
    Start-Sleep -Milliseconds 10
  } while ([DateTime]::UtcNow -lt $end)
}

function Read-Shared([string]$Path) {
  if (-not (Test-Path $Path)) { return '' }
  $file = [IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite, Delete')
  try { return [IO.StreamReader]::new($file, [Text.Encoding]::UTF8).ReadToEnd() } finally { $file.Dispose() }
}

function Log-Size { (Read-Shared $Log).Length }
function Log-Since([int]$From) { $text = Read-Shared $Log; if ($text.Length -gt $From) { $text.Substring($From) } else { '' } }

function Wait-Log([int]$From, [string]$Pattern, [int]$Seconds = 10) {
  $end = [DateTime]::UtcNow.AddSeconds($Seconds)
  do {
    if ((Log-Since $From) -match $Pattern) { return }
    Pause-For 50
  } while ([DateTime]::UtcNow -lt $end)
  throw "not in the log within $Seconds s: $Pattern"
}

function Start-Utter([int]$Seconds = 30) {
  $from = Log-Size
  $watch = [Diagnostics.Stopwatch]::StartNew()
  $script:Utter = Start-Process "$script:Dir\utter.exe" -PassThru
  Wait-Log $from 'agents socket open' $Seconds
  $script:StartSeconds = $watch.Elapsed.TotalSeconds
  return $from
}

function Stop-Utter {
  if ($script:Utter -and -not $script:Utter.HasExited) {
    Stop-Process -Id $script:Utter.Id -Force
    Assert ($script:Utter.WaitForExit(10000)) 'Utter did not stop'
  }
}

# The lasting copy of the helper, as an agent starts it: its event's JSON on stdin.
function Start-Helper([string]$Mode, [string]$EventName, [hashtable]$Payload) {
  $info = [Diagnostics.ProcessStartInfo]::new($Copy)
  $info.ArgumentList.Add($Mode); $info.ArgumentList.Add($EventName)
  $info.UseShellExecute = $false; $info.CreateNoWindow = $true
  $info.RedirectStandardInput = $true; $info.RedirectStandardOutput = $true; $info.RedirectStandardError = $true
  $info.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
  $info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
  $process = [Diagnostics.Process]::Start($info)
  $all = @{ cwd = 'C:\work\shop'; hook_event_name = $EventName } + $Payload
  $process.StandardInput.Write(($all | ConvertTo-Json -Depth 10 -Compress))
  $process.StandardInput.Close()
  $script:Children += $process
  return $process
}

function Finish-Helper($Process, [int]$Seconds = 10) {
  $end = [DateTime]::UtcNow.AddSeconds($Seconds)
  while (-not $Process.HasExited) {
    Assert ([DateTime]::UtcNow -lt $end) 'the helper did not finish'
    Pause-For 20
  }
  Assert ($Process.ExitCode -eq 0) "the helper's exit code is $($Process.ExitCode)"
  $err = $Process.StandardError.ReadToEnd()
  Assert (-not $err) "the helper wrote to stderr: $err"
  return $Process.StandardOutput.ReadToEnd().Trim()
}

# One event, and Utter's word that it has come.
function Send([string]$Mode, [string]$EventName, [hashtable]$Payload) {
  $from = Log-Size
  $printed = Finish-Helper (Start-Helper $Mode $EventName $Payload)
  $source = if ($Mode -eq 'claude') { 'Claude' } else { 'Codex' }
  Wait-Log $from "agent event source=$source event=`"?$EventName"
  return $printed
}

$Steps = @(
  @{ content = 'Найти ошибку'; status = 'completed' }, @{ content = 'Исправить оплату'; status = 'in_progress' },
  @{ content = 'Проверить тестами'; status = 'pending' }, @{ content = 'Собрать'; status = 'pending' }
)

function Send-Work([string]$Session) {
  $null = Send claude UserPromptSubmit @{ session_id = $Session; prompt = 'secret-payload' }
  $null = Send claude PostToolUse @{ session_id = $Session; tool_name = 'TodoWrite'; tool_input = @{ todos = $Steps } }
  $null = Send claude PreToolUse @{ session_id = $Session; tool_name = 'Edit'; tool_input = @{ file_path = 'C:\work\shop\src\billing.ts'; new_string = 'secret-payload' } }
}

function End-Session([string]$Session, [string]$Mode = 'claude') {
  $null = Send $Mode SessionEnd @{ session_id = $Session }
  Pause-For 1200
}

function Utter-Tree {
  $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
  $ids = [Collections.Generic.List[int]]::new(); $ids.Add($script:Utter.Id)
  for ($i = 0; $i -lt $ids.Count; $i++) {
    foreach ($p in $all) { if ($p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
  }
  return $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
}

# ---------- The desktop ----------

function Start-Desktop {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Desk {
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public MI mi; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string cls, string title);
  // Not from PowerShell: it would pass $null as an empty class name, which no window has.
  public static IntPtr Find(string title) { return FindWindow(null, title); }
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public static string Title(IntPtr h) { var s = new StringBuilder(256); GetWindowText(h, s, 256); return s.ToString(); }
  public static uint Owner(IntPtr h) { uint pid; GetWindowThreadProcessId(h, out pid); return pid; }
  public static uint Click() {
    var i = new INPUT[2];
    i[0].mi.flags = 2; i[1].mi.flags = 4;
    return SendInput(2, i, Marshal.SizeOf(typeof(INPUT)));
  }
}
'@ -ReferencedAssemblies System.Runtime, System.Runtime.InteropServices
  [void][Desk]::SetProcessDPIAware()
  $script:Forms = $true
  $script:Clicks = 0
  $f = [Windows.Forms.Form]::new()
  $f.Text = 'smoke-under'; $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'
  $f.Bounds = [Drawing.Rectangle]::new(20, 0, 980, 560)
  $f.BackColor = [Drawing.Color]::Magenta
  $f.Add_MouseDown({ $script:Clicks++ })
  $f.Show()
  $script:Under = $f
  Focus-Under
  Pause-For 3000
  Read-Place 1.0
}

# Where the island's window is; `K`: pixels per point. The points below are the page's.
function Read-Place([double]$K) {
  $m = [regex]::Matches((Read-Shared $Log), 'placed=Some\(PxRect \{ x: (-?\d+), y: (-?\d+), w: (\d+), h: (\d+) \}\)') | Select-Object -Last 1
  Assert $m 'the log does not say where the island is'
  $script:K = $K
  $script:X = [int]$m.Groups[1].Value; $script:Y = [int]$m.Groups[2].Value
  $script:W = [int]$m.Groups[3].Value; $script:H = [int]$m.Groups[4].Value
  $w = [Math]::Round(440 * $K, [MidpointRounding]::AwayFromZero); $h = [Math]::Round(230 * $K, [MidpointRounding]::AwayFromZero)
  Assert ($script:W -eq $w -and $script:H -eq $h) "the island's window is $script:W x $script:H, not $w x $h"
  $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
  Assert ($script:X -eq $area.X + [Math]::Floor(($area.Width - $w) / 2)) "the island is at x $script:X"
  Assert ($script:Y -eq $area.Y + [Math]::Round(8 * $K)) "the island is at y $script:Y"
}

function Mouse([int]$Dx, [int]$Dy) { [void][Desk]::SetCursorPos($script:X + [int]($Dx * $script:K), $script:Y + [int]($Dy * $script:K)) }
function Mouse-Away { [void][Desk]::SetCursorPos(900, 500) }

function Take-Shot([string]$Name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = [Drawing.Bitmap]::new($b.Width, $b.Height)
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
  $g.Dispose()
  $bmp.Save("$Out\$Name.png")
  return $bmp
}

# A point of the island's window. `dark`: the island (black, perhaps tinted); else the exact colour.
function Assert-Pixel($Bmp, [int]$Dx, [int]$Dy, [string]$Want, [string]$What) {
  $c = $Bmp.GetPixel($script:X + [int]($Dx * $script:K), $script:Y + [int]($Dy * $script:K))
  $ok = if ($Want -eq 'dark') { $c.R -lt 110 -and $c.G -lt 110 -and $c.B -lt 110 } else { $c.Name -eq $Want }
  Assert $ok "$What at ($Dx, $Dy): $($c.Name), expected $Want"
}

$Magenta = 'ffff00ff'

# The capsule is x 130-310, y 0-36 of the window; the open island starts at x 10.
function Assert-Closed($Bmp, [string]$Around = $Magenta) {
  Assert-Pixel $Bmp 220 18 'dark' 'the capsule'
  Assert-Pixel $Bmp 131 1 $Around 'the capsule''s top left corner'
  Assert-Pixel $Bmp 308 34 $Around 'the capsule''s bottom right corner'
  Assert-Pixel $Bmp 110 18 $Around 'beside the capsule'
  Assert-Pixel $Bmp 220 60 $Around 'under the capsule'
  Assert-Pixel $Bmp 220 -4 $Around 'above the capsule'
}

function Assert-Open($Bmp, [string]$Around = $Magenta) {
  Assert-Pixel $Bmp 20 40 'dark' 'the open island''s left end'
  Assert-Pixel $Bmp 220 6 'dark' 'the open island''s top'
  Assert-Pixel $Bmp 12 2 $Around 'the open island''s top left corner'
  Assert-Pixel $Bmp 427 2 $Around 'the open island''s top right corner'
  Assert-Pixel $Bmp 4 40 $Around 'beside the open island'
  Assert-Pixel $Bmp 220 -4 $Around 'above the open island'
  Assert-Pixel $Bmp 220 224 $Around 'under the open island'
}

# The white button («Разрешить», «Открыть»): the longest white run in the rows under the Drop's
# words. Returns its middle, in the window's points.
function Find-Button($Bmp) {
  $best = 0; $at = $null
  for ($y = [int](36 * $script:K); $y -lt 200 * $script:K; $y += 2) {
    $run = 0
    for ($x = [int](90 * $script:K); $x -lt 430 * $script:K; $x++) {
      $c = $Bmp.GetPixel($script:X + $x, $script:Y + $y)
      if ($c.R -gt 245 -and $c.G -gt 245 -and $c.B -gt 245) {
        $run++
        if ($run -gt $best) { $best = $run; $at = @([int](($x - $run / 2) / $script:K), [int]($y / $script:K)) }
      } else { $run = 0 }
    }
  }
  Assert ($best -ge 50 * $script:K) "no white button found (the longest white run is $best px)"
  return $at
}

function Click-At([int]$Px, [int]$Py) {
  [void][Desk]::SetCursorPos($Px, $Py)
  Pause-For 100
  Assert ([Desk]::Click() -eq 2) 'the click was not sent'
  Pause-For 400
}

# As a person does it: by a click. Windows lets no program take the focus by itself (the runner's
# own console has it at first). The window is above the others only for that click, so that
# Utter stays above it.
function Focus-Under {
  $script:Under.TopMost = $true
  Click-At 60 500
  $script:Under.TopMost = $false
  Mouse-Away
  Pause-For 400
  Assert ([Desk]::GetForegroundWindow() -eq $script:Under.Handle) "the test window is not active, but '$([Desk]::Title([Desk]::GetForegroundWindow()))' is"
}

# A permission request answered by a real click on «Разрешить», without taking the focus.
function Test-Allow([string]$Session, [string]$Shot) {
  Focus-Under
  $helper = Start-Helper claude PermissionRequest @{ session_id = $Session; tool_name = 'PowerShell'; tool_input = @{ command = 'npm run build' } }
  Pause-For 2000
  $bmp = Take-Shot $Shot
  Assert-Open $bmp
  $at = Find-Button $bmp
  $clicks = $script:Clicks
  $before = [Desk]::GetForegroundWindow()
  Mouse $at[0] $at[1]
  Pause-For 500
  Assert ([Desk]::Click() -eq 2) 'the click was not sent'
  $printed = Finish-Helper $helper 5
  $after = [Desk]::GetForegroundWindow()
  Mouse-Away
  $decision = ($printed | ConvertFrom-Json).hookSpecificOutput.decision
  Assert ($decision.behavior -eq 'allow') "the helper printed '$printed'"
  Assert ($script:Clicks -eq $clicks) 'the click also went to the window under the island'
  Assert ($before -eq $script:Under.Handle -and $after -eq $before) "the click took the focus: '$([Desk]::Title($after))' is active"
  End-Session $Session
  "button at $($at -join ', ')"
}

# A second start: it ends by itself and opens the first Utter's settings. Takes their picture.
function Open-Settings([string]$Shot) {
  $second = Start-Process "$script:Dir\utter.exe" -PassThru
  Assert ($second.WaitForExit(20000)) 'the second Utter goes on running'
  Assert (-not $script:Utter.HasExited) 'the first Utter has exited'
  if (-not $script:Forms) { return }
  $window = [IntPtr]::Zero
  for ($i = 0; $i -lt 100; $i++) {
    $window = [Desk]::Find('Utter')
    if ($window -ne [IntPtr]::Zero -and [Desk]::IsWindowVisible($window)) { break }
    Pause-For 100
  }
  Assert ($window -ne [IntPtr]::Zero -and [Desk]::Owner($window) -eq $script:Utter.Id) 'the settings did not open in the first Utter'
  Pause-For 2500
  $null = Take-Shot $Shot
  [void][Desk]::PostMessage($window, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) # WM_CLOSE
  Pause-For 1500
  Assert (-not $script:Utter.HasExited) 'closing the settings closed Utter'
}

function New-Full {
  $f = [Windows.Forms.Form]::new()
  $f.Text = 'smoke-full'; $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'
  $f.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $f.BackColor = [Drawing.Color]::Yellow
  $f.Show(); $f.Activate()
  [void][Desk]::SetForegroundWindow($f.Handle)
  return $f
}

# ---------- The checks ----------

try {
  Check install {
    Assert (Test-Path $Installer) "no installer at $Installer"
    foreach ($dir in "$env:USERPROFILE\.claude", "$env:USERPROFILE\.codex", "$env:APPDATA\app.utter.desktop") {
      New-Item -ItemType Directory -Force $dir | Out-Null
    }
    $mine = '{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo mine"}]}]}}'
    [IO.File]::WriteAllText($Claude, $mine)
    [IO.File]::WriteAllText($Codex, $mine)
    [IO.File]::WriteAllText("$env:APPDATA\app.utter.desktop\settings.json",
      '{"onboarding_done":true,"autostart":false,"ui_language":"Ru","agents":{"claude_code":true,"codex":true}}')
    $setup = Start-Process $Installer '/S' -PassThru
    Assert ($setup.WaitForExit(180000)) 'the installer did not finish within 3 minutes'
    Assert ($setup.ExitCode -eq 0) "the installer's exit code is $($setup.ExitCode)"
    Assert (Test-Path $Uninstall) 'Windows does not list Utter among this user''s programs'
    $script:Dir = (Get-ItemProperty $Uninstall).InstallLocation.Trim('"')
    Assert $script:Dir.StartsWith($env:LOCALAPPDATA) "installed outside the user's folder: $script:Dir"
    foreach ($exe in 'utter.exe', 'utter-agent.exe') { Assert (Test-Path "$script:Dir\$exe") "$exe is not installed" }
    'this machine''s user is an administrator: that none is needed shows only in the place (the user''s own folder)'
  }

  if ($Results.install.result -eq 'pass') {
    Check start {
      # A very slow machine once took 56 s for this (run 46639885802): the note says how long.
      $from = Start-Utter 120
      $took = $script:StartSeconds
      Pause-For 10000
      Assert (-not $script:Utter.HasExited) 'Utter has exited'
      $log = Log-Since $from
      $name = if ($Build) { [regex]::Escape("($Build)") + ' starting' } else { 'Utter .* starting' }
      Assert ($log -match $name) 'the log does not name this build'
      Assert ($log -match 'system: Windows 1') 'the log does not name the system'
      Assert ($log -notmatch 'panic') 'the log has a panic'
      '{0}; ready {1:N1} s after its start' -f ([regex]::Match($log, 'system: .*')).Value.Trim(), $took
    }

    Check hooks {
      Assert ((Get-FileHash $Copy).Hash -eq (Get-FileHash "$script:Dir\utter-agent.exe").Hash) 'the lasting copy is not the installed helper'
      $claude = Get-Content -Raw $Claude | ConvertFrom-Json
      $stop = @($claude.hooks.Stop.hooks)
      Assert ($claude.model -eq 'opus' -and $stop.command -contains 'echo mine') 'the user''s own Claude settings are gone'
      $ours = @($stop | Where-Object { $_.command -eq $Copy })
      Assert ($ours.Count -eq 1 -and ($ours[0].args -join ' ') -eq 'claude Stop') 'Claude Code''s hook is not the lasting copy'
      $codex = @((Get-Content -Raw $Codex | ConvertFrom-Json).hooks.Stop.hooks)
      Assert ($codex.command -contains 'echo mine') 'the user''s own Codex hook is gone'
      $line = @($codex.command | Where-Object { $_ -like '*/.utter/bin/utter-agent.exe codex-hook Stop' })
      Assert ($line.Count -eq 1) "Codex's hook is missing: $($codex.command -join ' | ')"
      # And Codex's line itself works.
      $from = Log-Size
      $printed = '{"session_id":"line","cwd":"C:\\work\\shop"}' | & cmd.exe /d /c $line[0]
      Assert ($LASTEXITCODE -eq 0 -and "$printed".Trim() -eq '{}') "Codex's Stop hook: code $LASTEXITCODE, printed '$printed'"
      Wait-Log $from 'agent event source=Codex event="?Stop'
      End-Session 'line' 'codex-hook'
      $line[0]
    }

    Check events {
      Send-Work 'c1'
      $null = Send claude Notification @{ session_id = 'c1'; notification_type = 'idle_prompt'; message = 'secret-payload' }
      $printed = Send claude PermissionRequest @{ session_id = 'c1'; tool_name = 'AskUserQuestion'; tool_input = @{ question = 'secret-payload' } }
      Assert (-not $printed) "a question must be answered in Claude Code, but the helper printed '$printed'"
      $null = Send claude Stop @{ session_id = 'c1'; last_assistant_message = 'secret-payload' }
      End-Session 'c1'
      $plan = @(@{ step = 'Найти ошибку'; status = 'completed' }, @{ step = 'Исправить'; status = 'in_progress' })
      $null = Send codex-hook UserPromptSubmit @{ session_id = 'x1' }
      $null = Send codex-hook PostToolUse @{ session_id = 'x1'; tool_name = 'update_plan'; tool_input = @{ plan = $plan } }
      $null = Send codex-hook PreToolUse @{ session_id = 'x1'; tool_name = 'request_user_input'; tool_input = @{ question = 'secret-payload' } }
      $printed = Send codex-hook Stop @{ session_id = 'x1'; last_assistant_message = 'secret-payload' }
      Assert ($printed -eq '{}') "Codex's Stop printed '$printed'"
      End-Session 'x1' 'codex-hook'
    }

    Check permission_pending {
      $from = Log-Size
      $helper = Start-Helper claude PermissionRequest @{ session_id = 'p1'; tool_name = 'Bash'; tool_input = @{ command = 'echo secret-payload' } }
      Wait-Log $from 'agent asks for permission'
      Pause-For 1500
      Assert (-not $helper.HasExited) 'the helper did not wait for the answer'
      Stop-Process -Id $helper.Id -Force
      Wait-Log $from 'the agent stopped waiting' 5
      End-Session 'p1'
    }

    if ($Desktop -eq 'yes') {
      $script:Ready = $false
      Check shots {
        Start-Desktop
        $script:Ready = $true
        Assert-Closed (Take-Shot 'rest')
        Send-Work 's1'
        Mouse 220 18
        Pause-For 1800
        $bmp = Take-Shot 'list'
        Mouse-Away
        Assert-Open $bmp
        Pause-For 1500
        Assert-Closed (Take-Shot 'working')
        End-Session 's1'
        $cards = [ordered]@{
          waiting = { $null = Send claude Notification @{ session_id = 's2'; notification_type = 'idle_prompt'; message = 'x' } }
          asking  = { $null = Send claude PermissionRequest @{ session_id = 's2'; tool_name = 'AskUserQuestion'; tool_input = @{ } } }
          done    = { $null = Send claude Stop @{ session_id = 's2' } }
        }
        foreach ($name in $cards.Keys) {
          & $cards[$name]
          Pause-For 1500
          Assert-Open (Take-Shot $name)
          End-Session 's2'
        }
        $rule = @{ type = 'addRules'; behavior = 'allow'; destination = 'localSettings'; rules = @(@{ toolName = 'PowerShell'; ruleContent = 'npm run:*' }) }
        $helper = Start-Helper claude PermissionRequest @{
          session_id = 's3'; tool_name = 'PowerShell'; permission_suggestions = @($rule)
          tool_input = @{ command = 'npm run deploy -- --environment production --force' }
        }
        Pause-For 2000
        Assert-Open (Take-Shot 'permission')
        $null = Send claude SessionEnd @{ session_id = 's3' }
        Assert (-not (Finish-Helper $helper)) 'a session that ended must get no decision'
        Pause-For 1500
        Assert-Closed (Take-Shot 'rest-again')
        "window at $script:X, $script:Y"
      }

      if (-not $script:Ready) {
        foreach ($name in $OnDesktop | Where-Object { -not $Results[$_] }) {
          $Results[$name] = [ordered]@{ result = 'fail'; note = 'the desktop was not ready (see shots)' }
        }
      } else {
        Check click_through {
          Focus-Under
          $before = $script:Clicks
          Mouse 220 18
          Assert ([Desk]::Click() -eq 2) 'the click was not sent'
          Mouse-Away
          Pause-For 500
          Assert ($script:Clicks -eq $before + 1) "the window under the capsule got $($script:Clicks - $before) clicks, not 1"
        }

        Check hover {
          Focus-Under
          Pause-For 800
          # Passing over the capsule on the way to a tab, at different moments of Utter's look.
          $from = Log-Size
          for ($i = 1; $i -le 8; $i++) {
            Mouse 220 18
            [Threading.Thread]::Sleep(80)
            Mouse-Away
            Pause-For (500 + 13 * $i)
          }
          Assert ((Log-Since $from) -notmatch 'agents hover over=true') 'a short pass opened the island'
          Assert-Closed (Take-Shot 'hover-short')
          $from = Log-Size
          Mouse 220 18
          Pause-For 700
          Wait-Log $from 'agents hover over=true' 2
          Pause-For 800
          Assert-Open (Take-Shot 'hover-open')
          # Inside the open island, far from the capsule: it stays.
          Mouse 40 60
          Pause-For 700
          Assert ((Log-Since $from) -notmatch 'agents hover over=false') 'the island closed under the pointer'
          Mouse-Away
          Wait-Log $from 'agents hover over=false' 2
          Pause-For 1500
          Assert-Closed (Take-Shot 'hover-left')
        }

        # How long the island waits: from the pointer's arrival until Utter opens it (its log has
        # the same clock) and until it is seen to grow. Promised to the user: about 0.15-0.25 s;
        # required: 0.3 s at most, this machine may be slow. What is seen is only written down.
        Check hover_time {
          Focus-Under
          $opened = @(); $seen = @()
          $point = [Drawing.Bitmap]::new(1, 1)
          $g = [Drawing.Graphics]::FromImage($point)
          for ($i = 1; $i -le 8; $i++) {
            Mouse-Away
            Pause-For (1800 + 13 * $i)
            $from = Log-Size
            $at = [DateTime]::UtcNow
            Mouse 220 18
            $grown = $null
            while (-not $grown -and ([DateTime]::UtcNow - $at).TotalMilliseconds -lt 2000) {
              # Just under the closed capsule.
              $g.CopyFromScreen($script:X + 220, $script:Y + 44, 0, 0, $point.Size)
              if ($point.GetPixel(0, 0).R -lt 110) { $grown = [DateTime]::UtcNow }
            }
            Assert $grown 'the island did not grow within 2 s'
            Wait-Log $from 'agents hover over=true' 2
            $line = [regex]::Match((Log-Since $from), '(\S+Z)\s+INFO \S+ agents hover over=true')
            Assert $line.Success 'the log line has no time'
            $logged = [DateTimeOffset]::Parse($line.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture).UtcDateTime
            $opened += ($logged - $at).TotalMilliseconds
            $seen += ($grown - $at).TotalMilliseconds
          }
          Mouse-Away
          Pause-For 1500
          $g.Dispose(); $point.Dispose()
          $opened = @($opened | Sort-Object); $seen = @($seen | Sort-Object)
          $note = '8 times: Utter opens it after {0:N0}-{1:N0} ms (median {2:N0}), it is seen to grow after {3:N0}-{4:N0} ms (median {5:N0})' -f `
            $opened[0], $opened[-1], $opened[4], $seen[0], $seen[-1], $seen[4]
          Assert ($opened[-1] -le 300) $note
          $note
        }

        Check allow { Test-Allow 'a1' 'allow' }

        # A click soon after the pointer has come to a button, at different moments of Utter's
        # look at the pointer. Nobody clicks sooner than 50 ms after reaching a button; a click
        # with no pause at all (a touch is like it) is only counted, not required.
        Check quick_click {
          Focus-Under
          $helper = Start-Helper claude PermissionRequest @{ session_id = 'q0'; tool_name = 'PowerShell'; tool_input = @{ command = 'npm run build' } }
          Pause-For 2000
          $at = Find-Button (Take-Shot 'quick-click')
          $null = Send claude SessionEnd @{ session_id = 'q0' }
          $null = Finish-Helper $helper
          $tries = 8; $through = @{}; $answered = @{}
          foreach ($pause in 50, 0) {
            $through[$pause] = 0; $answered[$pause] = 0
            for ($i = 1; $i -le $tries; $i++) {
              Pause-For 1200
              $id = "q$pause-$i"
              $helper = Start-Helper claude PermissionRequest @{ session_id = $id; tool_name = 'PowerShell'; tool_input = @{ command = 'npm run build' } }
              Pause-For (1800 + 13 * $i)
              $clicks = $script:Clicks
              Mouse $at[0] $at[1]
              if ($pause) { [Threading.Thread]::Sleep($pause) }
              Assert ([Desk]::Click() -eq 2) 'the click was not sent'
              Pause-For 600
              $through[$pause] += $script:Clicks - $clicks
              if ($helper.HasExited) { $answered[$pause]++ }
              Mouse-Away
              $null = Send claude SessionEnd @{ session_id = $id }
              $null = Finish-Helper $helper
            }
          }
          $note = (50, 0 | ForEach-Object { "after $_ ms: $($answered[$_]) of $tries answered, $($through[$_]) went underneath" }) -join '; '
          Assert ($through[50] -eq 0 -and $answered[50] -eq $tries) $note
          $note
        }

        Check open {
          # The helper's parent is this script, so «Открыть» must bring its test window forward
          # from behind another program's.
          $code = "Add-Type -AssemblyName System.Windows.Forms; `$f = New-Object Windows.Forms.Form; `$f.Text = 'smoke-other'; " +
            "`$f.StartPosition = 'Manual'; `$f.Left = 300; `$f.Top = 300; `$f.TopMost = `$true; [Windows.Forms.Application]::Run(`$f)"
          # No console, but not `-WindowStyle Hidden`: that would hide the program's first window too.
          $info = [Diagnostics.ProcessStartInfo]::new('powershell.exe')
          foreach ($arg in '-NoProfile', '-STA', '-EncodedCommand', [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))) { $info.ArgumentList.Add($arg) }
          $info.UseShellExecute = $false; $info.CreateNoWindow = $true
          $other = [Diagnostics.Process]::Start($info)
          $script:Children += $other
          try {
            $window = [IntPtr]::Zero
            for ($i = 0; $i -lt 200 -and $window -eq [IntPtr]::Zero; $i++) { Pause-For 100; $window = [Desk]::Find('smoke-other') }
            Assert ($window -ne [IntPtr]::Zero) 'the other program''s window did not open'
            Pause-For 800
            Click-At 400 450
            Pause-For 400
            $front = [Desk]::GetForegroundWindow()
            Assert ($front -eq $window) "the other window is not active, but '$([Desk]::Title($front))' is"
            $null = Send claude Stop @{ session_id = 'o1' }
            Pause-For 1200
            $at = Find-Button (Take-Shot 'open-before')
            $from = Log-Size
            Mouse $at[0] $at[1]
            Pause-For 500
            Assert ([Desk]::GetForegroundWindow() -eq $window) 'the other window lost the focus before the click'
            Assert ([Desk]::Click() -eq 2) 'the click was not sent'
            Wait-Log $from 'agent window opened|no window for the agent session' 5
            Pause-For 700
            Mouse-Away
            $null = Take-Shot 'open-after'
            $said = ([regex]::Match((Log-Since $from), '(agent window opened|no window for).*')).Value.Trim()
            $front = [Desk]::GetForegroundWindow()
            Assert ($front -eq $script:Under.Handle) "'$([Desk]::Title($front))' is in front; Utter: $said"
            Assert ($said -match 'outcome=Front') "Utter: $said"
            $said
          } finally {
            if (-not $other.HasExited) { Stop-Process -Id $other.Id -Force }
            End-Session 'o1'
          }
        }

        Check fullscreen {
          Focus-Under
          $f = New-Full
          try {
            Pause-For 4500
            Assert ([Desk]::GetForegroundWindow() -eq $f.Handle) 'the full-screen window is not active'
            Assert-Pixel (Take-Shot 'full-hidden') 220 18 'ffffff00' 'the place of the capsule'
            $null = Send claude Notification @{ session_id = 'f1'; notification_type = 'idle_prompt'; message = 'x' }
            Pause-For 1800
            Assert-Open (Take-Shot 'full-card') 'ffffff00'
            Assert ([Desk]::GetForegroundWindow() -eq $f.Handle) 'the card took the focus'
            End-Session 'f1'
            Pause-For 1500
            Assert-Pixel (Take-Shot 'full-after-card') 220 18 'ffffff00' 'the place of the capsule after the card'
          } finally { $f.Close(); $f.Dispose() }
          Focus-Under
          Pause-For 4500
          Assert-Closed (Take-Shot 'full-left')
        }

        # The card is there first: it must stay when the resting island goes.
        Check card_then_fullscreen {
          Focus-Under
          $helper = Start-Helper claude PermissionRequest @{ session_id = 'f2'; tool_name = 'PowerShell'; tool_input = @{ command = 'npm run build' } }
          Pause-For 1500
          $f = New-Full
          try {
            Pause-For 5000
            Assert ([Desk]::GetForegroundWindow() -eq $f.Handle) 'the full-screen window is not active'
            Assert (-not $helper.HasExited) 'the request has ended too early'
            Assert-Open (Take-Shot 'card-then-full') 'ffffff00'
          } finally {
            $f.Close(); $f.Dispose()
            $null = Send claude SessionEnd @{ session_id = 'f2' }
            $null = Finish-Helper $helper
          }
          Pause-For 4500
        }

        # Windows' «Text size» (not the display's scale) makes the page larger by itself.
        Check text_size {
          $key = 'HKCU:\Software\Microsoft\Accessibility'
          try {
            New-Item -Force $key | Out-Null
            Set-ItemProperty $key TextScaleFactor 125 -Type DWord
            Stop-Utter
            $null = Start-Utter
            Focus-Under
            Pause-For 5000
            $rest = Take-Shot 'text-125-rest'
            Open-Settings 'text-125-settings'
            Read-Place 1.25
            Assert-Closed $rest
            Test-Allow 't1' 'text-125-card'
          } finally {
            Remove-ItemProperty $key TextScaleFactor
            $script:K = 1.0
            Stop-Utter
            $null = Start-Utter
            Pause-For 2000
          }
        }
      }
    } else {
      foreach ($name in $OnDesktop) { $Results[$name] = [ordered]@{ result = 'not_checked'; note = "desktop: $Desktop" } }
    }

    Check second_start {
      Open-Settings 'settings'
      $null = Send claude UserPromptSubmit @{ session_id = 'r1' }
      End-Session 'r1'
    }

    Check restart {
      $before = (Get-Content -Raw $Claude) + (Get-Content -Raw $Codex)
      Stop-Utter
      $null = Start-Utter
      Assert (((Get-Content -Raw $Claude) + (Get-Content -Raw $Codex)) -eq $before) 'the hooks changed'
      $null = Send claude UserPromptSubmit @{ session_id = 'r2' }
      End-Session 'r2'
    }

    if ($script:Forms) { Mouse-Away; $script:Under.Close(); $script:Under.Dispose(); $script:Forms = $false }

    Check idle {
      Start-Sleep -Seconds 10
      $cpu = @{}
      foreach ($p in Utter-Tree) { $cpu[$p.Id] = $p.TotalProcessorTime.TotalSeconds }
      $start = [DateTime]::UtcNow
      Start-Sleep -Seconds 60
      $used = 0; $private = 0; $working = 0; $count = 0; $own = 0
      foreach ($p in Utter-Tree) {
        if (-not $cpu.ContainsKey($p.Id)) { continue }
        $count++
        $spent = $p.TotalProcessorTime.TotalSeconds - $cpu[$p.Id]
        $used += $spent
        if ($p.Id -eq $script:Utter.Id) { $own = $spent }
        $private += $p.PrivateMemorySize64; $working += $p.WorkingSet64
      }
      Assert ($count -ge 2) "only $count process: no WebView2 beside Utter"
      $seconds = ([DateTime]::UtcNow - $start).TotalSeconds
      '{0:N2} % of one core (Utter itself {1:N2} %), {2} processes, private memory {3:N0} MB, working sets together {4:N0} MB (shared pages counted more than once)' -f `
        (100 * $used / $seconds), (100 * $own / $seconds), $count, ($private / 1MB), ($working / 1MB)
    }

    Check uninstall {
      Assert (-not $script:Utter.HasExited) 'Utter has exited by itself'
      Stop-Utter
      $command = (Get-ItemProperty $Uninstall).UninstallString.Trim('"')
      $null = Start-Process $command '/S' -PassThru
      # The uninstaller goes on in a copy of itself: wait for what it does.
      for ($i = 0; $i -lt 120 -and ((Test-Path "$script:Dir\utter.exe") -or (Test-Path $Uninstall)); $i++) { Start-Sleep -Milliseconds 500 }
      foreach ($exe in 'utter.exe', 'utter-agent.exe') { Assert (-not (Test-Path "$script:Dir\$exe")) "$exe is still there" }
      Assert (-not (Test-Path $Uninstall)) 'Windows still lists Utter'
      Assert (Test-Path $Copy) 'the lasting copy is gone: the hooks would fail'
      $printed = Finish-Helper (Start-Helper claude Stop @{ session_id = 'u1'; last_assistant_message = 'secret-payload' })
      Assert (-not $printed) "without Utter the helper printed '$printed'"
      Assert ((Read-Shared $Log) -match 'agent event') 'there is no log to look for the events in'
      $secret = @($Log, "$Logs\utter-agent.log" | Where-Object { (Read-Shared $_) -match 'secret-payload' })
      Assert ($secret.Count -eq 0) "what an event carries is in: $($secret -join ', ')"
      Assert ((Read-Shared $Log) -notmatch 'panic') 'the log has a panic'
    }
  }
} finally {
  foreach ($p in @($script:Children) + $script:Utter) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  }
  New-Item -ItemType Directory -Force "$Out\files" | Out-Null
  foreach ($file in $Log, "$Logs\utter-agent.log", $Claude, $Codex) {
    if (Test-Path $file) { [IO.File]::WriteAllText("$Out\files\$(Split-Path -Leaf $file)", (Read-Shared $file)) }
  }
  foreach ($name in $Always + $OnDesktop) {
    if (-not $Results.Contains($name)) {
      $Results[$name] = [ordered]@{ result = 'fail'; note = 'not reached' }
    }
  }
  [IO.File]::WriteAllText("$Out\results.json", ($Results | ConvertTo-Json -Depth 5))
}

$bad = @($Results.Keys | Where-Object {
    $r = $Results[$_].result
    $r -eq 'fail' -or ($r -eq 'not_checked' -and ($Desktop -eq 'yes' -or $_ -notin $OnDesktop))
  })
Write-Host "`nchecked: $($Results.Count), bad: $($bad -join ', ')"
if ($bad.Count) { exit 1 }
exit 0
