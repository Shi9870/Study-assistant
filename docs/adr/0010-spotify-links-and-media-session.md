# 0010 音樂：用 Spotify 連結開啟播放清單，用 Windows 媒體工作階段 API 暫停與繼續

## 狀態

提議中（proposed）。屬於第二階段，尚未實作。

- 日期：2026-12-10
- 相關：SPEC「F11 音樂（Spotify）」

## 背景

使用者希望專注開始時播放指定的播放清單，休息與離開時暫停，回到專注時繼續。最直接的做法是 Spotify Web API，但它有門檻：

- 播放控制的 API 只對 Premium 使用者有效。
- 2026 年 2 月起，開發模式（Development Mode）的 app 擁有者必須有 Premium，每個 Client ID 最多 5 位授權使用者，每位開發者只能有一個 Client ID；要開放給更多人需要申請延伸配額，門檻遠超過這個專案的規模。來源：[Spotify 開發者部落格，2026-02-06](https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security)、[February 2026 Migration Guide](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide)。
- 使用 Web API 還要做 OAuth、保存 refresh token，並連網。

## 決策

- 設定檔可以指定一個播放清單。專注開始時以 Spotify 連結（`spotify:` URI 或 `open.spotify.com` 網址）交給系統開啟，由 Spotify 桌面程式播放。
- 休息、離開時，透過 Windows 的媒體工作階段 API（Global System Media Transport Controls）暫停目前的媒體；回到專注時繼續。
- 不需要 Spotify 帳號授權，不保存任何 Spotify 憑證，也不連 Spotify 的 API。
- Spotify 桌面程式與 open.spotify.com 預設不封鎖。

## 替代方案

### Spotify Web API

- 優點：可以精確控制播放、切歌、讀目前曲目。
- 缺點：需要 Premium；開發模式最多 5 位使用者；要 OAuth 與保存 token；要連網。
- 為什麼不選：免費使用者不能用，而且無法開放給 5 位以上的使用者。

### 模擬媒體鍵

- 優點：最簡單。
- 缺點：只能切換播放／暫停，不知道目前狀態，容易把暫停變成播放。
- 為什麼不選：媒體工作階段 API 能先讀狀態再動作。

## 後果與代價

- 好處：免費帳號也能用；不需要憑證與連網；媒體工作階段對其他播放器也有效。
- 代價：無法確認播放清單是否真的開始播放；Spotify 未安裝或未登入時只能開網頁版。
- 媒體工作階段可能同時有多個來源（瀏覽器、其他播放器），要只控制 Spotify 的工作階段，或在設定中說明行為。
