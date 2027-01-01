//! Throwaway feasibility prototype (stage 2). Not production code.
//!   vtt-spike <model.bin> <audio-16k-mono.wav> <cpu|gpu> [lang]
//!   vtt-spike ytdlp <url>
use std::{fs, process::Command, time::Instant};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

fn pcm_from_wav(path: &str) -> Vec<f32> {
    let bytes = fs::read(path).expect("read wav");
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if &bytes[pos..pos + 4] == b"data" {
            let end = (pos + 8 + size).min(bytes.len());
            return bytes[pos + 8..end]
                .chunks_exact(2)
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                .collect();
        }
        pos += 8 + size + (size & 1);
    }
    panic!("no data chunk");
}

fn ytdlp(url: &str) {
    let out = Command::new("yt-dlp")
        .args(["--js-runtimes", "deno", "--no-playlist", "--skip-download", "--print", "title", url])
        .output()
        .expect("start yt-dlp");
    println!(
        "{}",
        serde_json::json!({
            "ok": out.status.success(),
            "title": String::from_utf8_lossy(&out.stdout).trim(),
            "stderr": String::from_utf8_lossy(&out.stderr).trim(),
        })
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("ytdlp") {
        return ytdlp(&args[2]);
    }
    let (model, wav, device) = (&args[1], &args[2], args[3].as_str());
    let language = args.get(4).map(String::as_str).unwrap_or("auto");
    let audio = pcm_from_wav(wav);

    let start = Instant::now();
    let mut context_params = WhisperContextParameters::default();
    context_params.use_gpu(device == "gpu");
    context_params.flash_attn(std::env::var_os("VTT_FLASH").is_some());
    let context = WhisperContext::new_with_params(model, context_params).expect("load model");
    let mut state = context.create_state().expect("state");
    let load_s = start.elapsed().as_secs_f64();

    let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    params.set_n_threads(cores.min(8) as i32);
    params.set_language(Some(language));
    params.set_token_timestamps(true);
    // Experiment switch: do not condition a window on the previous text.
    params.set_no_context(std::env::var_os("VTT_NO_CONTEXT").is_some());
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    let start = Instant::now();
    state.full(params, &audio).expect("transcribe");
    let transcribe_s = start.elapsed().as_secs_f64();

    let segments: Vec<_> = state
        .as_iter()
        .map(|segment| {
            // A token that begins with a space starts a new word; times are centiseconds.
            let mut words: Vec<(Vec<u8>, i64, i64)> = Vec::new();
            for index in 0..segment.n_tokens() {
                let token = segment.get_token(index).expect("token");
                let bytes = token.to_bytes().expect("token bytes");
                if bytes.starts_with(b"[_") || bytes.starts_with(b"<|") {
                    continue;
                }
                let data = token.token_data();
                match words.last_mut() {
                    Some(word) if !bytes.starts_with(b" ") => {
                        word.0.extend_from_slice(bytes);
                        word.2 = data.t1;
                    }
                    _ => words.push((bytes.to_vec(), data.t0, data.t1)),
                }
            }
            serde_json::json!({
                "start": segment.start_timestamp() as f64 / 100.0,
                "end": segment.end_timestamp() as f64 / 100.0,
                "text": segment.to_str_lossy().expect("text"),
                "words": words.iter().map(|(w, t0, t1)| serde_json::json!({
                    "word": String::from_utf8_lossy(w), "start": *t0 as f64 / 100.0, "end": *t1 as f64 / 100.0,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();

    println!(
        "{}",
        serde_json::json!({
            "language": whisper_rs::get_lang_str(state.full_lang_id_from_state()),
            "load_s": load_s, "transcribe_s": transcribe_s, "segments": segments,
        })
    );
}
