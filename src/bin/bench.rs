//! Drives the engine the way Arto's page does, and times it.
//!
//! Two ways to run the same code: `inproc` calls the inference module in
//! this process, as Arto's built-in engine does; `engine` starts the
//! executable and speaks the protocol with it. Everything else is the same,
//! so the difference between the two is the process boundary.

use arto_engine_llama::client::{ClientError, Engine};
use arto_engine_llama::inference::{self, TRANSLATIONS_IN_FLIGHT, Task};
use arto_engine_llama::protocol::{Answer, Device, Direction, Switch};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

struct Options {
    model: String,
    document: PathBuf,
    executable: PathBuf,
    mode: String,
    task: Task,
    runs: usize,
    out: PathBuf,
    timeout: Duration,
    device: Device,
    /// How many of the document's texts to use; all of them when `None`.
    limit: Option<usize>,
}

fn options() -> Options {
    let mut options = Options {
        model: String::new(),
        document: PathBuf::new(),
        executable: PathBuf::from("target/release/arto-engine-llama"),
        mode: "engine".to_string(),
        task: translate(),
        runs: 3,
        out: PathBuf::from("bench-out"),
        timeout: Duration::from_secs(120),
        device: Device::Auto,
        limit: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().unwrap_or_default();
        match flag.as_str() {
            "--model" => options.model = value,
            "--doc" => options.document = PathBuf::from(value),
            "--engine" => options.executable = PathBuf::from(value),
            "--mode" => options.mode = value,
            "--task" => {
                options.task = match value.as_str() {
                    "translate" => translate(),
                    "chat" => chat(),
                    other => panic!("unknown task {other}; translate or chat"),
                }
            }
            "--runs" => options.runs = value.parse().expect("a number of runs"),
            "--out" => options.out = PathBuf::from(value),
            "--timeout" => {
                options.timeout = Duration::from_secs(value.parse().expect("a number of seconds"))
            }
            "--limit" => options.limit = Some(value.parse().expect("a number of texts")),
            "--device" => {
                options.device = match value.as_str() {
                    "auto" => Device::Auto,
                    "cpu" => Device::Cpu,
                    other => panic!("unknown device {other}; auto or cpu"),
                }
            }
            other => panic!("unknown option {other}"),
        }
    }
    options
}

/// The paragraphs of a Markdown document, as the page would hand them over.
fn paragraphs(document: &Path) -> Vec<String> {
    std::fs::read_to_string(document)
        .expect("the document can be read")
        .split("\n\n")
        .map(str::trim)
        .filter(|block| !block.is_empty() && !block.starts_with('#'))
        .map(|block| block.replace('\n', " "))
        .collect()
}

fn translate() -> Task {
    Task::Translate(Direction::Switch(Switch::JapaneseEnglish))
}

fn chat() -> Task {
    Task::Chat {
        system: Some("Answer in one short sentence.".to_string()),
        context: None,
    }
}

/// How the page asks: one text a request, [`TRANSLATIONS_IN_FLIGHT`] at once.
trait Answerer: Clone + Send + Sync + 'static {
    /// Ask for every text in one request. The outer error is the request's;
    /// a text without an answer fails alone.
    fn answer(
        &self,
        texts: Vec<String>,
    ) -> impl Future<Output = Result<Vec<Result<String, String>>, String>> + Send;

    fn answer_one(&self, text: String) -> impl Future<Output = Result<String, String>> + Send {
        async move {
            self.answer(vec![text])
                .await?
                .pop()
                .unwrap_or_else(|| Err("no entry for the text".to_string()))
        }
    }
}

#[derive(Clone)]
struct InProcess {
    model: String,
    task: Task,
    timeout: Duration,
}

impl Answerer for InProcess {
    async fn answer(&self, texts: Vec<String>) -> Result<Vec<Result<String, String>>, String> {
        let answers = tokio::time::timeout(
            self.timeout,
            inference::complete(PathBuf::from(&self.model), self.task.clone(), texts),
        )
        .await
        .map_err(|_| "timed out".to_string())?
        .map_err(|error| error.to_string())?;
        Ok(answers
            .into_iter()
            .map(|answer| answer.map_err(|error| error.to_string()))
            .collect())
    }
}

#[derive(Clone)]
struct OverProtocol {
    client: arto_engine_llama::client::Client,
    model: String,
    task: Task,
    timeout: Duration,
}

impl Answerer for OverProtocol {
    async fn answer(&self, texts: Vec<String>) -> Result<Vec<Result<String, String>>, String> {
        let answers = match self.task.clone() {
            Task::Translate(direction) => {
                self.client
                    .translate(&self.model, direction, texts, self.timeout)
                    .await
            }
            Task::Chat { system, context } => {
                self.client
                    .chat(&self.model, system, context, texts, self.timeout)
                    .await
            }
        }
        .map_err(|error| error.to_string())?;
        Ok(answers
            .into_iter()
            .map(|answer| match answer {
                Answer::Text { text } => Ok(text),
                Answer::Failed { error } => Err(error.message),
            })
            .collect())
    }
}

struct Page {
    first: Duration,
    total: Duration,
    answers: Vec<Result<String, String>>,
}

/// Answer `texts` as a page does and time it.
async fn page(answerer: &impl Answerer, texts: &[String]) -> Page {
    let start = Instant::now();
    let room = Arc::new(Semaphore::new(TRANSLATIONS_IN_FLIGHT));
    let done = Arc::new(AtomicUsize::new(0));
    let first = Arc::new(std::sync::Mutex::new(None));
    let tasks: Vec<_> = texts
        .iter()
        .map(|text| {
            let (answerer, text) = (answerer.clone(), text.clone());
            let (room, done, first) = (room.clone(), done.clone(), first.clone());
            tokio::spawn(async move {
                let _place = room.acquire().await.expect("the semaphore is open");
                let answer = answerer.answer_one(text).await;
                if done.fetch_add(1, Ordering::Relaxed) == 0 {
                    *first.lock().unwrap() = Some(start.elapsed());
                }
                answer
            })
        })
        .collect();
    let mut answers = Vec::new();
    for task in tasks {
        answers.push(task.await.expect("the task ran"));
    }
    let total = start.elapsed();
    let first = first.lock().unwrap().unwrap_or(total);
    Page {
        first,
        total,
        answers,
    }
}

#[cfg(unix)]
fn peak_rss_self() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // Reading this process's own usage; the struct is written whole.
    unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    let usage = unsafe { usage.assume_init() };
    #[cfg(target_os = "macos")]
    let bytes = usage.ru_maxrss as u64;
    #[cfg(not(target_os = "macos"))]
    let bytes = usage.ru_maxrss as u64 * 1024;
    bytes
}

#[cfg(not(unix))]
fn peak_rss_self() -> u64 {
    0
}

fn paragraph(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn record(out: &Path, name: &str, answers: &[Result<String, String>]) {
    let text: Vec<String> = answers
        .iter()
        .map(|answer| match answer {
            // A blank line separates the answers, so none may hold one.
            Ok(text) => paragraph(text),
            Err(error) => format!("<error: {error}>"),
        })
        .collect();
    std::fs::write(out.join(name), text.join("\n\n") + "\n").expect("the output can be written");
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

async fn measure(answerer: impl Answerer, options: &Options, texts: &[String], cold: Duration) {
    for run in 1..=options.runs {
        let page = page(&answerer, texts).await;
        let failed = page.answers.iter().filter(|answer| answer.is_err()).count();
        println!(
            "{}",
            serde_json::json!({
                "mode": options.mode, "run": run, "texts": texts.len(), "failed": failed,
                "coldMs": if run == 1 { Some(ms(cold)) } else { None },
                "firstMs": ms(page.first), "totalMs": ms(page.total),
            })
        );
        record(
            &options.out,
            &format!("{}-run{run}.txt", options.mode),
            &page.answers,
        );
    }
    // Every text in one request: the batches are filled the same way every
    // time, whatever the transport, so the outputs can be compared exactly.
    let start = Instant::now();
    let answers = answerer.answer(texts.to_vec()).await;
    let elapsed = start.elapsed();
    let answers = answers.unwrap_or_else(|error| vec![Err(error)]);
    println!(
        "{}",
        serde_json::json!({"mode": options.mode, "run": "all-in-one", "texts": texts.len(), "totalMs": ms(elapsed), "failed": answers.iter().filter(|answer| answer.is_err()).count()})
    );
    record(
        &options.out,
        &format!("{}-all-in-one.txt", options.mode),
        &answers,
    );
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let options = options();
    std::fs::create_dir_all(&options.out).expect("the output directory can be made");
    let mut texts = paragraphs(&options.document);
    if let Some(limit) = options.limit {
        texts.truncate(limit);
    }
    let warm_up = "This is a warm-up translation.".to_string();
    match options.mode.as_str() {
        "inproc" => {
            if matches!(options.device, Device::Cpu) {
                inference::restrict_to_cpu();
            }
            let answerer = InProcess {
                model: options.model.clone(),
                task: options.task.clone(),
                timeout: options.timeout,
            };
            let start = Instant::now();
            answerer
                .answer_one(warm_up)
                .await
                .expect("the warm-up is answered");
            let cold = start.elapsed();
            measure(answerer, &options, &texts, cold).await;
            println!(
                "{}",
                serde_json::json!({"mode": "inproc", "peakRssBytes": peak_rss_self()})
            );
        }
        "engine" => {
            let progress = Arc::new(AtomicUsize::new(0));
            let start = Instant::now();
            let engine = {
                let progress = progress.clone();
                Engine::start(&options.executable, options.device, move |_| {
                    progress.fetch_add(1, Ordering::Relaxed);
                })
                .await
                .expect("the engine starts")
            };
            let started = start.elapsed();
            let answerer = OverProtocol {
                client: engine.client.clone(),
                model: options.model.clone(),
                task: options.task.clone(),
                timeout: options.timeout,
            };
            answerer
                .answer_one(warm_up)
                .await
                .expect("the warm-up is answered");
            let cold = start.elapsed();
            println!(
                "{}",
                serde_json::json!({
                    "mode": "engine", "startedMs": ms(started),
                    "progressNotifications": progress.load(Ordering::Relaxed),
                    "engine": engine.info.engine, "capabilities": engine.info.capabilities,
                    "devices": engine.info.devices,
                })
            );
            measure(answerer, &options, &texts, cold).await;
            let peak = engine.stop();
            println!(
                "{}",
                serde_json::json!({"mode": "engine", "peakRssBytes": peak, "clientPeakRssBytes": peak_rss_self()})
            );
        }
        "crash" => {
            let engine = Engine::start(&options.executable, options.device, |_| {})
                .await
                .expect("the engine starts");
            let answerer = OverProtocol {
                client: engine.client.clone(),
                model: options.model.clone(),
                task: options.task.clone(),
                timeout: options.timeout,
            };
            answerer
                .answer_one(warm_up)
                .await
                .expect("the warm-up is answered");
            let killer = {
                let engine_client = answerer.clone();
                tokio::spawn(async move {
                    // Let the page get going, then take the engine away.
                    let probe = engine_client.answer_one(texts_sample()).await;
                    probe.is_ok()
                })
            };
            let page_task = {
                let answerer = answerer.clone();
                let texts = texts.clone();
                tokio::spawn(async move { page(&answerer, &texts).await })
            };
            assert!(killer.await.unwrap());
            let killed_at = Instant::now();
            engine.kill();
            let page = tokio::time::timeout(Duration::from_secs(10), page_task)
                .await
                .expect("the page settles after the crash")
                .unwrap();
            let settled = killed_at.elapsed();
            let failed = page.answers.iter().filter(|answer| answer.is_err()).count();
            let disconnected = page
                .answers
                .iter()
                .filter(|answer| {
                    matches!(answer, Err(message) if message == &ClientError::Disconnected.to_string())
                })
                .count();
            let after = answerer.answer_one(texts_sample()).await;
            println!(
                "{}",
                serde_json::json!({
                    "mode": "crash", "texts": texts.len(), "answered": texts.len() - failed,
                    "failed": failed, "disconnected": disconnected,
                    "settledMs": ms(settled), "afterCrash": after.err(),
                })
            );
        }
        "cancel" => {
            let engine = Engine::start(&options.executable, options.device, |_| {})
                .await
                .expect("the engine starts");
            let answerer = OverProtocol {
                client: engine.client.clone(),
                model: options.model.clone(),
                task: options.task.clone(),
                timeout: options.timeout,
            };
            answerer
                .answer_one(warm_up)
                .await
                .expect("the warm-up is answered");
            let start = Instant::now();
            let room = Arc::new(Semaphore::new(TRANSLATIONS_IN_FLIGHT));
            let tasks: Vec<_> = texts
                .iter()
                .map(|text| {
                    let (answerer, text, room) = (answerer.clone(), text.clone(), room.clone());
                    tokio::spawn(async move {
                        let _place = room.acquire().await.unwrap();
                        answerer.answer_one(text).await
                    })
                })
                .collect();
            // Wait for the first answer, then drop the second half of the
            // page, as a reader scrolling away would.
            let mut tasks = tasks;
            let first = tasks[0].abort_handle();
            while !first.is_finished() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let cancelled_at = start.elapsed();
            let mut rest = tasks.split_off(1);
            let half = rest.len() / 2;
            let dropped = rest.split_off(half);
            for task in &dropped {
                task.abort();
            }
            let mut kept = 0;
            for task in rest {
                if let Ok(Ok(_)) = task.await {
                    kept += 1;
                }
            }
            let total = start.elapsed();
            let after = answerer.answer_one(texts_sample()).await;
            println!(
                "{}",
                serde_json::json!({
                    "mode": "cancel", "texts": texts.len(), "cancelled": dropped.len(),
                    "keptAnswered": kept, "keptAsked": half,
                    "cancelledAtMs": ms(cancelled_at), "totalMs": ms(total),
                    "afterCancel": after.map(|_| "answered").map_err(|error| error.to_string()),
                })
            );
            engine.stop();
        }
        other => panic!("unknown mode {other}"),
    }
}

fn texts_sample() -> String {
    "The archive opens at nine.".to_string()
}
