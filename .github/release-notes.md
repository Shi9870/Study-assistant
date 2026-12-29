這是測試版，給自己和少數朋友試用。這個版本的所有功能與修正見 [CHANGELOG](https://github.com/Shi9870/Study-assistant/blob/main/CHANGELOG.md)。

第一次使用請先看 [安裝與使用說明](https://github.com/Shi9870/Study-assistant/blob/main/docs/安裝與使用.md)；資料怎麼處理見 [隱私說明](https://github.com/Shi9870/Study-assistant/blob/main/docs/隱私說明.md)。

## 安裝前請先知道

- **安裝檔沒有程式碼簽章。** Windows 的 SmartScreen 可能會擋下來，顯示「Windows 已保護您的電腦」。確認檔案是從這個頁面下載的，再按「其他資訊」→「仍要執行」。
- **沒有自動更新。** 有新版本時，請回到這個 Release 頁面下載新的安裝檔，直接安裝在舊版上。設定與紀錄會保留。
- **只從這個頁面下載。** 其他地方的檔案可能被改過。
- **下載後核對 SHA-256。** 在 PowerShell 執行：

  ```powershell
  Get-FileHash .\Study-Assistant_*_x64-setup.exe -Algorithm SHA256
  ```

  算出來的值要和 `SHA256SUMS.txt` 裡同一個檔名的那一行相同，大小寫不影響。不同的話請不要安裝。

## 檔案

| 檔案 | 用途 |
| --- | --- |
| `Study-Assistant_<版本>_x64-setup.exe` | Windows 10／11（x64）的安裝檔 |
| `Study-Assistant-extension_<版本>.zip` | Chrome／Edge 擴充功能，用來封鎖網站。解壓縮後，在擴充功能頁面開啟開發人員模式，按「載入未封裝項目」選這個資料夾 |
| `THIRD-PARTY-NOTICES.txt` | 程式內含的開放原始碼元件，以及它們的授權全文 |
| `SHA256SUMS.txt` | 上面三個檔案的 SHA-256 |

## 解除安裝

到 Windows 的「設定 → 應用程式」解除安裝 Study Assistant。

- 擴充功能連線的登記和 Discord Bot 金鑰，都會一起刪除。
- 要連紀錄和設定一起刪，請勾選「刪除應用程式資料」。
