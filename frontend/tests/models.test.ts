import assert from "node:assert/strict";
import { test } from "node:test";

import { formatBitrate, formatBytes, formatDuration, totalBitrate } from "../src/models/format.ts";
import { fileError, isYoutubeUrl, parseClip } from "../src/models/input.ts";
import { downloadState, queueLabel, transcriptionState } from "../src/models/status.ts";

const TRANSCRIPTION = ["queued", "preparing", "downloading", "extracting", "transcribing", "cancelling", "done", "error", "cancelled", "interrupted"];
const DOWNLOAD = ["queued", "downloading", "muxing", "validating", "done", "error", "cancelled", "interrupted"];

test("every transcription status has a label and a terminal flag", () => {
  for (const status of TRANSCRIPTION) assert.notEqual(transcriptionState(status).label, "", status);
  const terminal = TRANSCRIPTION.filter((s) => transcriptionState(s).terminal);
  assert.deepEqual(terminal, ["done", "error", "cancelled", "interrupted"]);
});

test("every download status has a label and a terminal flag", () => {
  for (const status of DOWNLOAD) assert.notEqual(downloadState(status).label, "", status);
  assert.deepEqual(DOWNLOAD.filter((s) => downloadState(s).terminal), ["done", "error", "cancelled", "interrupted"]);
});

test("a job that stops without a result says why", () => {
  assert.equal(transcriptionState("cancelled").failure, "Pekerjaan dibatalkan.");
  assert.match(transcriptionState("interrupted").failure ?? "", /terputus/);
  assert.match(downloadState("interrupted").failure ?? "", /terputus/);
  assert.equal(downloadState("error").failure, "Unduhan gagal.");
  assert.equal(transcriptionState("done").failure, null);
});

test("an unknown status is shown as it is and keeps polling", () => {
  assert.deepEqual(transcriptionState("warming_up"), { label: "warming_up", terminal: false, failure: null });
});

test("accepts only YouTube links", () => {
  assert.ok(isYoutubeUrl(" https://youtu.be/abc "));
  assert.ok(isYoutubeUrl("https://m.youtube.com/watch?v=abc"));
  for (const url of ["https://youtube.com.evil.test/x", "https://u:p@youtube.com/x", "https://youtube.com:81/x", "https://youtube.com/", "nonsense"]) {
    assert.ok(!isYoutubeUrl(url), url);
  }
});

test("checks the file before uploading", () => {
  assert.equal(fileError({ name: "Rapat.MP4", size: 10 }), null);
  assert.match(fileError({ name: "a.txt", size: 10 }) ?? "", /Format tidak didukung/);
  assert.equal(fileError({ name: "a.mp3", size: 0 }), "File tidak boleh kosong.");
  assert.equal(fileError({ name: "a.mp3", size: 2147483649 }), "Ukuran file melebihi batas 2048 MB.");
});

test("reads the optional clip range", () => {
  assert.deepEqual(parseClip(" ", ""), { start: null, end: null });
  assert.deepEqual(parseClip("1.5", "3"), { start: 1.5, end: 3 });
  for (const [start, end] of [["1", ""], ["", "2"], ["3", "3"], ["-1", "2"], ["a", "2"]]) {
    assert.equal(parseClip(start!, end!), null, `${start}-${end}`);
  }
});

test("formats sizes, times and bit rates", () => {
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(2848208), "2.7 MB");
  assert.equal(formatBytes(null), "Tidak tersedia");
  assert.equal(formatDuration(3725.9), "01:02:05");
  assert.equal(formatBitrate(3857402), "3.86 Mbps");
  assert.equal(formatBitrate(127998), "128 kbps");
  assert.equal(totalBitrate(1000, 8), 1000);
  assert.equal(totalBitrate(1000, null), null);
});

test("a waiting job shows its place in the queue", () => {
  assert.equal(queueLabel(transcriptionState("queued"), 2), "Menunggu antrean... (posisi 2)");
  assert.equal(queueLabel(transcriptionState("queued"), null), "Menunggu antrean...");
  assert.equal(queueLabel(transcriptionState("transcribing"), 0), "Mentranskripsi...");
});
