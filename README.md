# Replayer

Replayer is an instant replay app for Windows. It keeps the last 2 minutes of your screen and audio in memory, and saves them as a clip when you press a shortcut. You can set the length to anything from 15 seconds to 20 minutes.

Each clip has separate audio tracks. You can change them in Settings. The defaults are:

- Desktop audio, without Discord
- Discord
- Your microphone

You can play, trim and delete your clips on the Clips page.

Replayer stores the exe name of the program you were using inside each clip, such as `osu!.exe`. People you send a clip to can read it. You can turn this off on the Clip files page in Settings, where you can also change how clips are named.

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

The build writes the app to `src-tauri/target/release/replayer.exe` and the installer to `src-tauri/target/release/bundle/nsis`.

## Credits

Inspiration, sound files and folder rules from [Better Replays](https://github.com/foozey/better-replays).

## License

Replayer uses the [MIT license](LICENSE).
