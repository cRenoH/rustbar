Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc f, IntPtr l);
public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
'@

function CheckBars {
  $cnt = 0
  $vis = 0
  $cb = [W.U+EnumWindowsProc]{
    param($h,$l)
    $sb = New-Object System.Text.StringBuilder 256
    [void][W.U]::GetClassName($h, $sb, 256)
    if ($sb.ToString() -eq 'RustBarClass') {
      $script:cnt++
      if ([W.U]::IsWindowVisible($h)) { $script:vis++ }
    }
    return $true
  }
  [void][W.U]::EnumWindows($cb, [IntPtr]::Zero)
  return "$cnt bars, $vis visible"
}

Write-Output ("before: " + (CheckBars))

$p = [System.Windows.Forms.Screen]::PrimaryScreen
$f = New-Object System.Windows.Forms.Form
$f.StartPosition = 'Manual'
$f.Location = New-Object System.Drawing.Point $p.Bounds.Left, $p.Bounds.Top
$f.Size = New-Object System.Drawing.Size $p.Bounds.Width, $p.Bounds.Height
$f.FormBorderStyle = 'None'
$f.TopMost = $true
$f.BackColor = [System.Drawing.Color]::Black
$f.ShowInTaskbar = $false
$f.Show()
[void][W.U]::SetForegroundWindow($f.Handle)

Start-Sleep -Seconds 2
Write-Output ("t+2s (after TIMER_REFRESH): " + (CheckBars))

Start-Sleep -Seconds 12
$f.Close()
Start-Sleep -Seconds 2
Write-Output ("after close+2s: " + (CheckBars))
