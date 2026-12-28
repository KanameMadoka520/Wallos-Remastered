# Wallos-Remastered

[English](README_EN.md) · [下载镜像](https://github.com/KanameMadoka520/Wallos-Remastered/releases/tag/v6.2.1-remastered.7) · [升级与回退](docs/upgrade-rust.md) · [MCP 接入](docs/agent-api.md) · [更新记录](CHANGELOG.md)

用一套自托管的订阅账本，回答三个问题。今年实际花了多少？下个月有哪些续费？哪些订阅值得调整？可以在浏览器里操作，也可以把指定范围的账本权限交给自己的 Agent。

**v6.2.1-remastered.7** 使用完整的 Rust 后端。一个静态编译的程序提供网页、API、MCP、备份和计划任务。数据保存在 SQLite 中。容器无需 PHP、Go、独立 Web 服务器或 cron。旧链接里的 `.php` 由 Rust 路由直接处理。

**语言设置** 在「个人资料 → 语言」中选择并保存。英文、简体中文和繁体中文的付款确认、导入提示、图标搜索与统计说明已补齐。订阅卡片在筛选和翻页后沿用当前页面的语言。自定义名称及备注保留原文。

**从 Go 版或旧版 Rust 更新**可以[沿用原数据库、媒体卷和配置](docs/upgrade-rust.md#从-go-版切换到-rust-版)。先做备份和预检。MCP 客户端的地址、已签发密钥和权限范围都保持不变。

![浅色仪表盘，展示近期扣款、年度预算和实际支出，全部为演示数据](screenshots/rust-dashboard.png)

## 从哪里开始

| 你的情况 | 建议操作 |
| --- | --- |
| 第一次使用 | [加载发布镜像](#全新安装)，只在本机开放端口，创建第一个管理员 |
| 已有 Remastered 数据 | 先读[迁移手册](docs/upgrade-rust.md)。迁移 86 和 87 支持原库原位升级。请沿用现有卷 |
| 使用官方 Wallos | 在独立的新实例中导入 JSON v1，核对关联与金额。官方数据库有独立的迁移序列 |
| 已接入 Vikunja 或其他 MCP 客户端 | 复用原地址与有效密钥，重新发现工具。需要写入时在 [MCP 权限页](#把订阅交给-agent-管理) 创建对应密钥 |
| 维护代码 | 阅读[开发与验证](CONTRIBUTING.md)、[安全策略](SECURITY.md)和[上游适配范围](docs/upgrade-rust.md#与上游的关系) |

## 全新安装

需要 Docker 和 Compose v2。下面是 Linux AMD64 安装命令。其他架构可以在目标机器上[从源码构建](#从源码构建)。镜像通过 GitHub Release 分发，可下载后离线导入。

```bash
mkdir wallos-remastered && cd wallos-remastered
version=v6.2.1-remastered.7
base=https://github.com/KanameMadoka520/Wallos-Remastered/releases/download/$version
image=wallos-remastered-$version-linux-amd64.tar.gz
for file in "$image" compose.new.yaml SHA256SUMS
do
  curl -fL --retry 3 "$base/$file" -o "$file" || exit 1
done
sha256sum -c SHA256SUMS && docker load -i "$image" &&
  docker compose -f compose.new.yaml up -d --wait &&
  curl -fsS http://127.0.0.1:18282/health
```

1. 在宿主机打开 [http://127.0.0.1:18282](http://127.0.0.1:18282)。远程主机可以用 SSH 端口转发。先创建管理员并检查注册策略，再对外开放。
2. 确认账户和订阅可以保存。在该目录的 `.env` 中设置 `WALLOS_REQUIRE_EXISTING_DB=1`，再运行一次 `docker compose -f compose.new.yaml up -d`。以后数据卷丢失会阻止启动。
3. 上公网前，在反向代理启用 HTTPS，保留原始 Host、Authorization 和 MCP 请求头，并在 `.env` 中指定 `WALLOS_BASE_URL=https://wallos.example.org`。修改后重新执行上面的 Compose 命令。详情见[代理和环境变量](docs/upgrade-rust.md#网络与配置)。

新安装使用三个命名卷保存数据库、媒体和备份。请保留 Compose 项目名和卷映射，避免执行 `docker compose down -v`。现有部署请使用[已有实例流程](docs/upgrade-rust.md#旧版-remastered-实例与迁移细节)。

## 这一版快在哪里

- **打开页面时**，Rust 在服务端输出完整首屏。样式优先加载，浏览器可以在字体和交互脚本就绪前显示内容。手机上的工具栏会等搜索框就位后再显示，减少按钮跳动。按页面组织的 CSS 和延迟执行的脚本共用静态缓存，支持 Brotli 与 gzip。私有页面和订阅附件单独鉴权。
- **滚动长列表时**，浏览器可以略过屏幕外卡片内部的绘制。相邻卡片提前测量，展开备注和图片时才创建对应内容。拖动排序、批量选择、窄屏布局和键盘导航继续可用。
- **查看大账本时**，同一请求按批次读取付款和关联资料，统计与日历复用账本计算。多个读连接可以并行，写入保持事务顺序。管理页优先查询近期活动。
- **切换到后台时**，暂停动态壁纸视频。返回页面后恢复播放。主题、背景、转场、截图隐私和自定义样式仍由你控制。

技术细节见[运行架构和验证方法](docs/architecture.md)。前端使用 HTML、CSS 和浏览器原生 JavaScript，无需在部署服务器上运行 Node.js。

## 用账本管理订阅

- **查看下一笔钱花在哪里。** 仪表盘、日历、iCalendar 和统计共用周期计算。月底与闰日按锚点推进，支持一次性购买、临时优惠、自动续订、手动续费和取消提醒。
- **区分预计与实付。** 付款记录保留原币种、汇率和主币种快照。可按月、年和自定义账期查看预算与剩余额度，设置排除统计、用量和价值指标。
- **整理一大批订阅。** 支持[多付款人和多分类](docs/subscription-relations.md)、自定义页面、拖动、排序、筛选、备注搜索、[批量预览](docs/subscription-bulk.md)、回收站和恢复。超过 96 张卡片后按 48 张分段显示，排序时可展开全部。
- **查看详情。** 支持 Markdown 备注、[图标目录](docs/logo-sources.md)、详情图、缩略图与原图。截图隐私模式可遮蔽订阅名称、金额等敏感内容。演示前仍应检查页面和地址栏。
- **随设备使用。** 可分别切换栏目、指标、主题、动态背景和自定义 CSS。支持 30 种语言，缺失文案回退到英文。切换显示项目可直接看到变化。有效会话不再每 30 分钟要求刷新。
- **按需启用外部服务。** 可以配置 [AI 建议和分类翻译预览](docs/ai-recommendations.md)、邮件、Telegram、ntfy、Gotify、Pushover、Webhook 与[浏览器推送](docs/web-push.md)。配置前请了解数据会发给谁。

![订阅列表，展示多栏布局、实际付款、分类和页面](screenshots/rust-subscriptions.png)

<details>
<summary>手机订阅、月历与英文深色主题</summary>

<img src="screenshots/rust-mobile.png" alt="手机订阅列表" width="300">

![月历，区分已记录的付款与待付项目](screenshots/rust-calendar.png)

![深色仪表盘](screenshots/rust-dashboard-en.png)

所有示例均来自独立测试账户。

</details>

## 把订阅交给 Agent 管理

登录后进入顶部 **MCP** 或打开本站 `/agent.php`。为每个客户端创建一把有期限的专用密钥。明文只展示一次，请保存在客户端的凭据管理器里。

| 客户端选项 | 填写内容 |
| --- | --- |
| 传输 | Streamable HTTP |
| URL | `https://wallos.example.org/api/agent/mcp.php` |
| 鉴权 | `Authorization: Bearer <专用密钥>` |
| 首次自检 | 运行 `wallos_context` 核对账户与权限，再用 `wallos_subscriptions_overview` 获取精简列表 |
| 不支持 MCP 的应用 | [JSON HTTP](docs/agent-api.md) 入口 `/api/agent/v1/index.php` |

**最多 57 个工具**支持订阅、日历、付款记录、优惠、链接、引用数据、预算、统计与本账户审计。可选择只读、读写、完整权限或逐项勾选。读写预设不含删除。远端只会列出持有的权限足以执行的工具。原有密钥保留原权限，更新客户端开关不会扩大 Wallos 授权。

密钥限签发账户。写操作支持预演和幂等请求，更新已有数据要提交相应版本。订阅删除送入回收站，付款记录等独立资源的删除可能无法撤销。建议先在隔离账户试用。详见[接入示例](docs/agent-api.md)、[完整工具清单](docs/tool-catalog.md)和[机器可读参数](core/catalog.json)。

## 运维与恢复

| 数据 | 容器路径 | 用途 |
| --- | --- | --- |
| 数据库 | `/var/www/html/db` | `wallos.db`、SQLite WAL 与共享内存文件 |
| 媒体 | `/var/www/html/images/uploads/logos` | 图标、订阅图片和派生图 |
| 备份 | `/var/www/html/backups` | 完整归档、校验信息及选择保留的预检快照 |

- 应用以 `82:82` 运行。仅这三个目录和临时目录需要写权限。数据库和备份应放在仅运行用户可访问的本机存储，并保留一份独立的加密副本。
- 管理员可以发放邀请、管理分组、限制注册和通知目标、配置备份、查看维护状态。用户可以管理 TOTP、单点登录关联和设备凭据。
- 对外健康检查用 `GET /health`。旧探针 `GET /health.php` 继续返回 `OK`。容器内可执行 `/usr/local/bin/wallos verify` 检查结构、完整性与外键。
- 服务端会话和 CSRF 校验仍有效。登录失效时页面会提示重新认证。首次从旧运行时切换时建议先保存正在编辑的内容，部分设备需重新登录。

## 从源码构建

```bash
git clone --branch v6.2.1-remastered.7 --depth 1 https://github.com/KanameMadoka520/Wallos-Remastered.git
cd Wallos-Remastered
docker build --build-arg RELEASE_ID=v6.2.1-remastered.7 -t wallos-remastered:v6.2.1-remastered.7 .
docker compose -f docker/compose.new.yaml up -d
```

从源码构建需要联网获取基础镜像和 [Cargo.lock](core/Cargo.lock) 锁定的依赖。测试与编译阶段禁用网络。根目录的 `docker-compose.yaml` 为已有数据目录设计，缺库时拒绝启动。详见[本地测试、镜像检查与提交规范](CONTRIBUTING.md)。

## 许可与鸣谢

基于 [ellite/Wallos](https://github.com/ellite/Wallos) 的独立社区分支，依据 [GNU GPLv3](LICENSE.md) 分发。版本号表示本分支对照的[上游版本](https://github.com/ellite/Wallos/releases/tag/v6.2.1)和独立发布序号。欢迎在[本仓库](https://github.com/KanameMadoka520/Wallos-Remastered/issues)提交已脱敏的使用反馈。
