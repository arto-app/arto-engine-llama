//! What an executable's first bytes say about where it runs.

const CODE_SIGNATURE: u32 = 0x1d;
const EMBEDDED_SIGNATURE: [u8; 4] = [0xfa, 0xde, 0x0c, 0xc0];

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExecutableError {
    #[error("not an executable for {0}")]
    OtherSystem(String),
    /// macOS kills an arm64 program that carries no signature at all.
    #[error("carries no code signature, so macOS would not run it")]
    Unsigned,
}

pub fn check(target: &str, bytes: &[u8]) -> Result<(), ExecutableError> {
    let fits = match target {
        "aarch64-apple-darwin" => is_mach_o(bytes),
        "aarch64-unknown-linux-gnu" => is_elf(bytes, 183),
        "x86_64-unknown-linux-gnu" => is_elf(bytes, 62),
        "aarch64-pc-windows-msvc" => is_pe(bytes, 0xaa64),
        "x86_64-pc-windows-msvc" => is_pe(bytes, 0x8664),
        _ => false,
    };
    if !fits {
        return Err(ExecutableError::OtherSystem(target.into()));
    }
    if target.ends_with("-apple-darwin") && !is_signed(bytes) {
        return Err(ExecutableError::Unsigned);
    }
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    Some(u16::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(at..end)?.try_into().ok()?))
}

fn is_elf(bytes: &[u8], machine: u16) -> bool {
    bytes.starts_with(b"\x7fELF\x02\x01") && u16_at(bytes, 18) == Some(machine)
}

fn is_pe(bytes: &[u8], machine: u16) -> bool {
    let header = || {
        let at = u32_at(bytes, 0x3c)? as usize;
        Some(bytes.get(at..)?.starts_with(b"PE\0\0") && u16_at(bytes, at + 4) == Some(machine))
    };
    bytes.starts_with(b"MZ") && header() == Some(true)
}

fn is_mach_o(bytes: &[u8]) -> bool {
    u32_at(bytes, 0) == Some(0xfeed_facf) && u32_at(bytes, 4) == Some(0x0100_000c)
}

fn is_signed(bytes: &[u8]) -> bool {
    let signature = || {
        let mut at = 32;
        for _ in 0..u32_at(bytes, 16)? {
            if u32_at(bytes, at)? == CODE_SIGNATURE {
                let start = u32_at(bytes, at + 8)? as usize;
                return Some(bytes.get(start..)?.starts_with(&EMBEDDED_SIGNATURE));
            }
            at = at.checked_add(u32_at(bytes, at + 4)? as usize)?;
        }
        None
    };
    signature() == Some(true)
}

#[cfg(test)]
pub(crate) mod samples {
    fn elf(machine: u16) -> Vec<u8> {
        let mut bytes = b"\x7fELF\x02\x01".to_vec();
        bytes.resize(18, 0);
        bytes.extend(machine.to_le_bytes());
        bytes
    }

    fn pe(machine: u16) -> Vec<u8> {
        let mut bytes = b"MZ".to_vec();
        bytes.resize(0x3c, 0);
        bytes.extend(0x40u32.to_le_bytes());
        bytes.extend(b"PE\0\0");
        bytes.extend(machine.to_le_bytes());
        bytes
    }

    pub fn mach_o(signed: bool) -> Vec<u8> {
        let words: &[u32] = if signed {
            &[
                0xfeed_facf,
                0x0100_000c,
                0,
                2,
                2,
                24,
                0,
                0, // header
                0x1b,
                8, // LC_UUID, only to be stepped over
                0x1d,
                16,
                56,
                4, // LC_CODE_SIGNATURE
                u32::from_le_bytes([0xfa, 0xde, 0x0c, 0xc0]),
            ]
        } else {
            &[0xfeed_facf, 0x0100_000c, 0, 2, 1, 8, 0, 0, 0x1b, 8]
        };
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    pub fn of(target: &str) -> Vec<u8> {
        match target {
            "aarch64-apple-darwin" => mach_o(true),
            "aarch64-unknown-linux-gnu" => elf(183),
            "x86_64-unknown-linux-gnu" => elf(62),
            "aarch64-pc-windows-msvc" => pe(0xaa64),
            "x86_64-pc-windows-msvc" => pe(0x8664),
            other => panic!("no sample for {other}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::TARGETS;

    #[test]
    fn an_executable_fits_only_the_system_it_was_built_for() {
        for target in TARGETS {
            for built_for in TARGETS {
                assert_eq!(
                    check(target, &samples::of(built_for)).is_ok(),
                    target == built_for,
                    "{built_for} as {target}"
                );
            }
        }
    }

    #[test]
    fn a_file_cut_short_is_not_an_executable() {
        for target in TARGETS {
            let whole = samples::of(target);
            for length in 0..whole.len() {
                assert!(
                    check(target, &whole[..length]).is_err(),
                    "{target} {length}"
                );
            }
        }
    }

    #[test]
    fn a_macos_executable_without_a_signature_is_refused() {
        assert_eq!(
            check("aarch64-apple-darwin", &samples::mach_o(false)),
            Err(ExecutableError::Unsigned)
        );
    }
}
