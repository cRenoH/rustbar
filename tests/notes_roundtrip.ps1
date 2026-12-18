Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type -Namespace W -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wp, IntPtr lp);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr child, string cls, string win);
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

function Click([IntPtr]$hwnd, [int]$x, [int]$y) {
  $lp = [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))
  [void][W.U]::PostMessage($hwnd, 0x0201, [IntPtr]1, $lp)
  [void][W.U]::PostMessage($hwnd, 0x0202, [IntPtr]0, $lp)
}

function Shot([int]$x, [int]$y, [int]$w, [int]$h, [string]$path) {
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

# start from a clean note file
Remove-Item "$env:APPDATA\rustbar\notes.txt" -ErrorAction SilentlyContinue

$bars = FindByClass 'RustBarClass'
$primary = $bars | Where-Object {
  $r = New-Object W.U+RECT; [void][W.U]::GetWindowRect($_, [ref]$r); $r.L -eq 0
}

Click $primary 230 16
Start-Sleep -Milliseconds 1200

$note = FindByClass 'RustBarNotepad'
if ($note.Count -eq 0) { Write-Output 'FAIL: no notepad window'; exit 1 }
$hwnd = $note[0]
$edit = [W.U]::FindWindowEx($hwnd, [IntPtr]::Zero, 'EDIT', $null)
Write-Output "notepad hwnd=$hwnd edit=$edit"

$fg = [W.U]::GetForegroundWindow()
Write-Output "foreground=$fg (notepad=$hwnd)"

# type like a user: keys go to the focused EDIT (show_notepad calls SetFocus)
[System.Windows.Forms.SendKeys]::SendWait("Belanja: kopi, gula{ENTER}Review bab 4 skripsi{ENTER}Cek libur 25 Des")
Start-Sleep -Seconds 1

$sb = New-Object System.Text.StringBuilder 512
[void][W.U]::GetWindowText($edit, $sb, 512)
Write-Output ("edit text: '" + $sb.ToString().Replace("`r`n", ' / ') + "'")

$r = New-Object W.U+RECT
[void][W.U]::GetWindowRect($hwnd, [ref]$r)
Shot $r.L $r.T ($r.R-$r.L) ($r.B-$r.T) 'D:\rustbar\tests\notepad.png'

Start-Sleep -Seconds 4   # autosave timer is 3 s
Write-Output ("notes.txt after typing: " + ((Get-Content "$env:APPDATA\rustbar\notes.txt" -Raw -ErrorAction SilentlyContinue) -replace "`r`n", ' / '))

# close and reopen: text must come back from disk
Click $primary 230 16
Start-Sleep -Milliseconds 900
Click $primary 230 16
Start-Sleep -Milliseconds 1200
$note2 = FindByClass 'RustBarNotepad'
if ($note2.Count -eq 0) { Write-Output 'FAIL: reopen failed'; exit 1 }
$edit2 = [W.U]::FindWindowEx($note2[0], [IntPtr]::Zero, 'EDIT', $null)
$sb2 = New-Object System.Text.StringBuilder 512
[void][W.U]::GetWindowText($edit2, $sb2, 512)
Write-Output ("after reopen: '" + $sb2.ToString().Replace("`r`n", ' / ') + "'")
