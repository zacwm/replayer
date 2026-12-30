export interface MenuItem {
  label: string;
  /** Shown on the right, such as "Del". */
  key?: string;
  danger?: boolean;
  /** Draw a line above this item. */
  line?: boolean;
  run: () => void;
}

/** The one open context menu, drawn by ContextMenu.svelte. */
export const menu = $state({ open: null as { x: number; y: number; items: MenuItem[] } | null });

/** Call from an element's oncontextmenu to show a menu at the pointer. */
export function showMenu(e: MouseEvent, items: MenuItem[]) {
  e.preventDefault();
  menu.open = { x: e.clientX, y: e.clientY, items };
}
