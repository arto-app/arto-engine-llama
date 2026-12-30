# Link the static C runtime into llama.cpp as the Rust side does (crt-static);
# with Ninja the cmake crate does not pass /MT itself. CMP0091 is NEW for
# llama.cpp (policy range 3.14...3.28), so this is honoured.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
