# Desenha o ícone do Snout no VectorCraft e grava snout.svg (o original, para abrir e mexer), snout.png e snout.ico.
# É um focinho de gato em quatro formas e três cores: o pelo âmbar, as bochechas claras, o sinal que junta nariz e boca, e os bigodes.
# O âmbar vai até a borda de propósito, para o contorno aparecer inteiro tanto em fundo claro quanto em fundo escuro.
param(
    [string]$Saida = $PSScriptRoot,
    [string]$VectorCraft = 'C:\Program Files\ArtCraft\VectorCraft\vectorcraft-cli.exe'
)
$ErrorActionPreference = 'Stop'
$invariant = [Globalization.CultureInfo]::InvariantCulture
$dark = '#1B1A18'
$amber = '#F2B33D'
$cream = '#FFF3DC'

# --- Medidas
# Só a metade direita é desenhada; a esquerda é o espelho dela. O desenho grande usa a folha de 512, e os pequenos usam o próprio pixel como unidade.
# A bochecha é um círculo que só se inclina para o nariz em cima, e a boca corre por esse mesmo círculo. O contorno claro passa 4 para dentro do traço, para não sobrar um fio âmbar entre os dois.
# Os bigodes saem todos do mesmo ponto, no eixo do rosto. Cada um é: início, raio do início, fim, raio do fim.
$large = @{
    side = 512
    cheeks = 'M256,154 L306,154 C370,154 423.3,180.1 447.7,209.2 A104,104 0 0 1 368,380 A104,104 0 0 1 277.9,328 L256,328'
    nose = 'M256,122 C292,122 328,121 328,150 C328,174 304,187 286,206 C274,218.7 268,227 268,246 L268,276'
    mouth = @{ x = 368; y = 276; radius = 100; from = 28; to = 8; angle = 36 }
    whiskers = @(@(392, 246, 12, 489, 226.6, 7), @(392, 294, 12, 491, 308.6, 7))
}

# De 16 a 32 pixels o desenho é outro: filtro de dois pixels e bordas retas caindo em pixel inteiro. Em 16 e 20 não há bigodes, que ali se embolariam com o nariz, e as bochechas ocupam o lugar deles. Em 24 eles ficam na horizontal, com um pixel de espessura.
$small = @(
    @{
        side = 16
        cheeks = 'M8,6 L10,6 C13,6 15,7.2 15,9.4 C15,11.4 13.8,12.6 11.8,12.6 L8,12.6'
        nose = 'M8,4 L10,4 C10.7,4 11,4.4 11,5 C11,5.9 10.2,6.2 9.6,6.8 C9.2,7.2 9,7.6 9,8.2 L9,9.5'
        mouth = @{ x = 11.5; y = 9.5; radius = 2.5; from = 1.4; to = 0.9; angle = 50 }
    }
    @{
        side = 20
        cheeks = 'M10,7 L12,7 C16.2,7 18.7,8.8 18.7,11.6 C18.7,14.2 17,15.6 14.6,15.6 L10,15.6'
        nose = 'M10,5 L12,5 C12.8,5 13,5.4 13,6 C13,7 12.3,7.4 11.7,8.1 C11.2,8.7 11,9.2 11,10 L11,11.6'
        mouth = @{ x = 14.4; y = 11.6; radius = 3.4; from = 1.5; to = 0.9; angle = 50 }
    }
    @{
        side = 24
        cheeks = 'M12,8 L14.4,8 C18.8,8 22,10.2 22,13.4 C22,15.8 20.6,17.2 19,18.3 L12,18.3'
        nose = 'M12,6 L14.6,6 C15.7,6 16,6.6 16,7.3 C16,8.5 14.9,9 14.1,9.9 C13.3,10.7 13,11.3 13,12.2 L13,13.8'
        mouth = @{ x = 17.2; y = 13.8; radius = 4.2; from = 1.6; to = 0.9; angle = 48 }
        whiskers = @(@(18.5, 11.5, 0.5, 22.5, 11.5, 0.5), @(18.5, 14.5, 0.5, 22.5, 14.5, 0.5))
    }
    @{
        side = 32
        cheeks = 'M16,9.5 L19,9.5 C23,9.5 26.3,11.2 27.8,13 A6.3,6.3 0 0 1 23,23.3 A6.3,6.3 0 0 1 17.5,20.2 L16,20.2'
        nose = 'M16,8 L19.2,8 C20.6,8 21,8.8 21,9.7 C21,11.4 19.4,12 18.3,13.2 C17.4,14.2 17,14.8 17,16 L17,17'
        mouth = @{ x = 23; y = 17; radius = 6; from = 1.8; to = 0.9; angle = 40 }
        whiskers = @(@(24.6, 15.4, 0.8, 30.4, 14.3, 0.6), @(24.6, 18.6, 0.8, 30.6, 19.5, 0.6))
    }
)

# --- Geometria

function Format-Point([double]$x, [double]$y) { [string]::Format($invariant, '{0:0.###},{1:0.###}', $x, $y) }

# Fecha a metade direita com o espelho dela, num caminho só, para não sobrar emenda no eixo. Entende M, L, C e A absolutos.
function Join-Mirror([string]$half, [double]$side) {
    $points = New-Object Collections.Generic.List[object]
    $back = ''
    foreach ($m in [regex]::Matches($half, '([MLCA])([^MLCA]*)')) {
        $n = @([regex]::Matches($m.Groups[2].Value, '-?\d+(?:\.\d+)?') | ForEach-Object { [double]::Parse($_.Value, $invariant) })
        $kind = $m.Groups[1].Value
        # Um arco lido ao contrário e espelhado troca de sentido duas vezes, então o sentido fica igual.
        if ($kind -eq 'A') { $points.Add(@{ kind = "A$($n[0].ToString($invariant)),$($n[1].ToString($invariant)) 0 0 $($n[4]) "; xy = $n[5..6] }) }
        else { $points.Add(@{ kind = $kind; xy = $n }) }
    }
    for ($i = $points.Count - 1; $i -gt 0; $i--) {
        $xy = $points[$i].xy; $before = $points[$i - 1].xy
        $back += ' ' + $points[$i].kind
        for ($k = $xy.Count - 4; $k -ge 0; $k -= 2) { $back += (Format-Point ($side - $xy[$k]) $xy[$k + 1]) + ' ' }
        $back += Format-Point ($side - $before[-2]) $before[-1]
    }
    "$half$back Z"
}

# Meia boca, continuando do ponto onde o nariz para. A borda de dentro é o círculo da bochecha; a de fora é outro círculo, deslocado o bastante para o traço afinar até a ponta.
function New-Mouth($m, [double]$axis) {
    $end = $m.angle * [math]::PI / 180
    $tilt = ([math]::PI + $end) / 2 + [math]::PI / 2
    $shift = ($m.from - $m.to) / 2 / [math]::Cos([math]::PI - $tilt)
    $x = $m.x + $shift * [math]::Cos($tilt); $y = $m.y + $shift * [math]::Sin($tilt)
    $outer = $m.radius + ($m.from + $m.to) / 2
    $inside = Format-Point ($m.x + $m.radius * [math]::Cos($end)) ($m.y + $m.radius * [math]::Sin($end))
    $outside = Format-Point ($m.x + ($m.radius + $m.to) * [math]::Cos($end)) ($m.y + ($m.radius + $m.to) * [math]::Sin($end))
    $meet = Format-Point $axis ($y + [math]::Sqrt($outer * $outer - ($x - $axis) * ($x - $axis)))
    $r = $m.radius.ToString($invariant); $o = $outer.ToString('0.###', $invariant); $c = ($m.to / 2).ToString($invariant)
    " A$r,$r 0 0 0 $inside A$c,$c 0 0 1 $outside A$o,$o 0 0 1 $meet"
}

# Traço reto de pontas redondas que afina de um raio ao outro.
function New-Whisker([double]$x1, [double]$y1, [double]$r1, [double]$x2, [double]$y2, [double]$r2) {
    $length = [math]::Sqrt(($x2 - $x1) * ($x2 - $x1) + ($y2 - $y1) * ($y2 - $y1))
    $nx = ($y1 - $y2) / $length; $ny = ($x2 - $x1) / $length
    $a = $r1.ToString($invariant); $b = $r2.ToString($invariant)
    "M$(Format-Point ($x1 + $nx * $r1) ($y1 + $ny * $r1)) A$a,$a 0 0 1 $(Format-Point ($x1 - $nx * $r1) ($y1 - $ny * $r1)) L$(Format-Point ($x2 - $nx * $r2) ($y2 - $ny * $r2)) A$b,$b 0 0 1 $(Format-Point ($x2 + $nx * $r2) ($y2 + $ny * $r2)) Z"
}

# Superelipse de expoente 5 com oito nós: a curva entra no canto aos poucos, sem o degrau de um retângulo arredondado. As constantes são o melhor ajuste, com erro abaixo de um décimo de pixel em 512.
function New-Squircle([double]$side) {
    $h = $side / 2; $s = 0.87055 * $h; $a = 0.486 * $h; $b = 0.1986 * $h / [math]::Sqrt(2)
    $half = "M$(Format-Point $h 0) C$(Format-Point ($h + $a) 0) $(Format-Point ($h + $s - $b) ($h - $s - $b)) $(Format-Point ($h + $s) ($h - $s))"
    $half += " C$(Format-Point ($h + $s + $b) ($h - $s + $b)) $(Format-Point $side ($h - $a)) $(Format-Point $side $h)"
    $half += " C$(Format-Point $side ($h + $a)) $(Format-Point ($h + $s + $b) ($h + $s - $b)) $(Format-Point ($h + $s) ($h + $s))"
    $half += " C$(Format-Point ($h + $s - $b) ($h + $s + $b)) $(Format-Point ($h + $a) $side) $(Format-Point $h $side)"
    Join-Mirror $half $side
}

# --- VectorCraft

# Cada passo é uma linha de JSON; "$3.id" é o resultado do passo 3.
function Invoke-Drawing($drawing, [object[]]$exports) {
    $steps = New-Object Collections.Generic.List[string]
    $add = { param($command, $params) $steps.Add((ConvertTo-Json @{ command = $command; params = $params } -Depth 8 -Compress)); $steps.Count - 1 }
    $paint = {
        param($id, $name, $color)
        [void](& $add 'paint.setFill' @{ ids = @($id); color = $color })
        [void](& $add 'paint.setStroke' @{ ids = @($id); none = $true })
        [void](& $add 'object.setProps' @{ id = $id; name = $name })
    }
    $shape = {
        param($name, $path, $color)
        $id = "`$$(& $add 'path.create' @{ d = $path; closed = $true }).id"
        & $paint $id $name $color
        $id
    }
    $side = $drawing.side
    [void](& $add 'file.new' @{ name = 'Snout'; width = $side; height = $side; units = 'Pixels'; colorMode = 'rgb'; backgroundContents = 'transparent'; created = $null })
    [void](& $shape 'pelo' (New-Squircle $side) $amber)
    if ($drawing.cheeks) { [void](& $shape 'bochechas' (Join-Mirror $drawing.cheeks $side) $cream) }
    [void](& $shape 'nariz-e-boca' (Join-Mirror ($drawing.nose + (New-Mouth $drawing.mouth ($side / 2))) $side) $dark)
    if ($drawing.whiskers) {
        # Um lado é espelhado pelo programa, e os quatro viram uma forma só.
        $right = @(foreach ($whisker in $drawing.whiskers) { & $shape 'bigode' (New-Whisker @whisker) $dark })
        $left = & $add 'object.reflect' @{ ids = $right; axis = 'vertical'; origin = @(($side / 2), ($side / 2)); copy = $true }
        $all = $right + @(for ($i = 0; $i -lt $right.Count; $i++) { "`$$left.ids.$i" })
        $joined = & $add 'object.pathfinder.unite' @{ ids = $all; precision = 0.001 }
        & $paint "`$$joined.ids.0" 'bigodes' $dark
    }
    foreach ($export in $exports) {
        $params = @{ path = $export.path }
        if ($export.size) { $params.scale = $export.size / $side; $params.background = 'transparent' } else { $params.decimals = 2; $params.metadata = $false }
        [void](& $add 'document.export' $params)
    }
    $file = Join-Path $work "passos-$side.jsonl"
    [IO.File]::WriteAllLines($file, $steps, (New-Object Text.UTF8Encoding $false))
    $answer = & $VectorCraft run --commands $file
    if ($LASTEXITCODE) { throw "O VectorCraft não terminou o desenho de $side. $answer" }
}

New-Item -ItemType Directory -Force $Saida | Out-Null
$Saida = (Resolve-Path $Saida).Path
$work = Join-Path $env:TEMP "snout-logo-$PID"
New-Item -ItemType Directory $work | Out-Null
try {
    $sizes = 16, 20, 24, 32, 40, 48, 64, 256
    $exports = @(@{ path = "$work\snout.svg" }, @{ path = "$work\snout.png"; size = 512 })
    foreach ($size in $sizes) { if ($size -notin $small.side) { $exports += @{ path = "$work\$size.png"; size = $size } } }
    Invoke-Drawing $large $exports
    foreach ($drawing in $small) { Invoke-Drawing $drawing @(@{ path = "$work\$($drawing.side).png"; size = $drawing.side }) }

    # O .ico é um índice seguido das imagens em PNG. O lado de 256 é gravado como zero, porque o campo tem um byte só.
    $images = foreach ($size in $sizes) { , [IO.File]::ReadAllBytes("$work\$size.png") }
    $out = New-Object IO.MemoryStream
    $writer = New-Object IO.BinaryWriter $out
    $writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
    $at = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $edge = [byte]($sizes[$i] % 256)
        $writer.Write($edge); $writer.Write($edge); $writer.Write([uint16]0)
        $writer.Write([uint16]1); $writer.Write([uint16]32)
        $writer.Write([uint32]$images[$i].Length); $writer.Write([uint32]$at)
        $at += $images[$i].Length
    }
    foreach ($image in $images) { $writer.Write([byte[]]$image) }
    [IO.File]::WriteAllBytes("$Saida\snout.ico", $out.ToArray())
    Copy-Item "$work\snout.svg", "$work\snout.png" $Saida
    foreach ($name in 'snout.svg', 'snout.png', 'snout.ico') { "$name, $([math]::Round((Get-Item "$Saida\$name").Length / 1KB, 1)) KB" }
} finally {
    Remove-Item $work -Recurse -Confirm:$false
}
