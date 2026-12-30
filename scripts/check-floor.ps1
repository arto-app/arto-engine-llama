# Check that the CPU floor the executable reports (`--version`) is what
# ggml-cpu was compiled with, from the compiler command CMake recorded in
# compile_commands.json (scripts\build.cmd asks for it). See
# scripts/check-floor.sh for why.
#
#   powershell -File scripts\check-floor.ps1 <release dir>
param([Parameter(Mandatory)][string]$Dir)
$ErrorActionPreference = 'Stop'
$engine = Join-Path $Dir 'arto-engine-llama.exe'
$version = & $engine --version
if ($version -notmatch '\(cpu floor (.*)\)') { throw "no floor in '$version'" }
$floor = $Matches[1]
$commands = Get-ChildItem -Path (Join-Path $Dir 'build') -Recurse -Filter compile_commands.json |
  Where-Object { $_.FullName -match 'llama-cpp-sys-2' -and $_.FullName -notmatch 'vulkan-shaders-gen' } |
  Select-Object -First 1
if (-not $commands) { throw "no compile_commands.json for llama.cpp under $Dir\build" }
$entry = Get-Content -Raw $commands.FullName | ConvertFrom-Json |
  Where-Object { $_.file -match 'ggml-cpu[/\\]ggml-cpu\.c$' } | Select-Object -First 1
if (-not $entry) { throw "no entry for ggml-cpu.c in $($commands.FullName)" }
$flags = @($entry.command -split '\s+' | Where-Object { $_ -cmatch '^(-m(arch=|sse|avx|bmi|fma|f16c)|/arch:)' })
Write-Host "floor reported: $floor"
Write-Host "ggml-cpu flags: $($flags -join ' ')"
$problems = @()
if ($floor -like 'armv*') {
  # The last -march wins.
  $last = @($flags | Where-Object { $_ -like '-march=*' }) | Select-Object -Last 1
  if ($last -ne "-march=$floor") { $problems += "compiled with '$last', the executable reports '$floor'" }
} else {
  # clang-cl spells the x86 floor as /arch:AVX2, which for ggml implies AVX, FMA, F16C and BMI2.
  $has = @{}
  foreach ($f in $flags) {
    switch -Regex ($f) {
      '^/arch:AVX512$' { 'avx512f','avx2','avx','fma','f16c','bmi2','sse4.2' | ForEach-Object { $has[$_] = $true } }
      '^/arch:AVX2$' { 'avx2','avx','fma','f16c','bmi2','sse4.2' | ForEach-Object { $has[$_] = $true } }
      '^/arch:AVX$' { 'avx','sse4.2' | ForEach-Object { $has[$_] = $true } }
      '^-msse4(\.2)?$' { $has['sse4.2'] = $true }
      '^-m(avx512f|avx2|avx|bmi2|fma|f16c)$' { $has[$Matches[1]] = $true }
    }
  }
  foreach ($feature in $floor -split '\+') {
    if (-not $has[$feature]) { $problems += "the executable reports $feature, ggml-cpu was compiled without it" }
  }
  foreach ($feature in $has.Keys) {
    if (($floor -split '\+') -notcontains $feature) { $problems += "ggml-cpu was compiled with $feature, which the executable does not report" }
  }
}
if ($problems) { throw "check-floor: $($problems -join '; ')" }
Write-Host 'check-floor: the floor and the flags agree'
