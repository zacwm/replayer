# Replayer

Replayer is an instant replay app for Windows. It keeps the last few minutes of your screen in memory and saves them as a clip when you press a shortcut.

Each clip has separate audio tracks. The defaults are desktop audio without Discord, Discord, and your microphone. You can change them in Settings.

The Clips page plays, trims and deletes your clips.

## Install

1. Download the file ending in `-setup.exe` from the latest release and run it. It installs Replayer for your Windows account and does not need admin rights.
2. Install [ffmpeg](https://ffmpeg.org/download.html) and add it to your PATH. Replayer uses it for thumbnails, playback and trimming.

To use Replayer without installing it, download `replayer.exe` instead.

The first time you open Replayer, it asks where to save clips, which shortcut to use, and whether to start with Windows. It records nothing until you click Finish.

You need a graphics card that can encode H.264, HEVC or AV1. The shortcut is Alt+F10 unless you change it.

Closing the window leaves Replayer recording in the tray. To stop it, right-click the tray icon and choose Quit.

## Updates

Replayer checks this repo for a new release when it starts and every 6 hours. It installs an update only when you click Update. You can turn the check off in Settings.

## Build

Install Rust, Node.js, the Visual Studio C++ tools and the Windows SDK. Then run:

```powershell
npm install
npm run tauri build
```

The app is written to `src-tauri/target/release/replayer.exe`, and the installer to `src-tauri/target/release/bundle/nsis`.

## Credits

The save sound and the folder rules come from [Better Replays](https://github.com/foozey/better-replays), which uses the MIT license.

## License

Replayer uses the [MIT license](LICENSE).
