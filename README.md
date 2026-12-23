# Codex 数字员工连接器 5.0.0

一台专用设备绑定一个数字员工。Bridge Agent 负责设备身份与路由，应用 ID 保持为 `digital-employee-connector`。连接器使用当前系统账号，单独启动 `codex app-server`，通过标准输入输出收发任务。关闭数字员工不会主动退出设备上的 Codex 账号或关闭桌面客户端。

## 首次使用和从 4.x 升级

1. 先结束正在运行的任务，保存成果并备份应用数据目录。确认设备专用，移除无关凭据。在启动宿主的系统账号下检查 `codex login status`，需要时运行 `codex login`。
2. 在本机管理页核对 Codex 目录、员工名称与简介，确认设备用途并点击“绑定本机”。检查设备账号。应用内不再提供登录或退出操作。
3. 确认工作目录，勾选“允许已授权工作区调用”，保存资料和目录。读取并勾选可信工作区，保存授权。升级后，原目录与 Git 工作树设置保留，旧授权失效。原有 `runtime/codex`、历史记录和工作树原地保留，不自动迁移或接管。需要继续旧任务时先在原环境整理成果。
4. 默认直接在工作目录执行。并行开发可选 Git 工作树，从已提交的 HEAD 分离检出。使用 `git worktree list` 核对工作树，按需自行合并和清理。切换目录或设置前先停止执行。工作树只分开文件改动，沿用相同账号和权限。
5. 取消允许调用或撤权可停止新请求并断开对应通知流。“停止接单并终止执行”还会关闭连接器启动的 Codex 进程。已写文件、外部操作和脱离进程组的服务可能保留。换账号前先停止执行并核对工作区授权。

## 凭据与会话

使用宿主进程继承的 `CODEX_HOME`，未设置时使用当前账号的 `.codex`。设备的 Codex 登录方式、配置、工具与权限策略生效。连接器读取 `DIGITAL_EMPLOYEE_CODEX_BINARY` 指定的路径，未设置时查找 PATH 中的 `codex`，不会安装或更新它。宿主服务的环境可能不同于交互式终端。

**仅在可信专用设备上使用。** 连接器过滤宿主和本应用的环境变量。任务仍可能按设备权限读取同一系统账号的文件、凭据和其他会话数据。目录和会话校验只约束连接器接口，无法限制有足够权限的本机命令。不要将互不信任的工作区授权到同一设备。

远端只列出配置目录，只能访问本次绑定中由相应工作区创建、目录及工作树设置一致的会话。连接器不会枚举桌面项目，也不会自动接管同一目录下的其他会话。设备身份、系统账号目录或 Codex 目录变化后，需本机重新确认及授权。原路径下切换 Codex 登录不会触发重新绑定。

## 接口

`connector.json` 是方法、权限、事件和默认端口的唯一清单。HTTP 只绑定 loopback，需要宿主 Connector token 和可信工作区 Header。远端提供员工资料、任务查询、创建与恢复线程、发送与引导任务、中断以及审批；不开放原始 RPC 和员工配置写入。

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

在已安装兼容版本 `codex` 的机器运行 `cargo build --locked`，再执行以下检查。

```sh
python3 tools/smoke-runtime.py --connector target/debug/baijimu-digital-employee-connector --codex /absolute/path/to/codex
```

该检查使用临时设备账号目录、真实 `codex app-server` 与本地模拟模型服务，验证升级、授权、跨工作区拒绝、任务执行、工作树、续接、通知与紧急停止。宿主安装后的真实账号、审批和平台事件回传需在专用设备绑定后验收。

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
