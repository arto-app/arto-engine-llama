# Measure the engine on this machine: start, devices, a page of translations
# three times, the same texts in one request, a crash and a cancellation.
#
#   powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 <arto-engine-llama.exe> <bench.exe> <model.gguf> [results-dir]
#
# Results land in the results directory: summary.jsonl holds one JSON line per
# measurement, the *.txt files hold the translations, system.txt says what the
# machine is.
param([Parameter(Mandatory)][string]$Engine, [Parameter(Mandatory)][string]$Bench, [Parameter(Mandatory)][string]$Model,
      [string]$Out = "results-$(Get-Date -Format yyyyMMdd-HHmmss)")
$ErrorActionPreference = 'Stop'
$doc = Join-Path (Split-Path -Parent $PSScriptRoot) 'bench\lighthouse.md'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
@(
  (Get-Date).ToUniversalTime().ToString('o')
  (Get-CimInstance Win32_OperatingSystem).Caption + ' ' + (Get-CimInstance Win32_OperatingSystem).Version + ' ' + $env:PROCESSOR_ARCHITECTURE
  (Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) driver $($_.DriverVersion)" })
  (& $Engine --version)
  (if (Get-Command vulkaninfo -ErrorAction SilentlyContinue) { vulkaninfo --summary 2>$null | Select-String -Pattern 'deviceName|driverName|apiVersion' })
) | Out-File -Encoding utf8 (Join-Path $Out 'system.txt')
$summary = Join-Path $Out 'summary.jsonl'
& $Bench --mode engine --engine $Engine --model $Model --doc $doc --runs 3 --out $Out 2>> (Join-Path $Out 'stderr.txt') | Tee-Object -FilePath $summary
& $Bench --mode crash  --engine $Engine --model $Model --doc $doc --out $Out 2>> (Join-Path $Out 'stderr.txt') | Tee-Object -FilePath $summary -Append
& $Bench --mode cancel --engine $Engine --model $Model --doc $doc --out $Out 2>> (Join-Path $Out 'stderr.txt') | Tee-Object -FilePath $summary -Append
Write-Host "results in $Out; send the directory (Compress-Archive $Out $Out.zip)"
