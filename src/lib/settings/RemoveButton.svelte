<script lang="ts">
  let { what, onremove }: { what: string; onremove: () => void } = $props();

  const id = $props.id();
  let button = $state<HTMLButtonElement>();
  let tip = $state<HTMLElement>();
  let confirm = $state<HTMLButtonElement>();
  let open = $state(false);
  let place = $state('');

  /** Put the tooltip under the button, or above it at the bottom of the window. */
  function position(e: ToggleEvent) {
    if (e.newState !== 'open' || !button) return;
    const r = button.getBoundingClientRect();
    const above = r.bottom + 64 > window.innerHeight;
    place = `right: ${window.innerWidth - r.right}px; ${above ? `bottom: ${window.innerHeight - r.top + 6}px` : `top: ${r.bottom + 6}px`}`;
  }
  function close() {
    if (open) tip?.hidePopover();
  }
  function remove() {
    // Close first, because the next row in the list may reuse this button.
    close();
    onremove();
  }
</script>

<!-- The tooltip stays where it opened, so close it when the page moves. -->
<svelte:window onscrollcapture={close} onresize={close} />

<button class="quiet danger icon" bind:this={button} popovertarget={id} aria-label="Remove {what}" title="Remove">
  <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
    <path d="M1 1l8 8M9 1L1 9" stroke="var(--accent)" stroke-width="1.6" stroke-linecap="round" />
  </svg>
</button>
<!-- The browser closes it on Escape or a click elsewhere. -->
<div
  {id}
  popover="auto"
  role="dialog"
  aria-label="Remove {what}?"
  bind:this={tip}
  style={place}
  onbeforetoggle={position}
  ontoggle={(e) => {
    open = e.newState === 'open';
    if (open) confirm?.focus({ preventScroll: true });
  }}
>
  <span>Remove this {what}?</span>
  <button class="danger" bind:this={confirm} onclick={remove}>Remove</button>
</div>

<style>
  div {
    position: fixed;
    inset: auto;
    margin: 0;
    padding: 6px 6px 6px 12px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--raised);
    color: var(--text);
    box-shadow: 0 12px 32px #000a;
  }
  div:popover-open {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  div button {
    min-height: 28px;
    padding: 0 10px;
    font-size: 13px;
  }
</style>
