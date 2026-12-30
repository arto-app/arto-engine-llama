# The arm64 CPU floor on Linux, appended after every other flag.
#
# llama-cpp-sys-2 forwards the GGML_* environment to CMake and then, on Linux
# aarch64, pins GGML_CPU_ARM_ARCH=armv8-a over it, so ggml-cpu gets
# -march=armv8-a whatever the environment says. The last -march on a command
# line wins, and this rule puts the floor after <FLAGS>. Drop this file, and
# the CMAKE_TOOLCHAIN_FILE line in scripts/build.sh, once the sys crate honours
# the variable; GGML_CPU_ARM_ARCH alone then does the same.
set(CMAKE_C_COMPILE_OBJECT "<CMAKE_C_COMPILER> <DEFINES> <INCLUDES> <FLAGS> -march=armv8.2-a+dotprod -o <OBJECT> -c <SOURCE>")
set(CMAKE_CXX_COMPILE_OBJECT "<CMAKE_CXX_COMPILER> <DEFINES> <INCLUDES> <FLAGS> -march=armv8.2-a+dotprod -o <OBJECT> -c <SOURCE>")
