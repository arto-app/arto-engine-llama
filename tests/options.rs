//! What the executable answers when somebody runs it by hand.

use std::process::Command;

fn output_of(option: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_arto-engine-llama"))
        .arg(option)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_version_is_told_with_the_name_and_the_cpu_floor() {
    let expected = format!(
        "arto-engine-llama {} (cpu floor {})",
        env!("CARGO_PKG_VERSION"),
        arto_engine_llama::cpu::FLOOR
    );
    for option in ["--version", "-V"] {
        assert_eq!(output_of(option).trim_end(), expected, "{option}");
    }
}

#[test]
fn the_help_says_that_arto_starts_it() {
    for option in ["--help", "-h"] {
        let help = output_of(option);
        assert!(help.contains("not run by hand"), "{option}: {help}");
    }
}

#[test]
fn the_licenses_name_llama_cpp_and_the_rust_crates() {
    let licenses = output_of("--licenses");
    for expected in [
        "The ggml authors",
        "Mozilla Foundation",
        "llama-cpp-sys-2",
        "tokio",
        "Apache License",
    ] {
        assert!(licenses.contains(expected), "{expected} is missing");
    }
}
