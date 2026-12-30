{
  description = "An Arto extension that runs GGUF models with llama.cpp";

  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz";
    rust-overlay = {
      url = "git+https://github.com/oxalica/rust-overlay?shallow=1";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
    nix-github-release = {
      url = "github:lambdalisue/nix-github-release/v0.1.4";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      crane,
      nix-github-release,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system);
      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
      rustFor = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
      # What llama.cpp needs at build time beyond the Rust toolchain: CMake
      # and, on Linux, the shader compiler to run, and the Vulkan headers and
      # the loader's library to compile against. The executable does not
      # link the loader; it looks for it at run time (src/vulkan.rs).
      llamaNativeBuildInputs =
        pkgs: [ pkgs.cmake ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.shaderc ];
      llamaBuildInputs =
        pkgs:
        pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
          pkgs.vulkan-headers
          pkgs.vulkan-loader
          pkgs.spirv-headers
        ];
      # The CPU floor, as scripts/build.sh sets it: see src/floor.rs.
      floorFor =
        pkgs:
        if pkgs.stdenv.hostPlatform.isLinux && pkgs.stdenv.hostPlatform.isAarch64 then
          {
            GGML_CPU_ARM_ARCH = "armv8.2-a+dotprod";
            CMAKE_TOOLCHAIN_FILE = "${./cmake/linux-arm64-floor.cmake}";
          }
        else if pkgs.stdenv.hostPlatform.isx86_64 then
          {
            GGML_SSE42 = "ON";
            GGML_AVX = "ON";
            GGML_AVX2 = "ON";
            GGML_BMI2 = "ON";
            GGML_FMA = "ON";
            GGML_F16C = "ON";
          }
        else
          { };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          inherit (pkgs) lib;
          craneLib = (crane.mkLib pkgs).overrideToolchain rustFor;
          # The tag this flake was fetched at, from VERSION; see
          # github:lambdalisue/nix-github-release.
          version = nix-github-release.lib.version { inherit self; };
          build = {
            pname = "arto-engine-llama";
            # Cargo.toml's placeholder, so the dependency layer stays cached
            # across releases; the package itself is stamped with the version.
            version = "0.0.0";
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [
                ./Cargo.toml
                ./Cargo.lock
                ./build.rs
                ./THIRD-PARTY-LICENSES
                ./src
                ./tests
                ./cmake
                ./xtask
              ];
            };
            cargoExtraArgs =
              "--locked -p arto-engine-llama --bin arto-engine-llama"
              + lib.optionalString pkgs.stdenv.hostPlatform.isLinux " --features vulkan";
            strictDeps = true;
            nativeBuildInputs = llamaNativeBuildInputs pkgs;
            buildInputs =
              llamaBuildInputs pkgs ++ lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ];
            # The tests run in CI and with `just test`.
            doCheck = false;
          }
          // floorFor pkgs;
          arto-engine-llama = craneLib.buildPackage (
            nix-github-release.lib.stampCargo { inherit pkgs version; } (
              build
              // {
                cargoArtifacts = craneLib.buildDepsOnly build;
                meta.mainProgram = "arto-engine-llama";
              }
            )
          );
        in
        {
          inherit arto-engine-llama;
          default = arto-engine-llama;
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          rust = rustFor pkgs;
        in
        {
          default = pkgs.mkShell {
            packages = [
              rust
              pkgs.just
              pkgs.nixfmt
              pkgs.cargo-about # `just licenses`
              pkgs.actionlint # `just workflows`
              pkgs.zizmor # `just workflows`
            ]
            ++ llamaNativeBuildInputs pkgs
            ++ llamaBuildInputs pkgs
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ];
            # Nix sets DEVELOPER_DIR to its own SDK, which has no Metal
            # compiler; llama.cpp embeds the shader source and compiles it
            # at run time instead.
            shellHook = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isDarwin ''
              unset DEVELOPER_DIR
            '';
          };

          # Compile and link for macOS on Linux (`just dist aarch64-apple-darwin`),
          # the way Arto compiles its own macOS app: against Apple's SDK, with
          # lld, which signs what it links for arm64 ad hoc. CMake builds
          # llama.cpp with the same compiler, since the cmake crate takes it
          # from CC_aarch64_apple_darwin.
          cross =
            let
              llvm = pkgs.llvmPackages;
              # The compiler without its Nix wrapper, which would add the
              # host's headers and libraries. Options from a configuration
              # file, as clang does not warn there of one a call has no use
              # for, such as the linker of a compile.
              clangConfig = pkgs.writeText "darwin-clang.cfg" ''
                --target=arm64-apple-darwin
                -resource-dir ${llvm.clang}/resource-root
                -fuse-ld=lld
                -B${llvm.lld}/bin
              '';
              clang = pkgs.writeShellScript "darwin-clang" ''
                exec ${llvm.clang-unwrapped}/bin/clang --config=${clangConfig} "$@"
              '';
              clangxx = pkgs.writeShellScript "darwin-clang++" ''
                exec ${llvm.clang-unwrapped}/bin/clang++ --config=${clangConfig} "$@"
              '';
              # What clang compiles an Objective-C `@available` check into. On
              # a Mac it comes from compiler-rt, which this toolchain does not
              # have for the target; dyld's own check is what compiler-rt
              # calls as well.
              availability = pkgs.runCommand "darwin-availability" { } ''
                cat > availability.c <<'EOF'
                #include <stdbool.h>
                #include <stdint.h>
                typedef struct {
                  uint32_t platform;
                  uint32_t version;
                } dyld_build_version_t;
                extern bool _availability_version_check(uint32_t count, const dyld_build_version_t versions[]);
                int32_t __isPlatformVersionAtLeast(uint32_t platform, uint32_t major, uint32_t minor, uint32_t subminor) {
                  dyld_build_version_t version = { platform, (major << 16) | (minor << 8) | subminor };
                  return _availability_version_check(1, &version);
                }
                int32_t __isOSVersionAtLeast(int32_t major, int32_t minor, int32_t subminor) {
                  return __isPlatformVersionAtLeast(1, major, minor, subminor);
                }
                EOF
                ${clang} -O2 -c availability.c -o availability.o
                mkdir -p "$out/lib"
                ${llvm.llvm}/bin/llvm-ar rcs "$out/lib/libdarwin-availability.a" availability.o
              '';
            in
            pkgs.mkShell {
              packages = [
                (rust.override { targets = [ "aarch64-apple-darwin" ]; })
                llvm.llvm # `llvm-otool`, which the build workflow checks with
                pkgs.just
                pkgs.cmake
              ];
              CC_aarch64_apple_darwin = clang;
              CXX_aarch64_apple_darwin = clangxx;
              AR_aarch64_apple_darwin = "${llvm.llvm}/bin/llvm-ar";
              RANLIB_aarch64_apple_darwin = "${llvm.llvm}/bin/llvm-ranlib";
              CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER = clang;
              CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS = "-C link-arg=${availability}/lib/libdarwin-availability.a";
              SDKROOT = pkgs.runCommand "macos-sdk-26.1" { } ''
                mkdir -p "$out"
                tar -xJf ${
                  pkgs.fetchurl {
                    url = "https://github.com/joseluisq/macosx-sdks/releases/download/26.1/MacOSX26.1.sdk.tar.xz";
                    sha256 = "beee7212d265a6d2867d0236cc069314b38d5fb3486a6515734e76fa210c784c";
                  }
                } --strip-components=1 -C "$out"
              '';
            };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
