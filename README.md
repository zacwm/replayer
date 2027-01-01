![Replayer, showing saved clips sorted by day](docs/cover.png)

# Replayer

Replayer is an instant replay app for Windows. When something good happens, press a shortcut to save the last few moments of your screen and audio as a clip. You choose how far back a clip goes, from 15 seconds to 20 minutes.

Each clip has separate audio tracks. You can change them in Settings. The defaults are:

- Desktop audio, without Discord
- Discord
- Your microphone

You can play, trim and delete your clips on the Clips page.

![A clip open in Replayer, with a waveform for each audio track and handles to trim it](docs/trim.webp)

Replayer stores the exe name of the program you were using inside each clip, such as `osu!.exe`. People you send a clip to can read it. You can turn this off on the Clip files page in Settings, where you can also change how clips are named.

## Folders

Replayer sorts clips into folders by game. It names the folder after the first of these that matches:

1. Your own rules, which look at the window title
2. Game catalogs, which look at the exe
3. The window title

Clips of anything that isn't fullscreen go in Desktop.

A game catalog is an online list that Replayer stores on your PC and syncs every hour. It comes with one, from discord.com. On the Folders page in Settings you can turn it off, remove it, add others, and change their order and how often they sync. Replayer only downloads the lists. It never sends them the games you play.

To make your own catalog, put a JSON file like this on any https address:

```json
[
  {
    "name": "osu!",
    "executables": [{ "name": "osu!.exe", "os": "win32" }]
  }
]
```

For common exe names, put the folder in front too, such as `mygame/game.exe`.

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
