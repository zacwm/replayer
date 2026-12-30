import { api } from './api';

const RATE = 48000;
const CHUNK = 4; // seconds of audio per request
const AHEAD = 6; // seconds to keep scheduled
const TOLERANCE = 0.05; // resync when audio and video differ by more

/**
 * Plays every audio track of a clip alongside a muted <video>.
 *
 * All tracks are scheduled on one audio clock, so they can't drift from each other.
 * The audio follows the video element. It starts, stops and seeks when the video does.
 */
export class TrackPlayer {
  private ctx = new AudioContext({ sampleRate: RATE, latencyHint: 'interactive' });
  private master = this.ctx.createGain();
  private gains: GainNode[];
  private playing = new Set<AudioBufferSourceNode>();
  private cache = new Map<string, Promise<AudioBuffer | null>>();
  private anchor: { audio: number; media: number } | null = null;
  private next = 0;
  private run = 0; // changes whenever scheduled audio becomes stale
  private timer: number;
  private events = new AbortController();

  constructor(
    private video: HTMLVideoElement,
    private key: string,
    tracks: number,
    private duration: number,
  ) {
    this.master.connect(this.ctx.destination);
    this.gains = Array.from({ length: tracks }, () => {
      const g = this.ctx.createGain();
      g.connect(this.master);
      return g;
    });
    const on = (name: string, f: () => void) =>
      video.addEventListener(name, f, { signal: this.events.signal });
    on('playing', () => this.sync());
    on('seeked', () => !video.paused && this.sync());
    for (const name of ['pause', 'waiting', 'seeking', 'ended']) on(name, () => this.stop());
    this.timer = window.setInterval(() => this.tick(), 200);
    void this.load(0);
  }

  setGain(track: number, value: number) {
    this.gains[track]?.gain.setTargetAtTime(value, this.ctx.currentTime, 0.01);
  }

  setMaster(value: number) {
    this.master.gain.setTargetAtTime(value, this.ctx.currentTime, 0.01);
  }

  async play() {
    await this.ctx.resume();
    await this.video.play();
  }

  destroy() {
    clearInterval(this.timer);
    this.events.abort();
    this.stop();
    this.cache.clear();
    void this.ctx.close();
  }

  private stop() {
    this.run++;
    this.anchor = null;
    for (const node of this.playing) node.stop();
    this.playing.clear();
  }

  private sync() {
    this.stop();
    const media = this.video.currentTime;
    this.anchor = { audio: this.ctx.currentTime, media };
    this.next = Math.floor(media / CHUNK);
    this.fill();
  }

  /** Where the audio the user hears right now is, in clip time. */
  private position(): number {
    const a = this.anchor!;
    return a.media + this.ctx.currentTime - a.audio - (this.ctx.outputLatency || 0);
  }

  private tick() {
    if (!this.anchor || this.video.paused || this.video.seeking) return;
    // outputLatency is a fixed offset; correct it once by moving the anchor.
    if (Math.abs(this.position() - this.video.currentTime) > TOLERANCE) {
      const latency = this.ctx.outputLatency || 0;
      this.stop();
      const media = this.video.currentTime + latency;
      this.anchor = { audio: this.ctx.currentTime, media };
      this.next = Math.floor(media / CHUNK);
    }
    this.fill();
  }

  private fill() {
    if (!this.anchor) return;
    const until = Math.min(this.duration, this.video.currentTime + AHEAD);
    while (this.next * CHUNK < until) void this.schedule(this.next++, this.run);
  }

  private async schedule(chunk: number, run: number) {
    const buffers = await this.load(chunk);
    if (run !== this.run || !this.anchor) return;
    // Work out the time only now, as loading may have taken a moment.
    const at = this.anchor.audio + chunk * CHUNK - this.anchor.media;
    const now = this.ctx.currentTime + 0.005;
    const offset = Math.max(0, now - at);
    buffers.forEach((buffer, i) => {
      if (!buffer || offset >= buffer.duration) return;
      const node = this.ctx.createBufferSource();
      node.buffer = buffer;
      node.connect(this.gains[i]);
      node.onended = () => this.playing.delete(node);
      node.start(Math.max(at, now), offset);
      this.playing.add(node);
    });
  }

  private load(chunk: number): Promise<(AudioBuffer | null)[]> {
    return Promise.all(this.gains.map((_, i) => this.fetch(i, chunk)));
  }

  private fetch(track: number, chunk: number): Promise<AudioBuffer | null> {
    const id = `${track}:${chunk}`;
    let found = this.cache.get(id);
    if (!found) {
      found = api.pcm(this.key, track, chunk * CHUNK * RATE, CHUNK * RATE).then((raw) => {
        const pcm = new Int16Array(raw);
        const frames = pcm.length >> 1;
        if (!frames) return null;
        const buffer = this.ctx.createBuffer(2, frames, RATE);
        const [left, right] = [buffer.getChannelData(0), buffer.getChannelData(1)];
        for (let i = 0; i < frames; i++) {
          left[i] = pcm[i * 2] / 32768;
          right[i] = pcm[i * 2 + 1] / 32768;
        }
        return buffer;
      });
      found.catch(() => this.cache.delete(id));
      this.cache.set(id, found);
      while (this.cache.size > this.gains.length * 6) {
        this.cache.delete(this.cache.keys().next().value!);
      }
    }
    return found;
  }
}
