<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall</h1>

[English](README.md) · 繁體中文

CasterWall 是一款桌面程式，讓你在同一面直播牆上同時看很多個 Twitch 直播，支援 Windows x64 和 Apple Silicon Mac。

CasterWall 與 Twitch 無關，也未獲 Twitch 背書。

這個儲存庫只放下載檔案：安裝檔、程式更新時讀取的檔案，以及官方外掛。原始碼不在這裡。

## 下載

到 [GitHub 最新版本](https://github.com/weisunglee/CasterWall-Releases/releases/latest)，依你的電腦下載對應的檔案：

- Windows x64：`CasterWall_<版本>_x64-setup.exe`。執行後從開始功能表開啟 CasterWall。電腦沒有 WebView2 時，安裝程式會連網下載。
- macOS（Apple Silicon）：`CasterWall_<版本>_aarch64.dmg`。開啟後把 CasterWall 拖到「應用程式」。

版本裡的其他檔案是給程式內更新用的，不需要下載。

### 第一次開啟

程式目前還沒有正式簽章或公證，第一次開啟時系統可能會跳出警告。

- macOS：主程式使用臨時簽章，未經 Apple 公證，macOS 可能阻擋開啟。先開啟一次 CasterWall，再到「系統設定 → 隱私權與安全性」，按「強制打開」。
- Windows：執行安裝檔時若出現 SmartScreen 警告，按「其他資訊」，再按「仍要執行」。

這個步驟只需要做一次。

## 更新

CasterWall 會從這個儲存庫自動檢查更新。啟動時和之後每 30 分鐘檢查一次，經你確認後才安裝。也可以到「設定 → 關於」手動檢查。

## 外掛

額外功能以外掛提供。官方外掛可以在程式的「設定 → 外掛」安裝和更新，也可以到[外掛頁面](https://casterwall.hannya.studio/plugins)下載。

每個外掛各自發布，標籤格式是 `plugin-<id>-<版本>`。

## 網站

[casterwall.hannya.studio](https://casterwall.hannya.studio)

## 贊助

CasterWall 免費提供，靠贊助支持開發。如果它對你有幫助，歡迎[贊助開發](https://casterwall.hannya.studio/sponsor)。

## 意見回饋與支援

有問題、想回報錯誤或有建議，請寄信到 support@hannya.studio。
