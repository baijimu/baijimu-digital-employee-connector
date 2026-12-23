"""Real private app-server smoke check; no login or model turn is performed."""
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
            subprocess.run(["git", "-c", "user.email=test@example.invalid", "-c", "user.name=Test", "-c", "commit.gpgSign=false", "-c", "core.hooksPath=" + str(root / "empty"), *args], cwd=cwd, check=True, capture_output=True)
        git("init")
        (cwd / "file").write_text("committed")
        git("add","file")
        git("commit","-m","fixture")
        (cwd / "file").write_text("employee draft")
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        environment = {k: v for k, v in os.environ.items()
                       if not k.upper().startswith(("BAIJIMU_", "DIGITAL_EMPLOYEE_"))}
        environment.update(BAIJIMU_LOCAL_APP_DATA_DIR=str(state), DIGITAL_EMPLOYEE_CODEX_BINARY=codex)
        cli_fixture = root / "baijimu-fixture"
        cli_fixture.write_text('#!/usr/bin/env python3\nimport json\nprint(json.dumps({"errorCode":"0","data":{"list":[{"id":1,"name":"Fixture workspace"}],"totalPages":1}}))\n')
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
                headers["x-baijimu-workspace-id"] = "1"
            payload = None if data is None else json.dumps(data).encode()
            req = urllib.request.Request(f"http://127.0.0.1:{port}" + path, data=payload, headers=headers)
            try:
                with opener.open(req, timeout=30) as response:
                    return response.status, json.load(response)
            except urllib.error.HTTPError as error:
                return error.code, json.load(error)

        with (root / "connector.log").open("wb") as log:
            process = subprocess.Popen([binary, "start", "--port", str(port)], env=environment,
                                       stdout=log, stderr=log, stdin=subprocess.DEVNULL)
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
                assert request("/management/employee")[1]["data"]["employee"] is None
                assert request("/management/employee/register", {"name":"Fixture employee","description":"Test","enabled":True})[0] == 200
                status, account = request("/management/account/read")
                assert status == 200, account
                assert account["data"]["account"] is None, "Fresh employee inherited a login"
                assert request("/management/employee/configure", {"workingDirectory":str(cwd),"model":"not-local"})[0] == 400
                assert request("/management/employee/configure", {"workingDirectory":str(cwd)})[0] == 200
                assert request("/invoke/employeeProfile", {})[0] == 403
                assert request("/management/employee/authorize", {"authorizedWorkspaceIds":[1]})[0] == 200
                assert request("/invoke/employeeProfile", {})[1]["data"]["workingDirectory"] == str(cwd)
                assert request("/invoke/request", {"method":"account/logout"})[0] == 404
                assert request("/invoke/startThread", {"params":{"sandbox":"danger-full-access"}})[0] == 400
                status, runtime = request("/invoke/status", {})
                app = runtime["data"]["appServer"]
                child_pid = app["pid"]
                assert status == 200 and app["running"] and app["initialized"] and not app["shared"]
                assert Path(app["codexHome"]).resolve() == (state / "runtime/codex").resolve()
                status, created = request("/invoke/startThread", {})
                assert status == 200, created
                platform_model = created["data"]["result"]["model"]
                status, configured = request("/invoke/startThread", {"params":{"cwd":str(cwd),"model":platform_model}})
                assert status == 200 and configured["data"]["result"]["model"] == platform_model, configured
                assert "model" not in json.loads((state / "employee.json").read_text())
                task = created["data"]["result"]["thread"]["id"]
                status, read = request("/invoke/readThread", {"threadId": task})
                assert status == 200 and read["data"]["result"]["thread"]["id"] == task, read
                def check_nested_steer(thread):
                    # No model turn is active. A valid steer must reach Codex, which
                    # rejects the synthetic turn rather than the connector rejecting its ID.
                    status, result = request("/invoke/steerTurn", {
                        "params": {"threadId": thread, "turnId": "inactive"}, "input": "fixture"
                    })
                    assert status == 500 and result["error"]["code"] == "CODEX_RPC_ERROR", result
                check_nested_steer(task)

                def subscribe():
                    req = urllib.request.Request(f"http://127.0.0.1:{port}/streams/notifications", headers={
                        "Authorization":"Bearer "+token, "X-Baijimu-Workspace-Id":"1"})
                    return opener.open(req,timeout=4)

                stream=subscribe()
                assert request("/management/employee/authorize", {"authorizedWorkspaceIds":[]})[0] == 200
                assert not stream.read()
                try:
                    subscribe()
                    raise AssertionError("revoked SSE was accepted")
                except urllib.error.HTTPError as error:
                    assert error.code == 403
                assert request("/invoke/readThread", {"threadId": task})[0] == 403
                assert json.loads((state / "employee.json").read_text())["authorizedWorkspaceIds"] == []
                isolated = {"workingDirectory":str(cwd),"gitWorktree":True}
                assert request("/management/employee/configure", isolated)[0] == 409
                assert request("/management/employee/stop", {})[0] == 200
                if os.name == "posix":
                    try:
                        os.kill(child_pid,0)
                    except ProcessLookupError:
                        pass
                    else:
                        raise AssertionError("private Codex survived emergency stop")
                assert not request("/management/v1/setup/state")[1]["data"]["appServer"]["running"]
                assert request("/management/employee/configure", isolated)[0] == 200
                assert request("/management/employee/authorize", {"authorizedWorkspaceIds":[1]})[0] == 200
                assert request("/invoke/startThread", {})[0] == 403
                assert request("/management/employee/update", {"name":"Fixture employee","description":"Test","enabled":True})[0] == 200
                with concurrent.futures.ThreadPoolExecutor(2) as pool:
                    works=list(pool.map(lambda _:request("/invoke/startThread", {"cwd":str(cwd)}),range(2)))
                for code,data in works:
                    assert code==200, data
                threads=[x[1]["data"]["result"]["thread"] for x in works]
                dirs=[Path(t["cwd"]) for t in threads]
                assert dirs[0]!=dirs[1] and all(d.is_relative_to((state/"worktrees").resolve()) for d in dirs)
                assert all((d/"file").read_text()=="committed" for d in dirs)
                check_nested_steer(threads[1]["id"])
                assert request("/invoke/steerTurn", {
                    "params": {"threadId": task, "turnId": "inactive"}, "input": "fixture"
                })[0] == 409
                print("PASS: nested steering in both modes, unrelated thread denied")
                (dirs[0]/"file").write_text("task edit")
                assert (dirs[1]/"file").read_text()=="committed" and (cwd/"file").read_text()=="employee draft"
                assert request("/invoke/steerTurn",{"threadId":task,"input":"must be rejected"})[0]==409
                assert request("/invoke/steerTurn",{"threadId":threads[0]["id"],"input":"invalid"})[0]==400
                assert request("/invoke/startThread",{"cwd":str(dirs[0])})[0]==409
                assert request("/management/employee/stop", {})[0]==200
                assert request("/management/employee/update", {"name":"Fixture employee","description":"Test","enabled":True})[0] == 200
                assert request("/invoke/steerTurn",{"threadId":threads[0]["id"],"input":"invalid"})[0]==400
                assert request("/management/account/read")[0]==200
                child_pid=request("/invoke/status",{})[1]["data"]["appServer"]["pid"]
                print("PASS: stop, SSE revocation, concurrent isolated worktrees, original draft, old thread rejection")
                print("PASS: registration, local configuration, grants/revocation, raw RPC denial, private account, thread start/read")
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
                        raise RuntimeError("Private app-server survived Connector shutdown")
                    time.sleep(0.1)
                print("PASS: private app-server exits with Connector")


if __name__ == "__main__":
    main()
