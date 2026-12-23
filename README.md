<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall</h1>

English · [繁體中文](README.zh-TW.md)

CasterWall is a desktop app for watching many Twitch streams at once on a single wall. It runs on Windows x64 and Apple silicon Macs.

CasterWall is not affiliated with or endorsed by Twitch.

[Source](source/) | [GPL-3.0-only](LICENSE) | [Plugin downloads](https://github.com/weisunglee/CasterWall-Plugins/releases) | [Plugin source](https://github.com/weisunglee/CasterWall-Plugins)

## Download

Get the [latest release](https://github.com/weisunglee/CasterWall-Releases/releases/latest) and pick the file for your computer:

- **Windows x64:** `CasterWall_<version>_x64-setup.exe`. Run it, then start CasterWall from the Start menu. If WebView2 isn't installed, setup downloads it.
- **macOS (Apple silicon):** `CasterWall_<version>_aarch64.dmg`. Open it and drag CasterWall to Applications.

The other files in a release are for in-app updates. You don't need to download them.

### Opening it the first time

The app isn't signed or notarized yet, so your system may warn you the first time.

- **macOS:** the app is ad hoc signed and has not been notarized by Apple, so macOS may block it from opening. Open CasterWall once, then go to System Settings → Privacy & Security and select **Open Anyway**.
- **Windows:** if SmartScreen shows a warning when you run the installer, select **More info**, then **Run anyway**.

You only need to do this once.

## Updates

CasterWall updates itself from this repository. It checks at startup and every 30 minutes, and installs a new version only after you confirm. You can also check from Settings → About.

## Plugins

In CasterWall 0.7.2 or later, install and update plugins in Settings → Plugins. The old catalog for 0.7.0 and 0.7.1 closes when 0.7.2 ships. Update the app or download a compatible file from the [plugin page](https://casterwall.hannya.studio/en/plugins).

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

Run these commands from the same directory as package.json after the steps above. Use a fresh checkout with no signing credentials. These local builds disable updater signing and do not produce official updates.

On Apple silicon macOS, install Xcode command line tools and run

```bash
rustup target add aarch64-apple-darwin
APPLE_SIGNING_IDENTITY=- npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

Find the disk image in `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/`. On Windows x64 install Visual Studio Desktop development with C++, the Windows SDK and WebView2. In PowerShell 7.3 or newer run

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Content -Path local-build.json -Encoding utf8NoBOM -Value '{"bundle":{"createUpdaterArtifacts":false}}'
npm run tauri -- build --ci --target x86_64-pc-windows-msvc --bundles nsis --config "$PWD/local-build.json"
```

Find the installer in `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

## License

CasterWall is licensed under [GPL-3.0-only](LICENSE). See [branding and plugin terms](TRADEMARKS.md) for the name and icon restrictions and the plugin exception. Third-party components retain their own licenses.
