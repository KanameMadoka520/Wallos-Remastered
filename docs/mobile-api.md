# Wallos 移动端和普通应用 API

本版本对照[官方 v6.2.1 API 目录](https://github.com/ellite/Wallos/tree/v6.2.1/api)的 71 个入口，增加单设备登出。移动 API 是第一方客户端的账户接口。给自动化助手授予部分权限，请使用[独立 MCP 密钥](agent-api.md)。

## 凭据与登录

- 先请求 `GET /api/users/login_options.php`，按 `password_login`、`sso_name`、`no_users`、`registration` 和 `password_reset` 展示可用入口。首个账户是管理员。注册仍受实例开关、邀请、容量和邮箱验证约束。
- 密码登录向 `POST /api/users/login.php` 提交 `username`、`password`。启用两步验证的账户还要提交 `totp_code`。成功后安全保存 `api_key` 和 `expires_at`。每次登录签发独立的设备凭据，默认有效期六个月，个人资料页可以逐台撤销。
- 浏览器登录从 `/app_login.php?challenge=…&state=…` 开始。客户端生成 43 至 128 位 PKCE verifier，向服务器提交 SHA-256 摘要的无填充 Base64URL 编码以及独立随机 state。`sso=1` 可以开始单点登录。用户确认后跳回 `wallos://auth`。客户端核对 state，再向 `POST /api/users/app_token.php` 提交一次性 `code` 与原始 `verifier`。取消、过期、已使用或验证失败时重新开始流程。
- 请求使用 `Authorization: Bearer <设备或个人 API 密钥>` 或 `X-API-Key`。仅兼容旧表单时才通过 POST 正文传 `apiKey` 或 `api_key`。`ai/get_models` 和 `logos/set_google_search_key` 使用第三方凭据字段，必须把 Wallos 凭据放在请求头。
- GET 查询串不接受通用账户密钥。日历订阅使用独立 `wcal_` 只读链接。请保护 URL，不要将包含 token 的地址写入普通访问日志。
- 旧个人 API 密钥沿用读取权限。需要更新数据时请登录移动客户端或在个人资料页重新生成个人 API 密钥。重新生成会使旧凭据和相关设备登录失效。设备凭据与账户权限关联，管理员设备有管理能力。请勿提供给只需要操作订阅的第三方。
- `users/logout` 注销当前设备。账户状态、口令、二次认证和凭据变更会影响已授权会话，收到 401 后按当前登录选项重新认证。

## 路由索引

路径格式为 `/api/<目录>/<操作>.php`。例如 `/api/subscriptions/get_subscriptions.php`。需要登录的读取支持请求头鉴权。写入、登录、注册、换取令牌和 `ai/get_models` 使用 POST。涉及日历授权和外部凭据的操作另有权限限制。管理员目录要求管理员身份，演示模式限制敏感操作。

| 目录 | 登录与注册 | 读取 | 修改或执行 |
| --- | --- | --- | --- |
| `admin` | — | `get_admin_settings` `get_oidc_settings` `get_users` | `add_user` `backup` `delete_unused_logos` `delete_user` `restore` `run_job` `set_admin_settings` `set_disable_password_login` `set_oidc_settings` `test_smtp` |
| `ai` | — | `get_ai` `get_models` | `delete_recommendation` `generate_recommendations` `set_ai_settings` `translate_categories` |
| `categories` | — | `get_categories` | `set_categories` |
| `currencies` | — | `get_currencies` | `set_currencies` `update_rates` |
| `data` | — | `export_data` | `import_data` |
| `fixer` | — | `get_fixer` `get_usage` | `set_fixer` |
| `folders` | — | `get_folders` | `set_folders` |
| `household` | — | `get_household` | `set_household` |
| `logos` | — | `get_search_settings` `get_search_usage` `search_logos` | `set_google_search_key` |
| `notifications` | — | `get_notification_settings` | `set_notification_settings` `test_notification` |
| `payment_methods` | — | `get_payment_methods` `search_icons` | `set_payment_methods` `sort_payment_methods` |
| `settings` | — | `get_settings` | `set_settings` |
| `status` | — | `version` | — |
| `subscriptions` | — | `get_ical_feed` `get_monthly_cost` `get_period_budget` `get_subscription` `get_subscriptions` | `bulk_edit` `clone` `mark_paid` `renew` `set_subscriptions` `unmark_paid` |
| `users` | `app_token` `login` `login_options` `register` | `get_avatars` `get_calendar_token` `get_user` | `delete_account` `delete_avatar` `logout` `regenerate_api_key` `set_budget` `set_profile` `set_totp` |

## 兼容约定

1. 普通 POST 接受 JSON 或表单，图片和归档使用 multipart。成功响应通常包含 `success` 和 `status`，文件下载或订阅源直接返回文件。请同时处理 HTTP 状态码和业务错误。
2. `subscriptions/get_subscriptions` 支持 `category`、`member`、`payment`、`state`、`folder_id`、`sort`、`convert_currency` 和 `paidStatus=paid|unpaid`。多个分类、付款人仍按同一订阅汇总。`all-user-subscription` 需要管理员权限。
3. `subscriptions/set_subscriptions` 可以按 `action` 新增、编辑、删除和还原。建议更新携带读取到的 `expected_version`。冲突时先回读。`folder_id` 对应彩色分页，`payer_user_ids` 和 `category_ids` 可以表达多项。仅更新部分字段时保留其他字段和本分支扩展。
4. 手机标记已付仅针对当前应付日。只有该快捷操作产生且随后未改动的付款可以直接撤销。续订时复用已记账记录并推进账期。网页与 MCP 的快捷已付另有预演、推进和撤销规则。
5. `data/export_data` 与 `data/import_data` 使用 JSON v1 账户交换格式。本分支额外记录付款、规则、关联、媒体等扩展。导入替换账户内容，应先备份并确认。`admin/backup` 和 `admin/restore` 管理完整实例，权限与影响范围不同。
6. 应用设置中的掩码代表现有秘密。未指定秘密时保留已存值，修改服务器目标会受相应的凭据保护。由部署配置管理的字段不可经客户端覆盖。

实现见 [Rust 路由](../core/src/mobile.rs)、[认证](../core/src/mobile_auth.rs)、[订阅与付款](../core/src/mobile_subscriptions.rs)、[账户导入](../core/src/import.rs)及[管理员操作](../core/src/mobile_admin.rs)。兼容测试覆盖 HTTP 契约、测试浏览器回调和数据格式互通。具体移动 App 版本的凭据存储、系统深链和网络代理还取决于客户端实现。
