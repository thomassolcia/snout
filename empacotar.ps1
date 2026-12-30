# Gera o instalador, um arquivo só com os programas dentro.
# São duas compilações porque o instalador carrega os programas prontos.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --bin snout --bin snout-service --bin snout-cli
    if ($LASTEXITCODE) { throw 'A compilação dos programas falhou.' }
    cargo build --release --features setup --bin snout-setup
    if ($LASTEXITCODE) { throw 'A compilação do instalador falhou.' }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    Get-Item "$target\release\snout.exe", "$target\release\snout-service.exe", "$target\release\snout-cli.exe",
        "$target\release\snout-setup.exe" |
        ForEach-Object { '{0}  {1:N0} KB' -f $_.FullName, ($_.Length / 1KB) }
} finally {
    Pop-Location
}
