<script lang="ts">
  let { peaks, from, to, color, gain }: { peaks: number[]; from: number; to: number; color: string; gain: number } =
    $props();
  let canvas: HTMLCanvasElement;
  let width = $state(0);

  $effect(() => {
    const scale = devicePixelRatio;
    const w = (canvas.width = Math.max(1, Math.round(width * scale)));
    const h = (canvas.height = Math.round(52 * scale));
    const g = canvas.getContext('2d')!;
    g.fillStyle = getComputedStyle(canvas).color;
    g.globalAlpha = gain > 0 ? 0.9 : 0.25;
    const bar = Math.max(2, Math.round(2 * scale));
    // Peaks are stored as square roots, so gain scales by its root as well.
    const boost = Math.sqrt(gain > 0 ? gain : 1);
    for (let x = 0; x < w; x += bar + 1) {
      const a = Math.floor((from + ((to - from) * x) / w) * peaks.length);
      const b = Math.max(a + 1, Math.floor((from + ((to - from) * (x + bar + 1)) / w) * peaks.length));
      let max = 0;
      for (let i = a; i < b && i < peaks.length; i++) max = Math.max(max, peaks[i]);
      const size = Math.max(scale, Math.min(1, (max / 255) * boost) * (h - 8 * scale));
      g.fillRect(x, (h - size) / 2, bar, size);
    }
  });
</script>

<div bind:clientWidth={width} style:color>
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  div {
    height: 52px;
    border-top: 1px solid var(--line);
    overflow: hidden;
  }
  canvas {
    display: block;
    width: 100%;
    height: 52px;
  }
</style>
