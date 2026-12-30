//! Bakes the CPU floor into the executable: see `src/floor.rs`.

#[path = "src/floor.rs"]
mod floor;

fn main() {
    for variable in floor::ENV {
        println!("cargo:rerun-if-env-changed={variable}");
    }
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").expect("cargo sets the target");
    let (name, features) = match floor::from_env(&target_arch, |key| std::env::var(key).ok()) {
        Ok(floor) => floor,
        Err(reason) => panic!("the CPU floor cannot be checked at run time: {reason}"),
    };
    println!("cargo:rustc-env=ARTO_CPU_FLOOR_NAME={name}");
    println!(
        "cargo:rustc-env=ARTO_CPU_FLOOR_FEATURES={}",
        features.join(",")
    );
}
