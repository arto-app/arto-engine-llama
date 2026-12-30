//! The engine's side of the session: Arto's requests in, answers out.
//!
//! Requests are answered as they finish, not in the order they came: a page
//! keeps many in flight, and the scheduler ends them when it ends them.

use crate::inference::{self, Error, Task};
use crate::protocol::*;
use arto_lsp::{
    ErrorCode, Message, Notification, Outcome, Request, RequestId, Response, ResponseError,
    read_message, write_message,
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
        Error::BackendUnavailable => BACKEND_UNAVAILABLE,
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
    let devices: Vec<Device> = llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .map(|device| Device {
            name: device.name,
            description: device.description,
            backend: device.backend,
            memory_total: device.memory_total as u64,
        })
        .collect();
    let backend = inference::device()
        .map(|device| device.backend.to_lowercase())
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
        },
        devices,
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
        inference::set_progress_sink(Box::new(move |model: &Path, loaded: f32| {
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
                                .map(|texts| serde_json::to_value(TextsResult { texts }).unwrap_or_default())
                                .map_err(refusal),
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
                PathBuf::from(params.model),
                Task::Translate(params.direction),
                params.texts,
            ))
        }
        CHAT => {
            let params: ChatParams = params(request.params.clone())?;
            Ok((
                PathBuf::from(params.model),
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

/// Whether `response` answered with a result.
pub fn succeeded(response: &Response) -> bool {
    matches!(response.outcome, Outcome::Result(_))
}
