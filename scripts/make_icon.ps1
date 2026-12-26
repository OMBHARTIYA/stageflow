# Draws the program's icon (scripts/app/stageflow.ico): a tower of three blocks in the
# colours of the stages, to come (blue), on its way (orange) and done (cyan).
# Run it again only to change the picture.
param([string]$Out = (Join-Path $PSScriptRoot "app\stageflow.ico"))
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

function New-Picture([int]$s) {
    $b = New-Object Drawing.Bitmap $s, $s
    $g = [Drawing.Graphics]::FromImage($b)
    $g.SmoothingMode = "AntiAlias"
    $u = $s / 64.0
    # a rounded dark square
    $r = 24 * $u
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $e = $s - 1 - $r
    $p.AddArc(0, 0, $r, $r, 180, 90); $p.AddArc($e, 0, $r, $r, 270, 90)
    $p.AddArc($e, $e, $r, $r, 0, 90); $p.AddArc(0, $e, $r, $r, 90, 90); $p.CloseFigure()
    $g.FillPath((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 8, 24, 42))), $p)
    # three blocks seen from a corner, the lowest first: top, left and right side
    $blocks = @(@(45, 64, 217, 255), @(33, 255, 140, 26), @(21, 58, 128, 230))
    foreach ($c in $blocks) {
        $y = $c[0]; $w = 20; $d = 9; $h = 10
        $faces = @(
            @(1.0, @(32, ($y - $d)), @((32 + $w), $y), @(32, ($y + $d)), @((32 - $w), $y)),
            @(0.72, @((32 - $w), $y), @(32, ($y + $d)), @(32, ($y + $d + $h)), @((32 - $w), ($y + $h))),
            @(0.5, @((32 + $w), $y), @(32, ($y + $d)), @(32, ($y + $d + $h)), @((32 + $w), ($y + $h))))
        foreach ($f in $faces) {
            $k = $f[0]
            $q = foreach ($pt in $f[1..4]) { New-Object Drawing.PointF ($pt[0] * $u), (($pt[1] - 3) * $u) }
            $g.FillPolygon((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, [int]($c[1] * $k), [int]($c[2] * $k), [int]($c[3] * $k)))), [Drawing.PointF[]]$q)
        }
    }
    $g.Dispose()
    $m = New-Object IO.MemoryStream
    $b.Save($m, [Drawing.Imaging.ImageFormat]::Png)
    , $m.ToArray()
}

# an .ico file: a short list of the sizes, then the pictures (PNG) one after another
$sizes = 16, 24, 32, 48, 64, 128, 256
$pictures = foreach ($s in $sizes) { , (New-Picture $s) }
$f = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $f
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$at = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256) # 0 stands for 256
    $w.Write($side); $w.Write($side); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$pictures[$i].Length); $w.Write([uint32]$at)
    $at += $pictures[$i].Length
}
foreach ($p in $pictures) { $w.Write([byte[]]$p) }
[IO.File]::WriteAllBytes($Out, $f.ToArray())
Write-Host "Wrote $Out"
