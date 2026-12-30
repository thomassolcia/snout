# Cria um disco virtual com um pedaço em exFAT, um em FAT32 e um em NTFS, roda o teste dos discos nele e apaga tudo. Precisa de administrador:
#   powershell -ExecutionPolicy Bypass -File tests\disco-virtual.ps1
param([string]$teste, [string]$saida)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
if (-not $teste) {
    Set-Location (Split-Path $PSScriptRoot)
    $linhas = cargo test --test discos --no-run --message-format=json | ForEach-Object { $_ | ConvertFrom-Json }
    $teste = ($linhas | Where-Object { $_.executable -and $_.target.name -eq 'discos' }).executable
}
$livres = 'V', 'W', 'X', 'Y', 'Z', 'T', 'S', 'R' | Where-Object { -not (Test-Path "${_}:\") } | Select-Object -First 3
$disco = Join-Path $env:TEMP "snout-disco-$PID.vhd"
function Invoke-DiskPart([string[]]$linhas) {
    $linhas -join "`r`n" | diskpart | Out-Null
    if ($LASTEXITCODE) { throw "o diskpart parou com o erro $LASTEXITCODE" }
}
try {
    $i = 0
    $partes = foreach ($formato in 'exfat', 'fat32', 'ntfs') {
        "create partition primary size=120"
        "format fs=$formato quick label=snout"
        "assign letter=$($livres[$i])"
        $i++
    }
    Invoke-DiskPart (@("create vdisk file=""$disco"" maximum=400 type=expandable", 'attach vdisk') + $partes)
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
