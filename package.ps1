# Builds the installer, a single file with the programs inside.
# There are two builds because the installer carries the finished programs.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
$before = $env:CARGO_ENCODED_RUSTFLAGS
try {
    # Without this the programs carry the path of the libraries, with the name of whoever builds.
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$HOME=~"
    cargo build --release --bin snout --bin snout-service --bin snout-cli
    if ($LASTEXITCODE) { throw 'Building the programs failed.' }
    cargo build --release --features setup --bin snout-setup
    if ($LASTEXITCODE) { throw 'Building the installer failed.' }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    foreach ($file in Get-Item "$target\release\snout.exe", "$target\release\snout-service.exe",
        "$target\release\snout-cli.exe", "$target\release\snout-setup.exe") {
        $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($file.FullName))
        if ($text.Contains("$HOME\")) { throw "$($file.Name) carries the path of your home folder." }
        '{0}  {1:N0} KB' -f $file.FullName, ($file.Length / 1KB)
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $before
    Pop-Location
}
