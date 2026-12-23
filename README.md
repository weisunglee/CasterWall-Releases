<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall</h1>

English · [繁體中文](README.zh-TW.md)

CasterWall is a desktop app for watching many Twitch streams at once on a single wall. It runs on Windows x64 and Apple silicon Macs.

CasterWall is not affiliated with or endorsed by Twitch.

This repository only hosts downloads: the app installers, the update files the app reads, and the official plugins. The source code is not here.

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

Extra features come as plugins. Install and update the official ones inside the app from Settings → Plugins, or download them from the [plugin page](https://casterwall.hannya.studio/en/plugins).

Each plugin is released on its own, with a tag like `plugin-<id>-<version>`.

## Website

[casterwall.hannya.studio/en](https://casterwall.hannya.studio/en)

## Sponsor

CasterWall is free, and sponsors keep it going. If it's useful to you, you can [sponsor its development](https://casterwall.hannya.studio/sponsor/en). The payment page charges in New Taiwan dollars (TWD), and your card converts the amount.

## Feedback and support

Send questions, bug reports and suggestions to support@hannya.studio.
