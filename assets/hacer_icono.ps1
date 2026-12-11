# Genera marnitor.ico (una M de un solo trazo) en todos los tamaños.
Add-Type -AssemblyName System.Drawing
$dir = $PSScriptRoot

function New-Frame([int]$size) {
    $bmp = New-Object Drawing.Bitmap $size, $size
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $k = $size / 256.0
    $g.ScaleTransform($k, $k)

    $shape = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 112
    $shape.AddArc(8, 8, $d, $d, 180, 90)
    $shape.AddArc(248 - $d, 8, $d, $d, 270, 90)
    $shape.AddArc(248 - $d, 248 - $d, $d, $d, 0, 90)
    $shape.AddArc(8, 248 - $d, $d, $d, 90, 90)
    $shape.CloseFigure()
    # mismo violeta que el acento de la aplicación, plano
    $g.FillPath((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 124, 108, 255))), $shape)

    # en tamaños chicos el trazo es más grueso, para que se lea
    $width = if ($size -le 24) { 30 } else { 20 }
    $pen = New-Object Drawing.Pen ([Drawing.Color]::White), $width
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
    $xy = if ($size -le 24) { 60,180, 82,78, 128,150, 174,78, 196,180 }
          else { 70,174, 90,86, 128,146, 166,86, 186,174 }
    $points = for ($i = 0; $i -lt $xy.Count; $i += 2) { New-Object Drawing.PointF $xy[$i], $xy[$i + 1] }
    $g.DrawLines($pen, [Drawing.PointF[]]$points)
    $g.Dispose()

    $ms = New-Object IO.MemoryStream
    $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    , $ms.ToArray()
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$frames = foreach ($s in $sizes) { , (New-Frame $s) }
$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)
    $w.Write($side); $w.Write($side); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$frames[$i].Length); $w.Write([uint32]$offset)
    $offset += $frames[$i].Length
}
foreach ($f in $frames) { $w.Write([byte[]]$f) }
[IO.File]::WriteAllBytes("$dir\marnitor.ico", $out.ToArray())
[IO.File]::WriteAllBytes("$dir\marnitor.png", $frames[-1])
