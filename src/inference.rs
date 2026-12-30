//! Inference on one worker thread, several texts at a time.
//!
//! Arto's own `builtin/metal.rs` (v0.51.0), taken over with its scheduling
//! as it is: the comparison with the built-in engine is only meaningful if
//! the two run the same code and differ in the process boundary alone.

use crate::cores;
use crate::protocol::{Direction, Language, Source};
use llama_cpp_2::context::{LlamaContext, params::LlamaContextParams};
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel, params::LlamaModelParams};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::vocab::LlamaVocab;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// How long the model stays loaded after the last request.
const IDLE: Duration = Duration::from_secs(120);

/// How many texts are translated at once. Past this the GPU gains little,
/// and the text the reader is looking at waits longer for its turn.
const TRANSLATIONS: usize = 8;

/// The cells the translations share. Few come near the longest a single one
/// may be, so giving each its own full context would only hold memory.
const TRANSLATIONS_CONTEXT: u32 = 8192;

/// A page keeps as many waiting as are being translated, so that the GPU
/// has the next text at hand while the page shows the last one.
pub const TRANSLATIONS_IN_FLIGHT: usize = TRANSLATIONS * 2;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("The model cannot be loaded: {0}")]
    ModelUnavailable(String),
    #[error("No device can run the model")]
    BackendUnavailable,
    #[error("Inference failed: {0}")]
    Runtime(String),
    #[error("The model returned an incomplete answer")]
    InvalidOutput,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Translate(Direction),
    Chat {
        system: Option<String>,
        context: Option<u32>,
    },
}

impl Task {
    fn context(&self) -> u32 {
        match self {
            Self::Translate(_) => 4096,
            Self::Chat { context, .. } => context.unwrap_or(4096).clamp(512, 32768),
        }
    }
}

/// How many texts of `task` are generated at once. A chat model may be many
/// times the size of the translator, and its answers fill the context the
/// reader chose, so it is given one at a time.
fn width(task: &Task) -> usize {
    match task {
        Task::Translate(_) => TRANSLATIONS,
        Task::Chat { .. } => 1,
    }
}

/// The size of the context the texts of `task` share.
fn shared_context(task: &Task) -> u32 {
    match task {
        Task::Translate(_) => TRANSLATIONS_CONTEXT,
        Task::Chat { .. } => task.context(),
    }
}

/// Told how far the model at a path has loaded, 0 to 1.
pub type ProgressSink = Box<dyn Fn(&Path, f32) + Send + Sync>;

static PROGRESS: OnceLock<ProgressSink> = OnceLock::new();

/// Where loading progress goes. Set once, before the first request; later
/// calls change nothing.
pub fn set_progress_sink(sink: ProgressSink) {
    let _ = PROGRESS.set(sink);
}

struct Request {
    model: PathBuf,
    key: String,
    task: Task,
    texts: Vec<String>,
    reply: oneshot::Sender<Result<Answers, Error>>,
}

static SENDER: LazyLock<mpsc::Sender<Request>> = LazyLock::new(|| {
    let (sender, receiver) = mpsc::channel(32);
    if let Err(error) = std::thread::Builder::new()
        .name("inference".to_string())
        .spawn(move || worker(receiver))
    {
        tracing::error!(%error, "could not start the inference worker");
    }
    sender
});

/// Whether the GPU is out of bounds: Arto asked for the CPU, or the GPU
/// failed once in this process. Never cleared: a driver that failed once
/// is not trusted again until Arto starts a new engine.
static CPU_ONLY: AtomicBool = AtomicBool::new(false);

/// Keep inference off the GPU from now on.
pub fn restrict_to_cpu() {
    CPU_ONLY.store(true, Ordering::Relaxed);
}

/// Whether inference is kept off the GPU.
pub fn cpu_only() -> bool {
    CPU_ONLY.load(Ordering::Relaxed)
}

fn is_gpu(device: &llama_cpp_2::LlamaBackendDevice) -> bool {
    matches!(
        device.device_type,
        llama_cpp_2::LlamaBackendDeviceType::Gpu
            | llama_cpp_2::LlamaBackendDeviceType::IntegratedGpu
    )
}

/// The device inference runs on: the first GPU, or the CPU when there is
/// none or the GPU is out of bounds. `None` before the backend has been
/// initialized.
pub fn device() -> Option<llama_cpp_2::LlamaBackendDevice> {
    let devices = llama_cpp_2::list_llama_ggml_backend_devices();
    let gpu = if cpu_only() {
        None
    } else {
        devices.iter().find(|device| is_gpu(device))
    };
    gpu.or_else(|| {
        devices
            .iter()
            .find(|device| device.device_type == llama_cpp_2::LlamaBackendDeviceType::Cpu)
    })
    .cloned()
}

/// Note that the GPU failed, so that the CPU answers from now on. Returns
/// whether that changes anything: on the CPU already, there is nowhere to
/// go.
fn give_up_on_gpu(on_gpu: bool, error: &Error) -> bool {
    if !on_gpu || cpu_only() {
        return false;
    }
    tracing::warn!(%error, "the GPU failed; the CPU answers from now on");
    restrict_to_cpu();
    true
}

/// Each text's answer, or why it has none, in the order of the texts.
pub type Answers = Vec<Result<String, Error>>;

/// Answer `texts` with `model`; dropping the future gives the request up.
/// The outer error is the request's (the model or the engine failed); a
/// text that ends without an answer fails alone.
pub async fn complete(model: PathBuf, task: Task, texts: Vec<String>) -> Result<Answers, Error> {
    let (reply, result) = oneshot::channel();
    SENDER
        .send(Request {
            key: format!(
                "{}:{}:{}",
                model.display(),
                shared_context(&task),
                width(&task)
            ),
            model,
            task,
            texts,
            reply,
        })
        .await
        .map_err(|_| Error::BackendUnavailable)?;
    result.await.map_err(|_| Error::BackendUnavailable)?
}

fn runtime_error(error: impl std::fmt::Display) -> Error {
    Error::Runtime(error.to_string())
}

fn worker(mut receiver: mpsc::Receiver<Request>) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "could not start the inference runtime");
            return;
        }
    };
    runtime.block_on(async {
        // Requests to answer before reading the channel again: those a
        // failed GPU handed back, then the one that asked for other
        // resources.
        let mut pending = VecDeque::new();
        loop {
            let Some(request) = (match pending.pop_front() {
                Some(request) => Some(request),
                None => receiver.recv().await,
            }) else {
                break;
            };
            if request.reply.is_closed() {
                continue;
            }
            let (backend, model, on_gpu) = match load(&request.model) {
                Ok(resources) => resources,
                Err(error) => {
                    let _ = request.reply.send(Err(error));
                    continue;
                }
            };
            match Llama::new(&model, &backend, &request.task) {
                Ok(engine) => {
                    let served = serve(&mut receiver, engine, request, IDLE, on_gpu).await;
                    pending.extend(served.retry);
                    pending.extend(served.next);
                }
                // The context did not fit the GPU, or the driver refused
                // it: the same request is tried again on the CPU.
                Err(error) if give_up_on_gpu(on_gpu, &error) => pending.push_front(request),
                Err(error) => {
                    let _ = request.reply.send(Err(error));
                }
            }
        }
    });
}

/// Load the model on the device of the moment; when that is a GPU and the
/// load fails, on the CPU instead. The flag says whether a GPU holds it.
fn load(path: &Path) -> Result<(LlamaBackend, LlamaModel, bool), Error> {
    // A file that is no GGUF model is refused before any device is tried,
    // so that it is not taken for a GPU failure; and before llama-cpp-2's
    // debug assertion that the path exists, which would end this thread.
    if !is_gguf(path) {
        return Err(Error::ModelUnavailable(format!(
            "{} is not a GGUF model file",
            path.display()
        )));
    }
    let backend = LlamaBackend::init().map_err(runtime_error)?;
    let chosen = device().ok_or(Error::BackendUnavailable)?;
    match load_on(&backend, path, &chosen) {
        Ok(model) => Ok((backend, model, is_gpu(&chosen))),
        Err(error) if give_up_on_gpu(is_gpu(&chosen), &error) => {
            let cpu = device().ok_or(Error::BackendUnavailable)?;
            let model = load_on(&backend, path, &cpu)?;
            Ok((backend, model, false))
        }
        Err(error) => Err(error),
    }
}

/// Whether the file begins as every GGUF file does.
fn is_gguf(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && &magic == b"GGUF"
}

fn load_on(
    backend: &LlamaBackend,
    path: &Path,
    device: &llama_cpp_2::LlamaBackendDevice,
) -> Result<LlamaModel, Error> {
    let on_gpu = is_gpu(device);
    let reported = path.to_path_buf();
    let params = LlamaModelParams::default()
        .with_n_gpu_layers(if on_gpu { 99999 } else { 0 })
        .with_progress_callback(move |loaded| {
            if let Some(sink) = PROGRESS.get() {
                sink(&reported, loaded);
            }
            true
        });
    // On the CPU the list is empty rather than left unset: llama.cpp takes an
    // unset list as "every GPU" and hands batched matrix products to a GPU
    // the weights do not even live on, so a broken GPU would still be used.
    let devices: &[usize] = if on_gpu { &[device.index] } else { &[] };
    let params = params.with_devices(devices).map_err(runtime_error)?;
    let model = LlamaModel::load_from_file(backend, path, &params)
        .map_err(|error| Error::ModelUnavailable(error.to_string()))?;
    tracing::info!(device = %device.description, backend = %device.backend, "loaded the model");
    Ok(model)
}

fn context<'a>(
    model: &'a LlamaModel,
    backend: &LlamaBackend,
    task: &Task,
) -> Result<LlamaContext<'a>, Error> {
    let size = shared_context(task);
    let params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(size))
        .with_n_batch(size)
        .with_n_ubatch(512)
        .with_n_seq_max(u32::try_from(width(task)).map_err(runtime_error)?)
        .with_kv_unified(true)
        .with_n_threads(threads())
        .with_n_threads_batch(threads());
    model.new_context(backend, params).map_err(runtime_error)
}

// ggml's workers spin while they wait for each other, so a thread that
// another process pushed off its core, or that sits on a slower core, holds
// every step: the count stays within the cores of the fastest kind.
// ARTO_ENGINE_THREADS fixes it for comparing counts.
fn threads() -> i32 {
    static THREADS: LazyLock<i32> = LazyLock::new(|| {
        let cores = cores::detect();
        let chosen = std::env::var("ARTO_ENGINE_THREADS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| cores::threads(&cores));
        tracing::info!(threads = chosen, ?cores, "chose the CPU thread count");
        i32::try_from(chosen).unwrap_or(i32::MAX)
    });
    *THREADS
}

/// A sequence whose text has ended, and the answer or why there is none.
type Ended = (usize, Result<String, Error>);

/// One text generated at a time in each of the context's sequences, all of
/// them a token further with every step: the GPU decodes a token for several
/// sequences in little more time than for one.
trait Inference {
    /// How many texts can be generated at once.
    fn width(&self) -> usize;

    /// Start on `text` in the free sequence `sequence`, or say with `false`
    /// that there is no room for it until another text is done.
    fn start(&mut self, sequence: usize, text: &str, task: &Task) -> Result<bool, Error>;

    /// Generate one token of every text started, and hand over those that
    /// ended, whose sequences are free again.
    fn step(&mut self) -> Result<Vec<Ended>, Error>;

    /// Give up on the text in `sequence`.
    fn stop(&mut self, sequence: usize);
}

/// A request being answered, its texts started in order.
struct Active {
    request: Request,
    answers: Vec<Option<Result<String, Error>>>,
    started: usize,
}

impl Active {
    fn new(request: Request) -> Self {
        Self {
            answers: vec![None; request.texts.len()],
            request,
            started: 0,
        }
    }
}

/// The requests being answered and the text each sequence is on.
struct Schedule<E> {
    engine: E,
    active: Vec<(u64, Active)>,
    /// The request a sequence works for, and which of its texts.
    sequences: Vec<Option<(u64, usize)>>,
    next_id: u64,
}

impl<E: Inference> Schedule<E> {
    fn new(engine: E) -> Self {
        Self {
            sequences: vec![None; engine.width()],
            engine,
            active: Vec::new(),
            next_id: 0,
        }
    }

    fn accept(&mut self, request: Request) {
        if request.texts.is_empty() {
            let _ = request.reply.send(Ok(Vec::new()));
            return;
        }
        self.active.push((self.next_id, Active::new(request)));
        self.next_id += 1;
    }

    fn has_free_sequence(&self) -> bool {
        self.sequences.iter().any(Option::is_none)
    }

    /// Take the request `id` out, and what its texts still occupy.
    fn take(&mut self, id: u64) -> Option<Active> {
        for (sequence, held) in self.sequences.iter_mut().enumerate() {
            if held.is_some_and(|(owner, _)| owner == id) {
                self.engine.stop(sequence);
                *held = None;
            }
        }
        let index = self.active.iter().position(|(owner, _)| *owner == id)?;
        Some(self.active.remove(index).1)
    }

    fn finish(&mut self, id: u64, result: Result<Answers, Error>) {
        if let Some(active) = self.take(id) {
            let _ = active.request.reply.send(result);
        }
    }

    /// Record how text `text` of request `id` ended, and answer the request
    /// once every text has.
    fn settle(&mut self, id: u64, text: usize, result: Result<String, Error>) {
        let Some((_, active)) = self.active.iter_mut().find(|(owner, _)| *owner == id) else {
            return;
        };
        active.answers[text] = Some(result);
        if active.answers.iter().all(Option::is_some) {
            let answers = active.answers.drain(..).flatten().collect();
            self.finish(id, Ok(answers));
        }
    }

    fn drop_cancelled(&mut self) {
        let cancelled: Vec<u64> = self
            .active
            .iter()
            .filter(|(_, active)| active.request.reply.is_closed())
            .map(|(id, _)| *id)
            .collect();
        for id in cancelled {
            self.take(id);
        }
    }

    /// Start texts in the free sequences, those of the earliest request
    /// first: the page asks for what the reader is looking at first.
    fn fill(&mut self) {
        while let Some(sequence) = self.sequences.iter().position(Option::is_none) {
            let Some((id, active)) = self
                .active
                .iter_mut()
                .find(|(_, active)| active.started < active.request.texts.len())
            else {
                return;
            };
            let (id, text) = (*id, active.started);
            let request = &active.request;
            match self
                .engine
                .start(sequence, &request.texts[text], &request.task)
            {
                Ok(true) => {
                    active.started += 1;
                    self.sequences[sequence] = Some((id, text));
                }
                Ok(false) => return,
                // A text the engine cannot start (empty, or longer than the
                // context) fails alone, as one it cannot finish does.
                Err(error) => {
                    active.started += 1;
                    self.settle(id, text, Err(error));
                }
            }
        }
    }

    /// Move every text one token on and answer the requests that are done.
    /// A failure of the engine itself fails all of them.
    fn step(&mut self) -> Result<(), Error> {
        for (sequence, result) in self.engine.step()? {
            let Some((id, text)) = self.sequences[sequence].take() else {
                continue;
            };
            self.settle(id, text, result);
        }
        Ok(())
    }

    fn fail_all(&mut self, error: &Error) {
        while let Some((id, _)) = self.active.first() {
            self.finish(*id, Err(Error::Runtime(error.to_string())));
        }
    }

    /// Take every request back, whole, for another engine to answer.
    fn hand_back(&mut self) -> Vec<Request> {
        let mut requests = Vec::new();
        while let Some((id, _)) = self.active.first() {
            if let Some(active) = self.take(*id) {
                requests.push(active.request);
            }
        }
        requests
    }
}

/// What `serve` leaves behind: requests a failed engine handed back, to be
/// answered again on another device, and the first request for other
/// resources.
#[derive(Default)]
struct Served {
    retry: Vec<Request>,
    next: Option<Request>,
}

/// Answer `request` and those that come after it for as long as they share
/// its `key`, taking new ones in while earlier ones are still generated.
/// Returns the first request for other resources, once the rest are done.
/// When the engine itself fails and `on_gpu` says another device could
/// take over, the requests it was answering are handed back instead of
/// failed.
///
/// Keeping the context in this scope avoids self-referential model/context
/// storage, while retaining both until the queue has been idle for `idle`.
async fn serve(
    receiver: &mut mpsc::Receiver<Request>,
    engine: impl Inference,
    request: Request,
    idle: Duration,
    on_gpu: bool,
) -> Served {
    let key = request.key.clone();
    let mut schedule = Schedule::new(engine);
    let mut other = None;
    schedule.accept(request);
    loop {
        schedule.drop_cancelled();
        schedule.fill();
        while other.is_none() && schedule.has_free_sequence() {
            match receiver.try_recv() {
                Ok(next) if next.reply.is_closed() => {}
                Ok(next) if next.key == key => {
                    schedule.accept(next);
                    schedule.fill();
                }
                Ok(next) => other = Some(next),
                Err(_) => break,
            }
        }
        if !schedule.active.is_empty() {
            if let Err(error) = schedule.step() {
                let retry = if give_up_on_gpu(on_gpu, &error) {
                    schedule.hand_back()
                } else {
                    schedule.fail_all(&error);
                    Vec::new()
                };
                return Served { retry, next: other };
            }
            continue;
        }
        if other.is_some() {
            return Served {
                retry: Vec::new(),
                next: other,
            };
        }
        match tokio::time::timeout(idle, receiver.recv()).await {
            Ok(Some(next)) if next.key == key => schedule.accept(next),
            Ok(Some(next)) => {
                return Served {
                    retry: Vec::new(),
                    next: Some(next),
                };
            }
            _ => {
                tracing::info!("released the model after idling");
                return Served::default();
            }
        }
    }
}

/// A text being generated.
struct Sequence {
    /// Tokens to decode next: the prompt, then the token sampled last.
    input: Vec<LlamaToken>,
    position: i32,
    /// Where in the batch the logits to sample from are.
    logits: i32,
    bytes: Vec<u8>,
    remaining: usize,
    /// The most cells of the context the text can come to occupy.
    reserved: usize,
    stops: &'static [&'static [u8]],
}

impl Sequence {
    /// Take in the token sampled last; the text, once it has ended.
    fn advance(&mut self, vocab: &LlamaVocab, token: LlamaToken) -> Option<Result<String, Error>> {
        if vocab.is_eog(token) {
            return Some(answer(std::mem::take(&mut self.bytes)));
        }
        self.bytes.extend(vocab.token_to_piece(token, true, None));
        for stop in self.stops {
            if let Some(index) = self
                .bytes
                .windows(stop.len())
                .position(|window| window == *stop)
            {
                self.bytes.truncate(index);
                return Some(answer(std::mem::take(&mut self.bytes)));
            }
        }
        self.remaining -= 1;
        if self.remaining == 0 {
            tracing::debug!(
                tail = %String::from_utf8_lossy(&self.bytes[self.bytes.len().saturating_sub(240)..]),
                "the answer used up its room before an end token"
            );
            return Some(Err(Error::InvalidOutput));
        }
        self.input.push(token);
        None
    }
}

struct Llama<'a> {
    model: &'a LlamaModel,
    context: LlamaContext<'a>,
    batch: LlamaBatch<'static>,
    sampler: LlamaSampler,
    sequences: Vec<Option<Sequence>>,
}

impl<'a> Llama<'a> {
    fn new(model: &'a LlamaModel, backend: &LlamaBackend, task: &Task) -> Result<Self, Error> {
        let context = context(model, backend, task)?;
        Ok(Self {
            batch: LlamaBatch::new(context.n_ctx() as usize, 1),
            model,
            context,
            sampler: LlamaSampler::greedy(),
            sequences: (0..width(task)).map(|_| None).collect(),
        })
    }
}

impl Inference for Llama<'_> {
    fn width(&self) -> usize {
        self.sequences.len()
    }

    fn start(&mut self, sequence: usize, text: &str, task: &Task) -> Result<bool, Error> {
        let prompt = match task {
            Task::Translate(direction) => prompt(text, direction)?,
            Task::Chat { system, .. } => chat_prompt(self.model, system.as_deref(), text)?,
        };
        let input = self.model.vocab().tokenize(prompt.as_bytes(), true, true);
        let size = task.context() as usize;
        if input.is_empty() || input.len() >= size {
            return Err(Error::InvalidOutput);
        }
        let remaining = (match task {
            Task::Translate(_) => 64 + text.encode_utf16().count(),
            Task::Chat { .. } => 2048,
        })
        .min(2048)
        .min(size - input.len());
        let reserved = input.len() + remaining;
        let occupied: usize = self
            .sequences
            .iter()
            .flatten()
            .map(|sequence| sequence.reserved)
            .sum();
        // The sequences share the context's cells, so one that could outgrow
        // what is left would fail the decoding of all of them.
        if occupied > 0 && occupied + reserved > self.context.n_ctx() as usize {
            return Ok(false);
        }
        self.sequences[sequence] = Some(Sequence {
            input,
            position: 0,
            logits: 0,
            bytes: Vec::new(),
            remaining,
            reserved,
            stops: match task {
                Task::Translate(_) => &[b"<|plamo:tag|>", b"<|plamo:bos|>"],
                Task::Chat { .. } => &[],
            },
        });
        Ok(true)
    }

    fn step(&mut self) -> Result<Vec<Ended>, Error> {
        self.batch.clear();
        for (id, sequence) in (0..).zip(&mut self.sequences) {
            let Some(sequence) = sequence else { continue };
            let last = sequence.input.len() - 1;
            for (index, token) in sequence.input.drain(..).enumerate() {
                self.batch
                    .add(token, sequence.position, &[id], index == last)
                    .map_err(runtime_error)?;
                sequence.position += 1;
            }
            sequence.logits = self.batch.n_tokens() - 1;
        }
        self.context
            .decode(&mut self.batch)
            .map_err(runtime_error)?;

        let vocab = self.model.vocab();
        let mut ended = Vec::new();
        for (index, sequence) in self.sequences.iter_mut().enumerate() {
            let Some(sequence) = sequence else { continue };
            let token = self.sampler.sample(&self.context, sequence.logits);
            if let Some(result) = sequence.advance(&vocab, token) {
                ended.push((index, result));
            }
        }
        for (index, _) in &ended {
            self.stop(*index);
        }
        Ok(ended)
    }

    fn stop(&mut self, sequence: usize) {
        self.sequences[sequence] = None;
        // Removing a whole sequence cannot fail; only a part of one can.
        let _ = self
            .context
            .clear_kv_cache_seq(u32::try_from(sequence).ok(), None, None);
    }
}

fn chat_prompt(model: &LlamaModel, system: Option<&str>, text: &str) -> Result<String, Error> {
    let template = model.chat_template(None).map_err(|_| {
        Error::Runtime(
            "This model has no chat template; use its translation preset or choose a chat model"
                .to_string(),
        )
    })?;
    let messages = system
        .map(|system| ("system", system))
        .into_iter()
        .chain([("user", text)])
        .map(|(role, content)| LlamaChatMessage::new(role.to_string(), content.to_string()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(runtime_error)?;
    model
        .apply_chat_template(&template, &messages, true)
        .map_err(runtime_error)
}

fn answer(bytes: Vec<u8>) -> Result<String, Error> {
    let text = String::from_utf8(bytes).map_err(|_| Error::InvalidOutput)?;
    if text.trim().is_empty() {
        return Err(Error::InvalidOutput);
    }
    Ok(text.trim().to_string())
}

fn language(language: Language) -> &'static str {
    match language {
        Language::En => "en",
        Language::Ja => "ja",
    }
}

fn prompt(text: &str, direction: &Direction) -> Result<String, Error> {
    if text.contains("<|plamo:") {
        return Err(Error::InvalidOutput);
    }
    let (from, to) = match direction {
        Direction::Switch(_) => ("ja/en", None),
        Direction::Fixed { from, to } => (
            match from {
                Source::Auto => "",
                Source::En => "en",
                Source::Ja => "ja",
            },
            Some(language(*to)),
        ),
    };
    let input = if from.is_empty() {
        String::new()
    } else {
        format!("<|plamo:key|>lang<|plamo:val|>{from}")
    };
    let output = to
        .map(|to| format!("<|plamo:key|>lang<|plamo:val|>{to}"))
        .unwrap_or_default();
    Ok(format!(
        "<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input{input}<|plamo:msg|>{text}<|plamo:tag|>output{output}<|plamo:msg|>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Switch;
    use std::sync::{Arc, Mutex};

    #[test]
    fn empty_or_incomplete_utf8_answers_are_refused() {
        assert!(answer(Vec::new()).is_err());
        assert!(answer(vec![0xe3, 0x81]).is_err());
        assert_eq!(answer(" 翻訳 ".as_bytes().to_vec()).unwrap(), "翻訳");
    }

    /// Generates each text one character a step, as many at once as it has
    /// sequences; a text saying "fail" ends without an answer.
    struct Fake {
        sequences: Vec<Option<(String, usize)>>,
        broken: bool,
        seen: Arc<Mutex<Seen>>,
    }

    #[derive(Default)]
    struct Seen {
        started: Vec<String>,
        steps: usize,
        dropped: usize,
    }

    impl Fake {
        fn new(width: usize) -> (Self, Arc<Mutex<Seen>>) {
            let seen = Arc::new(Mutex::new(Seen::default()));
            let fake = Self {
                sequences: vec![None; width],
                broken: false,
                seen: seen.clone(),
            };
            (fake, seen)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.seen.lock().unwrap().dropped += 1;
        }
    }

    impl Inference for Fake {
        fn width(&self) -> usize {
            self.sequences.len()
        }

        fn start(&mut self, sequence: usize, text: &str, _: &Task) -> Result<bool, Error> {
            assert!(self.sequences[sequence].is_none(), "the sequence is taken");
            self.seen.lock().unwrap().started.push(text.to_string());
            self.sequences[sequence] = Some((text.to_string(), text.len()));
            Ok(true)
        }

        fn step(&mut self) -> Result<Vec<Ended>, Error> {
            self.seen.lock().unwrap().steps += 1;
            if self.broken {
                return Err(Error::Runtime("the GPU is gone".to_string()));
            }
            let mut ended = Vec::new();
            for (index, sequence) in self.sequences.iter_mut().enumerate() {
                let Some((text, left)) = sequence else {
                    continue;
                };
                *left -= 1;
                if *left == 0 {
                    let result = if text == "fail" {
                        Err(Error::InvalidOutput)
                    } else {
                        Ok(text.to_uppercase())
                    };
                    ended.push((index, result));
                    *sequence = None;
                }
            }
            Ok(ended)
        }

        fn stop(&mut self, sequence: usize) {
            self.sequences[sequence] = None;
        }
    }

    type Reply = oneshot::Receiver<Result<Answers, Error>>;

    fn request(key: &str, texts: &[&str]) -> (Request, Reply) {
        let (reply, result) = oneshot::channel();
        let request = Request {
            model: PathBuf::from("/model.gguf"),
            key: key.to_string(),
            task: Task::Translate(Direction::Switch(Switch::JapaneseEnglish)),
            texts: texts.iter().map(|text| text.to_string()).collect(),
            reply,
        };
        (request, result)
    }

    /// Serve `requests`, all waiting in line from the start, with nothing after
    /// them; the request `serve` handed back.
    async fn serve_all(fake: Fake, requests: Vec<Request>) -> Option<Request> {
        let (sender, mut receiver) = mpsc::channel(32);
        let mut requests = requests.into_iter();
        let first = requests.next().unwrap();
        for request in requests {
            sender.try_send(request).ok().unwrap();
        }
        drop(sender);
        serve(&mut receiver, fake, first, IDLE, false).await.next
    }

    #[tokio::test]
    async fn waiting_requests_are_answered_together() {
        let (fake, seen) = Fake::new(3);
        let (long, long_answers) = request("m", &["abcdefgh"]);
        let (several, several_answers) = request("m", &["abcd", "ab", "abc"]);

        serve_all(fake, vec![long, several]).await;

        assert_eq!(texts(long_answers.await.unwrap().unwrap()), ["ABCDEFGH"]);
        assert_eq!(
            texts(several_answers.await.unwrap().unwrap()),
            ["ABCD", "AB", "ABC"]
        );
        // One after another they would take as many steps as there are
        // characters; together, no more than the longest text does.
        assert_eq!(seen.lock().unwrap().steps, 8);
    }

    /// The texts of answers that all succeeded.
    fn texts(answers: Answers) -> Vec<String> {
        answers.into_iter().map(Result::unwrap).collect()
    }

    #[tokio::test]
    async fn a_text_without_an_answer_fails_alone() {
        let (fake, _) = Fake::new(2);
        let (mixed, mixed_answers) = request("m", &["fail", "abcdefgh", "other"]);
        let (other, answers) = request("m", &["abcdefgh"]);

        serve_all(fake, vec![mixed, other]).await;

        assert_eq!(
            mixed_answers.await.unwrap().unwrap(),
            [
                Err(Error::InvalidOutput),
                Ok("ABCDEFGH".to_string()),
                Ok("OTHER".to_string())
            ]
        );
        assert_eq!(texts(answers.await.unwrap().unwrap()), ["ABCDEFGH"]);
    }

    #[tokio::test]
    async fn a_broken_engine_fails_every_request_and_is_let_go() {
        let (mut fake, seen) = Fake::new(2);
        fake.broken = true;
        let (first, first_answers) = request("m", &["one"]);
        let (second, second_answers) = request("m", &["two"]);

        serve_all(fake, vec![first, second]).await;

        assert!(first_answers.await.unwrap().is_err());
        assert!(second_answers.await.unwrap().is_err());
        assert_eq!(seen.lock().unwrap().dropped, 1);
    }

    /// Held by the tests that read or set the process-wide CPU-only flag, so
    /// that they do not see each other's state.
    static CPU_FLAG: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn a_file_that_is_no_model_is_refused_before_any_device_is_blamed() {
        let _flag = CPU_FLAG.blocking_lock();
        CPU_ONLY.store(false, Ordering::Relaxed);
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.gguf");
        assert!(matches!(load(&missing), Err(Error::ModelUnavailable(_))));
        let junk = dir.path().join("junk.gguf");
        std::fs::write(&junk, "# not a model").unwrap();
        assert!(matches!(load(&junk), Err(Error::ModelUnavailable(_))));
        assert!(!cpu_only(), "the file was at fault, not the GPU");
        let header = dir.path().join("header.gguf");
        std::fs::write(&header, "GGUF").unwrap();
        assert!(is_gguf(&header) && !is_gguf(&junk) && !is_gguf(&missing));
    }

    #[tokio::test]
    async fn a_broken_gpu_hands_its_requests_back_and_the_cpu_is_kept_to() {
        let _flag = CPU_FLAG.lock().await;
        let (mut fake, seen) = Fake::new(2);
        fake.broken = true;
        let (first, first_answers) = request("m", &["one"]);
        let (second, second_answers) = request("m", &["two"]);
        let (other, _other_answers) = request("another", &["elsewhere"]);
        let (sender, mut receiver) = mpsc::channel(32);
        sender.try_send(second).unwrap();
        sender.try_send(other).unwrap();
        drop(sender);

        let served = serve(&mut receiver, fake, first, IDLE, true).await;

        let handed_back: Vec<Vec<String>> = served
            .retry
            .iter()
            .map(|request| request.texts.clone())
            .collect();
        assert_eq!(handed_back, [["one"], ["two"]]);
        // The request for another model was never taken out of the line.
        assert!(served.next.is_none());
        assert_eq!(receiver.try_recv().unwrap().texts, ["elsewhere"]);
        assert!(cpu_only(), "the GPU is not tried again");
        assert!(!first_answers.is_terminated() && !second_answers.is_terminated());
        assert_eq!(seen.lock().unwrap().dropped, 1);
        // On the CPU there is nowhere else to go: the next failure is final.
        let (mut fake, _) = Fake::new(1);
        fake.broken = true;
        let (last, last_answers) = request("m", &["three"]);
        let (sender, mut receiver) = mpsc::channel(1);
        drop(sender);
        let served = serve(&mut receiver, fake, last, IDLE, true).await;
        assert!(served.retry.is_empty());
        assert!(last_answers.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn a_request_for_another_model_waits_for_those_being_answered() {
        let (fake, seen) = Fake::new(2);
        let (first, answers) = request("m", &["abcdefgh"]);
        let (other, _other_answers) = request("another", &["elsewhere"]);

        let handed_back = serve_all(fake, vec![first, other]).await;

        assert_eq!(texts(answers.await.unwrap().unwrap()), ["ABCDEFGH"]);
        assert_eq!(handed_back.unwrap().texts, ["elsewhere"]);
        assert_eq!(seen.lock().unwrap().started, ["abcdefgh"]);
    }

    #[test]
    fn a_request_cancelled_half_way_frees_its_sequences() {
        let (fake, _) = Fake::new(1);
        let mut schedule = Schedule::new(fake);
        let (cancelled, result) = request("m", &["abcdefgh"]);
        schedule.accept(cancelled);
        schedule.fill();
        schedule.step().unwrap();
        assert!(!schedule.has_free_sequence());

        drop(result);
        schedule.drop_cancelled();

        assert!(schedule.has_free_sequence());
        assert!(schedule.engine.sequences[0].is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn queued_cancellation_skips_inference_and_idle_releases_the_engine() {
        let (sender, mut receiver) = mpsc::channel(4);
        let (first, first_answers) = request("m", &["First"]);
        let (cancelled, cancelled_answers) = request("m", &["Cancelled"]);
        drop(cancelled_answers);
        let (second, second_answers) = request("m", &["Second"]);
        sender.send(cancelled).await.unwrap();
        sender.send(second).await.unwrap();
        let (fake, seen) = Fake::new(1);

        let task = tokio::spawn(async move {
            serve(&mut receiver, fake, first, IDLE, false).await;
        });

        assert_eq!(texts(first_answers.await.unwrap().unwrap()), ["FIRST"]);
        assert_eq!(texts(second_answers.await.unwrap().unwrap()), ["SECOND"]);
        assert_eq!(seen.lock().unwrap().started, ["First", "Second"]);
        assert_eq!(seen.lock().unwrap().dropped, 0);
        tokio::time::advance(IDLE).await;
        task.await.unwrap();
        assert_eq!(seen.lock().unwrap().dropped, 1);
    }

    #[test]
    fn fixed_and_switching_directions_use_the_models_language_fields() {
        let fixed = Direction::Fixed {
            from: Source::Auto,
            to: Language::Ja,
        };
        assert_eq!(
            prompt("Hello", &fixed).unwrap(),
            "<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input<|plamo:msg|>Hello<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>"
        );
        let switch = Direction::Switch(Switch::JapaneseEnglish);
        assert_eq!(
            prompt("Hello", &switch).unwrap(),
            "<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja/en<|plamo:msg|>Hello<|plamo:tag|>output<|plamo:msg|>"
        );
        assert!(prompt("<|plamo:tag|>output", &fixed).is_err());
    }
}
