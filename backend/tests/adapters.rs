//! ffmpeg, yt-dlp output parsing, word grouping and process cancellation.
mod common;
use std::{
    process::Command,
    time::{Duration, Instant},
};

use common::temp_dir;
use vtt_backend::services::{
    engine::CancelToken,
    ffmpeg::{extract_audio, wav_samples},
    process::{run, RunError},
    whisper::{cue_end, group_words, Token},
    ytdlp::{parse_line, Line},
};

fn tone(path: &std::path::Path, seconds: u32) {
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:duration={seconds}"),
        ])
        .args(["-ar", "44100", "-ac", "2"])
        .arg(path)
        .status()
        .expect("ffmpeg on PATH");
    assert!(status.success());
}

#[test]
fn extracts_16k_mono_from_a_unicode_path_and_clips() {
    let dir = temp_dir().join("Rapat ke-2 日本語");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("suara asli.mp3");
    tone(&source, 4);
    let full = dir.join("full.wav");
    extract_audio(
        "ffmpeg".as_ref(),
        &source,
        &full,
        None,
        &CancelToken::default(),
    )
    .unwrap();
    let samples = wav_samples(&full).unwrap().len();
    assert!((63_000..=66_000).contains(&samples), "{samples}");
    let clip = dir.join("clip.wav");
    extract_audio(
        "ffmpeg".as_ref(),
        &source,
        &clip,
        Some((1.0, 3.0)),
        &CancelToken::default(),
    )
    .unwrap();
    let samples = wav_samples(&clip).unwrap().len();
    assert!((31_000..=33_000).contains(&samples), "{samples}");
}

#[test]
fn extraction_errors_are_readable() {
    let dir = temp_dir();
    let source = dir.join("broken.mp4");
    std::fs::write(&source, b"not media").unwrap();
    let error = extract_audio(
        "ffmpeg".as_ref(),
        &source,
        &dir.join("a.wav"),
        None,
        &CancelToken::default(),
    )
    .unwrap_err();
    assert!(error.starts_with("Ekstraksi audio gagal:"), "{error}");
    let error = extract_audio(
        "no-such-ffmpeg".as_ref(),
        &source,
        &dir.join("a.wav"),
        None,
        &CancelToken::default(),
    )
    .unwrap_err();
    assert!(error.contains("ffmpeg tidak ditemukan"), "{error}");
}

#[test]
fn cancel_kills_the_child_process_quickly() {
    let cancel = CancelToken::default();
    let other = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        other.cancel();
    });
    // A shell with a child of its own, like yt-dlp.exe.
    let mut command = Command::new("cmd");
    // Full path: cargo test does not always pass System32 on to grandchildren.
    command.args(["/c", r"%SystemRoot%\System32\ping.exe -n 30 127.0.0.1"]);
    let started = Instant::now();
    let result = run(command, &cancel, Duration::from_secs(60), &mut |_| {});
    let outcome = result.as_ref().map(|f| (f.status, f.errors.clone()));
    assert!(
        matches!(result, Err(RunError::Cancelled)),
        "{outcome:?} after {:?}",
        started.elapsed()
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn reads_yt_dlp_output() {
    assert_eq!(
        parse_line("VTT_PROGRESS 50 200 NA"),
        Some(Line::Progress(8))
    );
    assert_eq!(
        parse_line("VTT_PROGRESS 100 NA 100.0"),
        Some(Line::Progress(28))
    );
    assert_eq!(parse_line("VTT_PROGRESS 100 NA NA"), None);
    assert_eq!(
        parse_line("VTT_TITLE Judul: video"),
        Some(Line::Title("Judul: video".into()))
    );
    assert_eq!(
        parse_line("[download] File is larger than max-filesize (9 bytes > 1 bytes). Aborting."),
        Some(Line::TooLarge)
    );
    assert_eq!(parse_line("[youtube] abc: Downloading webpage"), None);
}

fn token(text: &[u8], start: i64, end: i64, probability: f32) -> Token {
    Token {
        bytes: text.to_vec(),
        start,
        end,
        dtw: -1,
        probability,
    }
}

#[test]
fn groups_tokens_into_words() {
    let tokens = [
        token(b"[_BEG_]", 0, 0, 1.0),
        token(b" tran", 0, 40, 0.8),
        token(b"script", 40, 90, 0.6),
        token(b".", 90, 100, 1.0),
        token(b" Ok", 100, 150, 0.5),
    ];
    let words = group_words(&tokens, 0, false);
    assert_eq!(
        words.iter().map(|w| w.word.as_str()).collect::<Vec<_>>(),
        [" transcript.", " Ok"]
    );
    assert_eq!((words[0].start, words[0].end), (0.0, 1.0));
    assert!((words[0].probability - 0.8).abs() < 1e-6);
}

#[test]
fn splits_unspaced_scripts_on_whole_characters() {
    let han = "日".as_bytes();
    let tokens = [
        token(&han[..1], 0, 10, 1.0),
        token(&han[1..], 10, 20, 1.0),
        token("本".as_bytes(), 20, 30, 1.0),
    ];
    let words = group_words(&tokens, 0, true);
    assert_eq!(
        words.iter().map(|w| w.word.as_str()).collect::<Vec<_>>(),
        ["日", "本"]
    );
    assert_eq!((words[0].start, words[0].end), (0.0, 0.2));
}

#[test]
fn dtw_times_replace_the_drifting_heuristic_ones() {
    // Values measured from ggml-small: DTW marks where each token ends.
    let timed = |text: &[u8], start, end, dtw| Token {
        bytes: text.to_vec(),
        start,
        end,
        dtw,
        probability: 0.9,
    };
    let tokens = [
        timed(b"[_BEG_]", 0, 0, -1),
        timed(b" to", 291, 304, 246),
        timed(b" transcript", 322, 360, 292),
        timed(b" project", 450, 450, 358),
        timed(b".", 452, 452, 448),
    ];
    let words = group_words(&tokens, 200, false);
    let times: Vec<(f64, f64)> = words.iter().map(|w| (w.start, w.end)).collect();
    // A segment starts at its own time, each later word where the previous one ended,
    // and punctuation does not stretch a word over the pause after it.
    assert_eq!(times, [(2.0, 2.46), (2.46, 2.92), (2.92, 3.58)]);
    assert_eq!(words[2].word, " project.");
}

#[test]
fn a_word_never_ends_before_it_starts() {
    let timed = |text: &[u8], dtw| Token {
        bytes: text.to_vec(),
        start: 0,
        end: 0,
        dtw,
        probability: 0.9,
    };
    let words = group_words(&[timed(b" The", 474), timed(b" end", 470)], 500, false);
    assert!(words.iter().all(|w| w.end >= w.start), "{words:?}");
    assert_eq!((words[0].start, words[0].end), (5.0, 5.0));
}

#[test]
fn a_subtitle_ends_with_its_last_word_not_after_the_silence() {
    let word = |end: f64| vtt_backend::models::job::Word {
        word: " a".into(),
        start: 0.0,
        end,
        probability: 1.0,
    };
    assert_eq!(cue_end(0.0, 10.0, &[word(1.0), word(2.5)]), 2.5);
    assert_eq!(cue_end(0.0, 2.0, &[word(3.0)]), 2.0);
    assert_eq!(cue_end(5.0, 7.0, &[word(5.0)]), 7.0);
    assert_eq!(cue_end(5.0, 7.0, &[]), 7.0);
}
