//! What Arto and the engine say to each other.
//!
//! JSON-RPC 2.0 in LSP's framing, as Arto's drivers speak it: Arto writes to
//! the engine's standard input and reads its standard output. `initialize`
//! comes first; after it, Arto asks [`TRANSLATE`] and [`CHAT`] for as many
//! texts at a time as it likes, cancels one with [`CANCEL`], and ends the
//! session with [`EXIT`] or by closing the input. The engine tells Arto how
//! far a model has loaded with [`PROGRESS`].

use serde::{Deserialize, Serialize};

/// The version of the protocol this crate speaks, sent in `initialize`.
pub const PROTOCOL_VERSION: u32 = 1;

/// The first request: which protocol, answered with what the engine is and
/// can do.
pub const INITIALIZE: &str = "initialize";
/// Translate texts with a translation model.
pub const TRANSLATE: &str = "engine/translate";
/// Answer texts with a chat model and its own chat template.
pub const CHAT: &str = "engine/chat";
/// From the engine: how far the model a request needs has loaded.
pub const PROGRESS: &str = "engine/progress";
/// From Arto: give up on a request. LSP's own, so a client that speaks LSP
/// has it already.
pub const CANCEL: &str = "$/cancelRequest";
/// From Arto: the session is over and the engine should exit.
pub const EXIT: &str = "exit";

/// The model file cannot be read, or is not a model this engine loads.
pub const MODEL_UNAVAILABLE: i64 = -32020;
/// The engine's backend is not available: no GPU this build can use.
pub const BACKEND_UNAVAILABLE: i64 = -32021;
/// The model produced no usable answer for a text.
pub const INVALID_OUTPUT: i64 = -32022;
/// Inference itself failed.
pub const INFERENCE_FAILED: i64 = -32023;
/// This processor lacks instructions the CPU backend was compiled for; the
/// backend would die with an illegal instruction, so it is never started.
pub const CPU_UNSUPPORTED: i64 = -32024;
/// LSP's own: the request was cancelled before it was answered.
pub const REQUEST_CANCELLED: i64 = -32800;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub protocol_version: u32,
    /// Which device may run the model. Arto asks for the CPU after an
    /// engine on the GPU went down.
    #[serde(default)]
    pub device: DeviceChoice,
}

/// Which device inference may run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceChoice {
    /// The first GPU, and the CPU when there is none or the GPU fails.
    #[default]
    Auto,
    /// The CPU only; no GPU code runs.
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub engine: EngineInfo,
    pub capabilities: Capabilities,
    /// The devices inference can run on, the one it will use first.
    #[serde(default)]
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub name: String,
    pub version: String,
    /// What runs the model: `metal`, `vulkan`, `cpu`.
    pub backend: String,
}

/// What the engine answers. Arto asks only for what is offered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    /// [`TRANSLATE`]
    pub translate: bool,
    /// [`CHAT`]
    pub chat: bool,
    /// How many texts the engine works on at once. Arto gains nothing by
    /// keeping more than this in flight, and the text the reader is looking
    /// at would wait behind them.
    pub concurrency: u32,
    /// Whether [`PROGRESS`] is sent while a model loads.
    pub progress: bool,
    /// What the engine does with the `model` of a request.
    pub model_file: ModelFile,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            translate: false,
            chat: false,
            concurrency: 1,
            progress: false,
            model_file: ModelFile::Unused,
        }
    }
}

/// Whether a request names a model file, and what happens when it does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelFile {
    /// Every request names one; one without is refused as invalid params.
    Required,
    /// A request may name one; without, the engine uses a model of its own.
    Optional,
    /// The engine answers with a model of its own and ignores the field.
    Unused,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub name: String,
    pub description: String,
    pub backend: String,
    pub memory_total: u64,
}

/// A language the translator reads or writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    En,
    Ja,
}

/// Where a text's language comes from when the destination is fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Auto,
    En,
    Ja,
}

/// Which way to translate, spelled as Arto's `translation.direction` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Direction {
    /// `"ja-en"`: Japanese to English or English to Japanese, whichever the
    /// text calls for.
    Switch(Switch),
    Fixed {
        from: Source,
        to: Language,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Switch {
    #[serde(rename = "ja-en")]
    JapaneseEnglish,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateParams {
    /// The absolute path of the model. Arto downloaded and checked it; the
    /// engine never reaches the network for one. Left out when the engine's
    /// [`Capabilities::model_file`] says a request needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub direction: Direction,
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The context the model is loaded with, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u32>,
    pub texts: Vec<String>,
}

/// The translations, one for each text and in the same order; a text
/// without one fails the request, as Arto's in-process engine did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextsResult {
    pub texts: Vec<String>,
}

/// The chat answers, one entry for each text and in the same order: a
/// text that ends without an answer takes nothing from the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatResult {
    pub texts: Vec<Answer>,
}

/// A chat answer, or why there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    Text { text: String },
    Failed { error: AnswerError },
}

/// Why a text has no answer, with the codes of the table above.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerError {
    pub code: i64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressParams {
    pub model: String,
    /// How much of the model has loaded, 0 to 1.
    pub loaded: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CancelParams {
    pub id: arto_lsp::RequestId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_is_spelled_as_arto_spells_it() {
        let switch: Direction = serde_json::from_str("\"ja-en\"").unwrap();
        assert_eq!(switch, Direction::Switch(Switch::JapaneseEnglish));
        let fixed: Direction = serde_json::from_str(r#"{"from":"auto","to":"ja"}"#).unwrap();
        assert_eq!(
            fixed,
            Direction::Fixed {
                from: Source::Auto,
                to: Language::Ja
            }
        );
        assert_eq!(serde_json::to_string(&switch).unwrap(), "\"ja-en\"");
    }

    #[test]
    fn initialize_chooses_the_gpu_unless_told_otherwise() {
        let params: InitializeParams = serde_json::from_str(r#"{"protocolVersion":1}"#).unwrap();
        assert_eq!(params.device, DeviceChoice::Auto);
        let params: InitializeParams =
            serde_json::from_str(r#"{"protocolVersion":1,"device":"cpu"}"#).unwrap();
        assert_eq!(params.device, DeviceChoice::Cpu);
        assert_eq!(
            serde_json::to_string(&params).unwrap(),
            r#"{"protocolVersion":1,"device":"cpu"}"#
        );
    }

    #[test]
    fn a_request_may_leave_the_model_out() {
        let params: TranslateParams =
            serde_json::from_str(r#"{"direction":"ja-en","texts":["a"]}"#).unwrap();
        assert_eq!(params.model, None);
        let params: ChatParams = serde_json::from_str(r#"{"texts":["a"]}"#).unwrap();
        assert_eq!(params.model, None);
        assert_eq!(
            serde_json::to_string(&params).unwrap(),
            r#"{"texts":["a"]}"#
        );
    }

    #[test]
    fn capabilities_say_what_the_engine_does_with_a_model_file() {
        let capabilities = Capabilities {
            model_file: ModelFile::Required,
            ..Capabilities::default()
        };
        let json = serde_json::to_value(&capabilities).unwrap();
        assert_eq!(json["modelFile"], "required");
        let read: Capabilities = serde_json::from_str("{}").unwrap();
        assert_eq!(read.model_file, ModelFile::Unused);
    }
}
