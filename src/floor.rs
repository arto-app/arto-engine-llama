//! The instruction set the CPU backend is compiled for, read from the same
//! `GGML_*` variables the build hands to ggml.
//!
//! ggml compiles its kernels for one set; there is no run-time dispatch in a
//! single executable. `-march` also lets the compiler use that architecture's
//! instructions anywhere in the backend (LSE atomics from armv8.1-a on), so
//! a processor below the floor dies with an illegal instruction at the first
//! one, wherever it is. This module only names what the processor must have;
//! `build.rs` bakes it into the executable and [`crate::cpu`] checks it before
//! the backend runs.

/// The variables read, so that the build reruns when one changes.
pub const ENV: &[&str] = &[
    "GGML_CPU_ARM_ARCH",
    "GGML_SSE42",
    "GGML_AVX",
    "GGML_AVX2",
    "GGML_BMI2",
    "GGML_FMA",
    "GGML_F16C",
    "GGML_AVX512",
];

/// The x86 options ggml offers, with the feature each needs as
/// `is_x86_feature_detected!` names it, and whether ggml turns it on by
/// default for a build that is not `GGML_NATIVE`.
const X86: &[(&str, &str, bool)] = &[
    ("GGML_SSE42", "sse4.2", true),
    ("GGML_AVX", "avx", true),
    ("GGML_AVX2", "avx2", true),
    ("GGML_BMI2", "bmi2", true),
    ("GGML_FMA", "fma", true),
    ("GGML_F16C", "f16c", true),
    ("GGML_AVX512", "avx512f", false),
];

/// The arm64 extensions a `GGML_CPU_ARM_ARCH` string may add with `+`, as
/// `is_aarch64_feature_detected!` names them.
pub const ARM_EXTENSIONS: &[&str] = &["dotprod", "i8mm", "fp16", "sve", "sve2", "lse"];

/// What ggml assumes without `GGML_CPU_ARM_ARCH` on arm64.
const ARM_DEFAULT: &str = "armv8-a";

/// The floor for a target, from the environment: its name for messages, and
/// the features a processor must report.
pub fn from_env(
    target_arch: &str,
    env: impl Fn(&str) -> Option<String>,
) -> Result<(String, Vec<&'static str>), String> {
    match target_arch {
        "aarch64" => {
            let arch = env("GGML_CPU_ARM_ARCH").unwrap_or_else(|| ARM_DEFAULT.to_string());
            arm_features(&arch).map(|features| (arch, features))
        }
        "x86_64" => {
            let features: Vec<&str> = X86
                .iter()
                .filter(|(option, _, default)| cmake_truthy(env(option).as_deref(), *default))
                .map(|(_, feature, _)| *feature)
                .collect();
            Ok((features.join("+"), features))
        }
        _ => Ok((target_arch.to_string(), Vec::new())),
    }
}

/// The features behind an arm64 `-march` string such as `armv8.2-a+dotprod`:
/// what the base version makes mandatory, then each `+` extension. A `+no…`
/// takes an extension away and asks for nothing.
pub fn arm_features(arch: &str) -> Result<Vec<&'static str>, String> {
    let mut parts = arch.split('+');
    let base = parts.next().unwrap_or_default();
    let mut features = Vec::new();
    match arm_version(base) {
        Some((8, minor)) if minor >= 1 => features.push("lse"),
        Some((major, _)) if major >= 9 => features.extend(["lse", "sve2"]),
        Some(_) => {}
        None => return Err(format!("{arch}: not an armv8/armv9 architecture")),
    }
    for extension in parts.filter(|part| !part.is_empty() && !part.starts_with("no")) {
        match ARM_EXTENSIONS.iter().find(|known| **known == extension) {
            Some(known) if !features.contains(known) => features.push(*known),
            Some(_) => {}
            None => {
                return Err(format!(
                    "{arch}: no run-time check for +{extension}; add it to src/floor.rs"
                ));
            }
        }
    }
    Ok(features)
}

/// `armv8.2-a` → (8, 2); `armv9-a` → (9, 0).
fn arm_version(base: &str) -> Option<(u32, u32)> {
    let version = base.strip_prefix("armv")?.strip_suffix("-a")?;
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// CMake's reading of a boolean cache entry.
fn cmake_truthy(value: Option<&str>, default: bool) -> bool {
    match value.map(|value| value.trim().to_ascii_uppercase()) {
        None => default,
        Some(value) => {
            !matches!(
                value.as_str(),
                "" | "0" | "OFF" | "NO" | "FALSE" | "N" | "IGNORE" | "NOTFOUND"
            ) && !value.ends_with("-NOTFOUND")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_arm_floor_asks_for_nothing() {
        assert_eq!(arm_features("armv8-a").unwrap(), Vec::<&str>::new());
    }

    #[test]
    fn extensions_and_the_base_version_add_features() {
        assert_eq!(
            arm_features("armv8.2-a+dotprod+i8mm").unwrap(),
            vec!["lse", "dotprod", "i8mm"]
        );
        assert_eq!(
            arm_features("armv9-a+i8mm").unwrap(),
            vec!["lse", "sve2", "i8mm"]
        );
    }

    #[test]
    fn a_removed_extension_asks_for_nothing() {
        assert_eq!(arm_features("armv8.2-a+nosve").unwrap(), vec!["lse"]);
    }

    #[test]
    fn an_extension_without_a_check_fails_the_build() {
        assert!(arm_features("armv8.2-a+crypto").is_err());
        assert!(arm_features("native").is_err());
    }

    #[test]
    fn x86_takes_ggml_defaults_unless_the_environment_turns_one_off() {
        let (name, features) = from_env("x86_64", |_| None).unwrap();
        assert_eq!(
            features,
            vec!["sse4.2", "avx", "avx2", "bmi2", "fma", "f16c"]
        );
        assert_eq!(name, "sse4.2+avx+avx2+bmi2+fma+f16c");
        let (_, features) = from_env("x86_64", |option| match option {
            "GGML_AVX2" => Some("OFF".to_string()),
            "GGML_AVX512" => Some("1".to_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(
            features,
            vec!["sse4.2", "avx", "bmi2", "fma", "f16c", "avx512f"]
        );
    }

    #[test]
    fn aarch64_reads_the_architecture_string() {
        let (name, features) =
            from_env("aarch64", |_| Some("armv8.2-a+dotprod".to_string())).unwrap();
        assert_eq!(name, "armv8.2-a+dotprod");
        assert_eq!(features, vec!["lse", "dotprod"]);
        let (name, features) = from_env("aarch64", |_| None).unwrap();
        assert_eq!(name, "armv8-a");
        assert!(features.is_empty());
    }
}
