# Logo 搜索来源与兼容性

订阅编辑表单的 Logo 搜索和设置页的自定义付款方式图标搜索现在共用来源选择器。默认仍是现有的网页搜索：DuckDuckGo 优先，失败后使用 Brave。可以切换至 selfh.st 或 Dashboard Icons，编辑搜索词并分页查看图标；每个结果显示名称和来源。选择图片后仍通过原有订阅或付款方式表单保存。

selfh.st 与 Dashboard Icons 无需配置额外密钥。目录搜索只在 Wallos 服务器取得公共索引后本地筛选；搜索词随带有 CSRF 保护的 POST 发送到本站，不会作为目录请求参数发送到上游。浏览器仅加载当前页的 PNG 预览，使用懒加载且不发送 Referer；上游仍会收到访问该 PNG 的网络请求。目录故障时保留已显示结果，可以继续选择已有结果，或切回网页搜索。切换来源或修改搜索词后，分页按钮只针对当前成功显示的查询启用，避免把旧结果的页码用于另一来源。

截图脱敏模式开启时，两处搜索入口都会阻断新查询；已经打开的搜索窗口会关闭并清空复制的查询和结果。不会通过新的搜索界面绕过订阅表单原有的脱敏保护。

## 上游对照

本实现吸收了 Wallos 官方 v5.10.4 的公共图标目录功能，参考 [官方 icon_search.php](https://github.com/ellite/Wallos/blob/v5.10.4/endpoints/logos/icon_search.php)，同时保留本分支的 DDG/Brave 搜索。上游目录格式已通过实际请求核对：

| 来源 | 公共索引 | 使用字段 | 图标路径 |
| --- | --- | --- | --- |
| [selfh.st/icons](https://github.com/selfhst/icons) | `https://raw.githubusercontent.com/selfhst/icons/main/index.json` | 数组中的 `Name`、`Reference`、`PNG: Yes` | 同仓库 `main/png/{Reference}.png` |
| [Dashboard Icons](https://github.com/homarr-labs/dashboard-icons) | `https://raw.githubusercontent.com/homarr-labs/dashboard-icons/main/tree.json` | `png` 数组中的 `.png` 文件名 | 同仓库 `main/png/{filename}` |

Dashboard Icons 的 `-light`、`-dark` 变体不重复展示，优先提供基础图标。两套目录均按固定主仓库路径请求，只返回 PNG；没有下载整个图标集合，也没有为生成搜索结果逐个请求图片。项目和单个品牌图标的权利归属以各目录仓库说明为准。

## 可选的 Google 图片搜索

每个账户可单独保存 SerpAPI 密钥。主动选择 Google 搜索时，服务器向 SerpAPI 提交查询和凭据，服务商可能按请求计费。相同账户、密钥和查询在进程中共用短时缓存，并合并重复请求。切换密钥会隔离旧结果。默认网页搜索和两套公共目录不需要此密钥。

## 请求与缓存

- 浏览器目录搜索使用 `POST /endpoints/logos/icon_search.php`，要求有效登录和 CSRF 令牌。支持 `selfhst`、`dashboardicons` 和合并目录。每页默认 24 项，最多 48 项。优先列出完全匹配的图标。
- 每个公共目录在内存缓存一小时。更新失败时最多复用上次成功取得的 24 小时内索引，并延迟一分钟重试。没有可用目录时返回 HTTP 503。重启会清除缓存。
- 目录仅接受认可的文件格式和名称。预览触发浏览器到图片来源的请求。常规网页搜索会向搜索服务商传递关键词。敏感内容建议使用本地上传。
- 点击结果只会填充表单。保存时由 Rust 服务下载并校验目标，限制响应和像素尺寸，经解码后写入 PNG，并按设置生成主题变体。付款方式和订阅仍走各自的保存路径。MCP 的订阅图片链接功能独立处理链接。

## 验证

`core/src/icons.rs` 提供目录与可选的 Google 搜索。`core/src/images.rs` 和 `core/src/media.rs` 处理图像与文件。在仓库根目录运行以下命令。第二项访问公共目录，需要联网。测试均使用临时数据。

```bash
( cd core && cargo test --locked )
python3 tests/run.py --group logos
```
