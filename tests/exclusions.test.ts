// Run with `npm.cmd test`. Node runs TypeScript files like this one by itself.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ExclusionQueue } from "../src/exclusions.ts";

/** A fake `set_excluded` that waits until the test lets each call finish. */
function fakeRust() {
  const calls: { changes: Record<string, boolean>; finish: (error?: string) => void }[] = [];
  const send = (changes: Record<string, boolean>) =>
    new Promise<void>((resolve, reject) => {
      calls.push({ changes, finish: (error) => (error ? reject(error) : resolve()) });
    });
  return { calls, send };
}

/** Lets promises that are ready run. */
const settleDown = () => new Promise((resolve) => setTimeout(resolve, 0));

function makeQueue() {
  const rust = fakeRust();
  const errors: { games: string[]; reason: unknown }[] = [];
  const queue = new ExclusionQueue(rust.send, () => {}, (games, reason) => errors.push({ games, reason }));
  return { queue, rust, errors };
}

test("a choice shows at once, before it is saved", () => {
  const { queue, rust } = makeQueue();
  void queue.choose("A", true);
  assert.equal(queue.isExcluded("A", false), true);
  assert.equal(queue.isExcluded("B", false), false, "other games show the library");
  assert.deepEqual(rust.calls[0].changes, { A: true });
  assert.equal(queue.pending, true);
});

test("choices made while one is saved go together, and the last one wins", async () => {
  const { queue, rust } = makeQueue();
  const first = queue.choose("A", true);
  const replaced = queue.choose("B", true);
  void queue.choose("C", true);
  const last = queue.choose("B", false);
  assert.equal(rust.calls.length, 1, "only one save at a time");

  rust.calls[0].finish();
  await settleDown();
  assert.equal(await first, true);
  assert.equal(await replaced, false, "never sent, because B was changed again");
  assert.deepEqual(rust.calls[1].changes, { B: false, C: true });

  rust.calls[1].finish();
  assert.equal(await last, true);
  assert.equal(queue.pending, false);
});

test("a failed save is undone in the window and reported", async () => {
  const { queue, rust, errors } = makeQueue();
  void queue.choose("A", true);
  // Both wait while A is saved, so they are sent together next.
  const include = queue.choose("A", false);
  const other = queue.choose("B", true);
  rust.calls[0].finish();
  await settleDown();
  assert.deepEqual(rust.calls[1].changes, { A: false, B: true });
  rust.calls[1].finish("disk full");
  assert.equal(await include, false);
  assert.equal(await other, false);
  assert.equal(queue.isExcluded("A", false), true, "back to what was saved before");
  assert.equal(queue.isExcluded("B", false), false, "back to the library");
  assert.deepEqual(errors, [{ games: ["A", "B"], reason: "disk full" }]);
});

test("a newer choice survives an older one failing", async () => {
  const { queue, rust } = makeQueue();
  void queue.choose("A", true);
  void queue.choose("A", false);
  rust.calls[0].finish("disk full");
  await settleDown();
  assert.equal(queue.isExcluded("A", true), false, "the newer choice still shows");
  assert.deepEqual(rust.calls[1].changes, { A: false });
});

test("a library read before the save doesn't undo it", async () => {
  const { queue, rust } = makeQueue();
  void queue.choose("A", true);
  rust.calls[0].finish();
  await settleDown();
  queue.settle([{ name: "A", excluded: false }]);
  assert.equal(queue.isExcluded("A", false), true);
  // Once the library shows it, the queue forgets it, and the library has the last word.
  queue.settle([{ name: "A", excluded: true }]);
  assert.equal(queue.isExcluded("A", false), false);
});
