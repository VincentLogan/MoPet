import assert from 'node:assert/strict';
import { test } from 'node:test';
import { completionStart, PetMotion, posturePose } from '../src/pet-motion.ts';
import { createPetClock, spriteOffset } from '../src/pet-renderer.ts';

const rest = [0, 1, 1, 0];
function near(actual, expected) {
  actual.forEach((value, index) => assert.ok(Math.abs(value - expected[index]) < 1e-6, `${actual} versus ${expected}`));
}

test('idle breath is purely vertical and symmetric over 4.4 seconds', () => {
  for (const [time, y] of [[0, 0], [1100, -1.25], [2200, -2.5], [3300, -1.25], [4400, 0]]) {
    near(posturePose('idle', time, true), [y, 1, 1, 0]);
    near(posturePose('idle', time, false), rest);
  }
});

test('work and wait use the original eased keyframe poses and cadence', () => {
  near(posturePose('work', 238, false), [1, 1.02, 0.98, 0]);
  near(posturePose('work', 476, false), [-2, 0.99, 1.02, 0]);
  near(posturePose('work', 680, false), rest);
  assert.ok(posturePose('work', 238 * 0.25, false)[0] < 0.25);
  near(posturePose('wait', 225, false), [-3.5, 1, 1, -1.6]);
  near(posturePose('wait', 450, false), rest);
  near(posturePose('wait', 675, false), [-2.5, 1, 1, 1.6]);
  near(posturePose('wait', 900, false), rest);
});

test('poke presses for 70ms, springs for 240ms, tilts for 380ms and holds xd separately', () => {
  const motion = new PetMotion();
  const sample = (now) => motion.sample(now, false, false);
  motion.press(0);
  assert.equal(sample(0).frame, 'xd');
  near(sample(0).pose, rest);
  assert.ok(sample(35).pose[1] > 1.03);
  near(sample(70).pose, [0, 1.06, 0.87, 0]);
  assert.equal(sample(70).moving, false);
  motion.release(100);
  near(sample(100).pose, [0, 1.06 * 1.04, 0.87 * 0.94, -2]);
  // At tilt's middle mark the spring has already overshot neutral scale.
  assert.ok(sample(271).pose[1] < 0.97);
  assert.equal(sample(271).pose[3], 2);
  const released = new PetMotion();
  released.release(0);
  const fromNeutral = new PetMotion();
  fromNeutral.press(0);
  fromNeutral.release(0);
  near(released.sample(240, false, false).pose, fromNeutral.sample(240, false, false).pose);
  assert.ok(sample(479).moving);
  near(sample(480).pose, rest);
  assert.equal(sample(480).moving, false);
  assert.equal(sample(480).nextChange, 1250);
  assert.equal(sample(1249).frame, 'xd');
  assert.equal(sample(1250).frame, 'idle');
});

test('repeated pokes and drag cancellation track the current posture', () => {
  const motion = new PetMotion();
  motion.setPosture('work', 0);
  motion.press(40);
  motion.release(60);
  motion.setPosture('wait', 300);
  motion.press(850);
  assert.equal(motion.sample(850, false, false).frame, 'xd');
  motion.release(900);
  assert.equal(motion.sample(1209, false, false).frame, 'xd');
  assert.equal(motion.sample(2049, false, false).frame, 'xd');
  assert.equal(motion.sample(2050, false, false).frame, 'wait');
  motion.press(2060);
  motion.cancelTouch();
  const afterDrag = motion.sample(2070, false, false);
  assert.equal(afterDrag.frame, 'wait');
  near(afterDrag.pose, posturePose('wait', 1770, false));
});

test('the grin pose repeats at 550ms and returns to breathing at 2.4 seconds', () => {
  const motion = new PetMotion();
  motion.setPosture('grin', 20, 20);
  near(motion.sample(20, true, false).pose, [0, 1, 1, -1]);
  near(motion.sample(295, true, false).pose, [-3, 1, 1, 1.5]);
  near(motion.sample(570, true, false).pose, [0, 1, 1, -1]);
  assert.equal(motion.sample(2419, true, false).frame, 'grin');
  near(motion.sample(2420, true, false).pose, rest);
  assert.equal(motion.sample(2420, true, false).frame, 'idle');
  near(motion.sample(4620, true, false).pose, [-2.5, 1, 1, 0]);
  assert.equal(motion.sample(4620, false, false).moving, false);
});

test('only fresh completions celebrate, and a new round restarts the window', () => {
  const completed = { state: 'grin', startedAt: 1000, updatedAt: 10_000 };
  const now = 100;
  const wallNow = 11_000;
  assert.equal(completionStart(completed, undefined, undefined, now, wallNow), -900);
  assert.equal(completionStart(completed, undefined, undefined, now, 12_400), undefined);
  assert.equal(completionStart(completed, { ...completed, state: 'work' }, undefined, now, wallNow), now);
  assert.equal(completionStart(completed, completed, -900, now, wallNow), -900);
  const next = { ...completed, startedAt: 10_500, updatedAt: 11_000 };
  assert.equal(completionStart(next, completed, -900, now, wallNow), now);
  assert.equal(completionStart({ ...completed, updatedAt: 11_000 }, completed, -900, now, wallNow), now);
  const motion = new PetMotion();
  motion.setPosture('grin', now, -900);
  assert.equal(motion.sample(1600, false, false).frame, 'idle');
  motion.setPosture('grin', 1601, completionStart(next, completed, -900, 1601, wallNow));
  assert.equal(motion.sample(1601, false, false).frame, 'grin');
});

test('reduced motion presents expressions without scheduling continuous motion', () => {
  const motion = new PetMotion();
  motion.setPosture('grin', 0, 0);
  assert.deepEqual(motion.sample(1, true, true), { frame: 'grin', pose: rest, moving: false, nextChange: 2400 });
  motion.press(200);
  motion.release(201);
  assert.deepEqual(motion.sample(202, true, true), { frame: 'xd', pose: rest, moving: false, nextChange: 1351 });
});

test('transformed sprites keep their pixels on screen at each dock edge', () => {
  const roomy = [100, 100, 100, 100];
  near(spriteOffset(rest, 96, 96, 96, [100, 100, 0, 100], false), [0, -3]);
  near(spriteOffset([1, 1.02, 0.98, 0], 96, 96, 96, [100, 100, 0, 100], false), [0, -3]);
  near(spriteOffset([-2.5, 1, 1, 0], 96, 96, 96, [0, 100, 100, 100], false), [0, 6]);
  near(spriteOffset([0, 1.06, 0.87, 0], 96, 96, 96, [100, 100, 100, 0], true), [2.88, 0]);
  near(spriteOffset([0, 1.06, 0.87, 0], 96, 96, 96, [100, 0, 100, 100], false), [-2.88, 0]);
  near(spriteOffset([0, 1.06, 0.87, -2], 96, 96, 96, roomy, true), [0, 0]);
});

test('the shared clock stops requesting frames when hidden or when every sprite is stationary', (t) => {
  const saved = { window: globalThis.window, requestAnimationFrame: globalThis.requestAnimationFrame, cancelAnimationFrame: globalThis.cancelAnimationFrame };
  const frames = new Map();
  let id = 0;
  globalThis.window = { setTimeout, clearTimeout };
  globalThis.requestAnimationFrame = (callback) => { frames.set(++id, callback); return id; };
  globalThis.cancelAnimationFrame = (frame) => { frames.delete(frame); };
  t.after(() => Object.assign(globalThis, saved));
  let visible = true;
  let moving = false;
  const refresh = createPetClock(() => visible, () => ({ moving, nextChange: Infinity }));
  refresh();
  assert.equal(frames.size, 0);
  moving = true;
  refresh();
  refresh();
  assert.equal(frames.size, 1);
  visible = false;
  refresh();
  assert.equal(frames.size, 0);
  visible = true;
  refresh();
  assert.equal(frames.size, 1);
  const [current, callback] = frames.entries().next().value;
  frames.delete(current);
  moving = false;
  callback(performance.now());
  assert.equal(frames.size, 0);
});
