//! Speech recognition with whisper.cpp.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use whisper_rs::{
    DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext,
    WhisperContextParameters, WhisperSegment, WhisperVadContext, WhisperVadContextParams,
    WhisperVadParams,
};

use super::{
    engine::{CancelToken, Progress, TranscribeOptions},
    ffmpeg::wav_samples,
    formatter::Segment,
    vad::condense,
};
use crate::models::job::Word;

/// One decoded piece; times are in centiseconds.
pub struct Token {
    pub bytes: Vec<u8>,
    pub start: i64,
    pub end: i64,
    /// DTW alignment: where the token ends, or -1 when not computed.
    pub dtw: i64,
    pub probability: f32,
}

struct Group {
    bytes: Vec<u8>,
    start: i64,
    end: i64,
    dtw: Option<i64>,
    probability: f32,
    count: u32,
}

/// A token starting with a space starts a word. Scripts written without spaces
/// (`by_character`) start one wherever the previous one ends on a whole character.
///
/// With DTW alignment a word ends where its last non-punctuation token does and
/// starts where the previous word ended; `t0`/`t1` drift by over a second.
pub fn group_words(tokens: &[Token], segment_start: i64, by_character: bool) -> Vec<Word> {
    let mut groups: Vec<Group> = Vec::new();
    for token in tokens {
        if token.bytes.starts_with(b"[_") || token.bytes.starts_with(b"<|") {
            continue;
        }
        let spoken = !token
            .bytes
            .iter()
            .all(|b| b.is_ascii_punctuation() || b.is_ascii_whitespace());
        let dtw = (token.dtw >= 0).then_some(token.dtw);
        match groups.last_mut() {
            Some(group)
                if !token.bytes.starts_with(b" ")
                    && !(by_character && std::str::from_utf8(&group.bytes).is_ok()) =>
            {
                group.bytes.extend_from_slice(&token.bytes);
                group.end = token.end;
                if spoken {
                    group.dtw = dtw.or(group.dtw);
                }
                group.probability += token.probability;
                group.count += 1;
            }
            _ => groups.push(Group {
                bytes: token.bytes.clone(),
                start: token.start,
                end: token.end,
                dtw,
                probability: token.probability,
                count: 1,
            }),
        }
    }
    let mut previous_end = segment_start;
    groups
        .into_iter()
        .map(|group| {
            let (start, end) = match group.dtw {
                // Never before the segment or the previous word.
                Some(dtw) => (previous_end, dtw.max(previous_end)),
                None => (group.start, group.end),
            };
            previous_end = end;
            Word {
                word: String::from_utf8_lossy(&group.bytes).into_owned(),
                start: start as f64 / 100.0,
                end: end as f64 / 100.0,
                probability: f64::from(group.probability) / f64::from(group.count),
            }
        })
        .collect()
}

/// Whisper stretches a segment over the silence after it; the last word knows
/// better. A word time that says nothing is ignored.
pub fn cue_end(start: f64, end: f64, words: &[Word]) -> f64 {
    match words.last() {
        Some(word) if word.end > start => word.end.min(end),
        _ => end,
    }
}

/// Alignment heads are per model, known from the ggml file name.
fn dtw_preset(model: &Path) -> Option<DtwModelPreset> {
    use DtwModelPreset::*;
    let name = model.file_stem()?.to_str()?.strip_prefix("ggml-")?;
    Some(match name {
        "tiny" => Tiny,
        "tiny.en" => TinyEn,
        "base" => Base,
        "base.en" => BaseEn,
        "small" => Small,
        "small.en" => SmallEn,
        "medium" => Medium,
        "medium.en" => MediumEn,
        "large-v1" => LargeV1,
        "large-v2" => LargeV2,
        "large-v3" => LargeV3,
        "large-v3-turbo" => LargeV3Turbo,
        _ => return None,
    })
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("Transkripsi gagal: {error}")
}

fn read_segment(segment: &WhisperSegment<'_>, by_character: bool) -> Result<Segment, String> {
    let mut tokens = Vec::new();
    for index in 0..segment.n_tokens() {
        let Some(token) = segment.get_token(index) else {
            continue;
        };
        let data = token.token_data();
        tokens.push(Token {
            bytes: token.to_bytes().map_err(failed)?.to_vec(),
            start: data.t0,
            end: data.t1,
            dtw: data.t_dtw,
            probability: data.p,
        });
    }
    let start = segment.start_timestamp();
    let words = group_words(&tokens, start, by_character);
    let start = start as f64 / 100.0;
    Ok(Segment {
        start,
        end: cue_end(start, segment.end_timestamp() as f64 / 100.0, &words),
        text: segment.to_str_lossy().map_err(failed)?.into_owned(),
        words,
    })
}

pub const VAD_MODEL: &str = "ggml-silero-v5.1.2.bin";

/// Where someone is speaking, in seconds.
fn detect_speech(model: &Path, samples: &[f32]) -> Result<Vec<(f64, f64)>, String> {
    if !model.is_file() {
        return Err(format!("Model VAD belum diunduh: {}", model.display()));
    }
    let path = model
        .to_str()
        .ok_or("Lokasi model VAD tidak bisa dibaca.")?;
    let mut context =
        WhisperVadContext::new(path, WhisperVadContextParams::new()).map_err(failed)?;
    let mut params = WhisperVadParams::new();
    params.set_speech_pad(200);
    let segments = context
        .segments_from_samples(params, samples)
        .map_err(failed)?;
    // The library counts in centiseconds.
    Ok(segments
        .map(|s| (f64::from(s.start) / 100.0, f64::from(s.end) / 100.0))
        .collect())
}

/// A model with the device it was loaded on.
type Loaded = (PathBuf, Option<usize>, Arc<WhisperContext>);

/// Keeps the last model loaded between jobs.
#[derive(Default)]
pub struct Whisper {
    loaded: Mutex<Option<Loaded>>,
}

impl Whisper {
    fn context(&self, model: &Path, gpu: Option<usize>) -> Result<Arc<WhisperContext>, String> {
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((path, device, context)) = loaded.as_ref() {
            if path == model && *device == gpu {
                return Ok(context.clone());
            }
        }
        // Free the previous model before loading the next one.
        *loaded = None;
        if !model.is_file() {
            return Err(format!("Model Whisper belum diunduh: {}", model.display()));
        }
        let mut params = WhisperContextParameters::default();
        params.use_gpu(gpu.is_some());
        params.gpu_device(gpu.unwrap_or(0) as i32);
        // DTW needs flash attention off, which is also faster on the Radeon iGPU.
        params.flash_attn(false);
        if let Some(model_preset) = dtw_preset(model) {
            params.dtw_parameters(DtwParameters {
                mode: DtwMode::ModelPreset { model_preset },
                ..Default::default()
            });
        }
        let context = Arc::new(WhisperContext::new_with_params(model, params).map_err(failed)?);
        *loaded = Some((model.to_path_buf(), gpu, context.clone()));
        Ok(context)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transcribe(
        &self,
        model: &Path,
        audio: &Path,
        options: &TranscribeOptions,
        gpu: Option<usize>,
        cancel: &CancelToken,
        progress: Arc<Progress>,
    ) -> Result<Vec<Segment>, String> {
        let mut samples = wav_samples(audio)?;
        let mut timeline = None;
        if options.vad {
            let speech = detect_speech(&model.with_file_name(VAD_MODEL), &samples)?;
            if speech.is_empty() {
                return Ok(Vec::new());
            }
            let (condensed, map) = condense(&samples, &speech, 16_000);
            samples = condensed;
            // whisper.cpp ignores input shorter than a second.
            samples.resize(samples.len().max(17_600), 0.0);
            timeline = Some(map);
        }
        let context = self.context(model, gpu)?;
        let mut state = context.create_state().map_err(failed)?;

        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: 5,
            patience: -1.0,
        });
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        params.set_n_threads(cores.min(8) as i32);
        params.set_language(Some(options.language.as_deref().unwrap_or("auto")));
        params.set_token_timestamps(true);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_progress_callback_safe(move |percent: i32| {
            progress((55 + percent.clamp(0, 100) * 42 / 100) as u8);
        });
        let token = cancel.clone();
        // whisper-rs 0.16 only calls this correctly when the closure type is already boxed.
        let abort: Box<dyn FnMut() -> bool> = Box::new(move || token.is_cancelled());
        params.set_abort_callback_safe::<_, Box<dyn FnMut() -> bool>>(abort);

        state.full(params, &samples).map_err(failed)?;
        let language =
            whisper_rs::get_lang_str(state.full_lang_id_from_state()).unwrap_or_default();
        let by_character = matches!(
            language,
            "zh" | "ja" | "th" | "lo" | "my" | "yue" | "km" | "bo"
        );
        let mut segments = state
            .as_iter()
            .map(|segment| read_segment(&segment, by_character))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(timeline) = timeline {
            for segment in &mut segments {
                segment.start = timeline.original(segment.start);
                segment.end = timeline.original(segment.end);
                for word in &mut segment.words {
                    word.start = timeline.original(word.start);
                    word.end = timeline.original(word.end);
                }
            }
        }
        Ok(segments)
    }
}
