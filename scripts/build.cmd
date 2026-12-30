@echo off
rem Build the release engine and bench on Windows on ARM with the CPU floor:
rem for this machine (arm64) or for x64 (`scripts\build.cmd x64`), then check
rem the floor the executable reports against the flags ggml-cpu got.
rem
rem Needs Visual Studio Build Tools (clang-cl, Ninja), CMake, the Vulkan SDK
rem (VULKAN_SDK), Rust, and long paths: LongPathsEnabled in the registry,
rem `git config --global core.longpaths true`, and short CARGO_HOME and
rem CARGO_TARGET_DIR (C:\c, C:\t), since cargo's checkout of llama.cpp exceeds
rem 260 characters otherwise.
setlocal
set "here=%~dp0.."
set "arch=%~1"
if "%arch%"=="" set "arch=arm64"
if not defined VCVARS_DIR set "VCVARS_DIR=C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build"
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%here%\target"
set CC=clang-cl
set CXX=clang-cl
set CMAKE_GENERATOR=Ninja
set LLAMA_STATIC_CRT=1
set CMAKE_EXPORT_COMPILE_COMMANDS=ON
if "%arch%"=="x64" (
  call "%VCVARS_DIR%\vcvarsarm64_amd64.bat" || exit /b 1
  set "CMAKE_TOOLCHAIN_FILE=%here:\=/%/cmake/windows-x64-cross.cmake"
  set CC_x86_64_pc_windows_msvc=clang-cl
  set CXX_x86_64_pc_windows_msvc=clang-cl
  set GGML_SSE42=ON
  set GGML_AVX=ON
  set GGML_AVX2=ON
  set GGML_BMI2=ON
  set GGML_FMA=ON
  set GGML_F16C=ON
  rustup target add x86_64-pc-windows-msvc >nul
  set "target=--target x86_64-pc-windows-msvc"
  set "out=%CARGO_TARGET_DIR%\x86_64-pc-windows-msvc\release"
) else (
  call "%VCVARS_DIR%\vcvarsarm64.bat" || exit /b 1
  set "CMAKE_TOOLCHAIN_FILE=%here:\=/%/cmake/windows-static-crt.cmake"
  set GGML_CPU_ARM_ARCH=armv8.2-a+dotprod
  set "target="
  set "out=%CARGO_TARGET_DIR%\release"
)
cd /d "%here%" || exit /b 1
cargo build --release --locked %target% --features vulkan %2 %3 %4 %5
if errorlevel 1 exit /b 1
powershell -NoProfile -ExecutionPolicy Bypass -File "%here%\scripts\check-floor.ps1" "%out%"
if errorlevel 1 exit /b 1
echo built %out%\arto-engine-llama.exe and %out%\bench.exe
