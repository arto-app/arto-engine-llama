#!/bin/sh
# Check that the CPU floor the executable reports (`--version`) is what
# ggml-cpu was compiled with, from the compiler command CMake recorded in
# compile_commands.json (scripts/build.sh asks for it). A floor the build
# baked in but the compiler never saw would refuse processors for nothing;
# one the compiler saw but the build did not know would crash them instead.
#
#   scripts/check-floor.sh <release dir>    # target/release, target/<triple>/release
set -eu
dir=$1
engine=$dir/arto-engine-llama
if ! version=$("$engine" --version 2>/dev/null); then
  # A cross-built x86_64 executable runs under qemu-user, if it is there.
  version=$(qemu-x86_64 -L /usr/x86_64-linux-gnu "$engine" --version)
fi
floor=$(printf '%s\n' "$version" | perl -ne 'print $1 if /\(cpu floor (.*)\)/')
commands=$(find "$dir/build" -path '*llama-cpp-sys-2*' -name compile_commands.json | grep -v vulkan-shaders-gen | head -1)
[ -n "$commands" ] || { echo "check-floor: no compile_commands.json for llama.cpp under $dir/build" >&2; exit 2; }
# The command that compiled ggml-cpu.c, with its JSON escapes undone.
command=$(perl -0ne 'while (/\{[^{}]*\}/g) { my $entry = $&; next unless $entry =~ m{"file":\s*"[^"]*ggml-cpu[/\\\\]+ggml-cpu\.c"}; my ($c) = $entry =~ /"command":\s*"((?:[^"\\\\]|\\\\.)*)"/; $c =~ s/\\\\(.)/$1/g; print $c; last }' "$commands")
[ -n "$command" ] || { echo "check-floor: no entry for ggml-cpu.c in $commands" >&2; exit 2; }
flags=$(printf '%s\n' "$command" | tr ' ' '\n' | grep -E '^-m|^/arch:' || true)
echo "floor reported: $floor"
echo "ggml-cpu flags: $(printf '%s' "$flags" | tr '\n' ' ')"
status=0
case "$floor" in
  armv*)
    # The last -march wins.
    last=$(printf '%s\n' "$flags" | grep -E '^-march=' | tail -1)
    [ "$last" = "-march=$floor" ] || { echo "check-floor: ggml-cpu was compiled with '$last', the executable reports '$floor'" >&2; status=1; }
    ;;
  *)
    for feature in $(printf '%s' "$floor" | tr '+' ' '); do
      case "$feature" in
        sse4.2) pattern='^-msse4(\.2)?$' ;;
        *) pattern="^-m$feature\$" ;;
      esac
      printf '%s\n' "$flags" | grep -Eq "$pattern" || { echo "check-floor: the executable reports $feature, ggml-cpu was compiled without -m$feature" >&2; status=1; }
    done
    for flag in $(printf '%s\n' "$flags" | grep -E '^-m(sse4|avx|bmi2|fma|f16c)' | perl -pe 's/^-msse4(\.2)?$/sse4.2/; s/^-m//'); do
      case "+$floor+" in *"+$flag+"*) ;; *) echo "check-floor: ggml-cpu was compiled with -m$flag, which the executable does not report" >&2; status=1 ;; esac
    done
    ;;
esac
[ $status -eq 0 ] && echo "check-floor: the floor and the flags agree"
exit $status
