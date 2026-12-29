# 參與開發

謝謝你願意幫忙。開始之前請先讀 [docs/SPEC.md](docs/SPEC.md)（功能規格）和 [docs/adr/](docs/adr/)（架構決策與理由）。

## 開發環境

所有依賴都裝在專案內，不裝到系統。步驟見 [README](README.md#開發環境專案內虛擬環境)：

```powershell
.\scripts\setup.ps1          # 第一次：下載 Node.js、gitleaks、cargo-deny 與 cargo-about（驗證 SHA-256）、安裝 npm 依賴、啟用 git hook
. .\scripts\activate.ps1     # 每次開新終端機
```

## 工作流程

1. `main` 受保護，不直接 push。從 `main` 開分支，命名如 `feat/weekly-export`、`fix/break-toast`、`chore/ci`。
2. 小 commit：一個 commit 做一件事，幾百行以內，方便退版。
3. Commit 訊息用 [Conventional Commits](https://www.conventionalcommits.org/zh-hant/)：`feat(timer): …`、`fix(blocking): …`、`docs(adr): …`、`chore(ci): …`。
4. 開 PR，填好 PR 範本的檢查清單；CI 全部通過、經過審查後以 **squash merge** 合併，PR 標題就是合併後的 commit 訊息，所以也要符合 Conventional Commits。

## 提交前的檢查

pre-commit hook 會自動檢查格式並用 gitleaks 掃描暫存的內容。CI 會再跑完整的檢查，本機可以先跑：

```powershell
npm run lint                 # eslint
npm run format:check         # prettier（npm run format 會直接修正）
npm run typecheck
npm test
cd app\src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

## 完成的定義

每個 PR 都要符合：

- [ ] 程式碼完成，CI 全部通過
- [ ] 新增或更新測試
- [ ] 如有行為變更，已更新 docs/SPEC.md
- [ ] 如有架構決策，已新增或更新 ADR
- [ ] 已更新 CHANGELOG
- [ ] 未新增不必要的權限、網路連線或相依套件

## 新增相依套件

盡量不加。真的需要時，在 PR 說明裡寫：

- 用途：為什麼需要它
- 替代方案：自己寫、標準函式庫、其他套件，以及為什麼不選
- 它帶進來的間接相依套件數量與授權

Lockfile（`package-lock.json`、`app/src-tauri/Cargo.lock`）要一起 commit。

## 不能違反的規則

- 以一般使用者權限執行，不要求系統管理員權限。
- 不使用：核心驅動程式、DLL 注入或 API 掛鉤、IFEO、看門狗互相重啟、隱藏行程、修改 hosts 檔、本機 TLS 中間人 Proxy、PyInstaller 打包。
- 系統程式與本程式自身不可被列入任何封鎖或限制。
- 隱私預設不同意：相機、所有連網功能、閒置偵測、程式監控、瀏覽器擴充功能，都要先說明並取得同意才啟用。
- 密鑰（API 金鑰、Bot 金鑰）只存在 Windows 認證管理員，不寫入設定檔、資料庫、程式碼或 log。
- 使用者輸入與匯入的內容一律以 `textContent` 顯示，不以 HTML 渲染。
- 封鎖機制要通用，不為特定遊戲或網站寫專屬邏輯；範本中的網域與程式辨識資訊必須查證後才寫入。
- 介面上不出現 F3、F4 這類內部功能編號。

## 回報問題

一般問題用 Issue 範本回報；安全問題請照 [SECURITY.md](SECURITY.md) 私下回報。
