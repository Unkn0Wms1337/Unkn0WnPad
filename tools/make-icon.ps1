param(
    [string]$Source = '',
    [int]$CornerPercent = 22,
    [int]$MaxSize = 256,
    [int]$PadPercent = 0
)

Add-Type -AssemblyName System.Drawing

$outDir = Join-Path $PSScriptRoot '..\assets'
$outDir = (Resolve-Path (New-Item -ItemType Directory -Path $outDir -Force)).Path

function New-RoundRect([Drawing.RectangleF]$rect, [single]$radius) {
    $path = New-Object Drawing.Drawing2D.GraphicsPath
    $d = $radius * 2
    $path.AddArc($rect.X, $rect.Y, $d, $d, 180, 90)
    $path.AddArc($rect.Right - $d, $rect.Y, $d, $d, 270, 90)
    $path.AddArc($rect.Right - $d, $rect.Bottom - $d, $d, $d, 0, 90)
    $path.AddArc($rect.X, $rect.Bottom - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function New-GamepadBitmap([int]$s) {
    $bmp = New-Object Drawing.Bitmap $s, $s, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.Clear([Drawing.Color]::Transparent)

    $k = $s / 256.0

    # Чёрный фон со скруглёнными углами.
    $radius = 256 * $CornerPercent / 100.0
    $bg = New-Object Drawing.RectangleF 0, 0, 256, 256
    $bgPath = New-RoundRect (New-Object Drawing.RectangleF 0, 0, (256 * $k), (256 * $k)) ($radius * $k)
    $g.FillPath([Drawing.Brushes]::Black, $bgPath)

    # Корпус геймпада: тёмный градиент.
    $body = New-RoundRect (New-Object Drawing.RectangleF (26 * $k), (78 * $k), (204 * $k), (78 * $k)) (36 * $k)
    $grips = New-Object Drawing.Drawing2D.GraphicsPath
    $grips.AddEllipse((28 * $k), (96 * $k), (88 * $k), (128 * $k))
    $grips.AddEllipse((140 * $k), (96 * $k), (88 * $k), (128 * $k))

    $darkTop = [Drawing.Color]::FromArgb(255, 78, 78, 78)
    $darkBottom = [Drawing.Color]::FromArgb(255, 26, 26, 26)
    $brush = New-Object Drawing.Drawing2D.LinearGradientBrush(
        (New-Object Drawing.Point 0, (70 * $k)),
        (New-Object Drawing.Point 0, (215 * $k)),
        $darkTop, $darkBottom)

    # Сначала широкий серый контур — потом заливка поверх него,
    # поэтому подсветка остаётся только снаружи силуэта.
    $rim = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(120, 165, 165, 165)), ([single](5 * $k))
    $rim.LineJoin = [Drawing.Drawing2D.LineJoin]::Round
    $g.DrawPath($rim, $body)
    $g.DrawPath($rim, $grips)

    $g.FillPath($brush, $body)
    $g.FillPath($brush, $grips)

    # Крестовина.
    $dpadBrush = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 12, 12, 12))
    $g.FillRectangle($dpadBrush, (66 * $k), (111 * $k), (42 * $k), (13 * $k))
    $g.FillRectangle($dpadBrush, (80 * $k), (97 * $k), (13 * $k), (42 * $k))

    # Кнопки: Y / B / A / X.
    $buttons = @(
        @(160, 102, 253, 216, 53),
        @(176, 118, 229, 57, 53),
        @(160, 134, 76, 175, 80),
        @(144, 118, 30, 136, 229)
    )
    foreach ($b in $buttons) {
        $d = 13 * $k
        $brushB = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, $b[2], $b[3], $b[4]))
        $g.FillEllipse($brushB, ($b[0] * $k - $d / 2), ($b[1] * $k - $d / 2), $d, $d)
        $brushB.Dispose()
    }

    $brush.Dispose(); $rim.Dispose(); $dpadBrush.Dispose()
    $g.Dispose()
    return $bmp
}

function New-FromSource([string]$path, [int]$s) {
    $src = [Drawing.Image]::FromFile($path)
    $bmp = New-Object Drawing.Bitmap $s, $s, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([Drawing.Color]::Transparent)

    $k = $s / 256.0
    $radius = 256 * $CornerPercent / 100.0
    $pathR = New-RoundRect (New-Object Drawing.RectangleF 0, 0, (256 * $k), (256 * $k)) ($radius * $k)
    $g.SetClip($pathR)

    $pad = 256 * $PadPercent / 100.0
    $inner = (256 - 2 * $pad) * $k
    $g.DrawImage($src, ($pad * $k), ($pad * $k), $inner, $inner)

    $g.ResetClip()
    $g.Dispose()
    $src.Dispose()
    return $bmp
}

$sizes = @(16, 24, 32, 48, 64, 128, 256) | Where-Object { $_ -le $MaxSize }
if ($sizes -notcontains 16) { throw 'MaxSize must be at least 16' }
$frames = @()

foreach ($s in $sizes) {
    if ($Source -ne '') {
        $bmp = New-FromSource $Source $s
    } else {
        $bmp = New-GamepadBitmap $s
    }

    $ms = New-Object IO.MemoryStream
    $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    $frames += , @($s, $ms.ToArray())

    if ($s -eq $MaxSize) {
        $bmp.Save((Join-Path $outDir 'xboxpad.png'), [Drawing.Imaging.ImageFormat]::Png)
    }

    $bmp.Dispose()
    $ms.Dispose()
}

$ico = New-Object IO.MemoryStream
$bw = New-Object IO.BinaryWriter($ico)
$bw.Write([UInt16]0)
$bw.Write([UInt16]1)
$bw.Write([UInt16]$frames.Count)

$offset = 6 + 16 * $frames.Count
foreach ($frame in $frames) {
    $s = $frame[0]
    $data = $frame[1]
    $dim = if ($s -ge 256) { 0 } else { $s }
    $bw.Write([Byte]$dim)
    $bw.Write([Byte]$dim)
    $bw.Write([Byte]0)
    $bw.Write([Byte]0)
    $bw.Write([UInt16]1)
    $bw.Write([UInt16]32)
    $bw.Write([UInt32]$data.Length)
    $bw.Write([UInt32]$offset)
    $offset += $data.Length
}
foreach ($frame in $frames) { $bw.Write($frame[1]) }

$bw.Flush()
[IO.File]::WriteAllBytes((Join-Path $outDir 'xboxpad.ico'), $ico.ToArray())
$bw.Dispose()

Write-Output ("icon written: " + (Join-Path $outDir 'xboxpad.ico'))
