import type { Clip } from './api';

/** What is being dragged inside the app: some clips or one folder. */
export const drag = $state({ clips: null as Clip[] | null, folder: null as string | null });

export function startDrag(e: DragEvent, what: { clips: Clip[] } | { folder: string }, label: string) {
  Object.assign(drag, { clips: null, folder: null }, what);
  if (!e.dataTransfer) return;
  e.dataTransfer.effectAllowed = 'move';
  // A small label, because a picture of the whole clip would cover the folders.
  const tag = document.createElement('div');
  tag.className = 'drag-label';
  tag.textContent = label;
  document.body.append(tag);
  e.dataTransfer.setDragImage(tag, -12, -8);
  setTimeout(() => tag.remove());
}

export function endDrag() {
  drag.clips = drag.folder = null;
}

export const parentOf = (folder: string) => folder.split('/').slice(0, -1).join('/');

/** `to` is a folder, or '' for the clips folder itself. */
export function canDrop(to: string): boolean {
  if (drag.clips) return drag.clips.some((c) => c.folder !== to);
  const from = drag.folder;
  return from !== null && to !== from && !to.startsWith(from + '/') && parentOf(from) !== to;
}
