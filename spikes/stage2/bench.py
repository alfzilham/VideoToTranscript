"""Run every engine/model/language combination; record time, peak RAM, WER, timestamp agreement."""
import json, os, re, subprocess, sys, threading, time
from pathlib import Path
import psutil

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
OUT = REPO / "tmp" / "bench"
MODELS = Path(r"D:\Workspace\tools\vtt-build\models")
SPIKE = {"cpu": HERE / "bin" / "vtt-spike-cpu.exe", "gpu": HERE / "bin" / "vtt-spike-vulkan.exe"}

def words(text: str) -> list[str]:
    return re.sub(r"[^\w\s]", " ", text.lower()).split()

def wer(reference: str, hypothesis: str) -> float:
    ref, hyp = words(reference), words(hypothesis)
    row = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        previous, row[0] = row[0], i
        for j, h in enumerate(hyp, 1):
            previous, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, previous + (r != h))
    return row[-1] / len(ref)

def run(command: list[str]) -> tuple[dict, float, float]:
    start = time.perf_counter()
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    peak = 0
    def watch() -> None:
        nonlocal peak
        handle = psutil.Process(process.pid)
        while process.poll() is None:
            try:
                family = [handle, *handle.children(recursive=True)]
                peak = max(peak, sum(p.memory_info().peak_wset for p in family))
            except psutil.Error:
                pass
            time.sleep(0.2)
    thread = threading.Thread(target=watch)
    thread.start()
    output = process.communicate()[0]
    thread.join()
    if process.returncode:
        raise RuntimeError(f"exit {process.returncode}: {command}")
    return json.loads(output.decode("utf-8")), time.perf_counter() - start, peak / 1e6

def main() -> None:
    models = sys.argv[1:] or ["small", "medium"]
    results_path = OUT / "results.json"
    results = json.loads(results_path.read_text()) if results_path.exists() else []
    for model in models:
        for lang in os.environ.get("BENCH_LANGS", "en,id").split(","):
            wav = str(OUT / f"{lang}.wav")
            reference = (OUT / f"{lang}.txt").read_text(encoding="utf-8")
            for engine in ("faster-whisper", "cpu", "gpu"):
                if engine == "faster-whisper":
                    command = [sys.executable, str(HERE / "bench_faster_whisper.py"), model, wav, "auto"]
                else:
                    command = [str(SPIKE[engine]), str(MODELS / f"ggml-{model}.bin"), wav, engine, "auto"]
                data, wall, ram = run(command)
                segments = data["segments"]
                row = {"model": model, "lang": lang, "engine": engine, "detected": data["language"],
                       "load_s": round(data["load_s"], 1), "transcribe_s": round(data["transcribe_s"], 1),
                       "wall_s": round(wall, 1), "ram_mb": round(ram), "segments": len(segments),
                       "words": sum(len(s["words"]) for s in segments),
                       "wer": round(wer(reference, " ".join(s["text"] for s in segments)), 3)}
                (OUT / f"{model}-{lang}-{engine}.json").write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
                results.append(row)
                results_path.write_text(json.dumps(results, indent=1))
                print(json.dumps(row), flush=True)

if __name__ == "__main__":
    main()
