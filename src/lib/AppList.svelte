<script lang="ts">
  let { apps = $bindable(), running }: { apps: string[]; running: string[] } = $props();
  let text = $state('');
  const id = $props.id();
  const has = (name: string) => apps.some((a) => a.toLowerCase() === name.toLowerCase());

  function add() {
    let name = text.trim().replace(/^.*[\\/]/, '');
    if (!name) return;
    if (!name.includes('.')) name += '.exe';
    if (!has(name)) apps.push(name);
    text = '';
  }
</script>

{#each apps as app, i (app)}
  <button class="chip" onclick={() => apps.splice(i, 1)} title="Remove {app}">
    {app.replace(/\.exe$/i, '')} <span aria-hidden="true">×</span>
  </button>
{/each}
<input
  type="text"
  list={id}
  placeholder="Add an app…"
  aria-label="Add an app"
  bind:value={text}
  onchange={add}
  onkeydown={(e) => e.key === 'Enter' && add()}
/>
<datalist {id}>
  {#each running.filter((r) => !has(r)) as r}<option value={r}></option>{/each}
</datalist>

<style>
  .chip {
    min-height: 28px;
    padding: 0 10px;
    border-radius: 14px;
    font-size: 13px;
  }
  .chip span {
    color: var(--dim);
  }
  input {
    width: 130px;
  }
</style>
