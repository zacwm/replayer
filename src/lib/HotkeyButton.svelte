<script lang="ts">
  import { api, type Hotkey } from './api';

  let { hotkey = $bindable(), label = $bindable() }: { hotkey: Hotkey; label: string } = $props();
  let listening = $state(false);

  async function listen() {
    listening = true;
    try {
      const got = await api.recordHotkey();
      if (got) {
        hotkey = got.hotkey;
        label = got.label;
      }
    } finally {
      listening = false;
    }
  }
</script>

<button type="button" onclick={listen} disabled={listening}>{listening ? 'Press a key, or Esc…' : label}</button>
