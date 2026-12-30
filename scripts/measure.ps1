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
$Out = (Resolve-Path $Out).Path
# Through cmd so that vulkaninfo's complaint on a machine without a loader stays
# out of PowerShell's error stream, which 'Stop' would turn into an exception.
$vulkan = if (Get-Command vulkaninfo -ErrorAction SilentlyContinue) { cmd /c 'vulkaninfo --summary 2>nul' | Select-String -Pattern 'deviceName|driverName|apiVersion' } else { @() }
# .NET writes the files: Out-File and Tee-Object write UTF-16 or a byte-order
# mark here, and the summary is read by tools that expect plain UTF-8.
[IO.File]::WriteAllLines((Join-Path $Out 'system.txt'), [string[]]@(
  (Get-Date).ToUniversalTime().ToString('o')
  (Get-CimInstance Win32_OperatingSystem).Caption + ' ' + (Get-CimInstance Win32_OperatingSystem).Version + ' ' + $env:PROCESSOR_ARCHITECTURE
  (Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) driver $($_.DriverVersion)" })
  (& $Engine --version)
  $vulkan
))
$summary = Join-Path $Out 'summary.jsonl'
# Start-Process rather than &: Windows PowerShell turns the first line a
# native program writes to a redirected stderr into an exception, and bench
# logs there.
function Invoke-Bench([string]$Mode, [string[]]$More) {
  $argv = @('--mode', $Mode, '--engine', $Engine, '--model', $Model, '--doc', $doc, '--out', $Out) + $More |
    ForEach-Object { '"' + $_ + '"' }
  $lines = Join-Path $Out "$Mode.jsonl"
  $run = Start-Process -FilePath $Bench -ArgumentList $argv -NoNewWindow -Wait -PassThru `
    -RedirectStandardOutput $lines -RedirectStandardError (Join-Path $Out "stderr-$Mode.txt")
  if ($run.ExitCode -ne 0) { throw "bench --mode $Mode exited with $($run.ExitCode); see stderr-$Mode.txt" }
  [IO.File]::AppendAllText($summary, [IO.File]::ReadAllText($lines))
  Get-Content $lines
}
Invoke-Bench engine @('--runs', '3', '--timeout', '900')
Invoke-Bench crash @('--timeout', '900')
Invoke-Bench cancel @('--timeout', '900')
Write-Host "results in $Out; send the directory (Compress-Archive $Out $Out.zip)"
