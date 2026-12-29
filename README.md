# Study-assistant

免費、開源、完全在本機運作的 Windows 專注工具：番茄鐘、專注時段封鎖程式與網站、行事曆與讀書排程。
完整規格見 [docs/SPEC.md](docs/SPEC.md)，重要的架構決策與理由見 [docs/adr/](docs/adr/)。

## 目前狀態

**測試版（0.1.0-beta），給自己和少數朋友試用。** 已有的功能包括：
- 計時與專注設定檔；
- 程式與網站封鎖、開放時段；
- 快捷鍵、離開狀態、週統計；
- 行事曆、讀書排程。

詳見 [CHANGELOG](CHANGELOG.md)。安裝檔沒有程式碼簽章，也沒有自動更新。

只支援 Windows 10／11（x64）。

## 下載與安裝

到 [Releases](https://github.com/Shi9870/Study-assistant/releases) 下載安裝檔與擴充功能，核對 SHA-256 後再安裝。

- [安裝與使用說明](docs/安裝與使用.md)：下載、安裝、擴充功能、升級、解除安裝，以及選用的檔案核對。
- [隱私說明](docs/隱私說明.md)：資料存在哪裡、哪些功能要先同意、什麼時候會連網。

## 專案結構

```
app/                Tauri 2 桌面主程式（Rust + Vite/TypeScript）
  src/              介面
  src-tauri/        Rust 端（狀態機、程式封鎖、Native Messaging host）
extension/          瀏覽器擴充功能（Manifest V3, TypeScript）
  public/           manifest.json、靜態頁面
  src/              service worker、內容腳本
docs/               規格文件（SPEC.md）
  adr/              架構決策紀錄（ADR）
scripts/            專案內虛擬環境（setup / activate）
.githooks/          pre-commit hook（格式檢查與 gitleaks）
.github/            CI、Dependabot、Issue 與 PR 範本
```

## 開發環境（專案內虛擬環境）

所有 Node.js 執行檔、npm 套件與 Cargo crate 都放在 repo 內的 `.tools/` 與 `node_modules/`（已 gitignore），不安裝到系統。刪掉這兩個資料夾就等於移除環境。

| 項目 | 位置 |
| --- | --- |
| Node.js（版本鎖定在 `.node-version`） | `.tools/node` |
| npm 快取、`npm i -g` 目標 | `.tools/npm-cache`、`.tools/npm-global` |
| Cargo registry、`cargo install` | `.tools/cargo`（`CARGO_HOME`） |
| Rust 編譯輸出 | `app/src-tauri/target` |

### 系統層級的前置需求（無法放進專案）

- [rustup](https://rustup.rs/) 與 stable MSVC 工具鏈（`rust-toolchain.toml` 會自動選用）
- Visual Studio Build Tools，勾選「使用 C++ 的桌面開發」
- WebView2 Runtime（Windows 11 內建）

### 第一次設定

```powershell
.\scripts\setup.ps1          # 下載 Node.js、gitleaks、cargo-deny 與 cargo-about（驗證 SHA-256）、安裝 npm 依賴、啟用 git hook
```

### 每次開發

```powershell
. .\scripts\activate.ps1     # 啟用環境，提示字元前會出現 (study)
npm run dev                  # 啟動 Tauri 主程式（開發模式）
npm run ext:build            # 建置擴充功能到 extension/build/
npm run typecheck            # 型別檢查
npm test                     # 前端與擴充功能的測試
npm run lint                 # eslint
npm run format:check         # prettier
deactivate                   # 離開環境
```

### 建置

```powershell
. .\scripts\activate.ps1
npm run build                # 建置擴充功能與桌面程式（不打包安裝檔，執行檔在 app/src-tauri/target/release/）
npm run build:installer      # 另外打包安裝檔，給自己測試用
```

本機打包的安裝檔在 `app/src-tauri/target/release/bundle/nsis/`，只給自己測試。打包用的 NSIS 會下載到 `app/src-tauri/target/.tauri/`，不放到專案外（`tauri.conf.json` 的 `bundle.useLocalToolsDir`）。要給別人的版本，由推送版本標籤時的發布流程（`.github/workflows/release.yml`）在 GitHub Actions 建置，`SHA256SUMS.txt` 也在那裡產生。

參與開發的流程與規則見 [CONTRIBUTING.md](CONTRIBUTING.md)。

在 VS Code 開這個資料夾時，新開的終端機會自動啟用環境（見 `.vscode/settings.json`）。

### 載入擴充功能

Chrome／Edge →「擴充功能」→ 開啟開發人員模式 →「載入未封裝項目」→ 選 `extension/build/`。

擴充功能的 ID 由 manifest 的 `key` 固定為 `jcijflkamabmflejppadihfbikhmecie`，桌面程式只接受這個 ID 連線。

啟用網站封鎖：

1. `npm run ext:build`，在 Chrome 載入 `extension/build/`。
2. 執行桌面程式，到 ⚙ 設定 → 隱私權限，打開「Chrome 擴充功能連線」並同意。這會在 `HKCU\Software\Google\Chrome\NativeMessagingHosts` 登記桌面程式；關閉開關會移除登記。
3. 擴充功能約 30 秒內會連上（或在 `chrome://extensions` 重新載入擴充功能讓它立刻連線）。桌面程式沒在執行時，擴充功能不封鎖任何網站。

### 手機提醒（Discord）

「離開一下」的時間到了，由你自己建立的 Discord Bot 私訊你；在手機上按訊息上的 ⏩ 可以延長 5 分鐘（每次離開最多 2 次）。預設關閉。

1. 到 [Discord Developer Portal](https://discord.com/developers/applications) 按「New Application」，取個名字。
2. 左邊選「Bot」，按「Reset Token」並複製。
3. 左邊選「OAuth2」，在 URL Generator 勾「bot」，用產生的網址把 Bot 加進一個你自己的伺服器（沒有的話先建一個只有你的伺服器）。Bot 要跟你在同一個伺服器才能私訊你。
4. 在 Discord 的「設定 → 進階」打開「開發者模式」，在自己的頭像上按右鍵選「複製使用者 ID」。
5. 桌面程式的 ⚙ 設定 → 隱私權限，打開「手機提醒（Discord）」並同意；在下面的「手機提醒（Discord）」貼上 Bot 金鑰與使用者 ID，各按一次儲存。
6. 按「送出測試訊息」，手機收到就完成了。

Bot 金鑰只存在 Windows 認證管理員（`控制台 → 認證管理員 → Windows 認證` 裡的 `StudyAssistant/discord-bot`），不會寫進設定檔，也不會再顯示在畫面上。只在時間到之後和按「送出測試訊息」時連線到 `discord.com`。

### 快捷鍵

- `Ctrl+Alt+F`「下一步」：待機或休息結束時開始專注、專注中暫停、暫停時繼續、離開中「我回來了」；休息中不動作。
- `Ctrl+Alt+A`「離開一下」：直接開始上廁所 10 分鐘。
- 主視窗在最前面時，單按組合裡的主要按鍵也可以（預設 `F`、`A`）。
- ⚙ 設定 →「快捷鍵」可以關閉、按「更換」換成別的組合（要有 Ctrl 或 Alt，再加字母、數字或 F1–F12），或還原預設。新的組合被其他程式占用時會保留原本的，並說明原因。

### 週統計

- 主視窗右上角 ⚙ 旁的長條圖按鈕：週一到週日每天的專注時間，以及本週的完成輪數、提早結束、攔下程式與解鎖次數；← → 切換前後週。
- 專注時間算實際專注的部分（提早結束的那一輪也算已專注的時間，閒置自動暫停補回的時間不算）。加上這個功能之前的舊紀錄只有輪數、沒有時間。
- 資料只存在本機。

## 安全

發現安全問題請照 [SECURITY.md](SECURITY.md) 私下回報，不要開公開的 Issue。

## 授權

以 [MIT 授權](LICENSE) 發布，著作權人為 Study Assistant contributors：可以自由使用、修改與散布（包括商業用途），只要保留著作權與授權聲明；軟體不附任何擔保。
