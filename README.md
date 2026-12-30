# Replayer

Replayer is an instant replay app for Windows. It keeps the last few minutes of your screen in memory and saves them as a clip when you press a shortcut.

Each clip has separate audio tracks. The defaults are desktop audio without Discord, Discord, and your microphone. You can change them in Settings.

The Clips page plays, trims and deletes your clips.

## Install

1. Download `replayer.exe` from the latest release and run it.
2. Install [ffmpeg](https://ffmpeg.org/download.html) and add it to your PATH. Replayer uses it for thumbnails, playback and trimming.

You need a graphics card that can encode H.264, HEVC or AV1. The default shortcut is Alt+F10.

Closing the window leaves Replayer recording in the tray. To stop it, right-click the tray icon and choose Quit.

## Build

Install Rust, Node.js, the Visual Studio C++ tools and the Windows SDK. Then run:

```powershell
npm install
npm run tauri build -- --no-bundle
```

The app is written to `src-tauri/target/release/replayer.exe`.

## Credits

The save sound and the folder rules come from [Better Replays](https://github.com/foozey/better-replays), which uses the MIT license.

## License

Replayer uses the [MIT license](LICENSE).
