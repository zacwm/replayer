<script lang="ts">
  import { api, clock, type Config } from '../api';
  import HotkeyButton from '../HotkeyButton.svelte';

  let {
    draft = $bindable(),
    label = $bindable(),
    autostart = $bindable(),
    notify,
  }: { draft: Config; label: string; autostart: boolean; notify: (text: string, bad?: boolean) => void } = $props();

  /** Windows stores this one, so it applies at once instead of on Save. */
  async function toggleAutostart() {
    try {
      await api.setAutostart(autostart);
    } catch (e) {
      autostart = !autostart;
      notify(String(e), true);
    }
  }
</script>

<h1>Replay</h1>
<label class="field">
  <span>Length</span>
  <div class="slide">
    <input type="range" min="15" max="1200" step="5" bind:value={draft.bufferSecs} />
    <output class="num">{clock(draft.bufferSecs)}</output>
  </div>
</label>
<div class="field">
  <span>Shortcut</span>
  <div><HotkeyButton bind:hotkey={draft.hotkey} bind:label /></div>
</div>
<label class="check"><input type="checkbox" bind:checked={draft.clearAfterSave} /> Clear the replay after each save, so clips don't overlap</label>
<label class="check"><input type="checkbox" bind:checked={draft.playSound} /> Play a sound when a clip is saved</label>
<label class="check"><input type="checkbox" bind:checked={autostart} onchange={toggleAutostart} /> Start with Windows, in the tray</label>
