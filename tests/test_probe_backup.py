import contextlib
import io
import json
import sys
import threading
import time
import unittest
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import probe_backup as probe  # noqa: E402

NOW = int(time.time())
DAY = 86400
APIS = ["SYNO.API.Auth", "SYNO.Backup.Task", "SYNO.ActiveBackup.Task",
        "SYNO.ActiveBackup.Log", "SYNO.ActiveBackup.Overview"]


def result(result_id, status, age_days, action=1):
    return {"result_id": result_id, "task_id": 5, "status": status, "job_action": action,
            "time_start": NOW - age_days * DAY - 60, "time_end": NOW - age_days * DAY}


class FakeNas(ThreadingHTTPServer):
    """依社群文件的回應格式模擬 DSM。"""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.calls = []
        self.apis = list(APIS)
        self.errors = {}
        self.hb_status = {"state": "backupable", "status": "none", "last_bkp_result": "done",
                          "last_bkp_success_time": "2026/12/26 03:10:22"}
        self.reject_new_fields = False
        # 刪除版本（131072）成功不能算備份成功。
        self.results = [result(11, 3, 1), result(10, 2, 2), result(12, 2, 0, action=131072)]

    def reply(self, form):
        api, method = form["api"], form["method"]
        if (api, method) in self.errors:
            return {"success": False, "error": {"code": self.errors[api, method]}}
        if api == "SYNO.API.Info":
            data = {name: {"path": "entry.cgi", "minVersion": 1, "maxVersion": 7}
                    for name in self.apis}
        elif method == "login":
            if form["passwd"] != "right&pass":
                return {"success": False, "error": {"code": 400}}
            data = {"sid": "SID", "synotoken": "TOKEN"}
        elif method == "logout":
            data = {}
        elif form.get("_sid") != "SID":
            return {"success": False, "error": {"code": 119}}
        elif (api, method) == ("SYNO.Backup.Task", "list"):
            data = {"task_list": [{"task_id": 1, "name": "每日備份"}]}
        elif (api, method) == ("SYNO.Backup.Task", "status"):
            if self.reject_new_fields and "last_bkp_success_time" in form["additional"]:
                return {"success": False, "error": {"code": 120}}
            data = self.hb_status
        elif api == "SYNO.ActiveBackup.Task":
            data = {"tasks": [{
                "task_id": 5, "task_name": "辦公室電腦", "backup_type": 2,
                "devices": [{"device_id": 1, "host_name": "PC-A", "host_ip": "192.168.0.9",
                             "agent_token": "abc"},
                            {"device_id": 2, "host_name": "PC-B"}],
                "last_result": self.results[0]}]}
        elif method == "list_result":
            offset, limit = json.loads(form["offset"]), json.loads(form["limit"])
            data = {"results": self.results[offset:offset + limit]}
        elif method == "list_result_detail":
            data = {"result_detail_list": [{"log_level": 0, "log_type": 1104, "error_code": 7,
                                            "other_params": {"device_name": "PC-B"}}]}
        elif method == "list_device_transfer_size":
            other_task = dict(result(99, 2, 0), task_id=6)
            data = {"device_list": [
                {"device": {"device_id": 1}, "transfer_list": [result(10, 2, 2), result(11, 2, 1)]},
                {"device": {"device_id": 2},
                 "transfer_list": [result(10, 2, 2), result(11, 4, 1), other_task]}]}
        else:
            return {"success": False, "error": {"code": 103}}
        return {"success": True, "data": data}


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        form = dict(urllib.parse.parse_qsl(body))
        self.server.calls.append((form["api"], form["method"]))
        payload = json.dumps(self.server.reply(form)).encode()
        self.send_response(200)
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args):
        pass


class ProbeTest(unittest.TestCase):
    def setUp(self):
        self.nas = FakeNas()
        threading.Thread(target=self.nas.serve_forever, daemon=True).start()
        self.addCleanup(self.nas.server_close)
        self.addCleanup(self.nas.shutdown)
        self.client = probe.DsmClient(f"http://127.0.0.1:{self.nas.server_port}", timeout=5)

    def run_probe(self, password="right&pass"):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            report, ok = probe.run(self.client, "viewer", password, None, 90)
        return report, ok, out.getvalue()

    def test_reads_both_packages_and_logs_out(self):
        report, ok, text = self.run_probe()
        self.assertTrue(ok)
        self.assertIn("2026/12/26 03:10:22", text)
        self.assertEqual(report["hyper_backup"]["tasks"][0]["label"], "成功")
        self.assertEqual(self.nas.calls[-1], ("SYNO.API.Auth", "logout"))

    def test_partial_success_names_the_failed_device(self):
        report, _, text = self.run_probe()
        task = report["active_backup"]["tasks"][0]
        self.assertEqual(task["last_result"]["status"], 3)
        self.assertEqual(task["last_success"]["result_id"], 10)
        self.assertEqual([d["last"]["status"] for d in task["devices"]], [2, 4])
        self.assertIn("部分成功（代碼 3）", text)
        self.assertIn("裝置 PC-B：失敗（代碼 4）", text)

    def test_reads_every_history_page(self):
        extra = [result(1000 + n, 4, 1) for n in range(probe.PAGE_SIZE)]
        self.nas.results = [result(11, 3, 1)] + extra + [result(10, 2, 2)]
        report, _, _ = self.run_probe()
        self.assertEqual(report["active_backup"]["tasks"][0]["last_success"]["result_id"], 10)

    def test_falls_back_when_new_fields_are_rejected(self):
        self.nas.reject_new_fields = True
        report, ok, _ = self.run_probe()
        self.assertTrue(ok)
        self.assertEqual(report["hyper_backup"]["tasks"][0]["label"], "成功")

    def test_one_package_failing_does_not_hide_the_other(self):
        self.nas.errors["SYNO.Backup.Task", "list"] = 105
        report, ok, text = self.run_probe()
        self.assertFalse(ok)
        self.assertIn("權限不足（代碼 105）", text)
        self.assertEqual(len(report["active_backup"]["tasks"]), 1)

    def test_unreadable_history_is_not_reported_as_no_success(self):
        self.nas.errors["SYNO.ActiveBackup.Log", "list_result"] = 105
        _, ok, text = self.run_probe()
        self.assertFalse(ok)
        self.assertIn("上次成功：無法確認", text)

    def test_missing_package_is_reported(self):
        self.nas.apis.remove("SYNO.ActiveBackup.Task")
        report, ok, _ = self.run_probe()
        self.assertFalse(ok)
        self.assertIsNone(report["active_backup"])

    def test_wrong_password_is_tried_once(self):
        with self.assertRaisesRegex(probe.ProbeError, "帳號或密碼錯誤"):
            self.run_probe("wrong")
        self.assertEqual(self.nas.calls.count(("SYNO.API.Auth", "login")), 1)

    def test_write_calls_never_leave_the_client(self):
        self.client.discover()
        before = len(self.nas.calls)
        with self.assertRaisesRegex(probe.ProbeError, "已阻擋"):
            self.client.call("SYNO.Backup.Task", "backup", task_id=1)
        self.assertEqual(len(self.nas.calls), before)


class RulesTest(unittest.TestCase):
    def test_hyper_backup_labels(self):
        def label(state="backupable", status="none", result="done", **extra):
            return probe.hyper_backup_label(
                {"state": state, "status": status, "last_bkp_result": result, **extra})
        self.assertEqual(label(), "成功")
        self.assertEqual(label(result="partial"), "部分成功")
        self.assertEqual(label(status="backup"), "執行中")
        self.assertEqual(label(result="brand_new"), "未知")
        self.assertEqual(label(state="brand_new"), "未知")
        self.assertTrue(label(state="restore_only").startswith("異常"))
        self.assertNotEqual(label(is_modified=True), "成功")

    def test_redacts_secrets_at_any_depth(self):
        cleaned = probe.redact({"devices": [{"agent_token": "a", "host_ip": "1", "host_name": "PC"}]})
        self.assertEqual(cleaned, {"devices": [
            {"agent_token": "***", "host_ip": "***", "host_name": "PC"}]})

    def test_only_private_addresses(self):
        for host in ("192.168.1.2", "10.0.0.1", "100.100.1.1"):
            probe.require_private(host, 5001)
        with self.assertRaisesRegex(probe.ProbeError, "公網"):
            probe.require_private("8.8.8.8", 5001)


if __name__ == "__main__":
    unittest.main()
