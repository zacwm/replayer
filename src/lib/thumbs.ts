import { api } from './api';

type Meta = { duration: number; thumb: string };
const known = new Map<string, Meta>();
const queue: (() => Promise<void>)[] = [];
let busy = 0;

// Each thumbnail runs ffmpeg, so only make a few at once.
function next() {
  while (busy < 3 && queue.length) {
    busy++;
    queue.pop()!().finally(() => {
      busy--;
      next();
    });
  }
}

export function thumbFor(path: string, version: number, signal: AbortSignal): Promise<Meta | null> {
  const id = `${path}|${version}`;
  const hit = known.get(id);
  if (hit) return Promise.resolve(hit);
  return new Promise((resolve) => {
    queue.push(async () => {
      if (signal.aborted) return resolve(null); // scrolled past already
      try {
        const m = await api.meta(path);
        known.set(id, m);
        resolve(m);
      } catch {
        resolve(null);
      }
    });
    next();
  });
}
