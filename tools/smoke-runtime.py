"""Run real codex app-server against a temporary device and local Responses fixture."""

import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


import http.server
import threading


class Api(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-length", "0")))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def emit(event, **kw):
            payload = json.dumps(dict(type=event, **kw))
            self.wfile.write(f"event: {event}\ndata: {payload}\n\n".encode())

        if api.steering:
            index = 300
            api.started.set()
            assert api.allow.wait(15)
        else:
            api.count += 1
            index = api.count
        emit(
            "response.created",
            response=dict(id="resp_" + str(index), status="in_progress"),
        )
        if index == 1:
            item = dict(
                id="fc_local",
                type="function_call",
                name="exec_command",
                call_id="local_one",
                arguments=json.dumps(
                    {
                        "cmd": 'test "$DEVICE_FIXTURE" = inherited && test -z "$BAIJIMU_LOCAL_APP_DATA_DIR$BRIDGE_AGENT_TOKEN$DIGITAL_EMPLOYEE_CONNECTOR_BAIJIMU_BINARY" && printf ok > marker'
                    }
                ),
            )
        else:
            item = dict(
                id="msg_local",
                type="message",
                role="assistant",
                content=[dict(type="output_text", text="OK")],
            )
        emit("response.output_item.added", output_index=0, item=item)
        emit("response.output_item.done", output_index=0, item=item)
        emit(
            "response.completed",
            response=dict(id="resp_" + str(index), status="completed", output=[item]),
        )


api = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Api)
api.count = 0
api.steering = False
api.started = threading.Event()
api.allow = threading.Event()
threading.Thread(target=api.serve_forever, daemon=True).start()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--connector", required=True)
    parser.add_argument("--codex", required=True)
    args = parser.parse_args()
    binary = str(Path(args.connector).resolve(strict=True))
    codex = str(Path(args.codex).resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="employee-smoke-") as temporary:
        root = Path(temporary)
        state = root / "state"
        cwd = root / "project"
        cwd.mkdir()
        cwd = cwd.resolve()

        def git(*args):
            subprocess.run(
                [
                    "git",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "user.name=Test",
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "core.hooksPath=" + str(root / "empty"),
                    *args,
                ],
                cwd=cwd,
                check=True,
                capture_output=True,
            )

        git("init")
        (cwd / "file").write_text("committed")
        git("add", "file")
        git("commit", "-m", "fixture")
        (cwd / "file").write_text("employee draft")
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        home = (root / "device-home").resolve()
        device = home / "codex"
        device.mkdir(parents=True)
        environment = {
            k: v
            for k, v in os.environ.items()
            if k
            in {
                "PATH",
                "LANG",
                "TMPDIR",
                "SYSTEMROOT",
                "SystemRoot",
                "COMSPEC",
                "PATHEXT",
            }
        }
        environment.update(
            HOME=str(home),
            USERPROFILE=str(home),
            CODEX_HOME=str(device),
            DEVICE_FIXTURE="inherited",
            BRIDGE_AGENT_TOKEN="synthetic",
            BAIJIMU_LOCAL_APP_DATA_DIR=str(state),
            DIGITAL_EMPLOYEE_CODEX_BINARY=codex,
        )
        (device / "config.toml").write_text(
            f'model_provider="fixture"\nmodel="gpt-5.4"\ncli_auth_credentials_store="file"\napproval_policy="never"\nsandbox_mode="workspace-write"\nallow_login_shell=false\n[model_providers.fixture]\nname="fixture"\nbase_url="http://127.0.0.1:{api.server_port}/v1"\nwire_api="responses"\nrequires_openai_auth=false\n'
        )
        (device / ".codex-global-state.json").write_text(
            json.dumps({"project-order": ["/personal-hidden"]})
        )
        legacy = state / "runtime/codex"
        legacy.mkdir(parents=True)
        (legacy / "auth.json").write_text("legacy unchanged")
        (state / "employee.json").write_text(
            json.dumps(
                dict(
                    schemaVersion="1.0.0",
                    name="Fixture employee",
                    description="Test",
                    enabled=True,
                    workingDirectory=str(cwd),
                    authorizedWorkspaceIds=[1],
                )
            )
        )
        cli_fixture = root / "baijimu-fixture"
        cli_fixture.write_text(
            """#!/usr/bin/env python3
import json,sys,pathlib
if sys.argv[1:4]==["workspace","project","checkout"]:
    pathlib.Path(sys.argv[sys.argv.index("--directory")+1]).mkdir()
    print(json.dumps(dict(branch="test",remoteUrl="https://fixture.invalid/repo")))
else:
    assert sys.argv[1:3]==["workspace","list"]
    print(json.dumps({"errorCode":"0","data":{"list":[{"id":1,"name":"Fixture workspace"},{"id":2,"name":"Second"}],"totalPages":1}}))
"""
        )
        cli_fixture.chmod(0o700)
        environment["DIGITAL_EMPLOYEE_CONNECTOR_BAIJIMU_BINARY"] = str(cli_fixture)
        token = None
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

        def request(path, data=None, authorized=True, workspace=True):
            headers = {}
            if authorized and token:
                headers["Authorization"] = "Bearer " + token
            if workspace:
                # Local fixture context, never sent to the platform.
                headers["x-baijimu-workspace-id"] = str(int(workspace))
            payload = None if data is None else json.dumps(data).encode()
            req = urllib.request.Request(
                f"http://127.0.0.1:{port}" + path, data=payload, headers=headers
            )
            try:
                with opener.open(req, timeout=30) as response:
                    return response.status, json.load(response)
            except urllib.error.HTTPError as error:
                return error.code, json.load(error)

        with (root / "connector.log").open("wb") as log:
            process = subprocess.Popen(
                [binary, "start", "--port", str(port)],
                env=environment,
                stdout=log,
                stderr=log,
                stdin=subprocess.DEVNULL,
            )
            child_pid = None
            try:
                deadline = time.monotonic() + 10
                while True:
                    if process.poll() is not None:
                        raise RuntimeError("Connector exited during startup")
                    try:
                        status, health = request("/healthz")
                        if status == 200:
                            break
                    except (OSError, urllib.error.URLError):
                        pass
                    if time.monotonic() > deadline:
                        raise RuntimeError("Connector startup timeout")
                    time.sleep(0.1)
                assert health["status"]["connector"]["pid"] == process.pid
                token = (state / "management-token").read_text().strip()
                assert request("/invoke/status", {}, authorized=False)[0] == 401
                assert request("/invoke/status", {}, workspace=False)[0] == 400
                assert request("/invoke/status", {})[0] == 403
                previous = request("/management/employee")[1]["data"]
                assert (
                    not previous["deviceBound"]
                    and not previous["employee"]["authorizedWorkspaceIds"]
                )
                assert request("/management/account/read")[0] == 403
                assert (
                    request(
                        "/management/employee/authorize",
                        {"authorizedWorkspaceIds": [1]},
                    )[0]
                    == 403
                )
                identity = {
                    "name": "Fixture employee",
                    "description": "Test",
                    "enabled": True,
                }
                assert request("/management/employee/bind", identity)[0] == 400
                bind = {**identity, "confirmDevice": True}
                status, confirmed = request("/management/employee/bind", bind)
                assert status == 200 and confirmed["data"]["deviceBound"], confirmed
                assert confirmed["data"]["employee"]["workingDirectory"] == str(cwd)
                assert request("/management/employee/bind", bind)[0] == 409
                assert request("/invoke/status", {})[0] == 403
                for action in ("login", "logout"):
                    assert request("/management/account/" + action, {})[0] == 404
                assert (legacy / "auth.json").read_text() == "legacy unchanged"
                status, checkout = request(
                    "/management/v1/projects/checkout",
                    {"workspaceId": 1, "projectId": 1},
                )
                assert status == 200 and checkout["data"]["branch"] == "test", checkout
                status, account = request("/management/account/read")
                assert status == 200, account
                assert account["data"]["account"] is None, (
                    "Fresh employee inherited a login"
                )
                assert (
                    request(
                        "/management/employee/configure",
                        {"workingDirectory": str(cwd), "model": "not-local"},
                    )[0]
                    == 400
                )
                assert (
                    request(
                        "/management/employee/configure", {"workingDirectory": str(cwd)}
                    )[0]
                    == 200
                )
                assert request("/invoke/employeeProfile", {})[0] == 403
                assert (
                    request(
                        "/management/employee/authorize",
                        {"authorizedWorkspaceIds": [1]},
                    )[0]
                    == 200
                )
                assert request("/invoke/employeeProfile", {})[1]["data"][
                    "workingDirectory"
                ] == str(cwd)
                assert (
                    request("/invoke/request", {"method": "account/logout"})[0] == 404
                )
                assert (
                    request(
                        "/invoke/startThread",
                        {"params": {"sandbox": "danger-full-access"}},
                    )[0]
                    == 400
                )
                status, runtime = request("/invoke/status", {})
                app = runtime["data"]["appServer"]
                child_pid = app["pid"]
                assert (
                    status == 200
                    and app["running"]
                    and app["initialized"]
                    and not app["shared"]
                )
                assert Path(app["codexHome"]).resolve() == device
                status, created = request("/invoke/startThread", {})
                assert status == 200, created
                platform_model = created["data"]["result"]["model"]
                status, configured = request(
                    "/invoke/startThread",
                    {"params": {"cwd": str(cwd), "model": platform_model}},
                )
                assert (
                    status == 200
                    and configured["data"]["result"]["model"] == platform_model
                ), configured
                assert "model" not in json.loads((state / "employee.json").read_text())
                task = created["data"]["result"]["thread"]["id"]
                deadline = time.monotonic() + 4
                while time.monotonic() < deadline:
                    events = request("/invoke/recentEvents", {})[1]["data"]["events"]
                    if any(
                        e["method"] == "thread/started"
                        and e["params"]["thread"]["id"] == task
                        for e in events
                    ):
                        break
                    time.sleep(0.05)
                else:
                    raise AssertionError("missing thread/started")
                status, read = request("/invoke/readThread", {"threadId": task})
                assert (
                    status == 200 and read["data"]["result"]["thread"]["id"] == task
                ), read

                def check_nested_steer(thread):
                    # No model turn is active. A valid steer must reach Codex, which
                    # rejects the synthetic turn rather than the connector rejecting its ID.
                    status, result = request(
                        "/invoke/steerTurn",
                        {
                            "params": {"threadId": thread, "turnId": "inactive"},
                            "input": "fixture",
                        },
                    )
                    assert (
                        status == 500 and result["error"]["code"] == "CODEX_RPC_ERROR"
                    ), result

                def check_active_steer(thread):
                    api.started.clear()
                    api.allow.clear()
                    api.steering = True
                    status, reply = request(
                        "/invoke/startTurn", {"threadId": thread, "input": "begin"}
                    )
                    assert status == 200, reply
                    turn = reply["data"]["result"]["turn"]["id"]
                    assert api.started.wait(8)
                    try:
                        status, reply = request(
                            "/invoke/steerTurn",
                            {
                                "params": {"threadId": thread, "turnId": turn},
                                "input": "more",
                            },
                        )
                        assert (
                            status == 200 and reply["data"]["result"]["turnId"] == turn
                        ), (status, str(reply)[:300])
                    finally:
                        api.allow.set()
                    for _ in range(80):
                        events = request("/invoke/recentEvents", {})[1]["data"][
                            "events"
                        ]
                        if any(
                            e["method"] == "turn/completed"
                            and e["params"]["turn"]["id"] == turn
                            for e in events
                        ):
                            break
                        time.sleep(0.1)
                    else:
                        raise RuntimeError("turn did not complete")
                    api.steering = False
                    print(
                        "PASS active nested steer accepted by codex and turn completed"
                    )

                check_nested_steer(task)
                check_active_steer(task)
                assert (
                    request(
                        "/management/employee/authorize",
                        {"authorizedWorkspaceIds": [1, 2]},
                    )[0]
                    == 200
                )
                for method, params in [
                    ("readThread", {"params": {"threadId": task}}),
                    ("listThreadTurns", {"threadId": task}),
                    (
                        "interruptTurn",
                        {"params": {"threadId": task, "turnId": "fixture"}},
                    ),
                    ("resumeThread", {"threadId": task}),
                    ("pendingRequests", {"threadId": task}),
                ]:
                    assert (
                        request("/invoke/" + method, params, workspace=2)[0] == 409
                    ), method
                for method in [
                    "listThreads",
                    "listSessions",
                    "recentEvents",
                    "listProjects",
                ]:
                    status, out = request("/invoke/" + method, {}, workspace=2)
                    assert (
                        status == 200
                        and task not in str(out)
                        and "personal-hidden" not in str(out)
                    ), out
                assert task in str(request("/invoke/listThreads", {})[1])
                print("PASS migration, local confirmation and per-workspace history")

                def subscribe():
                    req = urllib.request.Request(
                        f"http://127.0.0.1:{port}/streams/notifications",
                        headers={
                            "Authorization": "Bearer " + token,
                            "X-Baijimu-Workspace-Id": "1",
                        },
                    )
                    return opener.open(req, timeout=4)

                stream = subscribe()
                assert (
                    request(
                        "/management/employee/authorize", {"authorizedWorkspaceIds": []}
                    )[0]
                    == 200
                )
                assert not stream.read()
                try:
                    subscribe()
                    raise AssertionError("revoked SSE was accepted")
                except urllib.error.HTTPError as error:
                    assert error.code == 403
                assert request("/invoke/readThread", {"threadId": task})[0] == 403
                assert (
                    json.loads((state / "employee.json").read_text())[
                        "authorizedWorkspaceIds"
                    ]
                    == []
                )
                isolated = {"workingDirectory": str(cwd), "gitWorktree": True}
                assert request("/management/employee/configure", isolated)[0] == 409
                assert request("/management/employee/stop", {})[0] == 200
                if os.name == "posix":
                    try:
                        os.kill(child_pid, 0)
                    except ProcessLookupError:
                        pass
                    else:
                        raise AssertionError("private Codex survived emergency stop")
                assert not request("/management/v1/setup/state")[1]["data"][
                    "appServer"
                ]["running"]
                assert request("/management/employee/configure", isolated)[0] == 200
                assert (
                    request(
                        "/management/employee/authorize",
                        {"authorizedWorkspaceIds": [1]},
                    )[0]
                    == 200
                )
                assert request("/invoke/startThread", {})[0] == 403
                assert (
                    request(
                        "/management/employee/update",
                        {
                            "name": "Fixture employee",
                            "description": "Test",
                            "enabled": True,
                        },
                    )[0]
                    == 200
                )
                with concurrent.futures.ThreadPoolExecutor(2) as pool:
                    works = list(
                        pool.map(
                            lambda _: request("/invoke/startThread", {"cwd": str(cwd)}),
                            range(2),
                        )
                    )
                for code, data in works:
                    assert code == 200, data
                threads = [x[1]["data"]["result"]["thread"] for x in works]
                dirs = [Path(t["cwd"]) for t in threads]
                assert dirs[0] != dirs[1] and all(
                    d.is_relative_to((state / "worktrees").resolve()) for d in dirs
                )
                assert all((d / "file").read_text() == "committed" for d in dirs)
                check_nested_steer(threads[1]["id"])
                check_active_steer(threads[1]["id"])
                assert (
                    request(
                        "/invoke/steerTurn",
                        {
                            "params": {"threadId": task, "turnId": "inactive"},
                            "input": "fixture",
                        },
                    )[0]
                    == 409
                )
                print("PASS: nested steering in both modes, unrelated thread denied")

                status, reply = request(
                    "/invoke/startTurn",
                    {"threadId": threads[0]["id"], "input": "fixture"},
                )
                assert status == 200, reply
                deadline = time.monotonic() + 12
                while time.monotonic() < deadline and api.count < 2:
                    time.sleep(0.1)
                if not (dirs[0] / "marker").exists():
                    print("mock requests", api.count)
                    events = request("/invoke/recentEvents", {})[1]["data"]["events"]
                    print([ev["method"] for ev in events][-20:])
                    for ev in events:
                        if ev["method"] in [
                            "error",
                            "turn/completed",
                            "item/completed",
                        ]:
                            print(str(ev["params"])[:460])
                assert (dirs[0] / "marker").read_text() == "ok"
                assert (
                    not (dirs[1] / "marker").exists() and not (cwd / "marker").exists()
                )
                print(
                    "PASS device environment, host variables filtered, real codex command with local response fixture"
                )
                time.sleep(0.45)
                (dirs[0] / "file").write_text("task edit")
                assert (dirs[1] / "file").read_text() == "committed" and (
                    cwd / "file"
                ).read_text() == "employee draft"
                assert (
                    request(
                        "/invoke/steerTurn",
                        {"threadId": task, "input": "must be rejected"},
                    )[0]
                    == 409
                )
                assert (
                    request(
                        "/invoke/steerTurn",
                        {"threadId": threads[0]["id"], "input": "invalid"},
                    )[0]
                    == 400
                )
                assert request("/invoke/startThread", {"cwd": str(dirs[0])})[0] == 409
                assert request("/management/employee/stop", {})[0] == 200
                assert (
                    request(
                        "/management/employee/update",
                        {
                            "name": "Fixture employee",
                            "description": "Test",
                            "enabled": True,
                        },
                    )[0]
                    == 200
                )
                assert (
                    request(
                        "/invoke/steerTurn",
                        {"threadId": threads[0]["id"], "input": "invalid"},
                    )[0]
                    == 400
                )
                status, reply = request(
                    "/invoke/resumeThread", {"threadId": threads[0]["id"]}
                )
                assert status == 200, (status, str(reply)[:520])
                assert reply["data"]["result"]["thread"]["cwd"] == str(dirs[0])
                print("PASS resume after restart in same task worktree")
                child_pid = request("/invoke/status", {})[1]["data"]["appServer"]["pid"]
                print(
                    "PASS: stop, SSE revocation, concurrent Git worktrees, original draft, old thread rejection"
                )
                print(
                    "PASS: registration, local configuration, grants/revocation, raw RPC denial, device account, thread start/read"
                )
            finally:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
            if child_pid and os.name == "posix":
                deadline = time.monotonic() + 10
                while True:
                    try:
                        os.kill(child_pid, 0)
                    except ProcessLookupError:
                        break
                    if time.monotonic() > deadline:
                        raise RuntimeError(
                            "Private app-server survived Connector shutdown"
                        )
                    time.sleep(0.1)
                print("PASS: private app-server exits with Connector")


if __name__ == "__main__":
    main()
