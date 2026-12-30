<script lang="ts">
  import { clock, fileUrl, type Clip } from './api';
  import { thumbFor } from './thumbs';

  let { clip }: { clip: Clip } = $props();
  let box: HTMLElement;
  let meta = $state<{ duration: number; thumb: string } | null>(null);

  $effect(() => {
    const { path, modified } = clip;
    let work: AbortController | null = null;
    const seen = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return work?.abort();
        if (meta) return;
        work = new AbortController();
        void thumbFor(path, modified, work.signal).then((m) => m && (meta = m));
      },
      { rootMargin: '200px' },
    );
    seen.observe(box);
    return () => {
      seen.disconnect();
      work?.abort();
    };
  });
</script>

<div bind:this={box}>
  {#if meta}
    <img src={fileUrl(meta.thumb)} alt="" draggable="false" />
    <span class="num">{clock(meta.duration)}</span>
  {/if}
</div>

<style>
  div {
    position: relative;
    aspect-ratio: 16 / 9;
    background: var(--raised);
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    transition: filter 0.12s;
  }
  div:hover img {
    filter: brightness(1.15);
  }
  span {
    position: absolute;
    right: 6px;
    bottom: 6px;
    padding: 1px 6px;
    border-radius: 5px;
    background: #000b;
    font-size: 12px;
  }
</style>
