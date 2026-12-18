Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc f, IntPtr l);
public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool attach);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
[DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
'@

function Bars {
  $sb2 = New-Object System.Collections.ArrayList
  $cb = [W.U+EnumWindowsProc]{
    param($h,$l)
    $s = New-Object System.Text.StringBuilder 256
    [void][W.U]::GetClassName($h, $s, 256)
    if ($s.ToString() -eq 'RustBarClass') { [void]$sb2.Add([W.U]::IsWindowVisible($h)) }
    return $true
  }
  [void][W.U]::EnumWindows($cb, [IntPtr]::Zero)
  return ($sb2 -join ',')
}

function WorkArea {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen
  return "top=$($s.WorkingArea.Top) h=$($s.WorkingArea.Height)"
}

function ForceForeground([IntPtr]$h) {
  $fg = [W.U]::GetForegroundWindow()
  $fgPid = 0
  $fgThread = [W.U]::GetWindowThreadProcessId($fg, [ref]$fgPid)
  $me = [W.U]::GetCurrentThreadId()
  [void][W.U]::AttachThreadInput($fgThread, $me, $true)
  [void][W.U]::SetForegroundWindow($h)
  [void][W.U]::AttachThreadInput($fgThread, $me, $false)
}

Write-Output ("start      bars=[$(Bars)] work: $(WorkArea)")

$p = [System.Windows.Forms.Screen]::PrimaryScreen
$f = New-Object System.Windows.Forms.Form
$f.StartPosition = 'Manual'
$f.Location = New-Object System.Drawing.Point 0, 0
$f.Size = New-Object System.Drawing.Size $p.Bounds.Width, $p.Bounds.Height
$f.FormBorderStyle = 'None'
$f.TopMost = $true
$f.BackColor = [System.Drawing.Color]::Black
$f.ShowInTaskbar = $false
$f.Show()
ForceForeground($f.Handle)

Start-Sleep -Seconds 3
Write-Output ("fullscreen bars=[$(Bars)] work: $(WorkArea)  fg=$([W.U]::GetForegroundWindow().ToInt32())")

Start-Sleep -Seconds 6
$f.Close()
Start-Sleep -Seconds 3
Write-Output ("restored   bars=[$(Bars)] work: $(WorkArea)")

# maximize a normal window: it must start BELOW the reserved strip
$t = New-Object System.Windows.Forms.Form
$t.Text = 'maximize-test'
$t.WindowState = 'Maximized'
$t.Show()
Start-Sleep -Milliseconds 700
$r = $t.Bounds
Write-Output ("maximized  workarea.height=" + [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea.Height + "  form.top=" + $t.Top + " (screen coords top must be >= 32 in visible area)")
$t.Close()
