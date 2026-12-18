Add-Type -AssemblyName System.Drawing
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder lpClassName, int nMaxCount);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wp, IntPtr lp);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr child, string cls, string win);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SetWindowText(IntPtr hWnd, string text);
[DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr hWnd);
[DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wp, IntPtr lp);
public struct RECT { public int L,T,R,B; }
'@

function FindByClass([string]$cls) {
  $list = New-Object System.Collections.ArrayList
  $cb = [W.U+EnumWindowsProc]{
    param($h,$l)
    $sb = New-Object System.Text.StringBuilder 256
    [void][W.U]::GetClassName($h, $sb, 256)
    if ($sb.ToString() -eq $cls) { [void]$list.Add($h) }
    return $true
  }
  [void][W.U]::EnumWindows($cb, [IntPtr]::Zero)
  return $list
}

function Shot([int]$x, [int]$y, [int]$w, [int]$h, [string]$path) {
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
  Write-Output "saved $path"
}

function Click([IntPtr]$hwnd, [int]$x, [int]$y) {
  $lp = [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))
  [void][W.U]::PostMessage($hwnd, 0x0201, [IntPtr]1, $lp)
  [void][W.U]::PostMessage($hwnd, 0x0202, [IntPtr]0, $lp)
}

$bars = FindByClass 'RustBarClass'
Write-Output ("bars: {0}" -f (($bars | ForEach-Object { $_ }) -join ','))

# primary bar: clock widget lives at x 8..176, notepad at 180..280
$primary = $bars | Where-Object {
  $r = New-Object W.U+RECT; [void][W.U]::GetWindowRect($_, [ref]$r); $r.L -eq 0
}
Write-Output "primary bar: $primary"

Click $primary 90 16
Start-Sleep -Milliseconds 1200

$cal = FindByClass 'RustBarCalendar'
Write-Output ("calendar windows: {0}" -f $cal.Count)
if ($cal.Count -gt 0) {
  $r = New-Object W.U+RECT
  [void][W.U]::GetWindowRect($cal[0], [ref]$r)
  Write-Output ("calendar rect: {0},{1} {2}x{3} visible={4}" -f $r.L, $r.T, ($r.R-$r.L), ($r.B-$r.T), [W.U]::IsWindowVisible($cal[0]))
  Shot $r.L $r.T ($r.R-$r.L) ($r.B-$r.T) 'D:\rustbar\tests\calendar.png'
}

Click $primary 230 16
Start-Sleep -Milliseconds 1200

$note = FindByClass 'RustBarNotepad'
Write-Output ("notepad windows: {0}" -f $note.Count)
if ($note.Count -gt 0) {
  $r = New-Object W.U+RECT
  [void][W.U]::GetWindowRect($note[0], [ref]$r)
  Write-Output ("notepad rect: {0},{1} {2}x{3} visible={4}" -f $r.L, $r.T, ($r.R-$r.L), ($r.B-$r.T), [W.U]::IsWindowVisible($note[0]))
  $edit = [W.U]::FindWindowEx($note[0], [IntPtr]::Zero, 'EDIT', $null)
  Write-Output "edit child: $edit"
  if ($edit -ne [IntPtr]::Zero) {
    [void][W.U]::SetWindowText($edit, "Belanja: kopi, gula`r`nReview bab 4 skripsi`r`nCek libur 25 Des")
    Write-Output "text set"
  }
  Shot $r.L $r.T ($r.R-$r.L) ($r.B-$r.T) 'D:\rustbar\tests\notepad.png'
  Start-Sleep -Seconds 4   # autosave timer is 3 s
  Write-Output ("notes.txt: " + (Get-Content "$env:APPDATA\rustbar\notes.txt" -Raw -ErrorAction SilentlyContinue))
}
