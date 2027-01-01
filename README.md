# Codex 数字员工连接器 6.2.0

一台专用设备运行一个数字员工。Bridge Agent 负责设备身份、路由和可信调用上下文，平台负责设备方法和会话权限。应用 ID 保持为 `digital-employee-connector`。连接器使用当前系统账号，单独启动 `codex app-server`，通过标准输入输出收发任务。

## 首次启用和升级

1. 在专用设备上登录百积木客户端，检查平台设备权限。使用启动宿主的系统账号运行 `codex login status`，需要时运行 `codex login`。
2. 在本机管理页核对系统用户主目录与 Codex 目录。点击“确认并启用本机数字员工”。首次使用或从旧版升级时确认一次。无需另行注册员工、勾选工作区、选择项目或配置目录。
3. 新会话直接从用户主目录开始。告诉数字员工要处理的文件或仓库即可。默认起点取自 macOS 和 Linux 的 `HOME` 或 Windows 的 `USERPROFILE`，必须是可访问的绝对目录。应用不扫描磁盘或自动创建 Git 工作树。
4. “暂停接单”阻止后续请求并断开通知流。“停止接单并终止执行”还会关闭连接器的 Codex 进程，已写文件、外部操作和脱离进程组的服务可能保留。点击“恢复接单”重新开放调用。停止不会退出设备账号。

**仅在专用设备上启用。** 平台已授予设备调用权限的主体可以发起任务。旧版的本地工作区名单不再生效。任务会继承系统账号的环境，并可能按本机权限访问主目录中的文件和凭据。启用前应移除无关凭据，核对平台权限。不要在同一设备上运行互不信任的工作区任务。

## 凭据与历史

连接器沿用设备进程的 `CODEX_HOME`，未设置时使用用户目录下的 `.codex`。该目录用于 Codex 配置、登录与历史。连接器过滤宿主及应用专用环境变量，使用 `DIGITAL_EMPLOYEE_CODEX_BINARY` 指定的程序或 PATH 中的 `codex`。应用不负责安装、更新或登录 Codex。

5.0.0 已创建的会话按原始记录恢复，包含原有 Git 工作树。如果路径缺失、被替换为链接或工作树登记失效，续接会失败，不会将任务转到主目录。更早版本的私有凭据与历史保留在原位置。不会自动开放本机其他会话。

## 接口

`connector.json` 是方法、权限、事件和默认端口的唯一清单。HTTP 只绑定 loopback，需要宿主 Connector token 和可信工作区 Header。远端提供员工资料、任务查询、创建与恢复线程、发送与引导任务、中断以及审批；不开放原始 RPC 和员工配置写入。

平台提供模型、系统提示和其他 AgentConfig 字段。`employeeProfile` 自动返回用户主目录，供平台填入 `workingDirectory`。平台协议仍使用 `prepareProject` 核对该目录，返回空项目编号。应用已移除项目列表与检出功能。

完整状态归属、并发、失败恢复与发布边界见 [员工职责说明](docs/employee-ownership.md)。

默认端口来自清单，与桌面 Connector 独立；可用 `--port` 或 `DIGITAL_EMPLOYEE_CONNECTOR_PORT` 配置。桌面任务 ID 不代表本运行时的任务，禁止把此 Connector 用作桌面失联后的透明替代。

## 验证与发布

源码从桌面 Connector 2.2.0 的 RPC 实现拆出（上游提交 `796ee6a691ea2bb8684493bfa0a37fd0afb54ab8`，保留 MIT 许可），删除共享 daemon、桌面安装器和旧 JavaScript 运行时。

运行 `cargo fmt --check`、`cargo test --locked`、`npm test` 和 Python 发布合同测试。独立发布入口为本仓库 `.github/workflows/release.yml`，签名、OSS 和来源发布凭据必须在本仓库独立配置。不得借用桌面 Connector 的流水线或应用身份。来源版本冻结后提交独立市场审核，待审不等于公开可安装。

发布仓库需配置 Secrets：`APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD`、`SSL_COM_USERNAME`、`SSL_COM_PASSWORD`、`SSL_COM_CREDENTIAL_ID`、`SSL_COM_TOTP_SECRET`、`OSS_ACCESS_KEY_ID`、`OSS_ACCESS_KEY_SECRET`、`LOCAL_APP_MARKET_PUBLISH_TOKEN`。Variables：`APPLE_SIGNING_IDENTITY`、`LOCAL_APP_OWNER_WORKSPACE_ID`、`OSS_BUCKET`、`OSS_ENDPOINT`、`OSS_REGION`、`OSS_PUBLIC_BASE`、`OSS_DOWNLOAD_BASE`。值由签名、存储和来源应用各自所有者提供。

先对 `main` 运行 `publish=false` 三平台演练，通过后从已验证主线提交创建 `v1.0.1`，再对该标签运行 `publish=true`。不可变制品发布中断时保留第一次成功的签名字节；不能用重新签名产生的不同字节覆盖同一版本。市场待审需独立审核，禁止作者自行批准。

首次发布版本也必须先获得当前用户对准确版本的确认。PR 和主线提交自动执行三平台源码验证，不生成发布制品。正式流水线在构建前检查签名、存储及来源发布配置是否齐全；配置存在不代表凭据有效，仍以签名与发布结果为准。Windows 成品必须通过 Authenticode 验签并带可信时间戳。

可先设置 `configuration_only=true`、`publish=false`，单独核对运行器实际可访问的发布配置，不构建制品、不冻结版本。此检查只报告缺失项名称。

macOS 签名会将临时钥匙串注册到用户搜索列表，完成或失败后恢复原列表并删除临时凭据。可通过 `verify.yml` 的 `verify_macos_signing=true` 在正式发布前验证真实签名、验签与清理，不生成应用发布制品。

### 中断恢复

如果三平台打包已完成，而 OSS、GitHub 或来源版本发布中断，重新运行同一发布工作流，保持 `release_ref` 和 `publish=true`，将 `recovery_run_id` 设置为**最初产出签名制品的运行 ID**。恢复跳过构建和签名，验证来源仓库、工作流、提交、标签、平台、摘要和发布模式，再继续不可变上传与来源发布。不得直接点击失败运行的全部任务重跑来重新签名。

恢复须从仓库默认分支触发：应用清单和源码仍取原不可变标签；恢复与发布工具取本次工作流的固定提交，并独立执行合同测试、记录工具提交。这样可以修复发布工具而不移动应用标签或修改原签名制品。GitHub 草稿通过认证后的完整 Release 列表按准确标签查询，标签端点的 404 不能单独证明草稿不存在。

流水线保留原始制品 90 天；恢复必须三平台完整，未签名演练包、其他提交、过期或缺失制品均拒绝发布。若原始制品已无法取得，应停止该版本恢复并由发布负责人处理，不能覆盖已存在的版本。来源冻结和市场审核状态由平台记录，流水线只记录执行过程。

### 本机真实运行时验证

在已安装兼容版本 `codex` 的机器运行 `cargo build --locked`，再执行以下检查。

```sh
python3 tools/smoke-runtime.py --connector target/debug/baijimu-digital-employee-connector --codex /absolute/path/to/codex
```

该检查使用临时用户目录、真实 `codex app-server` 与本地模拟模型服务，验证主目录执行、会话归属、续接、通知和急停。增加 `--previous /absolute/path/to/5.0.0/baijimu-digital-employee-connector` 可验证普通会话及工作树会话的原位升级。真实平台授权、审批与事件回传需在已启用的专用设备上验收。

发布机访问 OSS 的传输地址与公开制品身份分开配置：`OSS_ENDPOINT` 用于上传；`OSS_DOWNLOAD_BASE` 用于发布工具和制品的 OSS 下载回读，可配置为已启用的 Bucket 传输加速入口。`OSS_PUBLIC_BASE` 继续写入公开 manifest，恢复发布不得改变它或既有制品字节。只有严格匹配公开地址前缀的无签名 URL 才转换下载入口，外部工具来源不转换。下载日志记录地址、字节数和耗时，并隐藏查询参数与用户信息。

## 事件交接边界

Connector 通过宿主 HTTP 接口交接事件；`HostEventReceipt` 是客户端对宿主确认的类型化投影，不编译依赖 Relay 服务实现。仅接受 `contractVersion: 2.0.0`、匹配的应用与事件 ID，以及 `queued` 或 `no_subscribers` 状态；其他响应保持原事件等待重试。

`test/fixtures/host-event-receipts.json` 与 Bridge Agent 的同名协议样例一致：宿主测试实际序列化结果，Connector 测试消费结果。宿主最小版本及能力要求仍由 `connector.json` 声明。

## 实时输出流

app-server 的逐条通知不再作为 `codexNotification` 事件上传，而是通过 `GET /streams/notifications`（SSE）提供，只在宿主挂接时才被拉取。鉴权和工作区 Header 与 `/invoke/*` 相同。

- 每条通知为 `event: notification`，`id` 为 `{streamId}:{sequence}`，`data` 为 `{sequence, receivedAt, method, params}`。`streamId` 每次进程启动重新生成，`sequence` 在进程内递增。
- 带 `Last-Event-ID` 时先补发内存中保留的后续条目（最近 1000 条）；游标来自其他进程运行或已超出保留窗口时，先发 `event: resync`（`id` 为当前位置），消费者需用 `readThread` / `listThreadTurns` 对账。格式错误返回 `400 INVALID_STREAM_CURSOR`。
- 每 15 秒发送一行注释保活；订阅者积压超过 1024 条会被断开，重连后按游标续传。
- `codexTurnCompleted`、`codexThreadClosed`、`codexThreadArchived` 仍是业务事件，经宿主事件交接上传。

## 通知流的执行事件

从 6.1.0 起，每条 notification 保留原有 method、params 和游标，增加 execution 对象。contractVersion 为 1.0.0，sourceId 等于该条 SSE 的 id。kind 为 events 时由 threadId 标识设备线程，frames 按顺序提供标准事件。工具完成时携带同一身份的调用及结果，结果正文在 result。重新订阅使用原游标，历史条目保持相同消息 ID。metadata 无对话输出，globalWarning 不绑定会话，invalid 表示无法映射。消费者按版本选择一次，不能在解析失败后再执行原始通知。设备不指定平台会话、用户或授权。

### 6.2.0 执行合同

连接器在完成本机授权和目录校验后，为会话、轮次和历史读取返回带版本的 `execution`，同时保留原有 `result` 和通知。收到明确版本的命令时只执行一次，拒绝混用原生参数。工作目录、文件访问和审批规则由本机决定。推理级别只在明确支持该版本的设备上使用。

`protocol/` 提供同源的 Rust 映射库。旧设备和保留的通知可以使用该库离线转换，无须改写会话或游标。历史补录只包含已结束轮次中的完整条目，使用与实时通知相同的消息标识，不驱动执行状态。
