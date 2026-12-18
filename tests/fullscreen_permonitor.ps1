Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder lpClassName, int nMaxCount);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, System.UIntPtr extra);
public struct RECT { public int L,T,R,B; }
'@

function Report($tag) {
  $list = New-Object System.Collections.ArrayList
  $cb = [W.U+EnumWindowsProc]{
    param($h,$l)
    $sb = New-Object System.Text.StringBuilder 256
    [void][W.U]::GetClassName($h, $sb, 256)
    if ($sb.ToString() -eq 'RustBarClass') {
      $r = New-Object W.U+RECT
      [void][W.U]::GetWindowRect($h, [ref]$r)
      [void]$list.Add([pscustomobject]@{ X=$r.L; W=$r.R-$r.L; Visible=[W.U]::IsWindowVisible($h) })
    }
    return $true
  }
  [void][W.U]::EnumWindows($cb, [IntPtr]::Zero)
  Write-Output ("{0}: {1}" -f $tag, (($list | ForEach-Object { "mon@$($_.X) visible=$($_.Visible)" }) -join ' | '))
}

function FgInfo() {
  $h = [W.U]::GetForegroundWindow()
  $sb = New-Object System.Text.StringBuilder 256
  [void][W.U]::GetClassName($h, $sb, 256)
  $r = New-Object W.U+RECT
  [void][W.U]::GetWindowRect($h, [ref]$r)
  Write-Output ("foreground: class='{0}' rect={1},{2}..{3},{4}" -f $sb.ToString(), $r.L, $r.T, $r.R, $r.B)
}

$sec = [System.Windows.Forms.Screen]::AllScreens | Where-Object { -not $_.Primary } | Select-Object -First 1
$b = $sec.Bounds
Write-Output ("secondary: {0}" -f $b)

Report 'before    '

$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'
$f.StartPosition = 'Manual'
$f.Bounds = $b
$f.TopMost = $true
$f.ShowInTaskbar = $false
$f.BackColor = [System.Drawing.Color]::Black
$f.Show()
[System.Windows.Forms.Application]::DoEvents()

# a real click is what actually grants the window foreground rights
[void][W.U]::SetCursorPos($b.X + [int]($b.Width/2), $b.Y + [int]($b.Height/2))
Start-Sleep -Milliseconds 200
[W.U]::mouse_event(0x0002, 0, 0, 0, [System.UIntPtr]::Zero)
[W.U]::mouse_event(0x0004, 0, 0, 0, [System.UIntPtr]::Zero)

$sw = [Diagnostics.Stopwatch]::StartNew()
$reported = $false
while ($sw.Elapsed.TotalSeconds -lt 4) {
  [System.Windows.Forms.Application]::DoEvents()
  Start-Sleep -Milliseconds 80
  if (-not $reported -and $sw.Elapsed.TotalSeconds -gt 1.6) { Report 'fullscreen'; FgInfo; $reported = $true }
}
$f.Close()

$sw.Restart()
while ($sw.Elapsed.TotalSeconds -lt 3) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 80 }
Report 'after     '
