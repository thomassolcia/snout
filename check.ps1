# Checks the project before a push: style, warnings and every test that does not need an administrator, here and on Linux, inside WSL.
#   powershell -ExecutionPolicy Bypass -File check.ps1
#   powershell -ExecutionPolicy Bypass -File check.ps1 -WindowsOnly
param([switch]$WindowsOnly)
$ErrorActionPreference = 'Stop'
$script:failed = $false

# Runs a command with everything it says going to a file, so that several can run together without mixing.
function Start-Part([string]$name, [string]$command) {
    $log = "$logs\$name.log"
    $process = Start-Process cmd -ArgumentList "/d /c $command > `"$log`" 2>&1" -NoNewWindow -PassThru
    # Windows PowerShell only keeps the exit code of whoever had the handle read while running.
    $null = $process.Handle
    [pscustomobject]@{ Name = $name; Log = $log; Process = $process }
}

# Says in one line what passed, and shows everything about what did not.
function Complete-Part($part, [int]$minutes = 10) {
    if (-not $part.Process.WaitForExit($minutes * 60000)) {
        taskkill /T /F /PID $part.Process.Id | Out-Null
        $part.Process.WaitForExit()
        $late = "still running after $minutes minutes"
    }
    $lines = @(Get-Content -LiteralPath $part.Log -Encoding UTF8)
    if ($part.Name -eq 'linux') {
        $lines
    } elseif (-not $late -and $part.Process.ExitCode -eq 0) {
        $passed = 0
        $lines | Where-Object { $_ -match '^test result: \w+\. (\d+) passed' } | ForEach-Object { $passed += [int]$Matches[1] }
        "  $($part.Name): $(if ($passed) { "$passed passed" } else { 'ok' })"
    } else {
        "  $($part.Name): FAILED $late"
        $lines | Where-Object { $_ -notmatch '\.\.\. ok$|^ +Compiling ' } | Select-Object -Last 150
    }
    if ($late -or $part.Process.ExitCode) { $script:failed = $true }
}

function Get-CleanTree {
    if (-not (git status --porcelain)) { git rev-parse 'HEAD^{tree}' }
}

Push-Location $PSScriptRoot
try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:Path += ";$HOME\.cargo\bin" }
    # A test program that cannot even open ends quietly, instead of putting a box on the screen of whoever is using the computer. The programs opened from here inherit this.
    Add-Type -Namespace Quiet -Name Errors -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetErrorMode(uint mode);'
    [Quiet.Errors]::SetErrorMode(3) | Out-Null
    $env:WSL_UTF8 = '1'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $logs = "$((cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory)\check"
    New-Item -ItemType Directory -Force $logs | Out-Null
    $tree = Get-CleanTree

    'Windows'
    Complete-Part (Start-Part 'style' 'cargo fmt --check')
    if ($failed) { 'Run cargo fmt to fix it.'; exit 1 }
    if (-not $WindowsOnly) { $linux = Start-Part 'linux' "wsl.exe --cd `"$PSScriptRoot`" -e bash -l check.sh --no-style" }
    # The installer only enters with its feature, and without it nobody would look at its warnings.
    Complete-Part (Start-Part 'warnings' 'cargo clippy --locked --all-targets --features setup -- -D warnings')
    Complete-Part (Start-Part 'build' 'cargo test --locked --no-run')
    if (-not $failed) {
        $engine = Start-Part 'engine' 'cargo test --locked --no-fail-fast --lib'
        $programs = Start-Part 'programs' 'cargo test --locked --no-fail-fast --test *'
        Complete-Part $engine
        Complete-Part $programs
        # The window is the last and runs alone here, because its tests count on the clock and on the focus.
        Complete-Part (Start-Part 'window' 'cargo test --locked --no-fail-fast --bins')
    }
    if ($linux) {
        Complete-Part $linux 15
        if (-not (Select-String -LiteralPath $linux.Log -Pattern '^Linux$' -Quiet)) {
            'Linux could not even start. Without a WSL ready for this, -WindowsOnly checks only this side.'
        }
    }

    if ($failed) { "Something failed. The complete logs are in $logs"; exit 1 }
    "All passed in $([int]$clock.Elapsed.TotalSeconds) s."
    # The push goes through without repeating all this when what passed is exactly what is in the commit.
    if ($linux -and $tree -and $tree -eq (Get-CleanTree)) {
        [IO.File]::WriteAllText("$PSScriptRoot\$(git rev-parse --git-path snout-checked)", "$tree`n")
    }
} finally {
    Pop-Location
}
