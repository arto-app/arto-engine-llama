#!/bin/sh
# Measure the engine on this machine: start, devices, a page of translations
# three times, the same texts in one request, a crash and a cancellation.
#
#   sh scripts/measure.sh <arto-engine-llama> <bench> <model.gguf> [results-dir]
#
# `bench` and the engine are the executables built for this machine
# (`cargo build --release [--features vulkan]`). Results land in the results
# directory: `summary.jsonl` holds one JSON line per measurement, the
# `*.txt` files hold the translations, `system.txt` says what the machine is.
set -eu
engine=$1; bench=$2; model=$3; out=${4:-results-$(date +%Y%m%d-%H%M%S)}
here=$(cd "$(dirname "$0")/.." && pwd)
doc=$here/bench/lighthouse.md
mkdir -p "$out"
{
  date -u +%Y-%m-%dT%H:%M:%SZ
  uname -a
  "$engine" --version
  command -v vulkaninfo >/dev/null 2>&1 && vulkaninfo --summary 2>/dev/null | sed -n '/^Devices/,$p' | head -40
  command -v nvidia-smi >/dev/null 2>&1 && nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv
  command -v system_profiler >/dev/null 2>&1 && system_profiler SPDisplaysDataType 2>/dev/null | head -20
} > "$out/system.txt" 2>&1 || true
# Written to the file, not piped through tee: a pipe would hide a failed run
# behind tee's exit code.
{
  "$bench" --mode engine --engine "$engine" --model "$model" --doc "$doc" --runs 3 --out "$out" --timeout 900
  "$bench" --mode crash  --engine "$engine" --model "$model" --doc "$doc" --out "$out" --timeout 900
  "$bench" --mode cancel --engine "$engine" --model "$model" --doc "$doc" --out "$out" --timeout 900
} > "$out/summary.jsonl" 2> "$out/stderr.txt"
cat "$out/summary.jsonl"
echo "results in $out; send the directory (tar czf $out.tgz $out)"
