import type { Frame, Task } from './shared';

export const CELEBRATION_MS = 2400;
export const CLOSED_EYES_MS = 1150;
const PRESS_MS = 70;
const REBOUND_MS = 240;
const TILT_MS = 380;

type Posture = Exclude<Frame, 'xd'>;
export type Pose = readonly [y: number, scaleX: number, scaleY: number, angle: number];
type Keyframe = readonly [at: number, pose: Pose];
type Ease = (progress: number) => number;
const rest: Pose = [0, 1, 1, 0];
const squash: Pose = [0, 1.06, 0.87, 0];
const work: readonly Keyframe[] = [[0, rest], [0.35, [1, 1.02, 0.98, 0]], [0.7, [-2, 0.99, 1.02, 0]], [1, rest]];
const wait: readonly Keyframe[] = [[0, rest], [0.25, [-3.5, 1, 1, -1.6]], [0.5, rest], [0.75, [-2.5, 1, 1, 1.6]], [1, rest]];
const grin: readonly Keyframe[] = [[0, [0, 1, 1, -1]], [0.5, [-3, 1, 1, 1.5]], [1, [0, 1, 1, -1]]];
const tilt: readonly Keyframe[] = [[0, [0, 1.04, 0.94, -2]], [0.45, [0, 0.97, 1.04, 2]], [1, rest]];

function bezier(x1: number, y1: number, x2: number, y2: number): Ease {
  const curve = (t: number, a: number, b: number) => 3 * (1 - t) * t * ((1 - t) * a + t * b) + t ** 3;
  return (x) => {
    if (x <= 0 || x >= 1) return x;
    let t = x;
    for (let i = 0; i < 5; i++) {
      const slope = 3 * ((1 - t) ** 2 * x1 + 2 * (1 - t) * t * (x2 - x1) + t ** 2 * (1 - x2));
      t = Math.min(1, Math.max(0, t - (curve(t, x1, x2) - x) / slope));
    }
    return curve(t, y1, y2);
  };
}

const easeInOut = bezier(0.42, 0, 0.58, 1);
const easeOut = bezier(0, 0, 0.58, 1);
const spring = bezier(0.34, 1.56, 0.64, 1);

function interpolate(from: Pose, to: Pose, amount: number): Pose {
  const lerp = (index: 0 | 1 | 2 | 3) => from[index] + (to[index] - from[index]) * amount;
  return [lerp(0), lerp(1), lerp(2), lerp(3)];
}

function keys(frames: readonly Keyframe[], progress: number, ease: Ease): Pose {
  for (let i = 1; i < frames.length; i++) {
    const [end, to] = frames[i];
    if (progress > end) continue;
    const [start, from] = frames[i - 1];
    return interpolate(from, to, ease(Math.max(0, (progress - start) / (end - start))));
  }
  return frames[frames.length - 1][1];
}

export function posturePose(posture: Posture, elapsed: number, breathe: boolean): Pose {
  elapsed = Math.max(0, elapsed);
  switch (posture) {
    case 'idle': return breathe ? [-1.25 * (1 - Math.cos(2 * Math.PI * elapsed / 4400)), 1, 1, 0] : rest;
    case 'work': return keys(work, elapsed % 680 / 680, easeInOut);
    case 'wait': return keys(wait, elapsed % 900 / 900, easeInOut);
    case 'grin': return keys(grin, elapsed % 550 / 550, easeInOut);
  }
}

function combine([y, xScale, yScale, angle]: Pose, [dy, xFactor, yFactor, tilt]: Pose): Pose {
  return [y + dy, xScale * xFactor, yScale * yFactor, angle + tilt];
}

type Completion = Pick<Task, 'state' | 'startedAt' | 'updatedAt'>;

export function completionStart(
  task: Completion, previous: Completion | undefined, current: number | undefined, now: number, wallNow: number,
) {
  if (task.state !== 'grin') return undefined;
  if (!previous) {
    const age = Math.max(0, wallNow - task.updatedAt);
    return age < CELEBRATION_MS ? now - age : undefined;
  }
  if (previous.state !== 'grin' || previous.startedAt !== task.startedAt || previous.updatedAt !== task.updatedAt) return now;
  return current;
}

export class PetMotion {
  private posture: Posture = 'idle';
  private postureAt = 0;
  private celebrateAt?: number;
  private pressAt?: number;
  private pressFrom = rest;
  private releaseAt?: number;
  private releaseFrom = squash;

  setPosture(posture: Posture, now: number, celebrateAt?: number) {
    if (this.posture !== posture) this.postureAt = now;
    this.posture = posture;
    this.celebrateAt = celebrateAt;
  }

  press(now: number) {
    this.pressFrom = this.touchPose(now);
    this.pressAt = now;
    this.releaseAt = undefined;
  }

  release(now: number) {
    this.releaseFrom = this.pressAt === undefined ? squash : this.touchPose(now);
    this.pressAt = undefined;
    this.releaseAt = now;
  }

  cancelTouch() {
    this.pressAt = undefined;
    this.releaseAt = undefined;
  }

  private touchPose(now: number): Pose {
    if (this.pressAt !== undefined) return interpolate(this.pressFrom, squash, easeOut(Math.min(1, Math.max(0, (now - this.pressAt) / PRESS_MS))));
    const elapsed = now - (this.releaseAt ?? -Infinity);
    if (elapsed >= TILT_MS) return rest;
    const bounce = interpolate(this.releaseFrom, rest, spring(Math.min(1, Math.max(0, elapsed / REBOUND_MS))));
    return combine(bounce, keys(tilt, elapsed / TILT_MS, easeOut));
  }

  sample(now: number, breathe: boolean, reduced: boolean) {
    const celebrationEnd = (this.celebrateAt ?? -Infinity) + CELEBRATION_MS;
    const celebrating = this.posture === 'grin' && now < celebrationEnd;
    const posture = this.posture === 'grin' && !celebrating ? 'idle' : this.posture;
    const start = celebrating ? this.celebrateAt! : this.posture === 'grin' && this.celebrateAt !== undefined
      ? celebrationEnd : this.postureAt;
    const eyesEnd = (this.releaseAt ?? -Infinity) + CLOSED_EYES_MS;
    const frame: Frame = this.pressAt !== undefined || now < eyesEnd ? 'xd' : posture;
    const moving = !reduced && (posture !== 'idle' || breathe
      || now < (this.pressAt ?? -Infinity) + PRESS_MS || now < (this.releaseAt ?? -Infinity) + TILT_MS);
    return {
      frame, moving,
      pose: reduced ? rest : combine(posturePose(posture, now - start, breathe), this.touchPose(now)),
      nextChange: Math.min(celebrating ? celebrationEnd : Infinity, now < eyesEnd ? eyesEnd : Infinity),
    };
  }
}
