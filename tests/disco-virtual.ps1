# Cria um disco virtual com um pedaço em exFAT, um em FAT32 e um em NTFS, roda o teste dos discos nele e apaga tudo. Precisa de administrador:
#   powershell -ExecutionPolicy Bypass -File tests\disco-virtual.ps1
# Com -refs o disco virtual tem um pedaço só, em ReFS, do jeito que o Windows 11 chama de unidade de desenvolvimento. Ela precisa ter 50 GB, mas o arquivo só ocupa o que for gravado nele.
param([string]$teste, [string]$saida, [switch]$refs)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
if (-not $teste) {
    Set-Location (Split-Path $PSScriptRoot)
    $linhas = cargo test --test discos --no-run --message-format=json | ForEach-Object { $_ | ConvertFrom-Json }
    $teste = ($linhas | Where-Object { $_.executable -and $_.target.name -eq 'discos' }).executable
}
$livres = 'V', 'W', 'X', 'Y', 'Z', 'T', 'S', 'R' | Where-Object { -not (Test-Path "${_}:\") } | Select-Object -First 3
$disco = Join-Path $env:TEMP "snout-disco-$PID.vhdx"
if ($refs) { $livres = @($livres[0]) }
function Invoke-DiskPart([string[]]$linhas) {
    $linhas -join "`r`n" | diskpart | Out-Null
    if ($LASTEXITCODE) { throw "o diskpart parou com o erro $LASTEXITCODE" }
}
try {
    $tamanho = if ($refs) { 52000 } else { 400 }
    $formatos = if ($refs) { @() } else { 'exfat', 'fat32', 'ntfs' }
    $i = 0
    $partes = foreach ($formato in $formatos) {
        "create partition primary size=120"
        "format fs=$formato quick label=snout"
        "assign letter=$($livres[$i])"
        $i++
    }
    if ($refs) { $partes = @('create partition primary') }
    Invoke-DiskPart (@("create vdisk file=""$disco"" maximum=$tamanho type=expandable", 'attach vdisk') + $partes)
    if ($refs) {
        # A letra vem depois de formatar: o Explorer pede para formatar um disco que ganha uma sem estar pronto.
        $parte = Get-Disk | Where-Object Location -eq $disco | Get-Partition
        if (@($parte).Count -ne 1) { throw 'não achei a parte do disco virtual' }
        $parte | Format-Volume -DevDrive -NewFileSystemLabel snout -Force -Confirm:$false | Out-Null
        $parte | Set-Partition -NewDriveLetter $livres[0]
    }
    $env:SNOUT_DISCOS = ($livres | ForEach-Object { "${_}:" }) -join ','
    # O que dá errado sai pela saída de erro, que o PowerShell trataria como falha do script.
    $ErrorActionPreference = 'Continue'
    $resultado = & $teste --ignored --nocapture 2>&1 | ForEach-Object { "$_" }
    $codigo = $LASTEXITCODE
    if ($saida) { $resultado | Out-File $saida -Encoding utf8 } else { $resultado }
} finally {
    if (Test-Path $disco) {
        Invoke-DiskPart "select vdisk file=""$disco""", 'detach vdisk'
        Remove-Item -LiteralPath $disco
    }
}
exit $codigo
