# 架構決策紀錄（ADR）

這裡記錄重要的架構決策：當時的背景、決定了什麼、考慮過哪些替代方案、要付出什麼代價。格式依照 [MADR](https://adr.github.io/madr/)。

新增決策時複製 [0000-template.md](0000-template.md)，用下一個編號。決策改變時不要改寫舊的 ADR，而是寫一份新的，並把舊的狀態改成「已被 ADR NNNN 取代」。

| 編號 | 決策 | 狀態 |
| --- | --- | --- |
| [0001](0001-local-first.md) | 本機優先：資料與運算都留在使用者的電腦 | 已接受 |
| [0002](0002-tauri-2.md) | 桌面主程式使用 Tauri 2 | 已接受 |
| [0003](0003-friction-not-lockdown.md) | 增加摩擦而不是無法關閉；解鎖分三級，預設寬鬆 | 已接受 |
| [0004](0004-declarative-net-request.md) | 網站封鎖使用 declarativeNetRequest | 已接受 |
| [0005](0005-user-level-interception.md) | 以一般權限攔截程式，包括啟動器；不用驅動程式或 IFEO | 已接受 |
| [0006](0006-service-library-and-profiles.md) | 服務庫加設定檔勾選 | 已接受 |
| [0007](0007-state-machine-single-time-source.md) | 狀態機是唯一的時間來源 | 已接受 |
| [0008](0008-ai-wait-button-state-same-window.md) | AI 等待只看按鈕狀態，等待分頁開在同一視窗 | 提議中 |
| [0009](0009-discord-bot-notifications.md) | 手機提醒使用自建 Discord Bot；ntfy 列為之後的選項 | 已接受 |
| [0010](0010-spotify-links-and-media-session.md) | Spotify 連結加 Windows 媒體工作階段 API | 提議中 |
| [0011](0011-custom-desktop-widget.md) | 桌面小工具自己做 | 提議中 |
| [0012](0012-rule-based-scheduling.md) | 排程預設規則式，LLM 選配 | 提議中 |
| [0013](0013-code-signing-and-update-keys.md) | 程式碼簽章、獨立更新金鑰、私鑰不落地 | 提議中 |
| [0014](0014-camera-detection-experimental.md) | 鏡頭偵測是實驗性功能，以獨立行程執行 | 提議中 |
| [0016](0016-schedule-proposals-and-user-autonomy.md) | 排程只產生提案，使用者保有決定權；第一版只有規則式引擎 | 已接受 |
| [0017](0017-task-progress.md) | 任務進度＝記到任務的完成輪數＋只能新增的手動調整 | 已接受 |
| [0018](0018-no-fragmented-blocks.md) | 排程不把任務切成碎片：每段最短時間、平均切分、整段優先 | 已接受 |
| [0019](0019-plugin-read-only-state.md) | 外掛只能讀計時狀態：獨立的具名管道，交握後單向推送 | 已接受 |
| [0020](0020-start-the-desktop-sprite.md) | 由本程式啟動桌面小精靈：只啟動它自己的執行檔，結束時請它自行關閉 | 已接受 |
| [0021](0021-protected-time.md) | 保留時間：範圍內至少留下一整段，預設沒有 | 已接受 |
| [0022](0022-uninstall-cleanup.md) | 解除安裝時清掉擴充功能連線，Discord 金鑰跟著「刪除應用程式資料」 | 已接受 |
