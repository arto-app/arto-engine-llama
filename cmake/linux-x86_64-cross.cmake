# Build x86_64 Linux on an arm64 Linux machine (Debian: crossbuild-essential-amd64
# and libvulkan-dev:amd64). CMake then treats it as a cross build: ggml builds
# its shader generator with the host compiler and leaves the x86 SIMD options
# at their non-native defaults (all off), so scripts/build.sh sets the floor
# through GGML_SSE42 … GGML_F16C.
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER x86_64-linux-gnu-gcc)
set(CMAKE_CXX_COMPILER x86_64-linux-gnu-g++)
set(CMAKE_FIND_ROOT_PATH /usr/x86_64-linux-gnu /usr/lib/x86_64-linux-gnu)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY BOTH)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE BOTH)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE BOTH)
