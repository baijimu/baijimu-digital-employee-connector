"""Run real codex app-server against a temporary device and local Responses fixture."""

import argparse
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
    parser.add_argument(
        "--previous", help="Optional released 5.0.0 executable for upgrade testing"
    )
    args = parser.parse_args()
    binary = str(Path(args.connector).resolve(strict=True))
    codex = str(Path(args.codex).resolve(strict=True))
    with tempfile.TemporaryDirectory(prefix="employee-smoke-") as temporary:
        root = Path(temporary).resolve()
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

        def launch(program, log):
            nonlocal token
            process = subprocess.Popen(
                [program, "start", "--port", str(port)],
                env=environment,
                stdout=log,
                stderr=log,
                stdin=subprocess.DEVNULL,
            )
            try:
                deadline = time.monotonic() + 10
                while process.poll() is None and time.monotonic() < deadline:
                    try:
                        status, health = request("/healthz")
                        if (
                            status == 200
                            and health["status"]["connector"]["pid"] == process.pid
                        ):
                            token = (state / "management-token").read_text().strip()
                            return process
                    except (OSError, urllib.error.URLError):
                        pass
                    time.sleep(0.1)
                raise RuntimeError("Connector startup failed")
            except BaseException:
                process.terminate()
                process.wait(timeout=10)
                raise

        def wait_turn(thread, turn):
            for _ in range(180):
                events = request("/invoke/recentEvents", {})[1]["data"]["events"]
                if any(
                    e["method"] == "turn/completed"
                    and e["params"]["threadId"] == thread
                    and e["params"]["turn"]["id"] == turn
                    for e in events
                ):
                    return
                time.sleep(0.1)
            raise RuntimeError("turn did not complete")

        with (root / "connector.log").open("wb") as log:
            old_threads = []
            if args.previous:
                program = str(Path(args.previous).resolve(strict=True))
                assert (
                    subprocess.check_output(
                        [program, "--version"], env=environment, text=True
                    ).strip()
                    == "5.0.0"
                )
                fixture = root / "baijimu-fixture"
                fixture.write_text(
                    '#!/usr/bin/env python3\nimport json\nprint(json.dumps({"errorCode":"0","data":{"list":[{"id":1,"name":"Fixture"}],"totalPages":1}}))\n'
                )
                fixture.chmod(0o700)
                environment["DIGITAL_EMPLOYEE_CONNECTOR_BAIJIMU_BINARY"] = str(fixture)
                previous = launch(program, log)
                try:
                    identity = dict(name="Fixture", description="", enabled=True)
                    assert (
                        request(
                            "/management/employee/bind",
                            {**identity, "confirmDevice": True},
                        )[0]
                        == 200
                    )
                    assert (
                        request(
                            "/management/employee/authorize",
                            {"authorizedWorkspaceIds": [1]},
                        )[0]
                        == 200
                    )
                    for tree in (False, True):
                        assert (
                            request(
                                "/management/employee/configure",
                                dict(workingDirectory=str(cwd), gitWorktree=tree),
                            )[0]
                            == 200
                        )
                        assert (
                            request("/management/employee/update", identity)[0] == 200
                        )
                        status, result = request("/invoke/startThread", {})
                        assert status == 200, result
                        thread = result["data"]["result"]["thread"]
                        old_threads.append(thread)
                        api.steering = True
                        api.allow.set()
                        status, result = request(
                            "/invoke/startTurn",
                            dict(threadId=thread["id"], input="fixture"),
                        )
                        assert status == 200, result
                        wait_turn(thread["id"], result["data"]["result"]["turn"]["id"])
                        api.steering = False
                        assert request("/management/employee/stop", {})[0] == 200
                    assert old_threads[0]["cwd"] == str(cwd) and old_threads[1][
                        "cwd"
                    ] != str(cwd)
                finally:
                    previous.terminate()
                    previous.wait(timeout=10)
                del environment["DIGITAL_EMPLOYEE_CONNECTOR_BAIJIMU_BINARY"]
                fixture.unlink()
            process = launch(binary, log)
            child_pid = None
            try:
                assert request("/invoke/status", {}, authorized=False)[0] == 401
                assert request("/invoke/status", {}, workspace=False)[0] == 400
                assert request("/invoke/status", {})[0] == 403
                initial = request("/management/employee")[1]["data"]
                assert not initial["confirmed"] and initial["workingDirectory"] == str(
                    home
                )
                assert request("/management/account/read")[0] == 403
                assert request("/management/employee/resume", {})[0] == 403
                assert request("/management/employee/enable", {})[0] == 400
                for action in ("bind", "update", "configure", "authorize"):
                    assert request("/management/employee/" + action, {})[0] == 404
                assert request("/management/v1/projects/checkout", {})[0] == 404
                status, enabled = request(
                    "/management/employee/enable", {"confirmDevice": True}
                )
                assert status == 200 and enabled["data"]["enabled"], enabled
                assert (
                    request("/management/employee/enable", {"confirmDevice": True})[0]
                    == 409
                )
                assert request("/management/account/read")[0] == 200
                assert request("/invoke/employeeProfile", {})[1]["data"][
                    "workingDirectory"
                ] == str(home)
                assert request("/invoke/listProjects", {})[0] == 404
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
                assert request(
                    "/invoke/prepareProject",
                    dict(type="LOCAL_DIRECTORY", directory=str(home)),
                )[1]["data"] == dict(directory=str(home), projectId=None)
                assert (
                    request(
                        "/invoke/prepareProject",
                        dict(type="LOCAL_DIRECTORY", directory=str(cwd)),
                    )[0]
                    == 403
                )
                assert (
                    request("/invoke/startThread", {"params": {"cwd": str(cwd)}})[0]
                    == 409
                )
                assert request("/invoke/startThread", {"cwd": str(device)})[0] == 409
                assert (legacy / "auth.json").read_text() == "legacy unchanged"
                for thread in old_threads:
                    tid = thread["id"]
                    assert (
                        request(
                            "/invoke/resumeThread",
                            {"threadId": tid, "params": {"cwd": str(home)}},
                        )[0]
                        == 409
                    )
                    status, out = request(
                        "/invoke/resumeThread",
                        {"threadId": tid, "params": {"cwd": thread["cwd"]}},
                    )
                    assert (
                        status == 200
                        and out["data"]["result"]["thread"]["cwd"] == thread["cwd"]
                    ), out
                    assert (
                        request(
                            "/invoke/startTurn",
                            {"threadId": tid, "cwd": str(home), "input": "wrong"},
                        )[0]
                        == 409
                    )
                if old_threads:
                    print("PASS v5 upgrade, both original directories restored")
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
                    {"params": {"cwd": str(home), "model": platform_model}},
                )
                assert (
                    status == 200
                    and configured["data"]["result"]["model"] == platform_model
                ), configured
                assert created["data"]["result"]["thread"]["cwd"] == str(home)
                assert "model" not in json.loads(
                    (state / "device-access.json").read_text()
                )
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
                for thread in old_threads:
                    check_active_steer(thread["id"])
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
                assert request("/management/employee/pause", {})[0] == 200
                assert not stream.read()
                assert request("/invoke/startThread", {})[0] == 403
                assert request("/management/employee/resume", {})[0] == 200
                status, reply = request(
                    "/invoke/startTurn", dict(threadId=task, input="fixture")
                )
                assert status == 200, reply
                wait_turn(task, reply["data"]["result"]["turn"]["id"])
                assert (home / "marker").read_text() == "ok" and not (
                    device / "marker"
                ).exists()
                assert (
                    not (cwd / "marker").exists()
                    and (cwd / "file").read_text() == "employee draft"
                )
                print("PASS real command in user home with filtered host variables")
                moved = root / "unavailable-home"
                home.rename(moved)
                try:
                    code, stopped = request("/management/employee/stop", {})
                    assert (
                        code == 200
                        and not stopped["data"]["enabled"]
                        and stopped["data"]["homeError"]
                    ), stopped
                    assert request("/management/employee/resume", {})[0] == 409
                    assert not request("/management/employee")[1]["data"]["enabled"]
                finally:
                    moved.rename(home)
                print("PASS emergency stop while user home unavailable")
                if os.name == "posix":
                    try:
                        os.kill(child_pid, 0)
                    except ProcessLookupError:
                        pass
                    else:
                        raise AssertionError("Codex process survived stop")
                process.terminate()
                process.wait(timeout=10)
                process = launch(binary, log)
                assert request("/invoke/status", {})[0] == 403
                assert request("/management/employee/resume", {})[0] == 200
                status, reply = request("/invoke/resumeThread", {"threadId": task})
                assert status == 200 and reply["data"]["result"]["thread"][
                    "cwd"
                ] == str(home), reply
                child_pid = request("/invoke/status", {})[1]["data"]["appServer"]["pid"]
                print("PASS pause, disconnect, emergency stop and restart")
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
