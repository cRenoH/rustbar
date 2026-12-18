Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc f, IntPtr l);
public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
public struct RECT { public int L,T,R,B; }
'@

function Report {
  $list = New-Object System.Collections.ArrayList
  $cb = [W.U+EnumWindowsProc]{
    param($h,$l)
    $sb = New-Object System.Text.StringBuilder 256
    [void][W.U]::GetClassName($h, $sb, 256)
    if ($sb.ToString() -eq 'RustBarClass') { [void]$list.Add($h) }
    return $true
  }
  [void][W.U]::EnumWindows($cb, [IntPtr]::Zero)
  
  $report = @()
  foreach ($h in $list) {
    $r = New-Object W.U+RECT
    [void][W.U]::GetWindowRect($h, [ref]$r)
    $vis = [W.U]::IsWindowVisible($h)
    $report += "mon@$($r.L) visible=$vis"
  }
  Write-Output ($report -join ' | ')
}

$primary = [System.Windows.Forms.Screen]::PrimaryScreen
Write-Output ("primary: Left=" + $primary.Bounds.Left + " Top=" + $primary.Bounds.Top + " W=" + $primary.Bounds.Width + " H=" + $primary.Bounds.Height)

Write-Output ("before    : " + (Report))

# fullscreen Form on PRIMARY monitor: cover entire primary screen
$form = New-Object System.Windows.Forms.Form
$form.StartPosition = 'Manual'
$form.Location = New-Object System.Drawing.Point $primary.Bounds.Left, $primary.Bounds.Top
$form.Size = New-Object System.Drawing.Size $primary.Bounds.Width, $primary.Bounds.Height
$form.FormBorderStyle = 'None'
$form.TopMost = $true
$form.BackColor = [System.Drawing.Color]::Black
$form.ShowInTaskbar = $false
$form.Show()
[void][W.U]::SetForegroundWindow($form.Handle)

Start-Sleep -Milliseconds 1500
Write-Output ("fullscreen: " + (Report))

$fg = [W.U]::GetForegroundWindow()
$sb2 = New-Object System.Text.StringBuilder 256
[void][W.U]::GetClassName($fg, $sb2, 256)
$r2 = New-Object W.U+RECT
[void][W.U]::GetWindowRect($fg, [ref]$r2)
Write-Output ("foreground: class='" + $sb2.ToString() + "' rect=$($r2.L),$($r2.T)..$($r2.R),$($r2.B)")

Start-Sleep -Seconds 15
$form.Close()
Start-Sleep -Milliseconds 1000
Write-Output ("after     : " + (Report))
