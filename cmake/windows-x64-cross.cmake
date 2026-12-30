# Build x86_64 Windows on a Windows on ARM machine with clang-cl, from a
# vcvarsarm64_amd64 shell. CMAKE_CROSSCOMPILING stays FALSE on purpose: ggml
# then builds its shader generator with the same compiler, as an x64 program,
# which Windows on ARM runs under emulation. With it TRUE, ggml picks a host
# compiler itself and took the x64-targeting cl.exe that vcvarsarm64_amd64 puts
# first on PATH, whose nested configure failed.
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR AMD64)
set(CMAKE_CROSSCOMPILING FALSE)
set(CMAKE_C_COMPILER clang-cl)
set(CMAKE_CXX_COMPILER clang-cl)
set(CMAKE_C_COMPILER_TARGET x86_64-pc-windows-msvc)
set(CMAKE_CXX_COMPILER_TARGET x86_64-pc-windows-msvc)
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
