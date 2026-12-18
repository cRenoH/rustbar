Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

function RedMetric {
  # count bright-red pixels in the visualizer area of the volume widget
  $bmp = New-Object System.Drawing.Bitmap 96, 26
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen(1222, 3, 0, 0, $bmp.Size)
  $n = 0
  for ($y = 0; $y -lt 26; $y++) {
    for ($x = 0; $x -lt 96; $x++) {
      $c = $bmp.GetPixel($x, $y)
      if ($c.R -gt 110 -and $c.R -gt ($c.G + 40)) { $n++ }
    }
  }
  $g.Dispose(); $bmp.Dispose()
  return $n
}

Write-Output ("silent red pixels: " + (RedMetric))
Start-Sleep -Milliseconds 600
Write-Output ("silent red pixels: " + (RedMetric))

$player = New-Object System.Media.SoundPlayer 'C:\Windows\Media\Alarm01.wav'
$player.PlayLooping()

$max = 0
$peakShot = $false
for ($i = 0; $i -lt 20; $i++) {
  Start-Sleep -Milliseconds 150
  $m = RedMetric
  if ($m -gt $max) { $max = $m }
  if (-not $peakShot -and $m -gt 200) {
    $bmp = New-Object System.Drawing.Bitmap 1366, 32
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size)
    $bmp.Save('D:\rustbar\tests\vis_playing.png', [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    $peakShot = $true
  }
}
$player.Stop()

Write-Output ("max red pixels while playing: $max")
Start-Sleep -Milliseconds 1500
Write-Output ("after stop: " + (RedMetric))
