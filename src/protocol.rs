//! What Arto and the engine say to each other.
//!
//! The protocol is Arto's, and so are its types: this is the `arto-engine`
//! crate under the name the rest of the engine uses.

pub use arto_engine::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_say_what_the_engine_does_with_a_model_file() {
        let capabilities = Capabilities {
            model_file: ModelFile::Required,
            ..Capabilities::default()
        };
        let json = serde_json::to_value(&capabilities).unwrap();
        assert_eq!(json["modelFile"], "required");
    }
}
