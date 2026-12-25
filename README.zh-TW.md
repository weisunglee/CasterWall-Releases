<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall</h1>

[English](README.md) · 繁體中文

CasterWall 是一款桌面程式，讓你在同一面直播牆上同時看很多個 Twitch 直播，支援 Windows x64 和 Apple Silicon Mac。

這是 CasterWall 的第一個公開測試版。程式免費，不用登入 Twitch 也能以訪客身分觀看直播。

### 主要功能

- 選擇直播牆版型，一面最多可看 64 個直播。
- 在其他螢幕開啟副直播牆。
- 用巡邏功能定時輪換自訂版面。
- 讓聲音跟隨選取的直播格，使用內建播放器時也可以依頻道記住音量。
- 讓聊天室跟隨選取的直播格、切換頻道分頁，或把聊天室開成獨立視窗。
- 登入後可查看 Twitch 共享聊天室有哪些頻道，也能收發私訊。
- 用群組整理頻道，整組拖到直播牆。
- 安裝外掛來增加功能。

CasterWall 與 Twitch 無關，也未獲 Twitch 背書。

[原始碼](source/) | [GPL-3.0-only 授權條款](LICENSE) | [外掛下載](https://github.com/weisunglee/CasterWall-Plugins/releases) | [外掛原始碼](https://github.com/weisunglee/CasterWall-Plugins)

## 效能

請看 [CasterWall、MultiTwitch 和 ViewGrid 同時播放 4 個直播的效能測試](benchmarks/4-streams/README.zh-TW.md)。

## 下載

到 [GitHub 最新版本](https://github.com/weisunglee/CasterWall-Releases/releases/latest)，依你的電腦下載對應的檔案：

- Windows x64：`CasterWall_<版本>_x64-setup.exe`。執行後從開始功能表開啟 CasterWall。電腦沒有 WebView2 時，安裝程式會連網下載。
- macOS（Apple Silicon）：`CasterWall_<版本>_aarch64.dmg`。開啟後把 CasterWall 拖到「應用程式」。

版本裡的其他檔案是給程式內更新用的，不需要下載。

### 第一次開啟

第一次開啟 CasterWall 或執行安裝檔時，系統可能會顯示警告。

- macOS：主程式使用臨時簽章，未經 Apple 公證，macOS 可能阻擋開啟。先開啟一次 CasterWall，再到「系統設定 → 隱私權與安全性」，按「強制打開」。
- Windows：執行安裝檔時若出現 SmartScreen 警告，按「其他資訊」，再按「仍要執行」。

這個步驟只需要做一次。

## 更新

CasterWall 會從這個儲存庫自動檢查更新。啟動時和之後每 30 分鐘檢查一次，經你確認後才安裝。也可以到「設定 → 關於」手動檢查。

## 外掛

可在「設定 → 外掛」安裝和更新外掛，也可以從[外掛頁面](https://casterwall.hannya.studio/plugins)下載。

每個 `.cwplugin` 檔都放在 [CasterWall-Plugins](https://github.com/weisunglee/CasterWall-Plugins/releases) 各自的 `plugin-<id>-<版本>` 標籤下。

## 網站

[casterwall.hannya.studio](https://casterwall.hannya.studio)

## 贊助

CasterWall 免費提供，靠贊助支持開發。如果它對你有幫助，歡迎[贊助開發](https://casterwall.hannya.studio/sponsor)。

## 意見回饋與支援

有問題、想回報錯誤或有建議，請寄信到 support@hannya.studio。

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

安裝 Python 3.9 以上版本。Windows 還需在 PATH 中提供 LLVM 的 clang-cl。

完成上方步驟後，請在 package.json 所在的目錄執行指令。請使用全新且沒有簽署憑證的環境。下列指令停用更新簽署，產生的安裝程式僅供本機使用。

在 Apple Silicon Mac 上安裝 Xcode 命令列工具，再執行

```bash
rustup target add aarch64-apple-darwin
mac_target=$(mktemp -d /tmp/casterwall-release.XXXXXX)
CARGO_TARGET_DIR="$mac_target" APPLE_SIGNING_IDENTITY=- python3 scripts/build_release.py npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

磁碟映像檔位於 `$mac_target/aarch64-apple-darwin/release/bundle/dmg/`。在 Windows x64 上安裝 Visual Studio C++ 桌面開發工具、Windows SDK 和 WebView2，然後以 PowerShell 7.3 或更新版本執行

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Content -Path local-build.json -Encoding utf8NoBOM -Value '{"bundle":{"createUpdaterArtifacts":false}}'
py -3 scripts/build_release.py npm run tauri -- build --ci --target x86_64-pc-windows-msvc --bundles nsis --config "$PWD/local-build.json"
```

安裝程式位於 `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

## 授權條款

CasterWall 採用 [GPL-3.0-only](LICENSE) 授權。名稱、圖示和外掛的例外規定請見[商標和外掛條款](TRADEMARKS.md)。第三方元件依其各自的授權條款使用。
