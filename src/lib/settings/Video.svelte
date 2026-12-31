<script lang="ts">
  import { bytes, clock, type Codec, type Config, type Devices } from '../api';

  let { draft = $bindable(), devices, reload }: { draft: Config; devices: Devices; reload: () => void } = $props();

  const names: Record<Codec, string> = {
    h264: 'H.264, plays in most apps',
    hevc: 'HEVC, better quality at the same file size',
    av1: 'AV1, best quality at the same file size',
  };
  const memory = $derived((draft.bitrateKbps / 8) * 1000 * draft.bufferSecs + draft.tracks.length * 20000 * draft.bufferSecs);
  const screen = $derived(devices.monitors.find((m) => m.id === draft.monitor) ?? devices.monitors.find((m) => m.primary));
  const heights = $derived([2160, 1440, 1080, 720].filter((h) => h < (screen?.height ?? 0) || h === draft.height));
</script>

<h1>Video</h1>
<label class="field">
  <span>Monitor</span>
  <select bind:value={draft.monitor} onchange={reload}>
    <option value={null}>Primary monitor</option>
    {#each devices.monitors as m}
      <option value={m.id}>{m.name} ({m.width} × {m.height}{m.hdr ? ', HDR' : ''})</option>
    {/each}
  </select>
</label>
<label class="field">
  <span>Resolution</span>
  <select bind:value={draft.height}>
    <option value={null}>Same as monitor{screen ? ` (${screen.height}p)` : ''}</option>
    {#each heights as h}<option value={h}>{h}p</option>{/each}
  </select>
</label>
<label class="field">
  <span>Frame rate</span>
  <select bind:value={draft.fps}>
    {#each [...new Set([30, 60, 120, draft.fps])].sort((a, b) => a - b) as f}<option value={f}>{f} fps</option>{/each}
  </select>
</label>
<label class="field">
  <span>Format</span>
  <select bind:value={draft.codec}>
    {#each ['h264', 'hevc', 'av1'] as Codec[] as c}
      <option value={c} disabled={devices.codecs.length > 0 && !devices.codecs.includes(c)}>{names[c]}</option>
    {/each}
  </select>
</label>
<label class="field">
  <span>Quality</span>
  <div class="slide">
    <input type="range" min="4000" max="80000" step="1000" bind:value={draft.bitrateKbps} />
    <output class="num">{draft.bitrateKbps / 1000} Mbps</output>
  </div>
</label>
<label class="check"><input type="checkbox" bind:checked={draft.showCursor} /> Show the mouse cursor</label>
<p class="dim">A full {clock(draft.bufferSecs)} replay uses about {bytes(memory)} of memory. The saved clip is about the same size.</p>
