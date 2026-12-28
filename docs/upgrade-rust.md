# 迁移到 Wallos-Remastered Rust 版

适用于 `v6.2.1-remastered.7`。请先确定**分支、迁移序列和实际卷路径**，再选择安装方式。升级会写入必要的结构变更。预检只在副本上运行迁移。

## 支持的输入

| 当前状态 | 路径 |
| --- | --- |
| 还没有 Wallos 数据 | 按 [README](../README.md#全新安装) 加载镜像，使用 `compose.new.yaml`。仅首次初始化允许缺库 |
| Remastered 的 Rust 版 `v6.2.1-remastered.5` 或 `.6` | 结构保持 87/1。预检后保留原卷，仅更新镜像，保留升级前的镜像用于回退 |
| Remastered 的 Go 版 `v6.2.1-remastered.1` 至 `.4` | 兼容标记 87、原生结构版本 1，预检通过后沿用原卷和配置。已经完成的迁移无需再次写入 |
| Remastered 86，例如 `v5.10.4-remastered.5` | 原位迁移到兼容标记 87，再应用原生结构版本 1 |
| Remastered 87 | 原位应用原生结构版本 1，已完成的步骤可重复验证 |
| 更早的 Remastered | 在隔离副本上用对应历史版本完成迁移到 86，核对无误后再用 Rust 版预检 |
| 官方 Wallos，例如 `v6.2.1` | 新建独立实例，在个人资料页导入官方 JSON v1。先在空账户演练，确认后再使用 |
| 空文件、未知序列、缺列、损坏或更新的数据库 | 停止升级并查明来源。保留原始文件和日志，不手动补写版本记录 |

官方和 Remastered 的迁移编号各自独立。官方 JSON 用于交换账户数据，导入会替换目标账户的相关业务数据。完整迁移和灾难恢复请使用同分支的数据库与媒体备份。第三方导出可能没有本分支的账本、价格规则、附件、身份和权限信息。

## 从 Go 版切换到 Rust 版

对已经使用 Go 版 `v6.2.1-remastered.1` 至 `.4` 或 Rust 版 `.5`、`.6` 的实例，**保留数据库、媒体和配置，替换应用镜像**。Rust 进程直接打开既有的 SQLite 数据库。账本 ID、账户归属、金额、价格规则、付款快照、预演版本、MCP 凭据和撤销记录沿用原值。正常切换不需要导出或导入 JSON。

1. 核对原 Compose 项目、服务名、挂载、用户和回退镜像。创建一致性备份并在独立目录验证。按 [README](../README.md#全新安装) 下载三个附件并校验，**只执行到 `docker load`**。
2. 在**原项目**中将服务镜像改为 `wallos-remastered:v6.2.1-remastered.7`，保持 `WALLOS_REQUIRE_EXISTING_DB=1`。下列命令假设服务名是 `wallos`。维护期间不要同时运行两个带调度器的服务。
3. 安排短暂的停写窗口。停写后再保留一份完整快照。先确认检查结果，再启动新版。

```bash
docker compose config --quiet
docker compose run --rm --no-deps --pull never wallos preflight
docker compose stop wallos
# 在这里保存停写后的 db、logos、backups 和配置
docker compose run --rm --no-deps --pull never wallos preflight --keep &&
docker compose run --rm --no-deps --pull never wallos verify &&
docker compose up -d --no-build --pull never wallos
docker compose ps
docker compose exec -T wallos /usr/local/bin/wallos verify
```

4. 完成[验收](#3-验收)。旧标签页建议在保存工作后重新打开一次，以获取新的静态资源。日常操作没有每 30 分钟刷新页面的要求。
5. 从 `.4`、`.5` 或 `.6` 升级且结构仍为 87/1 时，回退优先换回已验证的升级前镜像并重建同一服务，保留上线后的写入。切勿把旧 PHP 86 程序直接连接到这个库。其他来源的回退按下文处理。

### 接口与客户端

- 已有 MCP 地址 `/api/agent/mcp.php`、JSON HTTP 接口和 `/agent.php` 保持不变。客户端可以复用原有连接，调用 `wallos_context` 核对账户和范围。仍按权限发现工具，升级不会给旧密钥增加写入或删除权限。
- 原网页地址、会话 Cookie、移动应用授权、日历订阅、通知和 Web Push 继续使用原约定。`.php` 是兼容路径，镜像内只有一个 Rust 服务处理请求和定时任务。
- 保持同一个 HTTPS 域名和已有的代理信任设置。仅对已验证的代理接收转发头。访问日志、MCP 连接和备份可能包含敏感信息，切勿在公开工单中附上原件。

## 旧版 Remastered 实例与迁移细节

### 1. 盘点与备份

1. 记下当前镜像 ID、配置、Compose 项目名、服务名、端口、网络、代理地址和三处数据挂载。`docker inspect --format '{{json .Mounts}}' <容器名>` 可以在本机查看实际路径。不要公开配置或容器环境变量。
2. 在旧版管理页创建完整备份并验证。把归档与服务配置保存在独立的受限存储。保留旧镜像。确有需要时可用 `docker image save` 另存。
3. 下载[对应 Release](https://github.com/KanameMadoka520/Wallos-Remastered/releases/tag/v6.2.1-remastered.7)的镜像、`compose.new.yaml` 和 `SHA256SUMS` 到单独目录，执行 `sha256sum -c SHA256SUMS` 与 `docker load -i wallos-remastered-v6.2.1-remastered.7-linux-amd64.tar.gz`。已有实例只需加载镜像。
4. 另存旧 Compose 配置，参考[已有实例模板](../docker-compose.yaml)调整原项目。确保有充足磁盘空间，可同时容纳原库、预检的两份数据库副本、WAL、备份归档与解压后的媒体。
5. 建议先把数据和媒体的完整副本挂到一个与公网和生产网络隔离的测试容器，配置 `WALLOS_CRON_ENABLED=0`，避免发送提醒或重复续期。真实备份包含敏感信息，限制访问并在验收后安全清理。

| 保持不变 | 迁移旧 PHP 部署时的调整 |
| --- | --- |
| 公开域名、外层端口、账户与数据挂载 | 容器目标端口改为 `8282`。例如 `127.0.0.1:18282:8282` |
| 数据库目录 `/var/www/html/db` | 必须挂目录，以便 SQLite 在同一目录管理 WAL、共享内存和恢复标记 |
| 媒体目录 `/var/www/html/images/uploads/logos` | 保留完整的文件层级，包括头像和订阅图片 |
| 备份目录 `/var/www/html/backups` | 原有备份继续保留。预检保留的数据库快照不含图片 |
| 旧网页链接、MCP 和 JSON HTTP URL | 反向代理将请求整体交给 Rust 服务。移除转发到 FastCGI、旧 PHP 配置和源代码的挂载 |
| 容器数据的所有权 | 镜像默认 UID/GID 为 `82:82`。如用其他运行身份，应确认其对三个目录都有写入权 |
| 线上实例要求数据库已存在 | 固定 `WALLOS_REQUIRE_EXISTING_DB=1`。对绑定挂载设置 `create_host_path: false` |

只把新版镜像指向上述三个数据目录。将旧源码挂载到整个 `/var/www/html` 会遮住新版静态文件。若旧容器使用 `command` 或 `entrypoint` 启动 PHP 或 Nginx，请一并移除。

### 2. 预检与切换

以下命令使用已经映射到正确路径的新版 Compose 配置，服务名为 `wallos`。在旧服务仍然运行时可执行预检。切换前停止旧容器和其他写入方，暂停外部计划任务。

```bash
docker compose run --rm --no-deps wallos preflight --keep
```

`preflight` 以 SQLite 一致性快照读取已提交数据，包含 WAL 中的变更。它在第二份副本上执行两次迁移，然后逐表检查原行、字段内容和 SQLite 存储类型，验证完整性和外键。原表只允许多出本次迁移记录。`--keep` 会在备份卷保留一个仅运行用户可读写的 `preflight-*.db`。这个文件包含凭据等私密数据。默认会清理临时工作目录。需要支持硬链接的本地文件系统。

预检用 `mode=ro` 和 `query_only` 读取源库。请保留数据目录的正常挂载权限。[SQLite WAL 模式](https://www.sqlite.org/wal.html#read_only_databases)下，如果尚无 `-wal` 和 `-shm` 辅助文件，读连接也可能需要在目录里创建它们。把整个目录挂成只读可能报 `unable to open database file (14)`。不要删除辅助文件或对运行中的数据库启用 `immutable=1`。若只能读取只读介质，请先用 SQLite 备份接口生成一致性副本，再在可写的隔离目录中预检。

**预检成功后再进入维护窗口。** 确认旧服务已停写，最后一次完整保存数据库目录、媒体目录和配置，再运行一次预检。禁止在有写入时只复制主数据库文件。若使用相同 Compose 项目和服务名，可按下列顺序操作。任一步出现错误就停止，先保留现场。

```bash
docker compose stop wallos
# 在这里完成停写状态下的最终备份
docker compose run --rm --no-deps wallos preflight --keep &&
docker compose run --rm --no-deps wallos migrate &&
docker compose run --rm --no-deps wallos verify &&
docker compose up -d --no-build --pull never wallos
```

- `migrate` 必须找到既有数据库。新装用服务启动命令初始化。启动服务也会在监听前检查结构并完成必要迁移。
- `verify` 以只读方式检查结构、迁移标记、完整性和外键。`verify` 不会代替升级演练或对照媒体目录。
- [兼容迁移](../core/schema/from86.sql)新增会话版本、彩色分页、多 AI 配置、独立日历凭据、已付撤销状态等。[原生结构](../core/schema/native.sql)增加账期参数、续费锚点、会话和认证挑战、设备凭据、计划任务、实例通知及相关索引。
- 版本 87 的 `migrations/000087.php` 仅作为旧格式标记存储。所有结构变更由 Rust 服务在事务中执行。新安装使用[内置基线](../core/schema/baseline.sql)。

### 3. 验收

```bash
docker compose ps
docker compose exec wallos /usr/local/bin/wallos version
docker compose exec wallos /usr/local/bin/wallos verify
curl -fsS http://127.0.0.1:18282/health
curl -fsS http://127.0.0.1:18282/health.php
```

检查公网入口使用 HTTPS，旧探针返回 `OK`。核对账户数量、订阅、回收站、主币种、账本、价格规则、分类、付款人、页面、AI 配置和媒体。分别打开仪表盘、订阅、统计、日历、个人资料、MCP 和管理页。检查本月日历、月底账期和下次付款日。已有 MCP 客户端先调用 `wallos_context`、`tools/list` 再做只读查询。写入、删除、还原和真实通知测试只在已授权的隔离账户中执行。

旧 PHP 进程的临时会话没有导入原生会话表，切换前先保存表单。部分浏览器需要重新登录。已签发的 Agent 密钥保留原来的范围、有效期和撤销状态。日历订阅请从日历页复制独立的日历链接。旧个人 API 密钥不能代替日历凭据。

### 4. 回退与恢复

同结构的 `.4`、`.5`、`.6` 和 `.7` 支持在隔离环境下互相验证和恢复完整备份。请在切换前验证当前数据、备份与回退程序。跨越数据库结构版本的实例要单独演练。

- 预检失败时原库未执行迁移，仍可使用旧服务。迁移事务若失败，请先核对错误和原始版本。切勿删库、重建空库或手工伪造版本标记。
- 如果启动后的验收失败，先阻断写入并停止新服务，保留失败现场。不要假定所有旧程序都能读取新版结构。将停写备份还原到**独立目录**，用保留的旧镜像和配置离线验证。确认时间点、金额和媒体都正确后再切换挂载。
- 如果新服务已接收写入，先保存新快照并逐项核对增量。直接覆盖旧副本会丢失上线后的记录。优先尝试修复新版程序。
- 管理员完整归档包含数据库、媒体及 SHA-256 清单。恢复前先验证归档，在隔离环境试恢复。恢复会替换整套数据并使原会话失效，可能恢复归档时有效的凭据，需要复核撤销状态。恢复过程由独占锁和恢复日志保护。中断后保留日志和相关文件，按错误信息完成恢复。
- 个人资料页的账户 JSON 导入仅用于账户级交换。恢复整库请使用完整备份。首次安装的本地恢复还要求空实例、直接的本地连接和安装确认令牌。

## 网络与配置

把附加环境变量显式传给 Compose 服务。未在 Compose 的 `environment` 或 `env_file` 中引用的变量，单独写进 `.env` 可能只参与 Compose 插值。

| 变量 | 说明 |
| --- | --- |
| `WALLOS_BASE_URL` | 公共源，例如 `https://wallos.example.org`。使用域名根路径，不带查询、片段和额外路径 |
| `WALLOS_TRUSTED_PROXIES` | 逗号分隔的直连代理 IP 或 CIDR。只信任实测的代理地址，限制客户端直连后端 |
| `WALLOS_LISTEN` | 默认 `:8282`。修改容器内部端口需同步映射和探针 |
| `WALLOS_ROOT`、`WALLOS_DB_PATH` | 默认根目录 `/var/www/html`，数据库 `db/wallos.db`。一般保留默认值 |
| `TZ`、`WALLOS_CRON_ENABLED` | 实例时区与内置调度器开关。账户时区和备份时区可以独立设置 |
| `WALLOS_AGENT_ALLOWED_ORIGINS` | 对携带 Origin 的 Agent 请求按来源精确放行，详见 [MCP 说明](agent-api.md) |
| `OIDC_ISSUER`、`OIDC_CLIENT_ID`、`OIDC_CLIENT_SECRET_FILE`、`OIDC_REDIRECT_URL` | 发现模式的常用参数。还需按实例设置 `OIDC_ENABLED`、自动开户、邮箱验证和本地登录策略 |
| `WALLOS_SMTP_HOST`、`WALLOS_SMTP_PORT`、`WALLOS_SMTP_ENCRYPTION`、`WALLOS_SMTP_USERNAME`、`WALLOS_SMTP_PASSWORD_FILE`、`WALLOS_SMTP_FROM` | 部署管理的邮件服务。需要验证投递时使用独立测试接收方 |
| `WALLOS_TELEGRAM_BOT_TOKEN_FILE`、`WALLOS_NTFY_SERVER`、`WALLOS_NTFY_HEADERS_FILE`、`WALLOS_GOTIFY_SERVER`、`WALLOS_PUSHOVER_TOKEN_FILE` | 可集中配置实例级服务端。个人接收目标和令牌继续由各用户管理 |
| `http_proxy`、`https_proxy`、`all_proxy`、`no_proxy` | 应用出站 HTTP 代理使用小写变量。支持 HTTP、HTTPS、SOCKS4/4a 和 SOCKS5/5h。代理须能连接经校验的目标地址 |
| `SSRF_ALLOWLIST` | 受控的本地目标例外，按精确主机与端口配置。普通用户还受后台的本地目标开关限制 |
| `DEMO_MODE` | 演示模式会限制敏感操作和 Agent 入口。请使用独立的示例实例 |

密钥文件应只读挂载，并允许容器用户读取。外部注入的值不回写到 SQLite。服务端设置与个人接收目标分开。OIDC 先在保留管理员本地入口的情况下验证登录和退出，核对回调地址后再选择是否关闭密码登录。

反向代理示例适用于由同一台主机直接终止 HTTPS 的 Nginx。已有多层代理时应在最外层覆盖客户端伪造的转发头，只允许受信内层代理追加。

```nginx
location / {
    proxy_pass http://127.0.0.1:18282;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Authorization $http_authorization;
    proxy_read_timeout 245s;
}
```

按实际备份、附件大小和带宽设置上传限制与超时，确保请求不会被其他 PHP 路由规则接管。访问日志中避免记录凭据、日历 URL 查询串和用户提交的表单正文。

## 定时任务

内置调度器每分钟检查一次。自动任务在 SQLite 中按任务、账户和时段登记，避免同一时段因并发触发或重启而重复执行。建议单实例写入本地 SQLite，不要同时运行旧版 cron。若另有调度系统，请禁用内置调度，定期执行 `/usr/local/bin/wallos job tick`。手动执行具体任务会产生实际副作用。

| 任务 | 正常调度窗口 |
| --- | --- |
| 到期推进、汇率、提醒和取消通知 | 按账户时区分别在 01 时起、02 时、09 时、08 时运行 |
| 费用历史、每周与每月 AI | 周一 01 时 30 分起、周一 03 时 30 分起、每月 1 日 04 时。AI 取决于用户启用的计划 |
| 验证与重置邮件 | 每两分钟检查待投递队列 |
| 清理、延期删除 | 实例时区 03 时和 03 时 20 分起 |
| 自动备份 | 备份时区 03 时 40 分起。默认保留 14 天，可配置为 1 到 365 天 |

调度记录用于防重复，外部服务失败后请检查任务状态和目标系统的实际投递情况。实例停止期间错过的时间窗无法保证全部补发。不要把提醒、AI 调用等有副作用的任务当作健康检查。

## 与上游的关系

本分支对照 [Wallos v6.2.1](https://github.com/ellite/Wallos/releases/tag/v6.2.1) 和[官方发布记录](https://github.com/ellite/Wallos/blob/v6.2.1/CHANGELOG.md)实现功能。上游[镜像构建](https://github.com/ellite/Wallos/blob/v6.2.1/Dockerfile)仍使用 PHP。Remastered 的后端、数据库版本、容器和部分交互独立维护。

| 上游能力 | 本分支的实现与兼容说明 |
| --- | --- |
| 5.11 账期、文件夹、已付状态、通知 | 彩色分页对应文件夹，独立显示月均费用。统计和日历支持自定义账期。按应付日查询实付，提醒、待付和取消日期分别处理。网页快捷已付遵循本分支账本推进规则，移动端标记可单独撤销 |
| 5.12 至 5.13 AI、统计、日历和语言 | 多 AI 配置与活动服务商、分类翻译预览、按实际金额分桶的价格分布、币种和周期拆分、累计费用估算、独立日历凭据及印地语 |
| 6.0 账户与移动接口 | [移动 API](mobile-api.md)覆盖用户、资料、订阅、引用、配置、AI、通知和管理员操作。支持 JSON v1 双向交换，额外字段保存本分支账本与媒体信息 |
| 6.0.1 至 6.2.0 | 计划任务去重、代理、图标主题、演示模式、登录选项及首个账户注册。可不指定付款方式 |
| 6.2.1 | 登录凭据失效、敏感操作再确认、用户身份检查、SMTP 与出站目标校验、按账户投递取消提醒 |
| Remastered 定制 | 多付款人与分类、付款快照、优惠规则、回收站、媒体、截图隐私、主题、动态背景、管理与备份、可撤销的 Agent 密钥及 [MCP 工具](tool-catalog.md) |

Web 和 API 使用同一账本。月均费用将启用且计入统计的周期订阅按基础价格折算，过滤多付款人和分类时按比例分摊。按当前价格计算的累计费用是估算值，和实际支付的历史记录分开。月历的预计付款与实付通过订阅和应付日期匹配，避免同一笔记录重复显示。
