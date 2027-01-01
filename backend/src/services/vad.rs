//! Cut silence before recognition and put the times back afterwards.
//!
//! whisper.cpp has its own VAD, but it does not map word times back, so the
//! audio is condensed here instead.

const GAP_SECONDS: f64 = 0.1;

/// Where each kept piece sits in the condensed and in the original audio.
#[derive(Default)]
pub struct Timeline(Vec<(f64, f64, f64)>);

impl Timeline {
    /// The original time of a condensed time. The silence between pieces
    /// belongs to the end of the piece before it.
    pub fn original(&self, seconds: f64) -> f64 {
        let piece = self
            .0
            .iter()
            .rev()
            .find(|(start, ..)| *start <= seconds)
            .or_else(|| self.0.first());
        piece.map_or(seconds, |(start, original, length)| {
            original + (seconds - start).clamp(0.0, *length)
        })
    }
}

/// Keep only `speech` (start, end in seconds), with a short pause between pieces.
pub fn condense(samples: &[f32], speech: &[(f64, f64)], rate: usize) -> (Vec<f32>, Timeline) {
    let (mut condensed, mut timeline) = (Vec::new(), Timeline::default());
    let index =
        |seconds: f64| ((seconds * rate as f64).round().max(0.0) as usize).min(samples.len());
    for &(start, end) in speech {
        let (from, to) = (index(start), index(end));
        if to <= from {
            continue;
        }
        if !condensed.is_empty() {
            condensed.resize(condensed.len() + (GAP_SECONDS * rate as f64) as usize, 0.0);
        }
        let per = rate as f64;
        timeline.0.push((
            condensed.len() as f64 / per,
            from as f64 / per,
            (to - from) as f64 / per,
        ));
        condensed.extend_from_slice(&samples[from..to]);
    }
    (condensed, timeline)
}
