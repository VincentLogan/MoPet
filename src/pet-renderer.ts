import type { Frame } from './shared';
import type { Pose } from './pet-motion';

const gutter = 14;
const faces = { idle: '◕‿◕', work: '◔‿◔', wait: '◕︵◕', grin: '◠▽◠', xd: '＞ᴗ＜' };
const textures = new WeakMap<HTMLImageElement, { size: number; image: CanvasImageSource }>();
export type SpriteRoom = readonly [top: number, right: number, bottom: number, left: number];

export function spriteOffset(pose: Pose, size: number, width: number, height: number, room: SpriteRoom, mirrored: boolean) {
  const [y, sx, sy, angle] = pose;
  const [top, right, bottom, left] = room;
  const radians = angle * Math.PI / 180;
  const sin = Math.sin(radians);
  const cos = Math.cos(radians);
  const halfX = Math.abs(width / 2 * cos * sx);
  const halfY = Math.abs(width / 2 * sin * sy);
  const topX = height * sin * (mirrored ? -sx : sx);
  const topY = -height * cos * sy;
  // Leave room for vertical motion even when the slot is flush with the work area.
  const clearance = Math.max(0, 6 - top) - Math.max(0, 3 - bottom);
  const minX = size / 2 - halfX + Math.min(0, topX);
  const maxX = size / 2 + halfX + Math.max(0, topX);
  const minY = size + y + clearance - halfY + Math.min(0, topY);
  const maxY = size + y + clearance + halfY + Math.max(0, topY);
  // Keep transformed pixels inside the actual work area when the slot already touches an edge.
  return [Math.max(0, -left - minX) - Math.max(0, maxX - size - right),
    clearance + Math.max(0, -top - minY) - Math.max(0, maxY - size - bottom)];
}

function enableSmoothing(context: CanvasRenderingContext2D) {
  context.imageSmoothingEnabled = true;
  context.imageSmoothingQuality = 'high';
}

function texture(source: HTMLImageElement, size: number): CanvasImageSource {
  const cached = textures.get(source);
  if (cached?.size === size) return cached.image;
  // Scale the decoded source to device size once. Per-frame transforms only sample the small texture.
  const ratio = Math.min(size / source.naturalWidth, size / source.naturalHeight);
  const image = document.createElement('canvas');
  image.width = Math.max(1, Math.round(source.naturalWidth * ratio));
  image.height = Math.max(1, Math.round(source.naturalHeight * ratio));
  const context = image.getContext('2d');
  if (!context) return source;
  enableSmoothing(context);
  context.drawImage(source, 0, 0, image.width, image.height);
  textures.set(source, { size, image });
  return image;
}

export function createPetRenderer(canvas: HTMLCanvasElement, fallback: HTMLElement) {
  canvas.style.setProperty('--sprite-gutter', `${gutter}px`);
  const context = canvas.getContext('2d');
  let preparedFrames: Map<Frame, HTMLImageElement> | undefined;
  let preparedSize = 0;
  let lastImage: HTMLImageElement | undefined;
  let lastPose: Pose | undefined;
  let lastSize = 0;
  let lastRatio = 0;
  let lastMirror = false;
  let lastRoom: SpriteRoom | undefined;

  return (frames: Map<Frame, HTMLImageElement>, frame: Frame, pose: Pose, size: number, mirrored: boolean, room?: SpriteRoom) => {
    const image = context ? frames.get(frame) ?? frames.get('idle') : undefined;
    const [y, sx, sy, angle] = pose;
    if (canvas.hidden !== !image) canvas.hidden = !image;
    if (fallback.hidden !== Boolean(image)) fallback.hidden = Boolean(image);
    if (!image || !context) {
      lastImage = undefined;
      if (fallback.textContent !== faces[frame]) fallback.textContent = faces[frame];
      fallback.style.transform = `translateY(${y}px) scale(${mirrored ? -sx : sx}, ${sy}) rotate(${angle}deg)`;
      return;
    }

    const dpr = window.devicePixelRatio || 1;
    if (lastImage === image && lastSize === size && lastRatio === dpr && lastMirror === mirrored && lastRoom === room
      && lastPose?.every((value, index) => value === pose[index])) return;
    lastImage = image;
    lastSize = size;
    lastRatio = dpr;
    lastMirror = mirrored;
    lastRoom = room;
    lastPose = pose;

    const cssSize = size + 2 * gutter;
    const resolution = Math.ceil(cssSize * dpr);
    if (canvas.width !== resolution || canvas.height !== resolution) {
      canvas.width = canvas.height = resolution;
      enableSmoothing(context);
    }
    const scale = resolution / cssSize;
    const deviceSize = Math.max(1, Math.ceil(size * scale));
    if (preparedFrames !== frames || preparedSize !== deviceSize) {
      for (const source of new Set(frames.values())) texture(source, deviceSize);
      preparedFrames = frames;
      preparedSize = deviceSize;
    }
    const fit = Math.min(size / image.naturalWidth, size / image.naturalHeight);
    const width = image.naturalWidth * fit;
    const height = image.naturalHeight * fit;
    const [dx, dy] = room ? spriteOffset(pose, size, width, height, room, mirrored) : [0, 0];
    context.resetTransform();
    context.clearRect(0, 0, resolution, resolution);
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.translate(cssSize / 2 + dx, size + gutter + y + dy);
    context.scale(mirrored ? -sx : sx, sy);
    context.rotate(angle * Math.PI / 180);
    context.drawImage(texture(image, deviceSize), -width / 2, -height, width, height);
  };
}

export function createPetClock(visible: () => boolean, draw: (now: number) => { moving: boolean; nextChange: number }) {
  let frame = 0;
  let timer = 0;

  function tick(now: number) {
    frame = 0;
    timer = 0;
    if (!visible()) return;
    const { moving, nextChange } = draw(now);
    if (moving) frame = requestAnimationFrame(tick);
    else if (Number.isFinite(nextChange)) timer = window.setTimeout(() => tick(performance.now()), Math.max(1, nextChange - performance.now()));
  }

  return function refresh() {
    window.clearTimeout(timer);
    timer = 0;
    if (!visible()) {
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
    } else if (!frame) {
      tick(performance.now());
    }
  };
}
