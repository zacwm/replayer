<script lang="ts">
  let { label, onclick, disabled = false }: { label: string; onclick: () => void; disabled?: boolean } = $props();
</script>

<button {onclick} {disabled}>
  <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
    <path d="M5 1v8M1 5h8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
  </svg>
  {label}
</button>

<style>
  button {
    width: 100%;
  }
</style>
