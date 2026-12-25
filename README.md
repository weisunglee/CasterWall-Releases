<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall</h1>

English · [繁體中文](README.zh-TW.md)

CasterWall is a desktop app for watching many Twitch streams at once on a single wall. It runs on Windows x64 and Apple silicon Macs.

This is the first public beta of CasterWall. It’s free, and you can watch as a guest without signing in to Twitch.

### Features

- Choose a layout with up to 64 streams on one wall.
- Open extra stream walls for other monitors.
- Use Patrol to cycle through saved layouts on a timer.
- Set audio to follow the selected slot and, with the built-in player, remember volume by channel.
- Let chat follow the selected slot, switch between chat tabs, or pop chat out into its own window.
- When signed in, see which channels are in a Twitch Shared Chat and use whispers.
- Organize channels into groups and drag a whole group onto the wall.
- Add extra features with plugins.

CasterWall is not affiliated with or endorsed by Twitch.

[Source](source/) | [GPL-3.0-only](LICENSE) | [Plugin downloads](https://github.com/weisunglee/CasterWall-Plugins/releases) | [Plugin source](https://github.com/weisunglee/CasterWall-Plugins)

## Performance

See the [performance test of CasterWall, MultiTwitch and ViewGrid with 4 streams](benchmarks/4-streams/README.md).

## Download

Get the [latest release](https://github.com/weisunglee/CasterWall-Releases/releases/latest) and pick the file for your computer:

- **Windows x64:** `CasterWall_<version>_x64-setup.exe`. Run it, then start CasterWall from the Start menu. If WebView2 isn't installed, setup downloads it.
- **macOS (Apple silicon):** `CasterWall_<version>_aarch64.dmg`. Open it and drag CasterWall to Applications.

The other files in a release are for in-app updates. You don't need to download them.

### Opening it the first time

Your system may show a warning the first time you open CasterWall or run the installer.

- **macOS:** the app is ad hoc signed and has not been notarized by Apple, so macOS may block it from opening. Open CasterWall once, then go to System Settings → Privacy & Security and select **Open Anyway**.
- **Windows:** if SmartScreen shows a warning when you run the installer, select **More info**, then **Run anyway**.

You only need to do this once.

## Updates

CasterWall updates itself from this repository. It checks at startup and every 30 minutes, and installs a new version only after you confirm. You can also check from Settings → About.

## Plugins

Install and update plugins in Settings → Plugins, or download them from the [plugin page](https://casterwall.hannya.studio/en/plugins).

Find each `.cwplugin` file under its own `plugin-<id>-<version>` tag in [CasterWall-Plugins](https://github.com/weisunglee/CasterWall-Plugins/releases).

## Website

[casterwall.hannya.studio/en](https://casterwall.hannya.studio/en)

## Sponsor

CasterWall is free, and sponsors keep it going. If it's useful to you, you can [sponsor its development](https://casterwall.hannya.studio/sponsor/en). The payment page charges in New Taiwan dollars (TWD), and your card converts the amount.

## Feedback and support

Send questions, bug reports and suggestions to support@hannya.studio.

## Build from source

Install Node.js 24 or later, stable Rust and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform. From the repository root, run

```sh
cd source
npm ci
npm run build
cargo check --locked --manifest-path src-tauri/Cargo.toml
cargo build --locked --features custom-protocol --manifest-path src-tauri/Cargo.toml
```

## Build installers

Install Python 3.9 or later. On Windows, put LLVM clang-cl on PATH.

Run these commands from the same directory as package.json after the steps above. Use a fresh checkout with no signing credentials. These local builds disable updater signing and do not produce official updates.

On Apple silicon macOS, install Xcode command line tools and run

```bash
rustup target add aarch64-apple-darwin
mac_target=$(mktemp -d /tmp/casterwall-release.XXXXXX)
CARGO_TARGET_DIR="$mac_target" APPLE_SIGNING_IDENTITY=- python3 scripts/build_release.py npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

Find the disk image in `$mac_target/aarch64-apple-darwin/release/bundle/dmg/`. On Windows x64 install Visual Studio Desktop development with C++, the Windows SDK and WebView2. In PowerShell 7.3 or newer run

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Content -Path local-build.json -Encoding utf8NoBOM -Value '{"bundle":{"createUpdaterArtifacts":false}}'
py -3 scripts/build_release.py npm run tauri -- build --ci --target x86_64-pc-windows-msvc --bundles nsis --config "$PWD/local-build.json"
```

Find the installer in `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

## License

CasterWall is licensed under [GPL-3.0-only](LICENSE). See [branding and plugin terms](TRADEMARKS.md) for the name and icon restrictions and the plugin exception. Third-party components retain their own licenses.
