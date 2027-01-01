//! Real ffmpeg and Whisper model. Run: cargo test --release --test end_to_end -- --ignored
mod common;
use std::{process::Command, sync::Arc};

use common::*;
use serde_json::Value;
use vtt_backend::services::{
    components::{catalogue, Components},
    device,
    downloader::net::{Fetcher, Guard},
    settings::Settings,
};
use vtt_backend::{
    config::Config,
    models::{
        job::{JobStatus, Payload},
        store::JobStore,
    },
    services::{queue::Queue, system::SystemEngine},
};

fn letters(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

#[test]
#[ignore = "needs VTT_MODELS_DIR with ggml-small.bin, and Windows SAPI"]
fn transcribes_synthesised_speech_like_the_legacy_backend() {
    let dir = temp_dir();
    let speech = dir.join("speech.wav");
    let script = format!(
        "Add-Type -AssemblyName System.Speech;$s=New-Object System.Speech.Synthesis.SpeechSynthesizer;\
         $s.SetOutputToWaveFile('{}');$s.Speak('This is a short test recording for the video to transcript project. \
         The quick brown fox jumps over the lazy dog.');$s.Dispose()",
        speech.display()
    );
    assert!(Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .status()
        .unwrap()
        .success());

    let config = Config::from_env().unwrap();
    let store = Arc::new(JobStore::open(&dir.join("jobs.sqlite3")).unwrap());
    let config = Arc::new(config);
    let components = Arc::new(Components::new(
        config.data_dir.join("components"),
        catalogue(&config),
        Fetcher::new(Guard::public()),
    ));
    let settings = Arc::new(Settings::load("none.json".into(), device::list()));
    let engine = Arc::new(SystemEngine::new(config, components, settings));
    let queue = Queue::start(store.clone(), engine);
    let workdir = dir.join("work");
    std::fs::create_dir_all(&workdir).unwrap();
    let id = queue
        .submit(Payload {
            workdir,
            source: Some(speech),
            model: "small".into(),
            title: "speech.wav".into(),
            language: Some("en".into()),
            word_timestamps: true,
            ..Payload::default()
        })
        .unwrap();
    let job = wait_for(&store, &id, JobStatus::Done);

    let path = format!(
        "{}/tests/contract/fixtures/result_done.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let legacy: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let transcript = job.transcript.unwrap();
    println!("{transcript}");
    assert_eq!(
        letters(&transcript),
        letters(legacy["body"]["transcript"].as_str().unwrap())
    );

    let words = job.words.unwrap();
    let expected = legacy["body"]["words"].as_array().unwrap();
    assert_eq!(words.len(), expected.len(), "{words:?}");
    let mut worst = 0.0f64;
    for (word, old) in words.iter().zip(expected) {
        assert_eq!(letters(&word.word), letters(old["word"].as_str().unwrap()));
        assert!(word.end >= word.start);
        let gap = (word.start - old["start"].as_f64().unwrap()).abs();
        println!(
            "{:>14} {:6.2}-{:6.2}  start gap {gap:.2}",
            word.word, word.start, word.end
        );
        worst = worst.max(gap);
    }
    assert!(worst <= 0.2, "largest word start difference {worst:.2}s");
}
