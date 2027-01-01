import assert from "node:assert/strict";
import { test } from "node:test";

import { poll } from "../src/controllers/poll.ts";

function run(replies: (string | Error)[]) {
  const seen: string[] = [];
  let failed: unknown = null;
  const done = new Promise<void>((resolve) => {
    poll({
      interval: 0,
      read: async () => {
        const next = replies.shift() ?? "running";
        if (next instanceof Error) throw next;
        return next;
      },
      handle: async (status) => {
        seen.push(status);
        if (status !== "done") return false;
        resolve();
        return true;
      },
      fail: (cause) => {
        failed = cause;
        resolve();
      },
    });
  });
  return done.then(() => ({ seen, failed }));
}

test("stops once the job is finished", async () => {
  const replies = ["running", "done", "never"];
  const { seen } = await run(replies);
  assert.deepEqual(seen, ["running", "done"]);
  assert.deepEqual(replies, ["never"]);
});

test("gives up after four failures in a row, not four in total", async () => {
  const down = new Error("offline");
  const { seen, failed } = await run([down, down, down, "running", down, down, down, down]);
  assert.deepEqual(seen, ["running"]);
  assert.equal(failed, down);
});

test("stops when asked to", async () => {
  let reads = 0;
  const stop = poll({ interval: 0, read: async () => ++reads, handle: async () => false, fail: () => {} });
  await new Promise((resolve) => setTimeout(resolve, 20));
  stop();
  const after = reads;
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.ok(reads <= after + 1, `${after} then ${reads}`);
});
