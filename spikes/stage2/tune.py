"""Alternate faster-whisper and whisper-rs CPU and report medians: tune.py <model> <runs> <lang>..."""
import statistics, sys
from bench import HERE, MODELS, OUT, run

model, runs = sys.argv[1], int(sys.argv[2])
times: dict[tuple[str, str], list[float]] = {}
for index in range(runs):
    for lang in sys.argv[3:]:
        wav = str(OUT / f"{lang}.wav")
        commands = {
            "fw": [sys.executable, str(HERE / "bench_faster_whisper.py"), model, wav, "auto"],
            "rs": [str(HERE / "bin" / "vtt-spike-cpu.exe"), str(MODELS / f"ggml-{model}.bin"), wav, "cpu", "auto"],
        }
        for name in (("fw", "rs") if index % 2 == 0 else ("rs", "fw")):
            seconds = run(commands[name])[0]["transcribe_s"]
            times.setdefault((lang, name), []).append(seconds)
            print(index, model, lang, name, round(seconds, 1), flush=True)
for lang in sys.argv[3:]:
    fw, rs = (statistics.median(times[lang, n]) for n in ("fw", "rs"))
    print(f"MEDIAN {model} {lang} fw={fw:.1f} rs={rs:.1f} ratio={rs / fw:.2f}", flush=True)
