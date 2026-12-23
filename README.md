# Codex 数字员工连接器 4.1.0

应用 ID 为 `digital-employee-connector`。独立托管 Codex app-server，通过私有 stdio 处理任务、轮次、审批和通知，不连接桌面 IPC、桌面 control socket 或共享 daemon。桌面退出不影响此运行时；Connector 停止时其 stdio 关闭，后台子进程随之结束。

## 与员工同时办公

1. 设备主人在本机管理页为数字员工单独登录。升级保留既有账号、授权和工作目录。已配置目录保持原执行模式，首次设置时管理页默认勾选独立工作树。
2. Git 项目选择有提交的仓库根目录，勾选“每个新会话使用独立 Git 工作树”。正在运行时先选择“停止接单并终止执行”，完成配置后重新勾选允许调用并保存。只选择信任的仓库，Git 检出仍受仓库本地配置影响。
3. 新会话从 HEAD 分离检出，未提交的草稿不进入任务。管理页显示工作树根目录。通过 `git worktree list` 对照会话目录检查产物，确认需要保留的修改后自行提交和合并。即使异常中断也不会自动删除工作树。清理前先核对提交、未跟踪文件和会话状态。
4. 普通目录模式直接操作选定目录，请给员工分配专用目录。两个模式都不接管真人的 Codex 窗口，也不提供独立桌面。CPU、内存和操作系统身份仍共享。
5. 取消允许调用或撤销工作区授权会停止后续调用并断开对应通知流。紧急停止还会关闭连接器私有的 `codex app-server`，保留已落盘的改动。自行脱离进程组的外部服务、已完成的外部操作不随停止撤销。

独立工作树要求本机 `codex` 实际返回受限权限配置和唯一工作根，验证不通过即拒绝运行。本地已验证 `codex` 0.154.0。该模式下命令只使用最小系统读取范围及分配的工作树，禁止网络、越权审批和读取匹配的环境文件。需要访问其他目录、依赖下载或源仓库 Git 元数据的命令可能失败。共享工作区授权仍面向同一数字员工，不能用于互不信任的租户。

## 数据与认证

Bridge Agent 分配的 `BAIJIMU_LOCAL_APP_DATA_DIR/runtime/codex` 是唯一 `CODEX_HOME`；未由宿主分配时使用用户目录下 `.baijimu-digital-employee-connector/runtime/codex`。桌面 `.codex` 不作为后备目录。运行目录若通过符号链接落入桌面目录会被拒绝。平台项目默认检出到本应用数据目录下的 `projects`。

连接器从 `DIGITAL_EMPLOYEE_CODEX_BINARY` 读取运维明确配置的 Codex CLI 路径，未设置则执行 PATH 中的 `codex`。安装环境必须预先提供兼容 CLI（版本要求由代码中的协议下限声明）；此 Connector 不安装或更新用户桌面 CLI。

版本探测、私有运行时和工作树管理从空环境起步，仅保留程序查找、系统语言和证书路径等必需项。使用独立 HOME、配置、缓存和临时目录，不传入个人代理、SSH Agent 或云服务变量。依赖个人代理的网络环境需要单独验证。子进程不继承桌面的 `CODEX_HOME`、`OPENAI_API_KEY`、`CODEX_API_KEY` 和 Bridge 令牌环境变量，强制使用独立目录的文件式凭据存储，不复用系统钥匙串登录态。数字员工需要单独授权：在客户端的本应用“管理”页登录 ChatGPT。账号读取、登录与退出仅通过本地 management 操作开放，远端没有原始 RPC 入口。

这是会话、配置和凭据隔离，**不是操作系统用户或文件系统沙箱隔离**。需要多租户安全隔离时，应在不同 OS 用户或容器中分别部署 Connector，并按员工权限配置 app-server 沙箱与审批。

## 接口

`connector.json` 是方法、权限、事件和默认端口的唯一清单。HTTP 只绑定 loopback，需要宿主 Connector token 和可信工作区 Header。远端提供员工资料、任务查询、创建与恢复线程、发送与引导任务、中断以及审批；不开放原始 RPC 和员工配置写入。

在客户端本应用的“管理”页注册员工、登录 Codex、设置本地工作目录，再勾选可调用工作区。所有远端方法同时受本地授权与平台设备方法权限限制。停用或撤销工作区授权后，后续调用会被拒绝。升级保留员工配置与账号；不要通过删除数据目录执行升级。

模型、系统提示和其他 AgentConfig 字段继续由平台智能体配置提供，不保存在本地员工配置中。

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

在已有兼容 Codex CLI 的机器运行 `cargo build --locked`，再执行：

```sh
python3 tools/smoke-runtime.py --connector target/debug/baijimu-digital-employee-connector --codex /absolute/path/to/codex
```

该检查使用临时应用数据目录，验证 HTTP 鉴权、工作区上下文、独立 app-server 初始化、空登录态、任务创建与读取，以及 Unix 子进程退出。它不登录账号、不发起模型轮次；发布验收仍需在宿主安装后，以员工独立授权完成一次任务、审批和事件回传。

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
