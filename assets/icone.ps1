# Gera snout.ico a partir de snout.svg, com o WPF que já vem no Windows.
# Traços com data-min só entram a partir daquele tamanho, e os com data-max, abaixo dele: num ícone de 16 pixels, bigode vira sujeira.
param(
    [string]$Svg = "$PSScriptRoot\snout.svg",
    [string]$Ico = "$PSScriptRoot\snout.ico",
    [string]$Png,
    [int]$PngSize = 256
)
Add-Type -AssemblyName PresentationCore, WindowsBase
[xml]$drawing = [IO.File]::ReadAllText($Svg)
$culture = [Globalization.CultureInfo]::InvariantCulture

function New-Image([int]$size) {
    $visual = New-Object Windows.Media.DrawingVisual
    $canvas = $visual.RenderOpen()
    $canvas.PushTransform((New-Object Windows.Media.ScaleTransform ($size / 48), ($size / 48)))
    foreach ($path in @($drawing.svg.path) + @($drawing.svg.g.path)) {
        if ($path.'data-min' -and $size -lt [int]$path.'data-min') { continue }
        if ($path.'data-max' -and $size -ge [int]$path.'data-max') { continue }
        if ($path -eq $drawing.svg.g.path[0]) {
            $canvas.PushTransform((New-Object Windows.Media.TranslateTransform 0, -2.5))
            # Sem os bigodes sobra espaço, e o focinho maior continua reconhecível.
            if ($size -lt 28) { $canvas.PushTransform((New-Object Windows.Media.ScaleTransform 1.3, 1.3, 24, 27)) }
        }
        $brush = $null
        $pen = $null
        if ($path.fill -ne 'none') { $brush = [Windows.Media.BrushConverter]::new().ConvertFromString($path.fill) }
        if ($path.stroke) {
            $color = [Windows.Media.BrushConverter]::new().ConvertFromString($path.stroke)
            $pen = New-Object Windows.Media.Pen $color, ([double]::Parse($path.'stroke-width', $culture))
            $pen.StartLineCap = $pen.EndLineCap = $pen.LineJoin = 'Round'
        }
        # F1: áreas que se sobrepõem somam, como no SVG. O padrão do WPF abriria um buraco entre elas.
        $canvas.DrawGeometry($brush, $pen, [Windows.Media.Geometry]::Parse('F1 ' + $path.d))
    }
    $canvas.Close()
    $image = New-Object Windows.Media.Imaging.RenderTargetBitmap $size, $size, 96, 96, ([Windows.Media.PixelFormats]::Pbgra32)
    $image.Render($visual)
    $image
}

function Get-Png($image) {
    $encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($image))
    $stream = New-Object IO.MemoryStream
    $encoder.Save($stream)
    , $stream.ToArray()
}

if ($Png) {
    [IO.File]::WriteAllBytes($Png, (Get-Png (New-Image $PngSize)))
    return
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$images = foreach ($size in $sizes) { , (Get-Png (New-Image $size)) }
$out = New-Object IO.MemoryStream
$writer = New-Object IO.BinaryWriter $out
$writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
$at = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)
    $writer.Write($side); $writer.Write($side); $writer.Write([uint16]0)
    $writer.Write([uint16]1); $writer.Write([uint16]32)
    $writer.Write([uint32]$images[$i].Length); $writer.Write([uint32]$at)
    $at += $images[$i].Length
}
foreach ($image in $images) { $writer.Write([byte[]]$image) }
[IO.File]::WriteAllBytes($Ico, $out.ToArray())
"$Ico, $([math]::Round($out.Length / 1KB)) KB"
