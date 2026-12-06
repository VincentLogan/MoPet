import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createPetFrameLoader } from '../src/pet-frames.ts';

const urls = { idle: 'idle', work: 'work', wait: 'wait', xd: 'xd', grin: 'grin' };

test('prepares five decoded layers before presenting the skin', async (t) => {
  const decoders = new Map();
  globalThis.Image = class {
    cloneNode() { return { src: this.src }; }
    decode() {
      return new Promise((resolve, reject) => decoders.set(this.src, { resolve, reject }));
    }
  };
  t.after(() => { delete globalThis.Image; });
  const pending = createPetFrameLoader()(urls);
  assert.deepEqual([...decoders.keys()], Object.values(urls));
  let ready = false;
  void pending.then(() => { ready = true; });
  for (const [src, decoder] of decoders) {
    if (src !== 'xd') decoder.resolve();
  }
  await Promise.resolve();
  assert.equal(ready, false);
  decoders.get('xd').resolve();
  const frames = await pending;
  assert.deepEqual([...frames.values()].map((image) => image.src), Object.values(urls));
});

test('reuses a decoded URL and falls back when a frame cannot decode', async (t) => {
  const seen = [];
  globalThis.Image = class {
    cloneNode() { return { src: this.src }; }
    decode() {
      seen.push(this.src);
      return this.src === 'xd' ? Promise.reject(new Error('corrupt frame')) : Promise.resolve();
    }
  };
  t.after(() => { delete globalThis.Image; });
  const frames = await createPetFrameLoader()({ ...urls, wait: urls.idle, grin: urls.idle });
  assert.deepEqual(seen, ['idle', 'work', 'xd']);
  assert.equal(frames.get('wait'), frames.get('idle'));
  assert.equal(frames.get('xd'), frames.get('idle'));
  assert.equal(frames.get('grin'), frames.get('idle'));
});

test('leaves failed layers absent when the idle frame also cannot decode', async (t) => {
  globalThis.Image = class {
    cloneNode() { return { src: this.src }; }
    decode() {
      return this.src === 'work' ? Promise.resolve() : Promise.reject(new Error('corrupt frame'));
    }
  };
  t.after(() => { delete globalThis.Image; });
  const frames = await createPetFrameLoader()(urls);
  assert.deepEqual([...frames.keys()], ['work']);
});

test('shares in-flight and decoded images across slots without sharing their DOM nodes', async (t) => {
  const seen = [];
  globalThis.Image = class {
    cloneNode() { return { src: this.src }; }
    async decode() { seen.push(this.src); }
  };
  t.after(() => { delete globalThis.Image; });
  const load = createPetFrameLoader();
  const [first, second] = await Promise.all([load(urls), load(urls)]);
  await load(urls);
  assert.deepEqual(seen, Object.values(urls));
  assert.notEqual(first.get('xd'), second.get('xd'));
});
