<script lang="ts">
  import { menu, type MenuItem } from './menu.svelte';

  let el = $state<HTMLElement>();
  let left = $state(0);
  let top = $state(0);
  let before: HTMLElement | null = null;

  $effect(() => {
    if (!menu.open || !el) return;
    // Keep the whole menu inside the window.
    left = Math.max(4, Math.min(menu.open.x, window.innerWidth - el.offsetWidth - 4));
    top = Math.max(4, Math.min(menu.open.y, window.innerHeight - el.offsetHeight - 4));
    before ??= document.activeElement as HTMLElement | null;
    el.focus({ preventScroll: true });
  });

  function close() {
    if (!menu.open) return;
    menu.open = null;
    before?.focus({ preventScroll: true });
    before = null;
  }

  function choose(item: MenuItem) {
    close();
    item.run();
  }

  function key(e: KeyboardEvent) {
    // The page behind has its own Escape and Delete shortcuts.
    e.stopPropagation();
    const items = [...el!.querySelectorAll('button')];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') items[(at + 1) % items.length].focus();
    else if (e.key === 'ArrowUp') items[at <= 0 ? items.length - 1 : at - 1].focus();
    else if (e.key === 'Home') items[0].focus();
    else if (e.key === 'End') items[items.length - 1].focus();
    else if (e.key === 'Escape' || e.key === 'Tab') close();
    else return; // Enter and Space press the focused button
    e.preventDefault();
  }
</script>

<svelte:window onblur={close} onresize={close} />

{#if menu.open}
  <!-- Takes the click that closes the menu, so it doesn't also open a clip.
       A right click goes through, to open a menu somewhere else. -->
  <div
    class="behind"
    role="presentation"
    onclick={close}
    onwheel={close}
    onpointerdown={(e) => {
      if (e.button === 2) close();
    }}
  ></div>
  <div class="menu" role="menu" tabindex="-1" bind:this={el} style:left="{left}px" style:top="{top}px" onkeydown={key}>
    {#each menu.open.items as item}
      {#if item.line}<hr />{/if}
      <button
        role="menuitem"
        tabindex="-1"
        class={{ danger: item.danger }}
        onpointermove={(e) => e.currentTarget.focus({ preventScroll: true })}
        onclick={() => choose(item)}
      >
        {item.label}
        {#if item.key}<span>{item.key}</span>{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  .behind {
    position: fixed;
    inset: 0;
    z-index: 20;
  }
  .menu {
    position: fixed;
    z-index: 21;
    min-width: 180px;
    max-width: 320px;
    max-height: calc(100vh - 8px);
    overflow-y: auto;
    padding: 5px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--raised);
    box-shadow: 0 12px 32px #000a;
    outline: none;
  }
  button {
    display: flex;
    justify-content: space-between;
    gap: 24px;
    width: 100%;
    min-height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: 6px;
    background: none;
    outline: none;
  }
  button:hover:not(:disabled) {
    background: none;
  }
  button:focus,
  button:focus:hover:not(:disabled) {
    background: #343946;
  }
  button.danger:focus,
  button.danger:focus:hover:not(:disabled) {
    background: #3a1c1c;
  }
  span {
    color: var(--dim);
    font-size: 12px;
  }
  hr {
    margin: 5px;
    border: 0;
    border-top: 1px solid var(--line);
  }
</style>
