Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder lpClassName, int nMaxCount);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
public struct RECT { public int L,T,R,B; }
'@

function Bars() {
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
  return $list
}

function Report($tag) {
  $b = Bars
  Write-Output ("{0}: {1}" -f $tag, (($b | ForEach-Object { "mon@$($_.X) visible=$($_.Visible)" }) -join ' | '))
}

function FgInfo() {
  $h = [W.U]::GetForegroundWindow()
  $sb = New-Object System.Text.StringBuilder 256
  [void][W.U]::GetClassName($h, $sb, 256)
  $r = New-Object W.U+RECT
  [void][W.U]::GetWindowRect($h, [ref]$r)
  Write-Output ("foreground: class='{0}' rect={1},{2}..{3},{4}" -f $sb.ToString(), $r.L, $r.T, $r.R, $r.B)
}

Report 'before    '

$edge = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
$prof = Join-Path $env:TEMP "edgefs"
$args = @(
  "--app=about:blank",
  "--start-fullscreen",
  "--window-position=-1440,209",
  "--window-size=1440,900",
  "--user-data-dir=$prof",
  "--no-first-run",
  "--no-default-browser-check"
)
$p = Start-Process -FilePath $edge -ArgumentList $args -PassThru
Start-Sleep -Seconds 5
Report 'fullscreen'
FgInfo

Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Get-Process msedge -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -eq '' -and $_.Path -like '*Edge*' } | Out-Null
Start-Sleep -Seconds 3
Report 'after     '
