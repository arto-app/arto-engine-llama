#!/bin/sh
# Build the release engine and bench with the CPU floor, then check the floor
# the executable reports against the flags ggml-cpu was compiled with.
#
#   scripts/build.sh                                      # this machine
#   scripts/build.sh --target x86_64-unknown-linux-gnu    # x86_64 from arm64 Linux
#
# Linux needs the Vulkan SDK's headers, loader library and glslc at build
# time (Debian: libvulkan-dev glslc spirv-headers); the executable does not link
# the loader.
# The floor: arm64 armv8.2-a+dotprod, x86_64 x86-64-v3 (AVX2, BMI2, FMA, F16C).
set -eu
export CMAKE_EXPORT_COMPILE_COMMANDS=ON
here=$(cd "$(dirname "$0")/.." && pwd)
target=
if [ "${1:-}" = "--target" ]; then
  target=$2
  shift 2
fi
host=$(uname -m)
arch=${target%%-*}
[ -n "$arch" ] || arch=$host
# The target decides the backend and the floor, so a macOS executable built on
# Linux gets Metal rather than Vulkan.
case "$target" in
  *-apple-*) os=Darwin ;;
  *-linux-*) os=Linux ;;
  "") os=$(uname -s) ;;
  *) echo "build.sh: no rule for target $target" >&2; exit 2 ;;
esac
features=
[ "$os" = Linux ] && features=vulkan
case "$arch" in
  aarch64 | arm64)
    if [ "$os" = Linux ]; then
      export GGML_CPU_ARM_ARCH=armv8.2-a+dotprod
      export CMAKE_TOOLCHAIN_FILE="$here/cmake/linux-arm64-floor.cmake"
    fi
    ;;
  x86_64)
    export GGML_SSE42=ON GGML_AVX=ON GGML_AVX2=ON GGML_BMI2=ON GGML_FMA=ON GGML_F16C=ON
    if [ "$os" = Linux ] && [ "$host" = aarch64 ]; then
      export CMAKE_TOOLCHAIN_FILE="$here/cmake/linux-x86_64-cross.cmake"
      export CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc
      export CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++
      export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
    fi
    ;;
esac
# shellcheck disable=SC2086
(cd "$here" && cargo build --release --locked ${target:+--target "$target"} ${features:+--features "$features"} "$@")
out="${CARGO_TARGET_DIR:-$here/target}${target:+/$target}/release"
if [ "$os" = Linux ]; then
  "$here/scripts/check-floor.sh" "$out"
fi
echo "built $out/arto-engine-llama and $out/bench"
