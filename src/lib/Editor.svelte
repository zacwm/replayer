<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { save } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import { api, bytes, clock, fileUrl, type Clip, type OpenClip } from './api';
  import { TrackPlayer } from './player';
  import { removeClips } from './remove';
  import Wave from './Wave.svelte';

  let {
    clip,
    notify,
    onclose,
    onsaved,
  }: {
    clip: Clip;
    notify: (text: string, bad?: boolean) => void;
    onclose: () => void;
    onsaved: () => void;
  } = $props();

  let video = $state<HTMLVideoElement>();
  let timeline = $state<HTMLElement>();
  let info = $state<OpenClip | null>(null);
  let problem = $state('');
  let player = $state.raw<TrackPlayer | null>(null);

  let time = $state(0);
  let paused = $state(true);
  let start = $state(0);
  let end = $state(0);
  let view = $state({ from: 0, to: 1 }); // the part of the clip the timeline shows
  let mix = $state<{ on: boolean; volume: number }[]>([]);
  let merge = $state(false);
  let lossless = $state(false);
  let progress = $state<number | null>(null);

  const duration = $derived(info?.duration ?? 0);
  const frame = $derived(1 / (info?.fps ?? 60));
  const zoomed = $derived(view.to - view.from < duration - 0.01);
  const at = (t: number) => ((t - view.from) / (view.to - view.from)) * 100;
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

  onMount(() => {
    let gone = false;
    let raf = 0;
    api.open(clip.path).then(
      (c) => {
        if (gone) return;
        info = c;
        end = c.duration;
        view = { from: 0, to: c.duration };
        mix = c.tracks.map(() => ({ on: true, volume: 1 }));
      },
      (e) => (problem = String(e)),
    );
    const loop = () => {
      if (video && !video.seeking) {
        time = video.currentTime;
        // Stop at the end of the selection, but let people look past it.
        if (!video.paused && time >= end && time < end + 0.25 && end < duration - 0.05) {
          video.pause();
          video.currentTime = end;
        }
      }
      raf = requestAnimationFrame(loop);
    };
    loop();
    const progressed = listen<number>('export-progress', (e) => progress !== null && (progress = e.payload));
    return () => {
      gone = true;
      cancelAnimationFrame(raf);
      player?.destroy();
      void progressed.then((f) => f());
    };
  });

  $effect(() => {
    if (video && info && !player) player = new TrackPlayer(video, info.key, info.tracks.length, info.duration);
  });
  $effect(() => {
    // This runs again when a slider or the player changes. The player doesn't exist on the
    // first run. Return early then, because `player?.setGain(m.volume)` would not read the
    // volume, and Svelte only tracks values that were read.
    const p = player;
    if (!p) return;
    mix.forEach((m, i) => p.setGain(i, m.on ? m.volume : 0));
  });

  function toggle() {
    if (!video || !player) return;
    if (!video.paused) return video.pause();
    // Play the selection from its start once it has finished.
    if (video.currentTime >= end - frame && video.currentTime < end + 0.25) video.currentTime = start;
    player.play().catch((e) => notify(String(e), true));
  }

  function seek(t: number) {
    if (!video) return;
    time = clamp(t, 0, duration);
    video.currentTime = time;
  }
  function setStart(t: number) {
    start = clamp(t, 0, end - 0.1);
  }
  function setEnd(t: number) {
    end = clamp(t, start + 0.1, duration);
  }

  function drag(e: PointerEvent, move: (t: number) => void) {
    if (e.button !== 0 || !timeline) return;
    e.preventDefault();
    e.stopPropagation();
    const box = timeline.getBoundingClientRect();
    const to = (x: number) => view.from + ((x - box.left) / box.width) * (view.to - view.from);
    const stop = new AbortController();
    move(clamp(to(e.clientX), 0, duration));
    window.addEventListener('pointermove', (m) => move(clamp(to(m.clientX), 0, duration)), { signal: stop.signal });
    for (const end of ['pointerup', 'pointercancel']) {
      window.addEventListener(end, () => stop.abort(), { signal: stop.signal });
    }
  }

  function wheel(e: WheelEvent) {
    if (!timeline || !duration) return;
    e.preventDefault();
    const box = timeline.getBoundingClientRect();
    const span = view.to - view.from;
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      const by = ((e.deltaX || e.deltaY) / box.width) * span;
      const from = clamp(view.from + by, 0, duration - span);
      view = { from, to: from + span };
      return;
    }
    const ratio = clamp((e.clientX - box.left) / box.width, 0, 1);
    const wanted = clamp(span * Math.exp(e.deltaY * 0.0015), Math.min(1, duration), duration);
    const from = clamp(view.from + ratio * (span - wanted), 0, duration - wanted);
    view = { from, to: from + wanted };
  }

  function key(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (e.ctrlKey || e.altKey || el.matches('input[type=text], input[type=search], select')) return;
    const step = e.shiftKey ? 1 : frame;
    const actions: Record<string, () => void> = {
      ' ': toggle,
      ArrowLeft: () => seek(time - step),
      ArrowRight: () => seek(time + step),
      i: () => setStart(time),
      o: () => setEnd(time),
      Delete: remove,
      Escape: () => progress === null && onclose(),
    };
    const action = actions[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!action || (el.matches('input[type=range]') && e.key.startsWith('Arrow'))) return;
    e.preventDefault();
    action();
  }

  let deleting = false;
  async function remove() {
    if (deleting || progress !== null) return;
    deleting = true;
    video?.pause();
    try {
      if (await removeClips([clip])) {
        notify('Clip moved to the Recycle Bin');
        onsaved();
        onclose();
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      deleting = false;
    }
  }

  async function trim() {
    if (!info) return;
    const dot = clip.path.lastIndexOf('.');
    const output = await save({
      title: 'Save trimmed clip',
      defaultPath: `${clip.path.slice(0, dot)} trimmed.mp4`,
      filters: [{ name: 'MP4 video', extensions: ['mp4'] }],
    });
    if (!output) return;
    video?.pause();
    progress = 0;
    try {
      await api.export({
        source: clip.path,
        output,
        start,
        end,
        tracks: info.tracks.flatMap((t, index) =>
          mix[index].on ? [{ index, name: t.name, volume: mix[index].volume }] : [],
        ),
        merge,
        lossless,
      });
      notify('Trimmed clip saved');
      onsaved();
    } catch (e) {
      if (String(e) !== 'Cancelled') notify(`Replayer can't trim this clip. ${e}`, true);
    } finally {
      progress = null;
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="page">
  <header>
    <button class="quiet" onclick={onclose}>← Clips</button>
    <div class="title">
      <h1>{clip.folder || clip.name}</h1>
      <span class="dim num">{clip.name} · {bytes(clip.size)}{info?.exe ? ` · ${info.exe}` : ''}</span>
    </div>
    <button class="quiet" onclick={() => api.reveal(clip.path)}>Show file</button>
    <button class="danger" onclick={remove} disabled={progress !== null} title="Shortcut: Delete">Delete</button>
  </header>

  {#if problem}
    <p class="note error">Replayer can't open this clip. {problem}</p>
  {:else if !info}
    <p class="note dim">Opening clip…</p>
  {:else}
    <div class="stage">
      <!-- Sound comes from TrackPlayer, which can mix every track. -->
      <!-- svelte-ignore a11y_media_has_caption -->
      <video
        bind:this={video}
        src={fileUrl(info.video)}
        muted
        preload="auto"
        onclick={toggle}
        onplay={() => (paused = false)}
        onpause={() => (paused = true)}
        onerror={() => (problem = `Windows can't play ${info?.codec.toUpperCase()} video here.`)}
      ></video>
    </div>

    <div class="transport">
      <button class="icon" onclick={toggle} aria-label={paused ? 'Play' : 'Pause'}>
        <svg viewBox="0 0 16 16" width="14" height="14" fill="currentColor" aria-hidden="true">
          {#if paused}<path d="M3 1.5v13l11-6.5z" />{:else}<path d="M3 2h3.5v12H3zM9.5 2H13v12H9.5z" />{/if}
        </svg>
      </button>
      <span class="num">{clock(time, true)} <span class="dim">/ {clock(duration, true)}</span></span>
      <span class="gap"></span>
      {#if zoomed}
        <button class="quiet" onclick={() => (view = { from: 0, to: duration })}>Show whole clip</button>
      {/if}
      <button onclick={() => setStart(time)} title="Shortcut: I">Set start</button>
      <button onclick={() => setEnd(time)} title="Shortcut: O">Set end</button>
      <span class="num">{clock(end - start, true)} <span class="dim">selected</span></span>
    </div>

    <div class="tracks">
      <div class="names">
        <div class="ruler"></div>
        {#each info.tracks as track, i}
          <div class={['name', { off: !mix[i].on }]}>
            <label title={track.name}>
              <input type="checkbox" bind:checked={mix[i].on} style:accent-color="var(--t{i % 8})" />
              <span>{track.name}</span>
            </label>
            <input type="range" min="0" max="2" step="0.05" bind:value={mix[i].volume}
              ondblclick={() => (mix[i].volume = 1)}
              aria-label="{track.name} volume" title="{Math.round(mix[i].volume * 100)}% (double-click to reset)" />
          </div>
        {/each}
      </div>
      <!-- Keyboard control is on the window: arrows, I and O. -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="timeline" bind:this={timeline} onpointerdown={(e) => drag(e, seek)} onwheel={wheel}>
        <div class="ruler num">
          {#each Array(6) as _, i}
            <span style:left="{i * 20}%">{clock(view.from + ((view.to - view.from) * i) / 5, view.to - view.from < 20)}</span>
          {/each}
        </div>
        {#each info.tracks as track, i}
          <Wave peaks={track.peaks} from={view.from / duration} to={view.to / duration}
            color="var(--t{i % 8})" gain={mix[i].on ? mix[i].volume : 0} />
        {/each}
        {#if info.tracks.length === 0}<div class="silent dim">This clip has no audio</div>{/if}
        <div class="shade" style:left="0" style:right="{100 - clamp(at(start), 0, 100)}%"></div>
        <div class="shade" style:left="{clamp(at(end), 0, 100)}%" style:right="0"></div>
        {#if at(start) >= 0 && at(start) <= 100}
          <div class="handle start" style:left="{at(start)}%"
            onpointerdown={(e) => drag(e, (t) => { setStart(t); seek(start); })}></div>
        {/if}
        {#if at(end) >= 0 && at(end) <= 100}
          <div class="handle end" style:left="{at(end)}%"
            onpointerdown={(e) => drag(e, (t) => { setEnd(t); seek(end); })}></div>
        {/if}
        {#if at(time) >= 0 && at(time) <= 100}
          <div class="playhead" style:left="{at(time)}%"></div>
        {/if}
      </div>
    </div>

    <footer>
      {#if progress === null}
        <label><input type="checkbox" bind:checked={merge} /> Combine audio into one track</label>
        <label title="Copies the video without re-encoding. The start moves back to the nearest keyframe, up to a few seconds.">
          <input type="checkbox" bind:checked={lossless} /> Lossless, less exact start
        </label>
        <span class="gap dim">Unticked tracks won't be in the trimmed clip.</span>
        <button class="primary" onclick={trim}>Save trimmed clip…</button>
      {:else}
        <div class="progress"><i style:width="{progress * 100}%"></i></div>
        <span class="num">{Math.round(progress * 100)}%</span>
        <button onclick={() => api.cancelExport()}>Cancel</button>
      {/if}
    </footer>
  {/if}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 16px;
  }
  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  .title > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title h1 {
    font-size: 16px;
    flex-shrink: 0;
    max-width: 60%;
  }
  .note {
    padding: 80px 24px;
    text-align: center;
    user-select: text;
  }
  .stage {
    flex: 1;
    min-height: 0;
    background: #000;
    display: flex;
    justify-content: center;
  }
  video {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .transport,
  footer {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 16px;
  }
  .gap {
    flex: 1;
  }
  .tracks {
    display: grid;
    grid-template-columns: 190px 1fr;
    max-height: 40%;
    overflow-y: auto;
    padding: 0 16px;
    flex-shrink: 0;
  }
  .ruler {
    height: 22px;
    position: relative;
    font-size: 11px;
    color: var(--dim);
  }
  .ruler span {
    position: absolute;
    padding-left: 4px;
    border-left: 1px solid var(--line);
  }
  .name {
    height: 52px;
    padding: 4px 14px 4px 0;
    display: grid;
    align-content: center;
    gap: 4px;
  }
  .name.off {
    opacity: 0.5;
  }
  .name label,
  footer label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .name label span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name input[type='range'] {
    width: 100%;
    height: 14px;
    margin: 0;
    accent-color: var(--dim);
  }
  .timeline {
    position: relative;
    cursor: pointer;
    touch-action: none;
    overflow: hidden;
    border-radius: 8px;
    background: var(--panel);
  }
  .silent {
    height: 52px;
    display: grid;
    place-content: center;
  }
  .shade {
    position: absolute;
    top: 22px;
    bottom: 0;
    background: #101115c4;
    pointer-events: none;
  }
  .handle {
    position: absolute;
    top: 22px;
    bottom: 0;
    width: 12px;
    background: var(--accent);
    cursor: ew-resize;
  }
  .handle::after {
    content: '';
    position: absolute;
    inset: 40% 5px;
    background: var(--accent-ink);
  }
  .handle.start {
    border-radius: 6px 0 0 6px;
  }
  .handle.end {
    transform: translateX(-100%);
    border-radius: 0 6px 6px 0;
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--text);
    pointer-events: none;
  }
  .progress {
    flex: 1;
    height: 6px;
    border-radius: 3px;
    background: var(--raised);
    overflow: hidden;
  }
  .progress i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
</style>
