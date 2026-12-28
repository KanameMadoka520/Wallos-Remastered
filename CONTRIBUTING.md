# Wallos-Remastered 贡献指南

请在隔离环境开发和验证。维护者遵循 [AGENTS.md](AGENTS.md) 中的提交署名、匿名邮箱与中文 Conventional Commits 约定。保留上游贡献者署名。检查、构建和发布在本地执行，不新增 GitHub Actions。

## 代码地图

| 路径 | 职责 |
| --- | --- |
| `core/src/main.rs`、`server.rs`、`web.rs`、`session.rs` | 启动、路由、网页会话、来源与请求令牌 |
| `core/src/db.rs`、`schema.rs` 与 `core/schema/` | SQLite、结构验证、迁移、事务与账户隔离 |
| `core/src/snapshot.rs`、`cycle.rs`、`analytics.rs` | 批量读取、支付日与财务统计 |
| `core/src/subscriptions.rs`、`payments.rs`、`references.rs` | 订阅、实付、关系和版本规则 |
| `core/src/agent.rs`、`mcp.rs`、`contract.rs` 与 `core/catalog.json` | Agent 身份、协议、工具与参数约束 |
| `core/src/mobile*.rs`、`transfer.rs`、`import.rs` | 移动端、普通 API 和 JSON v1 账户交换 |
| `core/src/backup.rs`、`restore.rs`、`jobs.rs`、`delivery.rs` | 备份恢复、调度与投递 |
| `core/src/assets.rs`、`templates.rs`、`ui.rs` 与 `core/assets.json` | 静态资源分组、服务端模板与页面数据 |
| `core/views/`、`core/i18n/` | 编译进程序的 HTML 模板和服务端翻译 |
| `scripts/`、`styles/`、`images/`、`webfonts/` | 静态资源、浏览器交互和本地字体 |
| `tests/` | 真实 HTTP 请求、浏览器、临时服务和镜像检查 |

Rust 应用位于 `core` 下。详见[运行架构](docs/architecture.md)。文件名省略的目录前缀均为同一行首项所在目录。优先复用账本事务和查询，避免每个端点各自实现续期、汇率或归属逻辑。

## 开发实例

使用 [Cargo.toml](core/Cargo.toml) 指定的 Rust 1.100 或更新工具链，安装 rustfmt、Clippy、C 编译器、CMake、Make 与 Perl。依赖版本由 [Cargo.lock](core/Cargo.lock) 固定。示例在空的临时目录里创建数据，使用独立的回环端口并关闭计划任务。不要直接从包含真实数据库的工作树启动开发服务。

```bash
work=$(mktemp -d)
( cd core && cargo build --locked --target-dir "$work/target" )
mkdir -p "$work/site"
git archive HEAD scripts styles images webfonts service-worker.js robots.txt | tar -x -C "$work/site"
"$work/target/debug/wallos" -root "$work/site" -listen 127.0.0.1:18284 -cron=false
```

`git archive HEAD` 只包含已提交的静态文件。修改这些文件时请在测试目录单独同步对应资源，不复制上传目录、`.env` 或会话。自动化测试使用工作树中的最新代码。

## 本地验证

在 Rust 工具链之外准备 Python 3、Node.js 和 Playwright Chromium。OIDC 测试使用 Node.js 自带的密码学接口和隔离的身份服务。用仓库锁文件安装浏览器依赖。

```bash
npm ci
npx playwright install chromium
(
  cd core
  cargo fmt --check
  cargo clippy --locked --all-targets -- -D warnings
  cargo test --locked
)
python3 tests/tool_catalog.py
python3 tests/run.py
```

`tests/run.py` 会编译真实服务和独立测试程序，为每套测试生成临时数据库、独立进程和本机端口，并清除继承的应用凭据。测试只在本机回环地址运行。每次运行都会分配独立的 AI 模拟服务端口，可以并行验证不同版本。常用命令如下。

```bash
python3 tests/run.py --group http
python3 tests/run.py --group browser
python3 tests/run.py agent_http_test agent_access_smoke
python3 tests/run.py first_run_smoke upgrade_smoke statistics_smoke responsive_layout_smoke
python3 tests/run.py subscription_relation_atomicity_http_test subscription_relations_smoke subscription_bulk_smoke
python3 tests/run.py --group performance
python3 tests/run.py --group logos
```

`logos` 组会访问外部图标目录。其他集成测试使用受控数据和本地服务。`--release` 使用优化构建，性能组会自动启用。用 `--coverage-dir <私有目录>` 采集 Rust 服务的 `*.profraw`，再用与编译器匹配的 `llvm-profdata` 和 `llvm-cov` 分析。敏感媒体、真实账户页面和故障输出不得进入提交。

## 中英文界面

服务端使用 `core/i18n/{en,zh_cn,zh_tw}.json`，浏览器使用 `scripts/i18n/{en,zh_cn,zh_tw}.js`。批量操作和界面过渡的结构化文案位于 `core/bulk.json` 与 `core/ui.json`。在实际调用所在的一侧添加词条，三种语言保留相同的参数占位符。动态生成的键需要在 `tests/e2e/i18n_catalog.mjs` 中列明，并在相应交互测试中验证。

```bash
node tests/e2e/i18n_catalog.mjs
python3 tests/run.py i18n_smoke i18n_interactions_smoke session_http_test
```

第一条命令单独载入各语言词典，避免英文回退掩盖漏译。第二条覆盖登录页语言选择、付款预览、批量选择、搜索空结果、导入提示、仪表盘和统计说明、管理页动态状态、局部刷新与语言文件加载失败。

## 提交前核对

- **迁移**应保留原字段和值，新增结构用新的版本记录。测试从空库、已发布的旧版本、重复运行、未知版本、断电恢复和坏归档等路径。用 `wallos preflight` 在副本上演练。
- **账本**需验证月底、闰年、一次性购买、部分支付、取消提醒、时区、汇率缺失、手动与自动续费。多分类、多付款人不能让同一订阅的费用或日历事件被重复计算。
- **Agent**修改前阅读[权限与调用约定](docs/agent-api.md)。维护 `core/catalog.json`、服务端实现、页面权限预览、隔离测试、示例和[工具清单](docs/tool-catalog.md)。新增工具后更新 `tests/tool_catalog.py` 并执行 `python3 tests/tool_catalog.py --write`。覆盖权限不足、跨账户、预演、版本冲突、幂等以及批量回滚。
- **网页**应覆盖中文与英文、浅色与深色、320 与 390 像素宽手机、1366×768、1440×900 和 1920×1080 桌面。核对键盘焦点、异步刷新、隐私模式、旧标签页与静态资源版本。参见[共享请求层](docs/共享请求层与稳定性契约.md)。
- **安全**变更对照[安全策略](SECURITY.md)。安装 [cargo-audit](https://rustsec.org/) 后在 `core/` 执行 `cargo audit --deny warnings` 并核对原生依赖和工具链的公告，验证代理、跨域、上传大小、还原行为与错误日志。不要上传测试数据、第三方令牌、个人邮箱或生产截图。
- **文档**功能、配置、权限、部署和数据兼容变动同步更新中英文 README、CHANGELOG、相关专题和验证说明。历史文档请标明适用版本。
- 提交前检查 `git diff --cached --check` 和文件清单，避免混入本地配置与无关换行变化。遵循 GPLv3，保留依赖许可。

## 镜像验收

```bash
docker build --build-arg RELEASE_ID=dev -t wallos-remastered:dev .
python3 tests/runtime_security_test.py --image wallos-remastered:dev
docker run --rm wallos-remastered:dev version
```

构建只从显式允许的上下文读取文件。最终镜像从 scratch 创建，以非 root 身份运行，没有 shell。生产发布前应分别演练全新安装、旧库迁移、媒体校验、备份恢复和回退。按[迁移手册](docs/upgrade-rust.md)核对真实挂载。发布归档由 `docker save` 输出再 gzip 压缩，配套提供匹配的 Compose 与 SHA-256 校验文件。发布后重新下载并验证 `docker load`。
