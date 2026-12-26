import test from "node:test";
import assert from "node:assert/strict";
import {createAlertQueueController} from "../src/capsule/alert_queue.js";

globalThis.window = {addEventListener() {}};
globalThis.document = {createElement: () => ({})};
const settle = () => new Promise(setImmediate);
function fixture(invoke) {
  let state = "idle", click;
  const log = {appendChild(el) { this.textContent = el.textContent; }};
  const queue = createAlertQueueController({
    elements: {titleEl:{}, messageEl:{}, launchLogEl:log,
      btnSnoozeEl:{addEventListener(_, fn) { click = fn; }}},
    getCurrentState: () => state, enterState: async s => {state = s;},
    syncWindowHeight() {}, getSkinMediaCtrl() {}, getCountdownCtrl() {}, invoke,
  });
  return {queue, click, log};
}

test("延后未返回期间连点只处理队首一次", async () => {
  const calls = [];
  const {queue, click} = fixture(async (cmd, args) => {
    if (cmd === "snooze_task") calls.push(args.id);
  });
  for (const task_id of ["A","B"]) await queue.enqueue({task_id});
  click(); click();
  await settle();
  assert.equal(queue.getActiveTaskId(), "B");
  assert.deepEqual(calls, ["A"]);
});

for (const task_id of ["A", "__countdown__"]) {
  test("写盘失败保留弹窗并显示原因 " + task_id, async () => {
    const {queue, click, log} = fixture(async cmd => {
      if (cmd !== "dismiss_missed_digest") throw Error("磁盘写入失败");
    });
    await queue.enqueue({task_id});
    click();
    await settle();
    assert.equal(queue.getActiveTaskId(), task_id);
    assert.match(log.textContent, /磁盘写入失败/);
    assert.equal(log.hidden, false);
  });
}

test("再计时已成功但确认写盘失败时，只重试确认", async () => {
  let starts = 0, attempts = 0;
  const {queue, click, log} = fixture(async cmd => {
    if (cmd === "start_countdown") starts++;
    if (cmd === "dismiss_missed_digest" && !attempts++) throw Error("确认写盘失败");
  });
  await queue.enqueue({task_id:"__countdown__1", title:"休息"});
  click();
  await settle();
  assert.match(log.textContent, /确认写盘失败/);
  assert.equal(queue.getActiveTaskId(), "__countdown__1");
  click();
  await settle();
  assert.equal(starts, 1);
  assert.equal(attempts, 2);
  assert.equal(queue.getActiveTaskId(), null);
});
