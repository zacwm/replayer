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

/** The same for a folder and everything in it. */
export async function removeFolder(folder: string, count: number): Promise<boolean> {
  const inside = count === 0 ? '' : count === 1 ? ' and the clip in it' : ` and the ${count} clips in it`;
  const yes = await ask(`Move the folder "${folder.split('/').pop()}"${inside} to the Recycle Bin?`, {
    title: 'Delete folder',
    kind: 'warning',
    okLabel: 'Delete',
    cancelLabel: 'Cancel',
  });
  if (yes) await api.deleteFolder(folder);
  return yes;
}
