# Monta a logo do Snout no PhotoCraft, em camadas vetoriais, e gera o ícone do programa.
# Sai snout.psd, o original para abrir e mexer à mão (fica fora do git, porque este script o refaz), snout.png e snout.ico.
# Com -Pequeno faz só o desenho dos ícones de 16 a 24 pixels, sem os detalhes que ali viram sujeira.
param(
    [string]$Saida = $PSScriptRoot,
    [switch]$Pequeno,
    [string]$PhotoCraft = 'C:\Program Files\ArtCraft\PhotoCraft\photocraft-cli.exe'
)
$ErrorActionPreference = 'Stop'
$name = if ($Pequeno) { 'snout-pequeno' } else { 'snout' }
$requests = New-Object Collections.Generic.List[string]

function Invoke-Engine([string]$command, $params) {
    $body = @{ id = $requests.Count + 1; method = 'engine.execute'; params = @{ command = $command; params = $params } }
    $requests.Add((ConvertTo-Json $body -Depth 20 -Compress))
}

# --- Geometria. A folha tem 1024 de lado, e o eixo do rosto é x = 512.

# Nos ícones pequenos o rosto cresce em volta do centro, senão o nariz some.
$zoom = 1.0
function New-Knot($x, $y, $inX = $x, $inY = $y, $outX = $x, $outY = $y) {
    $p = foreach ($v in @($x, 512), @($y, 560), @($inX, 512), @($inY, 560), @($outX, 512), @($outY, 560)) { [double]$v[1] + ([double]$v[0] - $v[1]) * $script:zoom }
    @{ anchor = @($p[0], $p[1]); in = @($p[2], $p[3]); out = @($p[4], $p[5]); smooth = $false }
}
# Lê um caminho de SVG só com M, C, L e Z absolutos.
function Read-Path([string]$d, [switch]$mirror) {
    $marks = [regex]::Matches($d, '[MCLZ]|-?\d+(?:\.\d+)?') | ForEach-Object Value
    $knots = New-Object Collections.Generic.List[object]
    $i = 0
    while ($i -lt $marks.Count) {
        $kind = $marks[$i]; $i++
        if ($kind -eq 'Z') { break }
        do {
            $count = if ($kind -eq 'C') { 6 } else { 2 }
            $n = $marks[$i..($i + $count - 1)] | ForEach-Object { [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) }
            if ($mirror) { for ($k = 0; $k -lt $count; $k += 2) { $n[$k] = 1024 - $n[$k] } }
            $i += $count
            if ($kind -eq 'C') {
                $knots[$knots.Count - 1].out = (New-Knot $n[0] $n[1]).anchor
                $knots.Add((New-Knot $n[4] $n[5] $n[2] $n[3]))
            } else { $knots.Add((New-Knot $n[0] $n[1])) }
        } while ($i -lt $marks.Count -and $marks[$i] -notmatch '[MCLZ]')
    }
    $first = $knots[0]; $last = $knots[$knots.Count - 1]
    if ($knots.Count -gt 2 -and [math]::Abs($first.anchor[0] - $last.anchor[0]) + [math]::Abs($first.anchor[1] - $last.anchor[1]) -lt 0.01) {
        $first.in = $last.in
        $knots.RemoveAt($knots.Count - 1)
    }
    @{ closed = $true; op = 'combine'; knots = $knots.ToArray() }
}

# Superelipse: a curva entra no canto aos poucos, sem o degrau que um retângulo arredondado tem.
function New-Squircle([double]$half, [double]$n = 5) {
    $count = 64
    $points = for ($i = 0; $i -lt $count; $i++) {
        $t = 2 * [math]::PI * $i / $count
        $c = [math]::Cos($t); $s = [math]::Sin($t)
        $r = [math]::Pow([math]::Pow([math]::Abs($c), $n) + [math]::Pow([math]::Abs($s), $n), -1 / $n)
        $x = $c * $r; $y = $s * $r
        $tx = -[math]::Sign($y) * [math]::Pow([math]::Abs($y), $n - 1); $ty = [math]::Sign($x) * [math]::Pow([math]::Abs($x), $n - 1)
        $len = [math]::Sqrt($tx * $tx + $ty * $ty)
        , @((512 + $half * $x), (512 + $half * $y), ($tx / $len), ($ty / $len))
    }
    $knots = for ($i = 0; $i -lt $count; $i++) {
        $p = $points[$i]; $a = $points[($i + $count - 1) % $count]; $b = $points[($i + 1) % $count]
        $before = [math]::Sqrt([math]::Pow($p[0] - $a[0], 2) + [math]::Pow($p[1] - $a[1], 2)) / 3
        $after = [math]::Sqrt([math]::Pow($b[0] - $p[0], 2) + [math]::Pow($b[1] - $p[1], 2)) / 3
        New-Knot $p[0] $p[1] ($p[0] - $p[2] * $before) ($p[1] - $p[3] * $before) ($p[0] + $p[2] * $after) ($p[1] + $p[3] * $after)
    }
    @{ closed = $true; op = 'combine'; knots = @($knots) }
}
# Traço que muda de espessura ao longo da curva, como o de um pincel. A linha do meio é uma cúbica.
function New-Taper([double[]]$c, [double]$from, [double]$to, [switch]$mirror) {
    $steps = 14
    $left = @(); $right = @()
    for ($i = 0; $i -le $steps; $i++) {
        $t = $i / $steps; $u = 1 - $t
        $x = $u*$u*$u*$c[0] + 3*$u*$u*$t*$c[2] + 3*$u*$t*$t*$c[4] + $t*$t*$t*$c[6]
        $y = $u*$u*$u*$c[1] + 3*$u*$u*$t*$c[3] + 3*$u*$t*$t*$c[5] + $t*$t*$t*$c[7]
        $dx = 3*$u*$u*($c[2]-$c[0]) + 6*$u*$t*($c[4]-$c[2]) + 3*$t*$t*($c[6]-$c[4])
        $dy = 3*$u*$u*($c[3]-$c[1]) + 6*$u*$t*($c[5]-$c[3]) + 3*$t*$t*($c[7]-$c[5])
        $len = [math]::Max(0.001, [math]::Sqrt($dx*$dx + $dy*$dy))
        $w = ($from + ($to - $from) * [math]::Pow($t, 1.15)) / 2
        $left += , @(($x - $dy / $len * $w), ($y + $dx / $len * $w))
        $right = , @(($x + $dy / $len * $w), ($y - $dx / $len * $w)) + $right
    }
    # O começo é redondo: meia volta em volta do primeiro ponto.
    $cap = @()
    $base = [math]::Atan2($right[-1][1] - $c[1], $right[-1][0] - $c[0])
    for ($i = 1; $i -lt 6; $i++) {
        $a = $base - [math]::PI * $i / 6
        $cap += , @(($c[0] + [math]::Cos($a) * $from / 2), ($c[1] + [math]::Sin($a) * $from / 2))
    }
    $all = $left + $right + $cap
    $n = $all.Count
    $knots = for ($i = 0; $i -lt $n; $i++) {
        $p = $all[$i]; $a = $all[($i + $n - 1) % $n]; $b = $all[($i + 1) % $n]
        $sx = if ($mirror) { -1 } else { 1 }; $ox = if ($mirror) { 1024 } else { 0 }
        $tip = $i -eq $steps -or $i -eq $steps + 1
        $dx = if ($tip) { 0 } else { ($b[0] - $a[0]) / 6 }; $dy = if ($tip) { 0 } else { ($b[1] - $a[1]) / 6 }
        New-Knot ($ox + $sx * $p[0]) $p[1] ($ox + $sx * ($p[0] - $dx)) ($p[1] - $dy) ($ox + $sx * ($p[0] + $dx)) ($p[1] + $dy)
    }
    @{ closed = $true; op = 'combine'; knots = @($knots) }
}

# --- Camadas

function Add-Shape([string]$label, $subpaths, $fill, [double]$opacity = 1, [string]$blend, [switch]$clip) {
    Invoke-Engine 'shape.create' @{ kind = 'path'; name = $label; path = @{ subpaths = @($subpaths); fillRule = 'nonzero' }; fill = $fill; stroke = $null }
    $props = @{ opacity = $opacity }
    if ($blend) { $props.blend = $blend }
    if ($clip) { $props.clipped = $true }
    Invoke-Engine 'layer.setProps' $props
}

function New-Linear([object[]]$stops, [double]$angle = 90) { @{ gradient = @{ stops = $stops; style = 'linear'; angle = $angle; dither = $true } } }

# Mancha de luz ou de sombra que some nas bordas, sem precisar de desfoque.
function Add-Glow([string]$label, [double[]]$box, [string]$color, [double]$strength, [string]$blend, [switch]$clip) {
    $fill = @{ gradient = @{ stops = @(@(0, $color), @(1, $color)); opacityStops = @(@(0, 1), @(0.35, 0.72), @(0.7, 0.2), @(1, 0)); style = 'radial'; scale = 100; dither = $true } }
    Invoke-Engine 'shape.create' @{ kind = 'ellipse'; name = $label; rect = $box; fill = $fill; stroke = $null }
    $props = @{ opacity = $strength }
    if ($blend) { $props.blend = $blend }
    if ($clip) { $props.clipped = $true }
    Invoke-Engine 'layer.setProps' $props
}

function Add-Pair([string]$d) { (Read-Path $d), (Read-Path $d -mirror) }

$dark = '#2A1710'

# Base: pelo âmbar, com a luz vindo de cima.
# Nos pequenos ela vai até a borda, para os lados caírem em pixel inteiro.
Add-Shape 'pelo' (New-Squircle $(if ($Pequeno) { 512 } else { 484 })) (New-Linear @(@(0, '#D4690C'), @(0.4, '#EE9019'), @(0.75, '#F8AE36'), @(1, '#FFC759')))
Invoke-Engine 'layer.layerStyle.innerShadow' @{ color = '#FFF6DE'; opacity = 62; blend = 'screen'; angle = 90; distance = 5; choke = 0; size = 6 }
Invoke-Engine 'layer.layerStyle.innerShadow' @{ color = '#7A3303'; opacity = 42; blend = 'multiply'; angle = -90; distance = 12; choke = 0; size = 40; add = $true }
if ($Pequeno) { $zoom = 1.14 }

if (-not $Pequeno) {
    Add-Glow 'luz na testa' @(212, -60, 600, 560) '#FFE39A' 0.55 'Screen' -clip
    # A listra do meio desce na direção do nariz, e as outras abrem para os lados acompanhando o volume do rosto.
    $lines = @(
        @(406, 4, 412, 76, 428, 146, 458, 214, 50), @(300, 4, 308, 84, 336, 160, 384, 224, 48), @(190, 14, 200, 92, 238, 168, 296, 228, 42),
        @(4, 262, 74, 258, 146, 286, 206, 338, 40), @(4, 356, 66, 350, 124, 368, 176, 408, 40)
    )
    $stripes = @(New-Taper @(512, 4, 512, 90, 512, 176, 512, 262) 54 0.5)
    foreach ($line in $lines) { $stripes += New-Taper $line[0..7] $line[8] 0.5; $stripes += New-Taper $line[0..7] $line[8] 0.5 -mirror }
    Add-Shape 'listras' $stripes (New-Linear @(@(0, '#A8480A'), @(1, '#C2600F'))) 0.78 'Multiply' -clip
}

# Fio de pelo com três pontos: duas na raiz e uma na ponta. Com a raiz zerada ele afina dos dois lados.
# A semente é fixa para o desenho sair sempre igual.
$random = New-Object Random 7
function New-Hair([double]$x, [double]$y, [double]$dirX, [double]$dirY, [double]$length, [double]$width, [double]$bend, [switch]$rooted, [switch]$mirror) {
    $len = [math]::Sqrt($dirX * $dirX + $dirY * $dirY); $dx = $dirX / $len; $dy = $dirY / $len
    $at = {
        param([double]$t, [double]$side)
        $px = $x + $dx * $length * $t - $dy * ($bend * $length * $t * $t + $side); $py = $y + $dy * $length * $t + $dx * ($bend * $length * $t * $t + $side)
        if ($mirror) { $px = 1024 - $px }
        $px; $py
    }
    $root = if ($rooted) { $width / 2 } else { 0 }
    $a = & $at 0 $root; $a1 = & $at 0.4 ($width * 0.6); $a2 = & $at 0.75 ($width * 0.2)
    $tip = & $at 1 0
    $b2 = & $at 0.75 (-$width * 0.2); $b1 = & $at 0.4 (-$width * 0.6); $b = & $at 0 (-$root)
    @{ closed = $true; op = 'combine'; knots = @((New-Knot $a[0] $a[1] $a[0] $a[1] $a1[0] $a1[1]), (New-Knot $tip[0] $tip[1] $a2[0] $a2[1] $b2[0] $b2[1]), (New-Knot $b[0] $b[1] $b1[0] $b1[1])) }
}
if (-not $Pequeno) {
    $light = New-Object Collections.Generic.List[object]; $shade = New-Object Collections.Generic.List[object]
    for ($i = 0; $i -lt 1500; $i++) {
        $x = 34 + $random.NextDouble() * 956; $y = 34 + $random.NextDouble() * 956
        $hair = New-Hair $x $y ($x - 512) (($y - 420) * 1.1 + 1) (30 + $random.NextDouble() * 46) (2.4 + $random.NextDouble() * 2.4) (($random.NextDouble() - 0.5) * 0.35)
        if ($i % 2) { $light.Add($hair) } else { $shade.Add($hair) }
    }
    Add-Shape 'fios claros' $light.ToArray() '#FFE9B8' 0.3 'Screen' -clip
    Add-Shape 'fios escuros' $shade.ToArray() '#A54C06' 0.24 'Multiply' -clip
}

Add-Glow 'sombra do focinho' @(60, 420, 904, 560) '#7A3203' 0.6 'Multiply' -clip

if (-not $Pequeno) {
    # Queixo largo e baixo, quase todo escondido atrás das bochechas.
    Add-Shape 'queixo' (Read-Path 'M512,700 C620,700 704,744 700,786 C694,846 606,872 512,872 C418,872 330,846 324,786 C320,744 404,700 512,700 Z') (New-Linear @(@(0, '#E2B47C'), @(0.3, '#F4DDBB'), @(0.52, '#D9AC76'), @(0.72, '#A8693A'), @(1, '#A8693A')))
    Invoke-Engine 'layer.layerStyle.dropShadow' @{ enabled = $true; color = '#6E2C02'; opacity = 36; blend = 'multiply'; angle = 90; useGlobalLight = $false; distance = 8; spread = 0; size = 28 }

}

# Pelo que escapa da borda e quebra o contorno liso. O lado direito é o espelho do esquerdo.
function New-Fringe([int]$count, [double]$inset, [double]$scatter, [double]$minimum, [double]$spread, [double]$width, [bool]$rooted) {
    for ($i = 0; $i -lt $count; $i++) {
        $angle = (84 + 184 * ($i + $random.NextDouble() * 0.8) / $count) * [math]::PI / 180
        $c = [math]::Cos($angle); $n = [math]::Sin($angle)
        $deep = $inset + $random.NextDouble() * $scatter
        $x = 324 + (202 - $deep) * $c; $y = 605 + (203 - $deep) * $n
        $away = [math]::Sqrt([math]::Pow($x - 512, 2) + [math]::Pow($y - 420, 2))
        $dirX = $c * 0.6 + ($x - 512) / $away * 0.7; $dirY = $n * 0.6 + ($y - 420) / $away * 0.7
        $length = $minimum + $random.NextDouble() * $spread; $thick = $width * (0.7 + $random.NextDouble() * 0.6); $bend = ($random.NextDouble() - 0.4) * 0.5
        New-Hair $x $y $dirX $dirY $length $thick $bend -rooted:$rooted
        New-Hair $x $y $dirX $dirY $length $thick $bend -rooted:$rooted -mirror
    }
}
if (-not $Pequeno) {
    Add-Shape 'franja' @(New-Fringe 90 14 0 32 26 13 $true) (New-Linear @(@(0, '#E9BC84'), @(0.45, '#F7DFBE'), @(1, '#FFF0D8')))
    Invoke-Engine 'layer.layerStyle.dropShadow' @{ enabled = $true; color = '#5E2602'; opacity = 42; blend = 'multiply'; angle = 90; useGlobalLight = $false; distance = 9; spread = 0; size = 14 }
}

# Bochechas. A borda de dentro desce reta e vira na boca, e o traço da boca segue a mesma curva.
$cheek = 'M512,452 C476,418 418,398 344,402 C214,410 122,498 122,606 C122,726 214,808 336,808 C438,808 512,756 512,636 Z'
foreach ($side in 'esquerda', 'direita') {
    $path = if ($side -eq 'direita') { Read-Path $cheek -mirror } else { Read-Path $cheek }
    Add-Shape "bochecha $side" $path @{ gradient = @{ stops = @(@(0, '#FFFFFF'), @(0.52, '#FFFAF1'), @(0.8, '#FEF0DC'), @(1, '#F7DDBA')); style = 'radial'; scale = 122; offset = @(0, -0.14); dither = $true } }
    Invoke-Engine 'layer.layerStyle.dropShadow' @{ enabled = $true; color = '#5E2602'; opacity = $(if ($Pequeno) { 38 } else { 0 }); blend = 'multiply'; angle = 90; useGlobalLight = $false; distance = 12; spread = 0; size = 24 }
    Invoke-Engine 'layer.layerStyle.innerShadow' @{ color = '#C0793A'; opacity = 26; blend = 'multiply'; angle = -90; distance = 12; choke = 0; size = 48 }
}

if (-not $Pequeno) { Add-Shape 'franja de cima' @(New-Fringe 260 8 58 36 26 7 $false) (New-Linear @(@(0, '#F3D2A6'), @(0.4, '#FDEBD3'), @(1, '#FFF8EC'))) 0.95 }

# Boca: mais grossa no encontro das bochechas e sumindo nas pontas.
$curve = @(512, 620, 512, 756, 438, 808, 330, 808)
$start = if ($Pequeno) { 34 } else { 19 }
$mouth = @((New-Taper @(512, 452, 512, 510, 512, 570, 512, 630) ($start * 0.8) $start), (New-Taper $curve $start 3), (New-Taper $curve $start 3 -mirror))
Add-Shape 'boca' $mouth $dark

if (-not $Pequeno) {
    # Pintinhas entre os bigodes.
    $dots = foreach ($p in @(352, 546, 9), @(312, 588, 8), @(362, 616, 10), @(318, 658, 8), @(366, 686, 9)) {
        foreach ($x in $p[0], (1024 - $p[0])) {
            $r = $p[2]; $k = $r * 0.5523; $y = $p[1]
            @{ closed = $true; op = 'combine'; knots = @((New-Knot $x ($y - $r) ($x - $k) ($y - $r) ($x + $k) ($y - $r)), (New-Knot ($x + $r) $y ($x + $r) ($y - $k) ($x + $r) ($y + $k)), (New-Knot $x ($y + $r) ($x + $k) ($y + $r) ($x - $k) ($y + $r)), (New-Knot ($x - $r) $y ($x - $r) ($y + $k) ($x - $r) ($y - $k))) }
        }
    }
    Add-Shape 'pintas' $dots '#9A5A2C' 0.6 'Multiply'

    $whiskers = foreach ($c in @(276, 560, 210, 520, 136, 486, 62, 474), @(280, 626, 204, 610, 126, 608, 54, 624), @(296, 690, 222, 704, 142, 742, 80, 796)) {
        New-Taper $c 10 1.2
        New-Taper $c 10 1.2 -mirror
    }
    Add-Shape 'bigodes' $whiskers $dark
    Invoke-Engine 'layer.layerStyle.dropShadow' @{ enabled = $true; color = '#6E2C02'; opacity = 30; blend = 'multiply'; angle = 90; useGlobalLight = $false; distance = 7; spread = 0; size = 7 }
}

# Nariz: triângulo largo de cantos redondos, com as asas saindo para os lados.
if ($Pequeno) { $zoom = 1.7 }
$nose = 'M512,318 C468,308 426,308 398,320 C366,334 366,372 392,398 C420,426 464,436 490,462 C499,471 505,482 512,492 C519,482 525,471 534,462 C560,436 604,426 632,398 C658,372 658,334 626,320 C598,308 556,308 512,318 Z'
Add-Shape 'nariz' (Read-Path $nose) (New-Linear $(if ($Pequeno) { @(@(0, '#9E352F'), @(1, '#DB6A5E')) } else { @(@(0, '#B4483F'), @(0.5, '#DE776A'), @(1, '#F7AC9C')) }))
Invoke-Engine 'layer.layerStyle.dropShadow' @{ enabled = $true; color = '#4A1C02'; opacity = 50; blend = 'multiply'; angle = 90; useGlobalLight = $false; distance = 10; spread = 0; size = 20 }
Invoke-Engine 'layer.layerStyle.innerShadow' @{ color = '#FFE9E2'; opacity = 55; blend = 'screen'; angle = 90; distance = 5; choke = 0; size = 7 }
if (-not $Pequeno) {
    Add-Shape 'narinas' (Add-Pair 'M391,383 C396,361 420,350 441,358 C462,366 469,386 460,402 C454,412 443,410 440,400 C436,388 424,385 411,390 C400,395 388,394 391,383 Z') '#5B1A18' 0.86
    Add-Glow 'volume do nariz' @(402, 268, 220, 170) '#FFFFFF' 0.2 'Screen'
    Add-Shape 'brilho' (Read-Path 'M412,338 C428,328 456,326 480,331 C487,333 486,341 479,341 C458,340 438,342 422,349 C412,353 405,344 412,338 Z') '#FFFFFF' 0.78
}
# --- Sessão no PhotoCraft

New-Item -ItemType Directory -Force $Saida | Out-Null
$Saida = (Resolve-Path $Saida).Path
$work = Join-Path $env:TEMP "snout-logo-$PID-$name"
New-Item -ItemType Directory $work | Out-Null
try {
    $lines = New-Object Collections.Generic.List[string]
    $lines.Add((ConvertTo-Json @{ id = 'novo'; method = 'engine.execute'; params = @{ command = 'file.new'; params = @{ width = 1024; height = 1024; background = 'transparent'; name = $name } } } -Depth 6 -Compress))
    $lines.AddRange($requests)
    foreach ($ext in 'psd', 'png') { $lines.Add((ConvertTo-Json @{ id = "salvar-$ext"; method = 'doc.save'; params = @{ path = "$work\$name.$ext" } } -Compress)) }
    [IO.File]::WriteAllLines("$work\pedidos.jsonl", $lines, (New-Object Text.UTF8Encoding $false))
    cmd /c "`"$PhotoCraft`" serve --automation-write-root `"$work`" < `"$work\pedidos.jsonl`" > `"$work\respostas.jsonl`" 2> `"$work\erros.txt`""
    $answers = [IO.File]::ReadAllLines("$work\respostas.jsonl")
    $bad = @($answers | Where-Object { $_ -match '"error"' })
    if ($bad -or $answers.Count -ne $lines.Count) { throw "O PhotoCraft respondeu $($answers.Count) de $($lines.Count) pedidos. $($bad | Select-Object -First 3) $([IO.File]::ReadAllText("$work\erros.txt"))" }

    # As aspas do JSON vão escapadas porque o PowerShell 5.1 as perde ao chamar outro programa.
    function Resize-Png([string]$from, [int]$size, [string]$to) {
        $json = '{\"width\":' + $size + ',\"height\":' + $size + ',\"resample\":\"bicubicSharper\"}'
        cmd /c "`"$PhotoCraft`" run `"$from`" --cmd image.imageSize --params `"$json`" --out `"$to`" >nul 2>&1"
        if ($LASTEXITCODE) { throw "O PhotoCraft não reduziu $from para $size." }
    }

    if ($Pequeno) { Copy-Item "$work\$name.png" $Saida; return }

    & $PSCommandPath -Saida $work -Pequeno -PhotoCraft $PhotoCraft
    Copy-Item "$work\snout.psd" $Saida
    Resize-Png "$work\snout.png" 512 "$work\512.png"
    Copy-Item "$work\512.png" "$Saida\snout.png"

    $sizes = 16, 20, 24, 32, 40, 48, 64, 256
    $images = foreach ($size in $sizes) {
        Resize-Png $(if ($size -lt 28) { "$work\snout-pequeno.png" } else { "$work\snout.png" }) $size "$work\$size.png"
        , [IO.File]::ReadAllBytes("$work\$size.png")
    }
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
    [IO.File]::WriteAllBytes("$Saida\snout.ico", $out.ToArray())
    Get-Item "$Saida\snout.*" | ForEach-Object { "$($_.Name), $([math]::Round($_.Length / 1KB)) KB" }
} finally {
    Remove-Item $work -Recurse -Confirm:$false
}
