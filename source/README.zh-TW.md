## 從原始碼建置

安裝 Node.js 24 或更新版本、穩定版 Rust 和適用於作業系統的 [Tauri 2 必要套件](https://v2.tauri.app/start/prerequisites/)。從儲存庫根目錄執行下列指令。

```sh
cd source
npm ci
npm run build
cargo check --locked --manifest-path src-tauri/Cargo.toml
cargo build --locked --features custom-protocol --manifest-path src-tauri/Cargo.toml
```

## 建置安裝程式

完成上方步驟後，請在 package.json 所在的目錄執行指令。請使用全新且沒有簽署憑證的環境。下列指令停用更新簽署，產生的安裝程式僅供本機使用。

在 Apple Silicon Mac 上安裝 Xcode 命令列工具，再執行

```bash
rustup target add aarch64-apple-darwin
APPLE_SIGNING_IDENTITY=- npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

磁碟映像檔位於 `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/`。在 Windows x64 上安裝 Visual Studio C++ 桌面開發工具、Windows SDK 和 WebView2，然後以 PowerShell 7.3 或更新版本執行

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Content -Path local-build.json -Encoding utf8NoBOM -Value '{"bundle":{"createUpdaterArtifacts":false}}'
npm run tauri -- build --ci --target x86_64-pc-windows-msvc --bundles nsis --config "$PWD/local-build.json"
```

安裝程式位於 `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

## 授權條款

CasterWall 採用 [GPL-3.0-only](../LICENSE) 授權。名稱、圖示和外掛的例外規定請見[商標和外掛條款](../TRADEMARKS.md)。第三方元件依其各自的授權條款使用。
