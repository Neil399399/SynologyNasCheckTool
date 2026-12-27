#!/usr/bin/env python3
"""唯讀測試：讀取一台 Synology NAS 的 Hyper Backup 與 ABB 備份狀態。

只用 Python 標準函式庫（3.8 以上）。用到的是 DSM 內部 API，非官方文件所載，
所以每個狀態都同時印出原始代碼，供人工與 DSM 畫面比對。
"""
from __future__ import annotations

import argparse
import getpass
import http.client
import ipaddress
import json
import os
import re
import socket
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

# 只有這份清單裡的呼叫送得出去。login / logout 只建立與結束連線階段。
READ_ONLY_CALLS = {
    ("SYNO.API.Info", "query"),
    ("SYNO.API.Auth", "login"),
    ("SYNO.API.Auth", "logout"),
    ("SYNO.Backup.Task", "list"),
    ("SYNO.Backup.Task", "status"),
    ("SYNO.ActiveBackup.Task", "list"),
    ("SYNO.ActiveBackup.Log", "list_result"),
    ("SYNO.ActiveBackup.Log", "list_result_detail"),
    ("SYNO.ActiveBackup.Overview", "list_device_transfer_size"),
}

COMMON_ERRORS = {
    102: "API 不存在", 103: "方法不存在", 104: "不支援此版本",
    105: "權限不足", 106: "連線階段逾時", 107: "重複登入而中斷",
    119: "連線階段無效",
}
LOGIN_ERRORS = {
    400: "帳號或密碼錯誤", 401: "帳號已停用", 402: "權限不足",
    403: "需要兩步驟驗證碼", 404: "兩步驟驗證碼錯誤",
    406: "此帳號必須啟用兩步驟驗證", 407: "來源 IP 已被 NAS 封鎖",
    408: "密碼已過期", 409: "密碼已過期", 410: "必須先變更密碼",
}

# 對照來源：Hyper Backup 介面程式 util.js 的判斷順序（社群整理），尚未在本專案的 NAS 驗證。
HB_BAD_STATES = {
    "unauth": "異常（目的地未授權）",
    "endofservice": "異常（服務已終止）",
    "broken": "異常（目的地損毀）",
    "restore_only": "異常（僅能還原）",
}
HB_RESULTS = {
    "done": "成功", "success": "成功", "partial": "部分成功",
    "failed": "失敗", "cancel": "已取消", "suspend": "已暫停",
    "none": "從未執行", "backingup": "備份中", "resuming": "繼續備份中",
    "cksum_failed": "失敗（校驗錯誤）", "dest_missing": "失敗（找不到目的地）",
    "version_delete_failed": "失敗（刪除版本失敗）",
}
HB_FIELDS_BASIC = ["last_bkp_time", "next_bkp_time", "last_bkp_result",
                   "is_modified", "last_bkp_progress"]
HB_FIELDS = HB_FIELDS_BASIC + ["last_bkp_end_time", "last_bkp_success_time",
                               "last_bkp_error", "last_bkp_error_code"]

# 對照來源：synology-api 0.9.6 的 core_active_backup.py。
ABB_SUCCESS = 2
ABB_RESULTS = {2: "成功", 3: "部分成功", 4: "失敗", 5: "已取消", 6: "沒有備份"}
ABB_TYPES = {1: "虛擬機", 2: "PC", 3: "實體伺服器", 4: "檔案伺服器", 5: "NAS"}
ABB_LOG_LEVELS = {0: "錯誤", 1: "警告", 2: "資訊"}
ABB_ACTION_BACKUP = 1
PAGE_SIZE = 200
MAX_PAGES = 50

SECRET_KEY = re.compile(
    r"token|passw|secret|uuid|unikey|dsm_unique|login_user|user_?name|account|access_key|host_ip|^_?sid$", re.I)
TAILSCALE = ipaddress.ip_network("100.64.0.0/10")


class ProbeError(Exception):
    """讀取失敗，訊息可直接給使用者看。"""


class ApiError(ProbeError):
    def __init__(self, api, method, code):
        table = LOGIN_ERRORS if method == "login" else {}
        reason = table.get(code) or COMMON_ERRORS.get(code, "未知原因")
        super().__init__(f"{api} {method} 失敗：{reason}（代碼 {code}）")
        self.code = code


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class DsmClient:
    def __init__(self, base_url, context=None, timeout=30):
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout
        self.apis = {}
        self.sid = None
        self.token = None
        # 不走系統代理，也不跟隨轉址，避免帳密送到 NAS 以外的主機。
        self._opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({}), NoRedirect(),
            urllib.request.HTTPSHandler(context=context))

    def _post(self, path, params):
        headers = {"X-SYNO-TOKEN": self.token} if self.token else {}
        request = urllib.request.Request(
            f"{self.base_url}/webapi/{path}",
            data=urllib.parse.urlencode(params).encode(), headers=headers)
        try:
            with self._opener.open(request, timeout=self.timeout) as response:
                body = json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            raise ProbeError(f"NAS 回應 HTTP {exc.code}，請確認位址與連接埠") from exc
        except urllib.error.URLError as exc:
            if isinstance(exc.reason, ssl.SSLCertVerificationError):
                raise ProbeError(
                    "憑證驗證失敗。自簽憑證請用 --ca-file 指定，"
                    "或在信任的內網加上 --insecure") from exc
            raise ProbeError(f"連不到 NAS：{exc.reason}") from exc
        except (OSError, http.client.HTTPException) as exc:
            raise ProbeError(f"連不到 NAS：{exc}") from exc
        except ValueError as exc:
            raise ProbeError("回應不是 JSON，這個位址可能不是 DSM") from exc
        if not isinstance(body, dict):
            raise ProbeError("回應格式不符，這個位址可能不是 DSM")
        return body

    def _request(self, path, api, method, version, params):
        if (api, method) not in READ_ONLY_CALLS:
            raise ProbeError(f"已阻擋不在唯讀清單的呼叫：{api} {method}")
        body = self._post(path, {"api": api, "method": method, "version": version, **params})
        if not body.get("success"):
            raise ApiError(api, method, (body.get("error") or {}).get("code"))
        return body.get("data") or {}

    def discover(self):
        self.apis = self._request("query.cgi", "SYNO.API.Info", "query", 1, {"query": "all"})

    def has(self, api):
        return api in self.apis

    def login(self, user, password, otp=None):
        info = self.apis.get("SYNO.API.Auth")
        if not info:
            raise ProbeError("找不到登入 API，這個位址可能不是 DSM")
        params = {"account": user, "passwd": password, "session": "BackupProbe",
                  "format": "sid", "enable_syno_token": "yes"}
        if otp:
            params["otp_code"] = otp
        data = self._request(info["path"], "SYNO.API.Auth", "login",
                             min(int(info["maxVersion"]), 6), params)
        self.sid = data.get("sid")
        self.token = data.get("synotoken")
        if not self.sid:
            raise ProbeError("登入後沒有取得連線階段")

    def call(self, api, method, **params):
        info = self.apis.get(api)
        if not info:
            raise ProbeError(f"NAS 沒有提供 {api}")
        encoded = {key: json.dumps(value) for key, value in params.items()}
        encoded["_sid"] = self.sid
        return self._request(info["path"], api, method, int(info["minVersion"]), encoded)

    def logout(self):
        if self.sid:
            info = self.apis["SYNO.API.Auth"]
            self._request(info["path"], "SYNO.API.Auth", "logout",
                          min(int(info["maxVersion"]), 6),
                          {"session": "BackupProbe", "_sid": self.sid})
            self.sid = None


def hyper_backup_label(status):
    """依 state、status、last_bkp_result 的順序判讀；沒見過的值一律標未知。"""
    state = status.get("state")
    activity = status.get("status")
    result = status.get("last_bkp_result")
    if state in HB_BAD_STATES:
        return HB_BAD_STATES[state]
    if state == "error_detect":
        return "檢查備份完整性中"
    if state != "backupable":
        return "未知"
    if activity not in (None, "", "none"):
        return "執行中"
    if status.get("is_modified"):
        return "未知（設定已變更）"
    return HB_RESULTS.get(result, "未知")


def probe_hyper_backup(client):
    tasks = []
    listing = client.call("SYNO.Backup.Task", "list")
    for task in listing.get("task_list") or []:
        entry = {"task": task, "status": None, "error": None}
        try:
            query = {"task_id": task["task_id"], "blOnline": False}
            try:
                entry["status"] = client.call(
                    "SYNO.Backup.Task", "status", additional=HB_FIELDS, **query)
            except ApiError:
                # 較舊的版本可能不接受新欄位。
                entry["status"] = client.call(
                    "SYNO.Backup.Task", "status", additional=HB_FIELDS_BASIC, **query)
            entry["label"] = hyper_backup_label(entry["status"])
        except ProbeError as exc:
            entry["error"] = str(exc)
        tasks.append(entry)
    return {"tasks": tasks}


def fetch_abb_results(client, since):
    """回傳 (期間內的執行紀錄, 是否讀完)。"""
    results = {}
    for page in range(MAX_PAGES):
        data = client.call("SYNO.ActiveBackup.Log", "list_result", offset=page * PAGE_SIZE,
                           limit=PAGE_SIZE, filter={"from_timestamp": since})
        rows = data.get("results") or []
        before = len(results)
        results.update((row["result_id"], row) for row in rows)
        if len(rows) < PAGE_SIZE:
            return list(results.values()), True
        if len(results) == before:
            break
    return list(results.values()), False


def newest(rows):
    return max(rows, key=lambda row: row.get("time_end") or row.get("time_start") or 0,
               default=None)


def newest_success(rows):
    return newest([row for row in rows if row.get("status") == ABB_SUCCESS])


def probe_abb(client, days):
    now = int(time.time())
    since = now - days * 86400
    report = {"days": days, "tasks": [], "warnings": [], "history_complete": False}
    listing = client.call("SYNO.ActiveBackup.Task", "list", load_status=True,
                          load_result=True, load_devices=True, load_versions=False, filter={})

    results = []
    try:
        results, report["history_complete"] = fetch_abb_results(client, since)
        if not report["history_complete"]:
            report["warnings"].append("執行紀錄沒有讀完，上次成功時間可能不準")
    except ProbeError as exc:
        report["warnings"].append(f"讀不到執行紀錄：{exc}")

    transfers = {}
    try:
        overview = client.call("SYNO.ActiveBackup.Overview", "list_device_transfer_size",
                               time_start=since, time_end=now)
        for item in overview.get("device_list") or []:
            device_id = (item.get("device") or {}).get("device_id")
            transfers[device_id] = item.get("transfer_list") or []
    except ProbeError as exc:
        report["warnings"].append(f"讀不到各裝置結果：{exc}")

    for task in listing.get("tasks") or []:
        runs = [row for row in results if row.get("task_id") == task.get("task_id")
                and row.get("job_action") == ABB_ACTION_BACKUP]
        last = task.get("last_result") or newest(runs)
        run_ids = {row["result_id"] for row in runs}
        if last:
            run_ids.add(last.get("result_id"))
        entry = {"task": task, "last_result": last, "last_success": newest_success(runs),
                 "devices": [], "details": []}
        for device in task.get("devices") or []:
            # 同一台裝置可能屬於多個工作，只取這個工作的紀錄。
            rows = [row for row in transfers.get(device.get("device_id"), [])
                    if row.get("result_id") in run_ids]
            entry["devices"].append({"device": device, "last": newest(rows),
                                     "last_success": newest_success(rows)})
        if last and last.get("status") != ABB_SUCCESS:
            try:
                entry["details"] = client.call(
                    "SYNO.ActiveBackup.Log", "list_result_detail",
                    result_id=last["result_id"], limit=500).get("result_detail_list") or []
            except ProbeError as exc:
                report["warnings"].append(f"{task.get('task_name')}：讀不到錯誤明細：{exc}")
        report["tasks"].append(entry)
    return report


def redact(value):
    if isinstance(value, dict):
        return {key: "***" if SECRET_KEY.search(str(key)) and item not in (None, "")
                else redact(item) for key, item in value.items()}
    if isinstance(value, list):
        return [redact(item) for item in value]
    return value


def format_time(epoch):
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(epoch)) if epoch else "無"


def abb_label(row):
    if not row:
        return "沒有紀錄"
    code = row.get("status")
    return f"{ABB_RESULTS.get(code, '未知')}（代碼 {code}）"


def print_hyper_backup(report):
    print(f"\n【Hyper Backup】{len(report['tasks'])} 個工作")
    for entry in report["tasks"]:
        task, status = entry["task"], entry["status"]
        print(f"\n- {task.get('name')}")
        if entry["error"]:
            print(f"    讀取失敗：{entry['error']}")
            continue
        print(f"    判讀：{entry['label']}")
        print("    原始代碼：state={} status={} result={} error={}".format(
            status.get("state"), status.get("status"), status.get("last_bkp_result"),
            status.get("last_bkp_error") or status.get("last_bkp_error_code")))
        print("    上次成功：{}（NAS 當地時間）".format(
            status.get("last_bkp_success_time") or "NAS 未提供"))
        print("    上次結束：{}　下次執行：{}".format(
            status.get("last_bkp_end_time") or status.get("last_bkp_time") or "無",
            status.get("next_bkp_time") or "無排程"))


def print_abb(report):
    print(f"\n【Active Backup for Business】{len(report['tasks'])} 個工作")
    for warning in report["warnings"]:
        print(f"  注意：{warning}")
    missing = (f"近 {report['days']} 天內沒有" if report["history_complete"] else "無法確認")
    for entry in report["tasks"]:
        task, last = entry["task"], entry["last_result"]
        kind = ABB_TYPES.get(task.get("backup_type"), f"類型 {task.get('backup_type')}")
        print(f"\n- {task.get('task_name')}（{kind}）")
        print(f"    上次結果：{abb_label(last)}　結束：{format_time((last or {}).get('time_end'))}")
        success = entry["last_success"]
        print(f"    上次成功：{format_time(success['time_end']) if success else missing}")
        for item in entry["devices"]:
            ok = item["last_success"]
            print("    裝置 {}：{}　上次成功：{}".format(
                item["device"].get("host_name"), abb_label(item["last"]),
                format_time(ok["time_end"]) if ok else missing))
        problems = [row for row in entry["details"] if row.get("log_level") in (0, 1)]
        for row in problems[:10]:
            extra = redact(row.get("other_params") or {})
            print("    {}：log_type={} error_code={} {}".format(
                ABB_LOG_LEVELS[row["log_level"]], row.get("log_type"), row.get("error_code"),
                json.dumps(extra, ensure_ascii=False)))
        if len(problems) > 10:
            print(f"    另有 {len(problems) - 10} 筆，見 --json 輸出")


def require_private(host, port):
    try:
        infos = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
    except (OSError, UnicodeError) as exc:
        raise ProbeError(f"無法解析主機名稱 {host}：{exc}") from exc
    for info in infos:
        address = ipaddress.ip_address(info[4][0].split("%")[0])
        if not (address.is_private or (address.version == 4 and address in TAILSCALE)):
            raise ProbeError(f"{host} 解析到公網位址 {address}，已停止。請改用內網或 VPN 位址")


def run(client, user, password, otp, days):
    """回傳 (報告, 是否全部讀取成功)。"""
    client.discover()
    client.login(user, password, otp)
    report, ok = {}, True
    try:
        for key, title, api, probe, show in (
            ("hyper_backup", "Hyper Backup", "SYNO.Backup.Task",
             lambda: probe_hyper_backup(client), print_hyper_backup),
            ("active_backup", "Active Backup for Business", "SYNO.ActiveBackup.Task",
             lambda: probe_abb(client, days), print_abb),
        ):
            if not client.has(api):
                print(f"\n【{title}】這台 NAS 沒有提供 API，可能未安裝或未啟動")
                report[key], ok = None, False
                continue
            try:
                report[key] = probe()
            except ProbeError as exc:
                print(f"\n【{title}】讀取失敗：{exc}")
                report[key], ok = {"error": str(exc)}, False
                continue
            show(report[key])
            if report[key].get("warnings") or any(t.get("error") for t in report[key]["tasks"]):
                ok = False
    finally:
        try:
            client.logout()
        except ProbeError as exc:
            print(f"\n登出失敗（不影響結果）：{exc}", file=sys.stderr)
    return report, ok


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="唯讀測試 NAS 備份狀態。密碼由 NAS_PASSWORD 環境變數或執行時輸入取得。")
    parser.add_argument("--host", default=os.environ.get("NAS_HOST"), help="NAS 內網位址")
    parser.add_argument("--port", type=int, default=5001, help="DSM HTTPS 連接埠（預設 5001）")
    parser.add_argument("--user", default=os.environ.get("NAS_USER"), help="DSM 帳號")
    parser.add_argument("--otp", action="store_true", help="帳號有兩步驟驗證時，執行時詢問驗證碼")
    parser.add_argument("--days", type=int, default=90, help="ABB 紀錄往回查幾天（預設 90）")
    parser.add_argument("--json", metavar="檔案", help="另存原始回應（已遮蔽密碼、權杖、IP）")
    tls = parser.add_mutually_exclusive_group()
    tls.add_argument("--ca-file", help="自簽憑證或私有 CA 的 PEM 檔")
    tls.add_argument("--insecure", action="store_true", help="不驗證憑證，只在信任的內網使用")
    args = parser.parse_args(argv)
    if not args.host or not args.user:
        parser.error("請提供 --host 與 --user，或設定 NAS_HOST 與 NAS_USER")
    if args.days < 1:
        parser.error("--days 必須大於 0")
    return args


def main(argv=None):
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(errors="replace")
    args = parse_args(argv)
    try:
        require_private(args.host, args.port)
        try:
            context = ssl.create_default_context(cafile=args.ca_file)
        except OSError as exc:
            raise ProbeError(f"無法讀取憑證檔 {args.ca_file}：{exc}") from exc
        if args.insecure:
            context.check_hostname = False
            context.verify_mode = ssl.CERT_NONE
            print("注意：未驗證 NAS 憑證", file=sys.stderr)
        password = os.environ.get("NAS_PASSWORD") or getpass.getpass("DSM 密碼：")
        otp = input("兩步驟驗證碼：").strip() if args.otp else None
        host = f"[{args.host}]" if ":" in args.host else args.host
        client = DsmClient(f"https://{host}:{args.port}", context)
        report, ok = run(client, args.user, password, otp, args.days)
    except ProbeError as exc:
        print(f"錯誤：{exc}", file=sys.stderr)
        return 2
    if args.json:
        try:
            with open(args.json, "w", encoding="utf-8") as handle:
                json.dump(redact(report), handle, ensure_ascii=False, indent=2)
        except OSError as exc:
            print(f"錯誤：無法寫入 {args.json}：{exc}", file=sys.stderr)
            return 1
        print(f"\n原始回應已存到 {args.json}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
