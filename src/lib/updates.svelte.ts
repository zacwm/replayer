import { listen } from '@tauri-apps/api/event';
import { ask } from '@tauri-apps/plugin-dialog';
import { api, type UpdateState } from './api';

/** Shared by the sidebar notice and the settings page. */
export const updates = $state({
  current: '',
  release: null as UpdateState['release'],
  checking: false,
  checked: false,
  progress: null as number | null,
  error: '',
});

async function refresh() {
  Object.assign(updates, await api.updateState());
}

export function watchUpdates(): () => void {
  void refresh();
  const stop = [
    listen('update-checked', refresh),
    listen<number>('update-progress', (e) => {
      if (updates.progress !== null) updates.progress = Math.min(1, e.payload);
    }),
  ];
  return () => stop.forEach((s) => s.then((f) => f()));
}

export async function checkForUpdate() {
  updates.checking = true;
  updates.error = '';
  try {
    await api.checkUpdate();
    await refresh();
    updates.checked = true;
  } catch (e) {
    updates.error = String(e);
  } finally {
    updates.checking = false;
  }
}

export async function installUpdate() {
  if (!updates.release || updates.progress !== null) return;
  const yes = await ask(
    `Replayer will download version ${updates.release.version} and restart. Restarting clears the current replay, so save it first if you want to keep it.`,
    { title: 'Update Replayer', kind: 'info', okLabel: 'Update', cancelLabel: 'Cancel' },
  );
  if (!yes) return;
  updates.error = '';
  updates.progress = 0;
  try {
    await api.installUpdate(); // the app closes here if it worked
  } catch (e) {
    updates.error = String(e);
    updates.progress = null;
  }
}
