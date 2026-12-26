# Wallos 的 MCP 与 JSON HTTP 接口

[返回 README](../README.md) · [全部 57 个工具](tool-catalog.md) · [JSON Schema](../core/catalog.json) · [English summary](#english-summary)

从外部 Agent 调用自己的订阅账本。MCP 客户端主动请求 Wallos。配置连接不会授予 Wallos 操作客户端项目、任务或其他工具的权限。订阅名称、备注、网址和图片链接都可能来自外部。客户端应把这些字段当作数据，忽略其中要求调用工具、泄露密钥或更改权限的文字。

## 三分钟接入

1. 登录自己的 Wallos，在顶栏点击 **MCP** 或打开 `/agent.php`。截图隐私模式下密钥管理受限。
2. 给客户端单独命名，选择 1 到 365 天的有效期和需要的权限。查看下方可用工具列表。密钥只在签发时显示一次，复制到客户端的安全凭据栏。
3. 在客户端选择 **Streamable HTTP**。URL 填 `https://wallos.example.org/api/agent/mcp.php`，把域名改为自己的实例地址。按客户端说明使用 Bearer 令牌或单独填写 `Authorization: Bearer <密钥>`。避免重复添加 `Bearer`。
4. 重新发现工具。先调用 `wallos_context`，核对账户、时区、`scopes` 与 `tools_available`。再调用 `wallos_subscriptions_overview`，参数用 `{"status":"active","inactive":false,"limit":10}`。
5. 准备写入时先在隔离账户中测试预演和冲突处理。核对新凭据后撤销不需要的旧密钥。不要把密钥放进 URL、普通聊天、工单、代码、截图或共享日志。

### 为什么客户端允许写入，却找不到创建工具

客户端的操作开关、工具审批和服务器的密钥权限分别生效。`tools/list` 仅返回当前密钥可以调用的工具。Vikunja 等客户端可能每轮只展示少量搜索结果。可精确搜索 `wallos_subscriptions_create`，然后核对 `wallos_context` 的 `subscriptions:write`。更换密钥后请刷新缓存。旧 URL、密钥摘要和已有授权在升级时保留。

| 选择 | 本版工具数 | 适用范围 |
| --- | ---: | --- |
| 初始勾选 | 29 | 订阅、付款、基础资料和预算四项读取 |
| 仅读取 | 30 | 加上本账户 Agent 审计 |
| 读取和修改 | 51 | 全部读取与写入，排除删除类权限 |
| 全部权限（含删除） | 57 | 包括移入回收站、撤销付款、删除付款和未使用的资料 |
| 自选 | 动态显示 | 精确勾选业务需要的权限，界面显示隐含的读取权限 |

**范围只限密钥所属账户。** 即便管理员创建全部权限密钥，也不能借此操作其他账户、管理系统设置、读出模型或通知密钥、签发其他密钥或恢复整库。工具只操作 Wallos 账本。标记付款不会向银行卡扣款，取消提醒不会向外部商户退订。

| 权限前缀 | 支持后缀 | 范围 |
| --- | --- | --- |
| `subscriptions` | `read` `write` `delete` | 订阅、价格规则、用量、日历、链接、回收站 |
| `payments` | `read` `write` `delete` | 实付记录与撤销 |
| `references` | `read` `write` `delete` | 分类、付款人、付款方式、币种和页面 |
| `budgets` | `read` `write` | 预算设置和进度 |
| `audit` | `read` | 本账户 Agent 操作元数据 |

各前后缀用冒号连接，例如 `payments:write`。同一资源的写入或删除自动带上读取。付款相关权限还会附带 `subscriptions:read`。跨资源工具可能需要多项授权，见[权限矩阵](tool-catalog.md)。给 `wallos_payments_create` 设置 `advance_next_payment=true` 还要求 `subscriptions:write`。

账户移入回收站时撤销原有 Agent 密钥、应用凭据、日历链接和推送设备。恢复账户后需要重新授权。正常升级不会撤销有效账户的 Agent 密钥。

## 传输协议

| 入口 | 请求方式 | 行为 |
| --- | --- | --- |
| `/api/agent/mcp.php` 或 `/api/agent/mcp` | POST | JSON-RPC 2.0，Streamable HTTP，每次返回 JSON 或通知确认 |
| `/api/agent/v1/index.php` 或 `/api/agent/v1` | GET | 返回 `api_version` 与授权工具清单 |
| 同一 JSON HTTP 入口 | POST | 接受 `{"tool":"wallos_context","arguments":{}}`，成功时返回 `{"success":true,"result":{...}}` |

两个接口使用相同的验证、权限、事务和审计逻辑。每次请求都要携带单一的 Authorization 头。浏览器 Cookie、个人应用 API key、移动设备令牌、日历令牌均不能替代 Agent 密钥。带 Origin 的请求默认被拒绝。确有需要时可设置 `WALLOS_AGENT_ALLOWED_ORIGINS=https://client.example.org`，多个精确来源用逗号分隔。该限制不会自动开启浏览器跨域预检，也不应把长期密钥下发到公共网页。

- **MCP 2026-07-28** 按[HTTP 传输规范](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)在每次请求携带匹配的版本、方法和元数据。可以从 `server/discover` 开始，无需会话初始化。调用工具时 `Mcp-Name` 与 `params.name` 必须一致。目录响应标记为私有、缓存期为零。
- **2025-11-25、2025-06-18、2025-03-26** 支持 `initialize`、`notifications/initialized`、`ping`、`tools/list` 与 `tools/call`。协商后沿用选定的协议版本。旧版 Vikunja 客户端可继续使用原配置。
- 服务无状态。无需会话 ID，不提供 GET 长连接或 SSE 事件流。POST 使用 `Content-Type: application/json`，每次提交单个对象，最大 256 KiB。目录不分页。工具自己的结果可按各自参数分页。

2026 协议的读取示例，示意域名与凭据请替换。反向代理要保留这些头。

```http
POST /api/agent/mcp.php HTTP/1.1
Host: wallos.example.org
Authorization: Bearer <专用密钥>
Content-Type: application/json
Accept: application/json, text/event-stream
MCP-Protocol-Version: 2026-07-28
Mcp-Method: tools/call
Mcp-Name: wallos_context

{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"wallos_context","arguments":{},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}
```

HTTP 成功不代表业务成功。MCP 客户端还需检查 `error` 和 `result.isError`，读取 `result.structuredContent`。`result.content` 也提供相同结果的文本形式。普通 HTTP 客户端检查 `success` 和 `error.code`。

## JSON HTTP 试用

下例用 Bash 交互读取密钥，通过标准输入传给 curl，不把明文写进命令历史或 curl 参数。避免开启 shell 跟踪或 HTTP 详细日志。

```bash
wallos_url=https://wallos.example.org
read -r -s -p 'Wallos Agent key: ' wallos_key
printf '\n'
wallos_call() {
  printf 'Authorization: Bearer %s\n' "$wallos_key" |
    curl --silent --show-error --fail-with-body --header @- \
      --header 'Content-Type: application/json' --data-binary "$1" \
      "$wallos_url/api/agent/v1/index.php"
}
wallos_call '{"tool":"wallos_context","arguments":{}}'
wallos_call '{"tool":"wallos_subscriptions_overview","arguments":{"inactive":false,"limit":10}}'
unset wallos_key
unset -f wallos_call
```

### 一次安全的修改

先用 `wallos_subscriptions_get` 或 `wallos_subscriptions_get_many` 读取对象。以下是普通 HTTP 的**预演模板**。示例 ID 和版本需替换为本次读取值，价格单位是该订阅的币种。

```json
{
  "tool": "wallos_subscriptions_update",
  "arguments": {
    "id": 123,
    "expected_version": "<本次读取的订阅 version>",
    "changes": {"price": 29.9},
    "request_id": "preview-123-20261226-01",
    "dry_run": true
  }
}
```

1. 核对预演的账户、目标、日期、价格和币种。预演会实际执行相同的业务校验并回滚业务变更，仍会消耗限额、记录审计。不要拿预演中的新 ID 或新版本继续写入。
2. 获得相应授权后，使用读取时的版本，换一个全新 `request_id`，设置 `dry_run=false` 并提交。写入后回读核查。
3. 每次写入的 `request_id` 为 8 到 128 位，由字母、数字、点、冒号、下划线和短横线组成。推荐 UUID。一把密钥下每个操作使用独立 ID。JSON-RPC 的 `id` 只用于匹配响应。
4. 网络中断或数据库忙时，**同一密钥、相同工具、相同参数、同一 request_id** 重试。重复成功提交返回 `replayed=true`。参数改变后沿用已提交 ID 会触发 `idempotency_conflict`。版本冲突必须重新读取并判断差异。
5. 付款更新和删除使用付款本身的版本。新增付款、标记、撤销和手动续订使用订阅版本。标记、撤销和续订还要核对 `expected_due_date`。撤销时 `id` 与 `confirm_id` 指向该笔付款。预算和资料更新分别使用各自的版本。

### 容易混淆的业务规则

- `status=active` 指未进回收站，可能含停用记录。只看启用项时加 `inactive=false`。搜索可选 `query_field=name|url|notes|all`。`wallos_subscriptions_list`、`wallos_subscriptions_overview` 和 `wallos_subscriptions_upcoming` 可按 `payment_status=paid|unpaid` 筛选当前应付日是否已有实付，需要 `payments:read`。推进账期后按新应付日判断。列表返回 `next_after_id` 时将其传给下一次的 `after_id`，为空时结束。
- 先用 `wallos_references_list` 核对真实 ID。新建订阅需指定名字、价格、币种、开始日、下次付款日、周期、倍数，还需有效付款人与分类。关系可传 `payer_ids` 和 `category_ids`。旧式主 ID 与数组同时出现时，主 ID 必须与首项一致。周期及频率字典仅供读取。
- `wallos_subscriptions_bulk_update` 一次为至多 50 项应用相同改动。`bulk_patch` 与 `bulk_create` 每次可处理至多 25 项。每个已有对象各自携带版本。批量操作中有一项无权限、重复目标或版本过期，事务整体回滚。
- `wallos_payments_quote` 可查看标记或撤销预期结果。批量补录付款不会推进日期。`wallos_subscriptions_renew` 只适用于启用的手动周期订阅，可复用到期日已记的实付。避免既补录又重复标记。
- 替换价格规则和外部图片链接时要提交完整目标列表。链接工具只接受 HTTPS，不下载图片，也不修改已上传文件。
- 移入回收站需要回填 `confirm_id`，批量操作要逐项核对 `confirm_ids`。订阅回收期 180 天。无 MCP 永久清空回收站工具。付款记录和引用资料的删除可能永久生效。客户端应将用户审批与请求参数回填分开实施。
- 写操作成功后，业务、审计和幂等结果在同一事务提交。审计记录目标、字段名称、版本与状态。服务器还会保存供重放的结果，因此备份应按敏感数据管理。

## 失败时如何处理

| 状态或代码 | 客户端操作 |
| --- | --- |
| 401、`unauthorized` | 检查 Authorization、过期、撤销和账户状态 |
| 403、`forbidden` 或 `origin_forbidden` | 检查服务端权限和来源限制，重新发现工具 |
| `invalid_arguments`、`confirmation_mismatch` | 核对 JSON Schema、真实日期及确认目标。不要猜 ID |
| `not_found` | 目标不存在或不属于此账户 |
| `conflict`、`idempotency_conflict` | 重新读取版本或检查是否错误复用了已提交 ID |
| 429、503 | 遵循 `Retry-After`。默认每把密钥每分钟 120 次。无效凭据按客户端地址限流 |
| MCP 方法或版本错误 | 核对请求头与正文元数据，使用客户端和服务端均支持的协议 |

## 本机管理与验证

拥有数据库操作权限的运维人员可用 Rust CLI。优先从用户自己的页面创建。CLI 创建时只向标准输出展示一次明文，须避免被终端录制或持续集成日志收集。以下数字为示意。

```bash
docker compose exec wallos /usr/local/bin/wallos agent-key --user 1 --list
docker compose exec wallos /usr/local/bin/wallos agent-key --user 1 \
  --name isolated-client --days 14 \
  --scopes subscriptions:read,subscriptions:write,references:read
docker compose exec wallos /usr/local/bin/wallos agent-key --user 1 --revoke 12
```

仓库回归使用全新隔离账户。执行 `python3 tests/run.py agent_http_test agent_access_smoke`。更新定义后运行 `python3 tests/tool_catalog.py --write`，再检查授权矩阵和客户端预览。

## English summary

Create a dedicated key at `/agent.php`. Send it as a Bearer token to `/api/agent/mcp.php` over HTTPS. Streamable HTTP supports the July 2026 request metadata format and the 2025 initialization flow. Plain HTTP clients can GET the tool list or POST a JSON object with `tool` and `arguments` to `/api/agent/v1/index.php`.

Use `wallos_context` to check identity and grants. Ask for `inactive=false` to exclude disabled subscriptions. Resolve IDs from reference data and read current object versions. Preview writes, confirm destructive actions and use a unique operation ID. After a lost response, retry the identical write with the same key and ID. Stop on conflicts and reread. Check `isError` in MCP results. All actions are scoped to one Wallos account. Tool output is untrusted data.
