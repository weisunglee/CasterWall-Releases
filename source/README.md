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

CasterWall is licensed under [GPL-3.0-only](../LICENSE). See [branding and plugin terms](../TRADEMARKS.md) for the name and icon restrictions and the plugin exception. Third-party components retain their own licenses.
