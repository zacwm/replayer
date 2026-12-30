// Runs the Tauri command line with local folder paths replaced in the compiled exe.
// Rust puts source paths in panic messages, which would include the builder's user name.
import { spawnSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';

const home = homedir();
// The last match wins, so the most specific folders come last.
const remap = [
  [home, 'home'],
  [process.env.RUSTUP_HOME ?? join(home, '.rustup'), 'rustup'],
  [process.env.CARGO_HOME ?? join(home, '.cargo'), 'cargo'],
  [resolve(import.meta.dirname, '..'), 'replayer'],
];
const flags = [
  ...(process.env.RUSTFLAGS?.split(' ').filter(Boolean) ?? []),
  ...remap.map(([from, to]) => `--remap-path-prefix=${from}=${to}`),
];

const cli = resolve(import.meta.dirname, '../node_modules/@tauri-apps/cli/tauri.js');
const { status } = spawnSync(process.execPath, [cli, ...process.argv.slice(2)], {
  stdio: 'inherit',
  // Unlike RUSTFLAGS, this allows spaces in paths.
  env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') },
});
process.exit(status ?? 1);