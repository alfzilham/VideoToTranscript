"""Build en.wav / id.wav benchmark audio with reference text from google/fleurs (CC-BY 4.0)."""
import json, subprocess, sys, urllib.request, wave
from pathlib import Path

OUT = Path(__file__).resolve().parents[2] / "tmp" / "bench"
API = "https://datasets-server.huggingface.co/rows?dataset=google%2Ffleurs&config={}&split=validation&offset={}&length=40"

def main() -> None:
    offset = int(sys.argv[1]) if len(sys.argv) > 1 else 0
    suffix = "" if offset == 0 else str(offset)
    OUT.mkdir(parents=True, exist_ok=True)
    for lang, config in (("en", "en_us"), ("id", "id_id")):
        rows = json.load(urllib.request.urlopen(API.format(config, offset), timeout=60))["rows"]
        pcm, texts, seen = bytearray(), [], set()
        for item in rows:
            row = item["row"]
            if row["id"] in seen:
                continue
            seen.add(row["id"])
            raw = urllib.request.urlopen(row["audio"][0]["src"], timeout=60).read()
            pcm += subprocess.run(
                ["ffmpeg", "-v", "error", "-i", "pipe:0", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"],
                input=raw, capture_output=True, check=True,
            ).stdout
            pcm += b"\0\0" * 8000  # 0.5 s pause
            texts.append(row["transcription"])
            if len(pcm) >= 150 * 32000:
                break
        with wave.open(str(OUT / f"{lang}{suffix}.wav"), "wb") as wav:
            wav.setnchannels(1), wav.setsampwidth(2), wav.setframerate(16000)
            wav.writeframes(bytes(pcm))
        (OUT / f"{lang}{suffix}.txt").write_text(" ".join(texts), encoding="utf-8")
        print(lang, round(len(pcm) / 32000, 1), "s", len(texts), "clips")

if __name__ == "__main__":
    main()
