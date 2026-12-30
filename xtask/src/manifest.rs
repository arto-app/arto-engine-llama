//! `arto-extension.json`, by which Arto finds, checks and starts the engine.

use crate::executable::{self, ExecutableError};
use arto_engine_llama::protocol::PROTOCOL_VERSION;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE_NAME: &str = "arto-extension.json";

pub const TARGETS: [&str; 5] = [
    "aarch64-apple-darwin",
    "aarch64-pc-windows-msvc",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
];

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("not a release version: {0}")]
    Version(String),
    #[error("{asset}: {source}")]
    Read {
        asset: String,
        source: std::io::Error,
    },
    #[error("{asset}: {source}")]
    Executable {
        asset: String,
        source: ExecutableError,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    manifest_version: u32,
    kind: &'static str,
    id: &'static str,
    name: &'static str,
    version: String,
    description: &'static str,
    protocol_version: u32,
    executables: BTreeMap<&'static str, Executable>,
}

#[derive(Serialize)]
struct Executable {
    asset: String,
    sha256: String,
}

pub fn asset_name(target: &str) -> String {
    let suffix = if target.contains("-windows-") {
        ".exe"
    } else {
        ""
    };
    format!("arto-engine-llama-{target}{suffix}")
}

/// The manifest of `version` for the executables in `dist`, every one of
/// which has to be there and be for the system its name says.
pub fn build(version: &str, dist: &Path) -> Result<Manifest, ManifestError> {
    let version = version.strip_prefix('v').unwrap_or(version);
    if !is_version(version) {
        return Err(ManifestError::Version(version.into()));
    }
    let executables = TARGETS
        .into_iter()
        .map(|target| {
            let asset = asset_name(target);
            let bytes = std::fs::read(dist.join(&asset)).map_err(|source| ManifestError::Read {
                asset: asset.clone(),
                source,
            })?;
            executable::check(target, &bytes).map_err(|source| ManifestError::Executable {
                asset: asset.clone(),
                source,
            })?;
            let sha256 = sha256(&bytes);
            Ok((target, Executable { asset, sha256 }))
        })
        .collect::<Result<_, _>>()?;
    Ok(Manifest {
        manifest_version: 2,
        kind: "engine",
        id: "llama",
        name: "llama.cpp engine",
        version: version.into(),
        description: "Runs the models of Arto's Built-in lenses with llama.cpp",
        protocol_version: PROTOCOL_VERSION,
        executables,
    })
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_version(text: &str) -> bool {
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|pre| {
            pre.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executable::samples;
    use serde_json::json;
    use tempfile::TempDir;

    fn dist() -> TempDir {
        let dir = TempDir::new().unwrap();
        for target in TARGETS {
            std::fs::write(dir.path().join(asset_name(target)), samples::of(target)).unwrap();
        }
        dir
    }

    #[test]
    fn the_manifest_is_what_arto_reads() {
        let dist = dist();
        let mut manifest = serde_json::to_value(build("0.1.0", dist.path()).unwrap()).unwrap();
        let executables = manifest["executables"].take();

        assert_eq!(
            manifest,
            json!({
                "manifestVersion": 2,
                "kind": "engine",
                "id": "llama",
                "name": "llama.cpp engine",
                "version": "0.1.0",
                "description": "Runs the models of Arto's Built-in lenses with llama.cpp",
                "protocolVersion": 1,
                "executables": null
            })
        );
        let assets: BTreeMap<&str, &str> = executables
            .as_object()
            .unwrap()
            .iter()
            .map(|(target, executable)| (target.as_str(), executable["asset"].as_str().unwrap()))
            .collect();
        assert_eq!(
            assets,
            BTreeMap::from([
                (
                    "aarch64-apple-darwin",
                    "arto-engine-llama-aarch64-apple-darwin"
                ),
                (
                    "x86_64-unknown-linux-gnu",
                    "arto-engine-llama-x86_64-unknown-linux-gnu"
                ),
                (
                    "aarch64-unknown-linux-gnu",
                    "arto-engine-llama-aarch64-unknown-linux-gnu"
                ),
                (
                    "x86_64-pc-windows-msvc",
                    "arto-engine-llama-x86_64-pc-windows-msvc.exe"
                ),
                (
                    "aarch64-pc-windows-msvc",
                    "arto-engine-llama-aarch64-pc-windows-msvc.exe"
                ),
            ])
        );
    }

    #[test]
    fn a_hash_is_the_published_sha_256_in_lower_case_hex() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn every_executable_is_listed_with_the_hash_of_its_own_file() {
        let dist = dist();

        let manifest = serde_json::to_value(build("0.1.0", dist.path()).unwrap()).unwrap();

        for target in TARGETS {
            let executable = &manifest["executables"][target];
            let file = dist.path().join(executable["asset"].as_str().unwrap());
            assert_eq!(executable["sha256"], sha256(&std::fs::read(file).unwrap()));
        }
    }

    #[test]
    fn the_version_is_the_tag_without_its_v() {
        let dist = dist();
        for (tag, version) in [("v1.2.3", "1.2.3"), ("0.0.0-ci", "0.0.0-ci")] {
            assert_eq!(build(tag, dist.path()).unwrap().version, version);
        }
        for tag in ["", "v1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "nightly"] {
            assert!(build(tag, dist.path()).is_err(), "{tag}");
        }
    }

    #[test]
    fn a_missing_executable_leaves_no_manifest_to_publish() {
        for target in TARGETS {
            let dist = dist();
            std::fs::remove_file(dist.path().join(asset_name(target))).unwrap();
            let error = build("0.1.0", dist.path()).err().unwrap().to_string();
            assert!(error.contains(target), "{error}");
        }
    }

    #[test]
    fn an_executable_under_another_system_s_name_is_refused() {
        let dist = dist();
        std::fs::write(
            dist.path().join(asset_name("x86_64-unknown-linux-gnu")),
            samples::of("aarch64-unknown-linux-gnu"),
        )
        .unwrap();
        assert!(build("0.1.0", dist.path()).is_err());
    }
}
