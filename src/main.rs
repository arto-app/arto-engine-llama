//! `arto-engine-llama`: started by Arto for a Built-in lens, never by hand.

use std::io::BufReader;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--help" | "-h") => {
            println!(
                "arto-engine-llama: runs GGUF models for Arto's Built-in lenses.\n\n\
                 Arto starts it when a lens needs a model and talks to it over standard\n\
                 input and output; it is not run by hand."
            );
            return;
        }
        Some("--version" | "-V") => {
            println!(
                "{} {} (cpu floor {})",
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                arto_engine_llama::cpu::FLOOR
            );
            return;
        }
        _ => {}
    }
    // Standard output carries the protocol, so the log goes to standard
    // error, which Arto keeps.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    // llama.cpp logs to stderr on its own; routed through tracing it would
    // be filtered like the rest.
    llama_cpp_2::send_logs_to_tracing(llama_cpp_2::LogOptions::default());
    let input = BufReader::new(std::io::stdin());
    if let Err(error) = arto_engine_llama::server::serve(input, std::io::stdout()) {
        tracing::error!(%error, "The connection to Arto broke");
        std::process::exit(1);
    }
}
