# Draws a plain grey block sheet with the agreed layout, for building before the real art arrives.
Add-Type -AssemblyName System.Drawing
$out = Join-Path $PSScriptRoot '..\placeholder'
$names = 'idle','walk','run','stopwatch','megaphone','whip','airhorn','coffee','celebrate'
$bmp = New-Object System.Drawing.Bitmap 416,720
$g = [System.Drawing.Graphics]::FromImage($bmp); $g.Clear([System.Drawing.Color]::Transparent)
$body = [System.Drawing.Brushes]::Gray; $tool = [System.Drawing.Brushes]::DimGray
$anims = [ordered]@{}
for ($r = 0; $r -lt 9; $r++) {
  for ($f = 0; $f -lt 4; $f++) {
    $x = $f * 104; $y = $r * 80; $up = $f % 2
    $g.FillRectangle($body, $x + 30, $y + 26 - $up, 20, 50 + $up)
    $reach = switch ($names[$r]) { 'whip' { 0,10,48,20 } 'coffee' { 6,14,44,14 } 'megaphone' { 14,16,18,16 } 'airhorn' { 12,14,16,14 } 'stopwatch' { 8,8,8,8 } default { 0,0,0,0 } }
    if ($reach[$f]) { $g.FillRectangle($tool, $x + 50, $y + 46, $reach[$f], 3) }
  }
  $anims[$names[$r]] = [ordered]@{ row = $r; frames = 4; frameMs = 140 }
}
$g.Dispose(); $bmp.Save((Join-Path $out 'deadline-sheet.png')); $bmp.Dispose()
$enc = New-Object System.Text.UTF8Encoding $false
$j = [ordered]@{ frameWidth = 104; frameHeight = 80; feetY = 76; facing = 'right'; bodyCenterX = 40; animations = $anims } | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path $out 'deadline-sheet.json'), $j, $enc)
$p = [ordered]@{}; foreach ($n in 'stopwatch','megaphone','airhorn','whip','coffee','started','finished','waiting','failed') { $p[$n] = @("Placeholder: $n 1", "Placeholder: $n 2") }
[IO.File]::WriteAllText((Join-Path $out 'phrases.json'), ($p | ConvertTo-Json), $enc)