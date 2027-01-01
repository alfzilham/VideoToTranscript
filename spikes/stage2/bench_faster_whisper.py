"""Baseline with the legacy settings (int8, beam 5, min(8, cores) threads)."""
import json, os, sys, time
from faster_whisper import WhisperModel

model_name, wav, language = sys.argv[1], sys.argv[2], sys.argv[3]
start = time.perf_counter()
model = WhisperModel(model_name, device="cpu", compute_type="int8",
                     cpu_threads=max(1, min(8, os.cpu_count() or 4)), num_workers=1)
load_s = time.perf_counter() - start
start = time.perf_counter()
segments, info = model.transcribe(wav, beam_size=5, language=None if language == "auto" else language,
                                  task="transcribe", word_timestamps=True)
out = [{"start": s.start, "end": s.end, "text": s.text,
        "words": [{"word": w.word, "start": w.start, "end": w.end} for w in s.words or []]} for s in segments]
print(json.dumps({"language": info.language, "load_s": load_s,
                  "transcribe_s": time.perf_counter() - start, "segments": out}))
