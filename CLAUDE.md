# CLAUDE.md

給在這個 repo 工作的 Claude 的規則。完整規格見 [docs/SPEC.md](docs/SPEC.md)。

## 環境

- 所有依賴都裝在專案內，不裝到系統：先執行 `. .\scripts\activate.ps1`（Node 在 `.tools/node`，`CARGO_HOME` 在 `.tools/cargo`）。不用 winget、全域 npm 或 `cargo install` 到使用者目錄。
- 已在系統上的只有 rustup 與 MSVC Build Tools。
- repo 使用 SHA-256 物件格式。

## 工作方式

- `main` 受保護，不直接 push。每段工作從 `main` 開 feature branch（`feat/…`、`fix/…`、`chore/…`），完成後開 PR，CI 通過後由使用者以 squash merge 合併。
- Commit 訊息與 PR 標題用 Conventional Commits（`feat(timer): …`、`fix(blocking): …`）。
- 小 commit：每完成一個功能或段落就在本機 commit，一次控制在幾百行以內，方便退版。等使用者自己測試、確認沒問題後才 push 分支並開 PR。
- 每一段開始前，先說明打算做什麼，等使用者同意再動手。
- 遇到需求不明確或需要取捨的地方，先停下來問，不要自行決定。
- 每個 commit 附測試；提交前跑 `npm run lint`、`npm run format:check`、`npm run typecheck`、`npm test`、`cargo fmt`、`cargo clippy --all-targets -- -D warnings`、`cargo test --lib`。pre-commit hook 會再檢查格式並跑 gitleaks。
- 新增相依套件時，在 PR 說明寫用途與替代方案；lockfile 一起 commit。
- 架構決策寫成 ADR（`docs/adr/`，MADR 格式，從 `0000-template.md` 複製）。
- 介面上不出現 F3、F4 這類內部編號。

## 完成的定義

每個 PR 合併前都要符合：

- [ ] 程式碼完成，CI 全部通過
- [ ] 新增或更新測試
- [ ] 如有行為變更，已更新 docs/SPEC.md
- [ ] 如有架構決策，已新增或更新 ADR
- [ ] 已更新 CHANGELOG
- [ ] 未新增不必要的權限、網路連線或相依套件

## 安全與隱私（不可違反）

- 一般使用者權限執行，不要求系統管理員權限。
- 不使用：核心驅動程式、DLL 注入或 API 掛鉤、IFEO、看門狗互相重啟、隱藏行程、修改 hosts 檔、本機 TLS 中間人 Proxy、PyInstaller 打包。
- 系統程式與本程式自身不可被列入任何封鎖或限制。
- 隱私預設不同意：相機、所有連網功能、閒置偵測、程式監控、瀏覽器擴充功能，都要先說明並取得同意才啟用；未同意時該功能停用。
- 密鑰（API 金鑰、Bot 金鑰、Webhook URL）只存在 Windows 認證管理員，不寫入設定檔、資料庫、程式碼或 log。
- 使用者輸入與匯入的內容一律以 `textContent` 顯示，不以 HTML 渲染。
- 封鎖機制要通用：不為特定遊戲或網站寫專屬邏輯，原神等只是範本資料。範本中的網域與程式辨識資訊必須查證後才寫入。
