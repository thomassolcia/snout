# Builds the installer, a single file with the programs inside.
# There are two builds because the installer carries the finished programs.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --bin snout --bin snout-service --bin snout-cli
    if ($LASTEXITCODE) { throw 'Building the programs failed.' }
    cargo build --release --features setup --bin snout-setup
    if ($LASTEXITCODE) { throw 'Building the installer failed.' }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    Get-Item "$target\release\snout.exe", "$target\release\snout-service.exe", "$target\release\snout-cli.exe",
        "$target\release\snout-setup.exe" |
        ForEach-Object { '{0}  {1:N0} KB' -f $_.FullName, ($_.Length / 1KB) }
} finally {
    Pop-Location
}
