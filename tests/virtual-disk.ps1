# Creates a virtual disk with one piece in exFAT, one in FAT32 and one in NTFS, runs the disks test on it and deletes everything. Needs an administrator:
#   powershell -ExecutionPolicy Bypass -File tests\virtual-disk.ps1
# With -refs the virtual disk has a single piece, in ReFS, which Windows 11 calls a Dev Drive. It has to be 50 GB, but the file only takes up what is written to it.
param([string]$test, [string]$out, [switch]$refs)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
if (-not $test) {
    Set-Location (Split-Path $PSScriptRoot)
    $lines = cargo test --test disks --no-run --message-format=json | ForEach-Object { $_ | ConvertFrom-Json }
    $test = ($lines | Where-Object { $_.executable -and $_.target.name -eq 'disks' }).executable
}
$free = 'V', 'W', 'X', 'Y', 'Z', 'T', 'S', 'R' | Where-Object { -not (Test-Path "${_}:\") } | Select-Object -First 3
$disk = Join-Path $env:TEMP "snout-disk-$PID.vhdx"
if ($refs) { $free = @($free[0]) }
function Invoke-DiskPart([string[]]$lines) {
    $lines -join "`r`n" | diskpart | Out-Null
    if ($LASTEXITCODE) { throw "diskpart stopped with error $LASTEXITCODE" }
}
try {
    $size = if ($refs) { 52000 } else { 400 }
    $formats = if ($refs) { @() } else { 'exfat', 'fat32', 'ntfs' }
    $i = 0
    $parts = foreach ($format in $formats) {
        "create partition primary size=120"
        "format fs=$format quick label=snout"
        "assign letter=$($free[$i])"
        $i++
    }
    if ($refs) { $parts = @('create partition primary') }
    Invoke-DiskPart (@("create vdisk file=""$disk"" maximum=$size type=expandable", 'attach vdisk') + $parts)
    if ($refs) {
        # The letter comes after formatting: Explorer asks to format a disk that gets one before it is ready.
        $part = Get-Disk | Where-Object Location -eq $disk | Get-Partition
        if (@($part).Count -ne 1) { throw 'could not find the partition of the virtual disk' }
        $part | Format-Volume -DevDrive -NewFileSystemLabel snout -Force -Confirm:$false | Out-Null
        $part | Set-Partition -NewDriveLetter $free[0]
    }
    $env:SNOUT_DISKS = ($free | ForEach-Object { "${_}:" }) -join ','
    # What goes wrong comes out through standard error, which PowerShell would treat as a failure of the script.
    $ErrorActionPreference = 'Continue'
    $result = & $test --ignored --nocapture 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    if ($out) { $result | Out-File $out -Encoding utf8 } else { $result }
} finally {
    if (Test-Path $disk) {
        Invoke-DiskPart "select vdisk file=""$disk""", 'detach vdisk'
        Remove-Item -LiteralPath $disk
    }
}
exit $code
