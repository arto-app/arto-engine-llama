#!/bin/sh
# Make the Vulkan path fail at each stage and see the engine finish on the
# CPU. Needs lavapipe (mesa-vulkan-drivers) and the layer from build.sh.
#
#   sh scripts/vulkan-fault/run.sh <engine> <bench> <model.gguf> <out dir>
#
# The byte counts are this model's (PLaMo 3 translate 0.8B Q4_0), read off
# an ARTO_VK_FAULT_LOG=1 run: the weights are one 316,561,408-byte buffer,
# the context adds 364,179,520 bytes (output, KV cache, compute buffers),
# and the first decode asks for 1,024 more.
set -u
engine=$1; bench=$2; model=$3; out=$4
here=$(cd "$(dirname "$0")" && pwd)
doc=$here/../../bench/lighthouse.md
mkdir -p "$out"
export RUST_LOG=info GGML_VK_VISIBLE_DEVICES=0
export VK_LAYER_PATH=$here VK_LOADER_LAYERS_ENABLE=VK_LAYER_ARTO_fault
status=0
device=auto
# run <name> <texts> finishes|dies|cpu <env>...: "finishes" wants every text
# answered, "dies" wants the process gone, "cpu" wants every text answered
# without a single Vulkan allocation.
run() {
  name=$1; limit=$2; expect=$3; shift 3
  rm -rf "$out/$name" "$out/$name.jsonl" "$out/$name.err"
  env "$@" "$bench" --mode engine --engine "$engine" --model "$model" --doc "$doc" --device "$device" \
    --runs 1 --limit "$limit" --timeout 900 --out "$out/$name" > "$out/$name.jsonl" 2> "$out/$name.err"
  exit=$?
  grep -E 'fault layer\] vkAllocateMemory|the GPU failed|loaded the model' "$out/$name.err" | perl -pe 's/\e\[[0-9;]*m//g' | cut -c1-200
  answered=$(grep -c . "$out/$name/engine-run1.txt" 2>/dev/null)
  case $expect in
    dies)
      if [ "$exit" -ne 0 ] && grep -q 'the engine is no longer running' "$out/$name.err"; then
        echo "$name: ok, the engine died (ggml-vulkan does not catch an allocation failure during decode)"
      else
        echo "$name: FAILED (exit $exit; the process was expected to die)"; status=1
      fi ;;
    *)
      if [ "$exit" -eq 0 ] && [ "$answered" = "$limit" ] && ! grep -q '<error: ' "$out/$name/engine-run1.txt"; then
        echo "$name: ok, $answered texts answered"
      else
        echo "$name: FAILED (exit $exit, $answered texts)"; status=1
      fi
      if [ "$expect" = cpu ] && grep -q 'fault layer\] vkAllocateMemory' "$out/$name.err"; then
        echo "$name: FAILED, the CPU was asked for and Vulkan memory was still allocated"; status=1
      fi ;;
  esac
}
echo "=== the weights cannot be allocated on the GPU"
run load-fails 20 finishes ARTO_VK_FAULT_MIN_BYTES=300000000
echo "=== the weights fit, the context's compute buffer does not"
run context-fails 20 finishes ARTO_VK_FAULT_AFTER_BYTES=400000000
echo "=== everything fits until the first decode"
run decode-fails 3 dies ARTO_VK_FAULT_AFTER_BYTES=680740928
echo "=== Arto's restart after that: the GPU is visible and faulty, the CPU is asked for"
device=cpu
run cpu-asked 20 cpu ARTO_VK_FAULT_MIN_BYTES=1
exit $status
