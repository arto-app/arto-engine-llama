//! The engine's side of the session: Arto's requests in, answers out.
//!
//! Requests are answered as they finish, not in the order they came: a page
//! keeps many in flight, and the scheduler ends them when it ends them.

use crate::cpu;
use crate::inference::{self, Error, Task};
use crate::protocol::*;
use arto_lsp::{
    ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError, read_message,
    write_message,
};
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

fn send(writer: &SharedWriter, message: &Message) -> std::io::Result<()> {
    let body = message.to_bytes()?;
    // A poisoned lock means another writer panicked mid-message; the
    // stream is past saving either way, and the next read ends the session.
    let mut writer = writer
        .lock()
        .map_err(|_| std::io::Error::other("the output is poisoned"))?;
    write_message(&mut *writer, &body)
}

fn refusal(error: Error) -> ResponseError {
    let code = match &error {
        Error::ModelUnavailable(_) => MODEL_UNAVAILABLE,
        Error::BackendUnavailable => DEVICE_UNAVAILABLE,
        Error::Runtime(_) => INFERENCE_FAILED,
        Error::InvalidOutput => INVALID_OUTPUT,
    };
    ResponseError {
        code,
        message: error.to_string(),
        data: None,
    }
}

fn params<P: DeserializeOwned>(params: Option<serde_json::Value>) -> Result<P, ResponseError> {
    serde_json::from_value(params.unwrap_or(serde_json::Value::Null))
        .map_err(|error| ResponseError::new(ErrorCode::InvalidParams, error.to_string()))
}

/// What the engine is, for `initialize`.
pub fn describe() -> InitializeResult {
    let chosen = inference::device();
    let devices = used_first(
        llama_cpp_2::list_llama_ggml_backend_devices(),
        chosen.as_ref().map(|device| device.index),
    )
    .into_iter()
    .map(|device| DeviceInfo {
        name: device.name,
        description: device.description,
        backend: device.backend,
        memory_total: device.memory_total as u64,
    })
    .collect();
    let backend = chosen
        .map(|device| backend_name(&device.backend))
        .unwrap_or_else(|| "none".to_string());
    InitializeResult {
        engine: EngineInfo {
            name: env!("CARGO_PKG_NAME").to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            backend,
        },
        capabilities: Capabilities {
            translate: true,
            chat: true,
            concurrency: inference::TRANSLATIONS_IN_FLIGHT as u32,
            progress: true,
            model_file: ModelFile::Required,
        },
        devices,
    }
}

/// Arto reads the first device as the one the model will load on, so the
/// chosen one leads the list whatever order ggml found them in; asked for
/// the CPU, the engine lists the CPU first and any GPU after it.
fn used_first(
    mut devices: Vec<llama_cpp_2::LlamaBackendDevice>,
    chosen: Option<usize>,
) -> Vec<llama_cpp_2::LlamaBackendDevice> {
    if let Some(position) = chosen.and_then(|index| devices.iter().position(|d| d.index == index)) {
        devices[..=position].rotate_right(1);
    }
    devices
}

/// ggml's name for a backend, as the protocol spells it: `metal`, `vulkan`,
/// `cpu`. ggml calls Metal `MTL`.
fn backend_name(ggml: &str) -> String {
    match ggml {
        "MTL" => "metal".to_string(),
        other => other.to_lowercase(),
    }
}

/// A load reports every tensor; Arto hears the start, every step this wide,
/// and the end.
pub const PROGRESS_STEP: f32 = 0.02;

/// What each loading model last reported, to hold back the rest.
#[derive(Default)]
struct ProgressGate(Mutex<HashMap<PathBuf, f32>>);

impl ProgressGate {
    fn passes(&self, model: &Path, loaded: f32) -> bool {
        let Ok(mut last) = self.0.lock() else {
            return false;
        };
        let due = match last.get(model) {
            None => true,
            Some(&reported) => {
                (loaded >= 1.0 && reported < 1.0) || loaded >= reported + PROGRESS_STEP
            }
        };
        if due {
            if loaded >= 1.0 {
                last.remove(model);
            } else {
                last.insert(model.to_path_buf(), loaded);
            }
        }
        due
    }
}

/// The requests being answered, by id, and how to give each up.
#[derive(Default)]
struct InFlight(HashMap<RequestId, oneshot::Sender<()>>);

/// Serve Arto on `reader` and `writer` until it says `exit` or closes the
/// input. Returns the error that broke the stream, if one did.
pub fn serve(mut reader: impl BufRead, writer: impl Write + Send + 'static) -> std::io::Result<()> {
    let writer: SharedWriter = Arc::new(Mutex::new(Box::new(writer)));
    {
        let writer = writer.clone();
        let gate = ProgressGate::default();
        inference::set_progress_sink(Box::new(move |model: &Path, loaded: f32| {
            if !gate.passes(model, loaded) {
                return;
            }
            let params = ProgressParams {
                model: model.display().to_string(),
                loaded,
            };
            if let Ok(params) = serde_json::to_value(params) {
                let _ = send(&writer, &Notification::new(PROGRESS, Some(params)).into());
            }
        }));
    }
    // Two threads: answers are written as they come, while the main thread
    // keeps reading so that a cancellation is seen at once.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()?;
    let in_flight = Arc::new(Mutex::new(InFlight::default()));
    let mut initialized = false;
    while let Some(body) = read_message(&mut reader)? {
        let message = match Message::from_bytes(&body) {
            Ok(message) => message,
            Err(error) => {
                let refusal = ResponseError::new(ErrorCode::ParseError, error.to_string());
                send(&writer, &Response::error(RequestId::Null, refusal).into())?;
                continue;
            }
        };
        match message {
            Message::Request(request) if request.method == INITIALIZE => {
                let id = request.id.clone();
                let outcome = if initialized {
                    Err(ResponseError::new(
                        ErrorCode::InvalidRequest,
                        "the session is already initialized",
                    ))
                } else {
                    params::<InitializeParams>(request.params).and_then(|params| {
                        if params.protocol_version != PROTOCOL_VERSION {
                            return Err(ResponseError::new(
                                ErrorCode::InvalidRequest,
                                format!(
                                    "this engine speaks protocol {PROTOCOL_VERSION}, not {}",
                                    params.protocol_version
                                ),
                            ));
                        }
                        let missing = cpu::missing();
                        if !missing.is_empty() {
                            return Err(ResponseError {
                                code: CPU_UNSUPPORTED,
                                message: format!(
                                    "this processor lacks {}; the CPU backend was compiled for {}",
                                    missing.join(", "),
                                    cpu::FLOOR
                                ),
                                data: None,
                            });
                        }
                        if params.device == Device::Cpu {
                            inference::restrict_to_cpu();
                        }
                        serde_json::to_value(describe()).map_err(|error| {
                            ResponseError::new(ErrorCode::InternalError, error.to_string())
                        })
                    })
                };
                initialized |= outcome.is_ok();
                let response = match outcome {
                    Ok(result) => Response::result(id, result),
                    Err(error) => Response::error(id, error),
                };
                send(&writer, &response.into())?;
            }
            Message::Request(request) if !initialized => {
                let refusal =
                    ResponseError::new(ErrorCode::ServerNotInitialized, "initialize comes first");
                send(&writer, &Response::error(request.id, refusal).into())?;
            }
            Message::Request(request) => match job(&request) {
                Ok((model, task, texts)) => {
                    let (cancel, cancelled) = oneshot::channel();
                    let id = request.id.clone();
                    if let Ok(mut in_flight) = in_flight.lock() {
                        in_flight.0.insert(id.clone(), cancel);
                    }
                    let (writer, in_flight) = (writer.clone(), in_flight.clone());
                    runtime.spawn(async move {
                        let outcome = tokio::select! {
                            // Dropping the inference future gives the request
                            // up: the scheduler sees its reply closed.
                            answers = inference::complete(model, task, texts) => answers
                                .map_err(refusal)
                                .and_then(result_value),
                            _ = cancelled => Err(ResponseError {
                                code: REQUEST_CANCELLED,
                                message: "the request was cancelled".to_string(),
                                data: None,
                            }),
                        };
                        if let Ok(mut in_flight) = in_flight.lock() {
                            in_flight.0.remove(&id);
                        }
                        let response = match outcome {
                            Ok(result) => Response::result(id, result),
                            Err(error) => Response::error(id, error),
                        };
                        if let Err(error) = send(&writer, &response.into()) {
                            tracing::debug!(%error, "could not write an answer");
                        }
                    });
                }
                Err(error) => send(&writer, &Response::error(request.id, error).into())?,
            },
            Message::Notification(notification) if notification.method == CANCEL => {
                if let Ok(params) = params::<CancelParams>(notification.params)
                    && let Ok(mut in_flight) = in_flight.lock()
                    && let Some(cancel) = in_flight.0.remove(&params.id)
                {
                    let _ = cancel.send(());
                }
            }
            Message::Notification(notification) if notification.method == EXIT => break,
            Message::Notification(_) | Message::Response(_) => {}
        }
    }
    // Requests still in flight are not answered: the session is over.
    runtime.shutdown_background();
    Ok(())
}

fn job(request: &Request) -> Result<(PathBuf, Task, Vec<String>), ResponseError> {
    match request.method.as_str() {
        TRANSLATE => {
            let params: TranslateParams = params(request.params.clone())?;
            Ok((
                model_file(params.model)?,
                Task::Translate(params.direction),
                params.texts,
            ))
        }
        CHAT => {
            let params: ChatParams = params(request.params.clone())?;
            Ok((
                model_file(params.model)?,
                Task::Chat {
                    system: params.system,
                    context: params.context_length,
                },
                params.texts,
            ))
        }
        method => Err(ResponseError::new(
            ErrorCode::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}

/// The result of a request: each text is answered, or refused, on its own.
fn result_value(answers: inference::Answers) -> Result<serde_json::Value, ResponseError> {
    let texts = answers
        .into_iter()
        .map(|answer| match answer {
            Ok(text) => Answer::Text { text },
            Err(error) => {
                let ResponseError { code, message, .. } = refusal(error);
                Answer::Failed {
                    error: AnswerError { code, message },
                }
            }
        })
        .collect();
    serde_json::to_value(TextsResult { texts })
        .map_err(|error| ResponseError::new(ErrorCode::InternalError, error.to_string()))
}

/// This engine ships no model, so every request names one.
fn model_file(model: Option<String>) -> Result<PathBuf, ResponseError> {
    model.map(PathBuf::from).ok_or_else(|| {
        ResponseError::new(
            ErrorCode::InvalidParams,
            "this engine needs a model file: its modelFile capability is \"required\"",
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_device_the_model_loads_on_leads_the_list() {
        let device = |index: usize, backend: &str| llama_cpp_2::LlamaBackendDevice {
            index,
            name: format!("{backend}{index}"),
            description: String::new(),
            backend: backend.to_string(),
            memory_total: 0,
            memory_free: 0,
            device_type: llama_cpp_2::LlamaBackendDeviceType::Unknown,
        };
        let names = |devices: Vec<llama_cpp_2::LlamaBackendDevice>| {
            devices.into_iter().map(|d| d.name).collect::<Vec<_>>()
        };
        let found = || vec![device(0, "Vulkan"), device(1, "Vulkan"), device(2, "CPU")];
        assert_eq!(
            names(used_first(found(), Some(2))),
            ["CPU2", "Vulkan0", "Vulkan1"]
        );
        assert_eq!(
            names(used_first(found(), Some(0))),
            ["Vulkan0", "Vulkan1", "CPU2"]
        );
        assert_eq!(
            names(used_first(found(), None)),
            ["Vulkan0", "Vulkan1", "CPU2"]
        );
    }

    use super::*;

    #[test]
    fn progress_passes_at_the_start_every_step_and_the_end() {
        let gate = ProgressGate::default();
        let model = Path::new("/a.gguf");
        let seen: Vec<bool> = [0.0, 0.01, 0.019, 0.02, 0.03, 0.041, 0.99, 1.0]
            .into_iter()
            .map(|loaded| gate.passes(model, loaded))
            .collect();
        assert_eq!(seen, [true, false, false, true, false, true, true, true]);
        assert!(gate.passes(model, 0.0), "a later load starts over");
    }

    #[test]
    fn a_text_without_an_answer_takes_nothing_from_the_others() {
        let answers: inference::Answers = vec![Ok("yes".to_string()), Err(Error::InvalidOutput)];
        assert_eq!(
            result_value(answers).unwrap(),
            serde_json::json!({"texts": [
                {"text": "yes"},
                {"error": {"code": INVALID_OUTPUT, "message": Error::InvalidOutput.to_string()}}
            ]})
        );
    }

    #[test]
    fn backends_are_named_as_the_protocol_spells_them() {
        assert_eq!(backend_name("MTL"), "metal");
        assert_eq!(backend_name("Vulkan"), "vulkan");
        assert_eq!(backend_name("CPU"), "cpu");
    }

    #[test]
    fn each_model_is_gated_on_its_own() {
        let gate = ProgressGate::default();
        assert!(gate.passes(Path::new("/a.gguf"), 0.5));
        assert!(gate.passes(Path::new("/b.gguf"), 0.5));
        assert!(!gate.passes(Path::new("/a.gguf"), 0.51));
    }

    #[test]
    fn a_request_without_a_model_is_invalid_params() {
        let request = Request::new(
            RequestId::from(1),
            TRANSLATE,
            Some(serde_json::json!({"direction": "ja-en", "texts": ["a"]})),
        );
        let error = job(&request).unwrap_err();
        assert_eq!(
            error.code,
            ResponseError::new(ErrorCode::InvalidParams, "").code
        );
        let request = Request::new(
            RequestId::from(2),
            CHAT,
            Some(serde_json::json!({"model": "/m.gguf", "texts": ["a"]})),
        );
        let (model, _, _) = job(&request).unwrap();
        assert_eq!(model, PathBuf::from("/m.gguf"));
    }
}
