import { ask } from '@tauri-apps/plugin-dialog';
import { api, totalSize, type Clip } from './api';

/**
 * Ask first, then move clips to the Recycle Bin.
 * Resolves to false if the user said no, and throws if any clip couldn't be moved.
 */
export async function removeClips(clips: Clip[], beforeDelete?: () => void): Promise<boolean> {
  if (!clips.length) return false;
  const what = clips.length === 1 ? `"${clips[0].name}"` : `${clips.length} clips`;
  const yes = await ask(`Move ${what} (${totalSize(clips)}) to the Recycle Bin?`, {
    title: clips.length === 1 ? 'Delete clip' : 'Delete clips',
    kind: 'warning',
    okLabel: 'Delete',
    cancelLabel: 'Cancel',
  });
  if (!yes) return false;
  beforeDelete?.();
  await api.delete(clips.map((c) => c.path));
  return true;
}
