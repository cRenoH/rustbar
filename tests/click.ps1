Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wp, IntPtr lp);
public struct RECT { public int L,T,R,B; }
'@

$x = [int]$args[0]
$y = [int]$args[1]
$cls = 'RustBarClass'

$bars = New-Object System.Collections.ArrayList
$cb = [W.U+EnumWindowsProc]{
  param($h,$l)
  $sb = New-Object System.Text.StringBuilder 256
  [void][W.U]::GetClassName($h, $sb, 256)
  if ($sb.ToString() -eq $cls) {
    $r = New-Object W.U+RECT
    [void][W.U]::GetWindowRect($h, [ref]$r)
    [void]$bars.Add([pscustomobject]@{ H=$h; X=$r.L })
  }
  return $true
}
[void][W.U]::EnumWindows($cb, [IntPtr]::Zero)

$target = $bars | Where-Object { $_.X -eq 0 } | Select-Object -First 1
if (-not $target) { $target = $bars | Select-Object -First 1 }
if (-not $target) { Write-Output 'NO BAR WINDOW'; exit 1 }

$lp = [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))
[void][W.U]::PostMessage([IntPtr]$target.H, 0x0201, [IntPtr]1, $lp)
[void][W.U]::PostMessage([IntPtr]$target.H, 0x0202, [IntPtr]0, $lp)
Write-Output ("clicked {0},{1} on hwnd {2}" -f $x, $y, $target.H)
