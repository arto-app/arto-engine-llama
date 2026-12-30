//! Arto's side of the session: the engine as a child process.
//!
//! What Arto would hold in place of `builtin/metal.rs`: start the engine
//! when a lens needs it, ask it for texts from any thread, and give up on a
//! request by dropping its future.

use crate::protocol;
use crate::protocol::*;
use arto_lsp::{
    Message, Notification, Request, RequestId, ResponseError, read_message, write_message,
};
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClientError {
    /// The engine answered with an error.
    #[error("{0}")]
    Refused(ResponseError),
    /// The engine is gone, or its output stopped making sense.
    #[error("the engine is no longer running")]
    Disconnected,
    #[error("the engine did not answer in time")]
    TimedOut,
    /// What the engine answered is not what the method returns.
    #[error("the engine answered something unexpected: {0}")]
    Malformed(String),
    #[error("could not start the engine: {0}")]
    Start(String),
}

type Answer = Result<serde_json::Value, ResponseError>;

#[derive(Default)]
struct Waiting {
    open: bool,
    requests: HashMap<RequestId, oneshot::Sender<Answer>>,
}

struct Inner {
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    waiting: Mutex<Waiting>,
    next_id: AtomicI64,
}

impl Inner {
    fn send(&self, message: &Message) -> Result<(), ClientError> {
        let body = message.to_bytes().map_err(|_| ClientError::Disconnected)?;
        let mut writer = self.writer.lock().map_err(|_| ClientError::Disconnected)?;
        let stream = writer.as_mut().ok_or(ClientError::Disconnected)?;
        write_message(stream, &body).map_err(|_| ClientError::Disconnected)
    }

    fn close(&self) {
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.open = false;
            waiting.requests.clear();
        }
        if let Ok(mut writer) = self.writer.lock() {
            writer.take();
        }
    }
}

/// A session with one engine. Clones share it.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

/// The engine process and the session with it.
pub struct Engine {
    pub client: Client,
    pub info: InitializeResult,
    child: Arc<Mutex<Child>>,
}

impl Engine {
    /// Start `executable` and initialize a session with it on `device`.
    /// `on_progress` is called, on the reader thread, for every progress
    /// notification.
    pub async fn start(
        executable: impl AsRef<Path>,
        device: Device,
        on_progress: impl Fn(ProgressParams) + Send + 'static,
    ) -> Result<Self, ClientError> {
        let mut child = Command::new(executable.as_ref())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| ClientError::Start(error.to_string()))?;
        let stdin = child.stdin.take().ok_or(ClientError::Disconnected)?;
        let stdout = child.stdout.take().ok_or(ClientError::Disconnected)?;
        let client = Client::connect(BufReader::new(stdout), stdin, on_progress);
        let info = client.initialize(device).await?;
        Ok(Self {
            client,
            info,
            child: Arc::new(Mutex::new(child)),
        })
    }

    /// Kill the engine, as a crash would.
    pub fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    /// Ask the engine to exit and wait for it. Returns its peak resident
    /// set size in bytes when the system reports one.
    pub fn stop(self) -> Option<u64> {
        let _ = self
            .client
            .inner
            .send(&Notification::new(EXIT, None).into());
        self.client.inner.close();
        let mut child = self.child.lock().ok()?;
        let _ = child.wait();
        peak_child_rss()
    }
}

#[cfg(unix)]
fn peak_child_rss() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // Reading the usage of ended children; the struct is written whole.
    let code = unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) };
    if code != 0 {
        return None;
    }
    let usage = unsafe { usage.assume_init() };
    #[cfg(target_os = "macos")]
    let bytes = usage.ru_maxrss as u64;
    #[cfg(not(target_os = "macos"))]
    let bytes = usage.ru_maxrss as u64 * 1024;
    Some(bytes)
}

#[cfg(not(unix))]
fn peak_child_rss() -> Option<u64> {
    None
}

impl Client {
    pub fn connect(
        mut reader: impl BufRead + Send + 'static,
        writer: impl Write + Send + 'static,
        on_progress: impl Fn(ProgressParams) + Send + 'static,
    ) -> Self {
        let inner = Arc::new(Inner {
            writer: Mutex::new(Some(Box::new(writer))),
            waiting: Mutex::new(Waiting {
                open: true,
                requests: HashMap::new(),
            }),
            next_id: AtomicI64::new(1),
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("engine-reader".to_string())
            .spawn(move || {
                while let Ok(Some(body)) = read_message(&mut reader) {
                    let Some(inner) = weak.upgrade() else { break };
                    match Message::from_bytes(&body) {
                        Ok(Message::Response(response)) => {
                            let waiter = inner
                                .waiting
                                .lock()
                                .ok()
                                .and_then(|mut waiting| waiting.requests.remove(&response.id));
                            if let Some(waiter) = waiter {
                                let _ = waiter.send(response.into_result());
                            }
                        }
                        Ok(Message::Notification(notification))
                            if notification.method == PROGRESS =>
                        {
                            if let Ok(params) = serde_json::from_value::<ProgressParams>(
                                notification.params.unwrap_or_default(),
                            ) {
                                on_progress(params);
                            }
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
                // The engine is gone: nothing waiting will be answered.
                if let Some(inner) = weak.upgrade() {
                    inner.close();
                }
            })
            .expect("a thread can be spawned");
        Self { inner }
    }

    pub async fn initialize(&self, device: Device) -> Result<InitializeResult, ClientError> {
        let params = InitializeParams {
            protocol_version: PROTOCOL_VERSION,
            device,
        };
        let (_, receiver) = self.send_request(INITIALIZE, &params)?;
        let answer = tokio::time::timeout(Duration::from_secs(30), receiver)
            .await
            .map_err(|_| ClientError::TimedOut)?
            .map_err(|_| ClientError::Disconnected)?;
        parse(answer)
    }

    /// Send a request and hand back the id it went out under, with the
    /// receiver of its answer.
    fn send_request<P: serde::Serialize>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<(RequestId, oneshot::Receiver<Answer>), ClientError> {
        let id = RequestId::Number(self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let (sender, receiver) = oneshot::channel();
        {
            let mut waiting = self
                .inner
                .waiting
                .lock()
                .map_err(|_| ClientError::Disconnected)?;
            if !waiting.open {
                return Err(ClientError::Disconnected);
            }
            waiting.requests.insert(id.clone(), sender);
        }
        let params = serde_json::to_value(params).map_err(|_| ClientError::Disconnected)?;
        let request = Request::new(id.clone(), method, Some(params));
        if let Err(error) = self.inner.send(&request.into()) {
            if let Ok(mut waiting) = self.inner.waiting.lock() {
                waiting.requests.remove(&id);
            }
            return Err(error);
        }
        Ok((id, receiver))
    }

    /// Ask `method`; dropping the future tells the engine to give up.
    async fn ask<P: serde::Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
        timeout: Duration,
    ) -> Result<R, ClientError> {
        let (id, receiver) = self.send_request(method, params)?;
        let guard = CancelOnDrop {
            inner: self.inner.clone(),
            id,
            armed: true,
        };
        let answer = tokio::time::timeout(timeout, receiver)
            .await
            .map_err(|_| ClientError::TimedOut)?
            .map_err(|_| ClientError::Disconnected)?;
        let mut guard = guard;
        guard.armed = false;
        parse(answer)
    }

    pub async fn translate(
        &self,
        model: &str,
        direction: Direction,
        texts: Vec<String>,
        timeout: Duration,
    ) -> Result<Vec<protocol::Answer>, ClientError> {
        let params = TranslateParams {
            model: Some(model.to_string()),
            direction,
            texts,
        };
        let result: TextsResult = self.ask(TRANSLATE, &params, timeout).await?;
        Ok(result.texts)
    }

    pub async fn chat(
        &self,
        model: &str,
        system: Option<String>,
        context_length: Option<u32>,
        texts: Vec<String>,
        timeout: Duration,
    ) -> Result<Vec<protocol::Answer>, ClientError> {
        let params = ChatParams {
            model: Some(model.to_string()),
            system,
            context_length,
            texts,
        };
        let result: TextsResult = self.ask(CHAT, &params, timeout).await?;
        Ok(result.texts)
    }
}

/// Tells the engine to give up on a request its future was dropped before
/// answering.
struct CancelOnDrop {
    inner: Arc<Inner>,
    id: RequestId,
    armed: bool,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut waiting) = self.inner.waiting.lock() {
            waiting.requests.remove(&self.id);
        }
        let params = serde_json::to_value(CancelParams {
            id: self.id.clone(),
        })
        .ok();
        let _ = self.inner.send(&Notification::new(CANCEL, params).into());
    }
}

fn parse<R: DeserializeOwned>(answer: Answer) -> Result<R, ClientError> {
    let value = answer.map_err(ClientError::Refused)?;
    serde_json::from_value(value).map_err(|error| ClientError::Malformed(error.to_string()))
}
