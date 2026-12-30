//! Whether this processor has what the CPU backend was compiled for.

/// The floor, as the build named it (`armv8.2-a+dotprod`, `avx2+fma…`).
pub const FLOOR: &str = env!("ARTO_CPU_FLOOR_NAME");

/// The features of the floor this processor lacks. Empty means the backend
/// may run.
pub fn missing() -> Vec<&'static str> {
    env!("ARTO_CPU_FLOOR_FEATURES")
        .split(',')
        .filter(|feature| !feature.is_empty() && !has(feature))
        .collect()
}

#[cfg(target_arch = "aarch64")]
fn has(feature: &str) -> bool {
    match feature {
        "dotprod" => std::arch::is_aarch64_feature_detected!("dotprod"),
        "i8mm" => std::arch::is_aarch64_feature_detected!("i8mm"),
        "fp16" => std::arch::is_aarch64_feature_detected!("fp16"),
        "sve" => std::arch::is_aarch64_feature_detected!("sve"),
        "sve2" => std::arch::is_aarch64_feature_detected!("sve2"),
        "lse" => std::arch::is_aarch64_feature_detected!("lse"),
        // build.rs admits only the names above.
        _ => true,
    }
}

#[cfg(target_arch = "x86_64")]
fn has(feature: &str) -> bool {
    match feature {
        "sse4.2" => std::arch::is_x86_feature_detected!("sse4.2"),
        "avx" => std::arch::is_x86_feature_detected!("avx"),
        "avx2" => std::arch::is_x86_feature_detected!("avx2"),
        "bmi2" => std::arch::is_x86_feature_detected!("bmi2"),
        "fma" => std::arch::is_x86_feature_detected!("fma"),
        "f16c" => std::arch::is_x86_feature_detected!("f16c"),
        "avx512f" => std::arch::is_x86_feature_detected!("avx512f"),
        _ => true,
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
fn has(_feature: &str) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests run on the machine that built them, which is at or above
    /// the floor unless the floor was set for another machine on purpose.
    #[test]
    fn the_build_machine_is_above_its_own_floor() {
        assert_eq!(missing(), Vec::<&str>::new(), "floor {FLOOR}");
    }
}
