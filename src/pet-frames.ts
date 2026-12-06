import type { Frame } from './shared';

const FRAMES: readonly Frame[] = ['idle', 'work', 'wait', 'xd', 'grin'];
const CACHE_LIMIT = 80;

export function createPetFrameLoader() {
  const decoded = new Map<string, Promise<HTMLImageElement | undefined>>();

  function imageFor(url: string) {
    const cached = decoded.get(url);
    if (cached) {
      decoded.delete(url);
      decoded.set(url, cached);
      return cached;
    }
    const image = new Image();
    image.className = 'pet-img pet-frame';
    image.alt = '';
    image.draggable = false;
    image.src = url;
    const pending = image.decode().then(() => image, () => {
      if (decoded.get(url) === pending) decoded.delete(url);
      return undefined;
    });
    decoded.set(url, pending);
    if (decoded.size > CACHE_LIMIT) decoded.delete(decoded.keys().next().value!);
    return pending;
  }

  return async function loadFrames(urls: Record<Frame, string>): Promise<Map<Frame, HTMLImageElement>> {
    const images = await Promise.all(FRAMES.map((frame) => imageFor(urls[frame])));
    const layers = new Map<Frame, HTMLImageElement>();
    const instances = new Map<HTMLImageElement, HTMLImageElement>();
    for (const [index, frame] of FRAMES.entries()) {
      const source = images[index] ?? images[0];
      if (!source) continue;
      let layer = instances.get(source);
      if (!layer) {
        // Each slot owns its DOM nodes while sharing WebKit's decoded image resource.
        layer = source.cloneNode() as HTMLImageElement;
        instances.set(source, layer);
      }
      layers.set(frame, layer);
    }
    return layers;
  };
}
