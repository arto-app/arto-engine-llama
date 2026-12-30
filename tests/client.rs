//! Arto's side of the session against a scripted engine.

use arto_engine_llama::client::Client;
use arto_engine_llama::protocol::{
    Answer, AnswerError, Direction, INVALID_OUTPUT, Switch, TRANSLATE,
};
use arto_lsp::{Message, Response, read_message, write_message};
use serde_json::json;
use std::io::{BufReader, pipe};
use std::time::Duration;

#[tokio::test]
async fn a_translation_that_fails_for_one_text_keeps_the_others() {
    let (requests, to_engine) = pipe().unwrap();
    let (from_engine, mut answers) = pipe().unwrap();
    let engine = std::thread::spawn(move || {
        let body = read_message(&mut BufReader::new(requests))
            .unwrap()
            .unwrap();
        let Message::Request(request) = Message::from_bytes(&body).unwrap() else {
            panic!("the client sends a request");
        };
        let result = json!({"texts": [
            {"text": "はい"},
            {"error": {"code": INVALID_OUTPUT, "message": "no answer"}}
        ]});
        let response: Message = Response::result(request.id, result).into();
        write_message(&mut answers, &response.to_bytes().unwrap()).unwrap();
        request.method
    });
    let client = Client::connect(BufReader::new(from_engine), to_engine, |_| {});

    let texts = client
        .translate(
            "/m.gguf",
            Direction::Switch(Switch::JapaneseEnglish),
            vec!["yes".to_string(), "no".to_string()],
            Duration::from_secs(10),
        )
        .await
        .unwrap();

    assert_eq!(
        texts,
        [
            Answer::Text {
                text: "はい".to_string()
            },
            Answer::Failed {
                error: AnswerError {
                    code: INVALID_OUTPUT,
                    message: "no answer".to_string()
                }
            },
        ]
    );
    assert_eq!(engine.join().unwrap(), TRANSLATE);
}
