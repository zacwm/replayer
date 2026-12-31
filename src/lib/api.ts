import { convertFileSrc, invoke } from '@tauri-apps/api/core';

export type Codec = 'h264' | 'hevc' | 'av1';

export type Source =
  | { kind: 'desktop'; exclude: string[] }
  | { kind: 'app'; apps: string[] }
  | { kind: 'input'; device: string | null; mono: boolean };

export interface Track {
  name: string;
  volume: number;
  sources: Source[];
}

export interface Hotkey {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  vk: number;
}

export interface Config {
  clipsDir: string;
  clipName: string;
  storeExe: boolean;
  bufferSecs: number;
  monitor: string | null;
  /** Null follows the monitor. */
  fps: number | null;
  height: number | null;
  codec: Codec;
  bitrateKbps: number;
  showCursor: boolean;
  tracks: Track[];
  hotkey: Hotkey;
  sortByGame: boolean;
  folderRules: { contains: string; folder: string }[];
  /** The first one that knows a game names it. */
  catalogs: { url: string; enabled: boolean }[];
  syncEvery: { count: number; unit: 'minutes' | 'hours' | 'days' };
  clearAfterSave: boolean;
  playSound: boolean;
  checkForUpdates: boolean;
}

export interface Settings {
  config: Config;
  hotkeyLabel: string;
  autostart: boolean;
  firstRun: boolean;
}

export interface Devices {
  monitors: { id: string; name: string; width: number; height: number; fps: number; primary: boolean; hdr: boolean }[];
  inputs: { id: string; name: string }[];
  apps: string[];
  codecs: Codec[];
}

export interface Status {
  state: 'running' | 'stopped' | 'error';
  error: string | null;
  encoder: string | null;
  width: number;
  height: number;
  hdr: boolean;
  bufferedSecs: number;
  bufferedBytes: number;
  levels: number[];
}

export interface Clip {
  path: string;
  name: string;
  /** Relative to the clips folder, such as "Games/Minecraft". Empty for none. */
  folder: string;
  size: number;
  modified: number;
}

export interface Library {
  clips: Clip[];
  /** Every folder, empty ones too, written like `Clip.folder`. */
  folders: string[];
}

export interface OpenClip {
  key: string;
  video: string;
  duration: number;
  width: number;
  height: number;
  fps: number;
  codec: string;
  exe: string | null;
  tracks: { name: string; peaks: number[] }[];
}

export interface ExportJob {
  source: string;
  output: string;
  start: number;
  end: number;
  tracks: { index: number; name: string; volume: number }[];
  merge: boolean;
  lossless: boolean;
}

export interface UpdateState {
  current: string;
  release: { version: string; notes: string; size: number } | null;
}

export interface CatalogState {
  url: string;
  /** What is stored. `age` is in seconds. Null before the first sync. */
  info: { programs: number; age: number } | null;
  error: string | null;
}

export const api = {
  status: () => invoke<Status>('status'),
  settings: () => invoke<Settings>('get_settings'),
  setConfig: (config: Config) => invoke<void>('set_config', { config }),
  finishSetup: (config: Config, autostart: boolean) => invoke<void>('finish_setup', { config, autostart }),
  setAutostart: (on: boolean) => invoke<void>('set_autostart', { on }),
  devices: (monitor: string | null) => invoke<Devices>('devices', { monitor }),
  recordHotkey: () => invoke<{ hotkey: Hotkey; label: string } | null>('record_hotkey'),
  setEnabled: (on: boolean) => invoke<void>('set_enabled', { on }),
  saveReplay: () => invoke<void>('save_replay'),
  clips: () => invoke<Library>('list_clips'),
  meta: (path: string) => invoke<{ duration: number; thumb: string }>('clip_meta', { path }),
  open: (path: string) => invoke<OpenClip>('open_clip', { path }),
  pcm: (key: string, track: number, start: number, count: number) =>
    invoke<ArrayBuffer>('read_pcm', { key, track, start, count }),
  export: (job: ExportJob) => invoke<void>('export_clip', { job }),
  cancelExport: () => invoke<void>('cancel_export'),
  delete: (paths: string[]) => invoke<void>('delete_clips', { paths }),
  createFolder: (parent: string, name: string) => invoke<string>('create_folder', { parent, name }),
  moveFolder: (folder: string, parent: string, name: string) => invoke<string>('move_folder', { folder, parent, name }),
  deleteFolder: (folder: string) => invoke<void>('delete_folder', { folder }),
  moveClips: (paths: string[], folder: string) => invoke<void>('move_clips', { paths, folder }),
  updateState: () => invoke<UpdateState>('update_state'),
  checkUpdate: () => invoke<void>('check_update'),
  installUpdate: () => invoke<void>('install_update'),
  catalogStates: () => invoke<CatalogState[]>('catalog_states'),
  syncCatalogs: () => invoke<void>('sync_now'),
  reveal: (path: string) => invoke<void>('reveal_clip', { path }),
};

export const fileUrl = convertFileSrc;

/** What to call a clip: its innermost folder, or its file name if it has none. */
export const heading = (clip: Clip) => clip.folder.split('/').pop() || clip.name;

export function clock(seconds: number, precise = false): string {
  const s = Math.max(0, seconds);
  const whole = Math.floor(s);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const sec = String(whole % 60).padStart(2, '0');
  const base = h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
  return precise ? `${base}.${String(Math.floor((s % 1) * 100)).padStart(2, '0')}` : base;
}

export function bytes(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  return `${Math.ceil(n / 1e3)} KB`;
}

export const totalSize = (clips: Clip[]) => bytes(clips.reduce((sum, c) => sum + c.size, 0));
