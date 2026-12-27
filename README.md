# SynologyNasCheckTool

Check Synology Nas Status and backup in one web

目標是在一個網頁集中查看多台 Synology NAS 的備份狀況（Hyper Backup 與 Active Backup for Business）。
後端使用 Rust。目前只有第一步：確認 DSM 讀得到資料的唯讀測試程式 `probe`，之後的 server 會沿用同一套讀取模組。

## 唯讀測試程式

需要 [Rust](https://rustup.rs) 目前的穩定版。在連得到 NAS 內網或 VPN 的電腦上執行：

```
cargo run --bin probe -- --host 192.168.1.10 --user 帳號 --json probe-nas1.json
```

執行時會詢問密碼。也可以改用環境變數 `NAS_HOST`、`NAS_USER`、`NAS_PASSWORD`。

- **帳號**：Hyper Backup 的 API 只回應 administrators 群組。建議另建專用帳號，並拒絕它存取所有共用資料夾。
- **兩步驟驗證**：帳號有啟用時加上 `--otp`。
- **自簽憑證**：用 `--ca-file nas.pem` 指定憑證；在信任的內網也可以改用 `--insecure` 略過驗證。
- **ABB 紀錄**：預設往回查 90 天，可用 `--days` 調整。

程式只送出 `src/dsm.rs` 中 `READ_ONLY_CALLS` 清單裡的查詢，另外只有登入與登出，DSM 會留下登入紀錄。
解析到公網位址時會直接停止。密碼錯誤不會重試，避免觸發 NAS 的自動封鎖。

`--json` 會遮蔽密碼、權杖、帳號與裝置 IP，但保留工作與裝置名稱，分享前請先看過。

結束代碼：`0` 全部讀到，`1` 有部分讀不到，`2` 參數、連線或登入失敗。

## 與 DSM 畫面比對

狀態代碼來自社群整理，不是官方文件，所以要逐項比對：

1. 每個工作的「判讀」或「上次結果」，是否與 DSM 顯示相同。
2. 「上次成功」時間是否相同。Hyper Backup 顯示 NAS 當地時間，ABB 顯示執行程式那台電腦的時區。
3. ABB 每台裝置的結果，是否與工作詳細資料相同，尤其是失敗與部分成功。
4. 出現「未知」時，記下原始代碼與 DSM 當時顯示的文字。

## 測試

```
cargo test
```
