# Wallos-Remastered

[简体中文](README.md) · [Download the image](https://github.com/KanameMadoka520/Wallos-Remastered/releases/tag/v6.2.1-remastered.4) · [Migration guide](docs/upgrade-go.md) · [Agent tools](docs/tool-catalog.md) · [Changelog](CHANGELOG.md)

A self-hosted subscription ledger. See what you actually spent, what will renew next and how much of your budget remains. Use the web app, a mobile client or an agent with access to the parts of your account you choose.

**v6.2.1-remastered.4** runs the UI, APIs, MCP, backups and scheduled jobs in one Go process. It stores data in SQLite. The container needs no PHP interpreter, web server, separate database or cron daemon. Existing HTTP routes ending in `.php` are served by Go so clients can keep their URLs.

![Dashboard with upcoming payments and yearly budget in dark mode. All data is fictional.](screenshots/go-dashboard-en.png)

## Choose your starting point

- **New installation** — follow the [quick start](#quick-start).
- **Existing Remastered data** — read [upgrading safely](#upgrading-safely) before starting a new container. Keep your volume mappings.
- **Official Wallos** — export the supported JSON v1 data and try importing it into a separate instance. Check currencies, categories, payers, dates, attachments and totals. The official and Remastered schemas have independent migration histories.
- **Existing MCP client** — reuse the URL and an unexpired key. Refresh the tool list. New tools that require more permissions only appear for keys with the necessary grants.

## Quick start

Linux AMD64 images are distributed as Docker archives through GitHub Releases. Download on a connected machine if your server is offline. Use Docker with Compose v2.

```bash
mkdir wallos-remastered && cd wallos-remastered
version=v6.2.1-remastered.4
base=https://github.com/KanameMadoka520/Wallos-Remastered/releases/download/$version
image=wallos-remastered-$version-linux-amd64.tar.gz
for file in "$image" compose.new.yaml SHA256SUMS
do
  curl -fL --retry 3 "$base/$file" -o "$file" || exit 1
done
sha256sum -c SHA256SUMS && docker load -i "$image" &&
  docker compose -f compose.new.yaml up -d
curl -fsS http://127.0.0.1:18282/health
```

1. Visit [http://127.0.0.1:18282](http://127.0.0.1:18282) on the host. A remote operator can use SSH port forwarding. Create the first administrator and check registration settings before exposing the app.
2. Confirm account data survives a restart. In the same directory, set `WALLOS_REQUIRE_EXISTING_DB=1` in `.env` and run `docker compose -f compose.new.yaml up -d` again. A missing database will now stop startup.
3. For public access, terminate TLS at a reverse proxy. Preserve the original Host, Authorization and MCP headers. Set `WALLOS_BASE_URL=https://wallos.example.org` to the public origin and run the same Compose command again. Set `TZ` as appropriate. The default container timezone is `Asia/Shanghai`. Each account can set its own timezone.

The supplied file for new installations creates three named volumes. Keep the Compose project name and the mounts stable. Avoid `docker compose down -v`. Removing these volumes would erase your data.

## Daily use

- **Plan renewals.** The dashboard, calendar, iCalendar and forecasts share date calculations for end-of-month and leap-day anchors. Track one-off purchases, temporary prices, manual and automatic renewals, and cancellation reminders.
- **Understand spending.** Payment history preserves the original currency, conversion rate and main-currency amount at payment time. Compare actuals and projections across monthly, yearly or custom periods. Record usage and track remaining value.
- **Organize the account.** Assign multiple categories and payers. Use custom pages, drag ordering, search, filters, previews of bulk edits, trash and restore. Above 96 cards, the initial view renders 48 at a time. Expand the list to reorder everything.
- **Keep supporting details.** Add Markdown notes, logos from configurable sources and private images with thumbnails. Use screenshot privacy mode for demos and check the visible content before sharing.
- **Work across devices.** Switch columns and metrics without reloading. The UI offers 30 languages, an English fallback, customizable themes, backgrounds and CSS. Active sessions no longer interrupt editing with a 30-minute refresh prompt.
- **Connect other services.** Optional recommendations and category translation previews use your configured AI provider. Email, Telegram, ntfy, Gotify, Pushover, webhooks and Web Push support notifications. Consider what data each service will receive.

![Subscriptions in a two-column layout with payment records](screenshots/go-subscriptions-en.png)

<details>
<summary>Mobile view and light theme</summary>

<img src="screenshots/go-mobile-en.png" alt="Mobile subscription view" width="300">

![Light dashboard with synthetic data](screenshots/go-dashboard.png)

</details>

## Agent access and MCP

Open **MCP** or `/agent.php` after signing in. Generate a separate, time-limited key for each client. Store the one-time plaintext value in your client’s credential store.

| Setting | Value |
| --- | --- |
| Transport | Streamable HTTP |
| MCP URL | `https://wallos.example.org/api/agent/mcp.php` |
| Authentication | `Authorization: Bearer <agent key>` |
| First calls | `wallos_context` to check identity and permissions, then `wallos_subscriptions_overview` for compact results |
| Plain HTTP clients | `GET /api/agent/v1/index.php` lists permitted tools. POST JSON with `tool` and `arguments` to call one |

Up to **57 tools** cover subscriptions, calendars, payments, price rules, image links, reference data, budgets, statistics and personal audit history. Choose read-only, read/write, full or individual scopes. Read/write excludes deletion grants. Keys cannot act on other accounts. Both Wallos and the client must permit a write.

Preview changes with `dry_run`. Reuse the same `request_id` only for retries of an identical write. Supply current versions for edits. Removing a subscription moves it to the trash. Other operations such as deleting a payment can be permanent. Try the workflow with a test account first.

See the [tool reference](docs/tool-catalog.md), [machine-readable schemas](core/catalog.json) and [protocol examples](docs/agent-api.md).

## Upgrading safely

Remastered schemas 86 and 87 are supported. Upgrade older installations to a compatible release on a copy first. Stop on any failed check. Retain the previous image and configuration. Store a complete, verified backup on another device.

| Container directory | Contents |
| --- | --- |
| `/var/www/html/db` | `wallos.db` and SQLite sidecars |
| `/var/www/html/images/uploads/logos` | Uploaded logos, attachments and derivatives |
| `/var/www/html/backups` | Backup archives, verification data and optional rehearsal snapshots |

1. Keep the old Compose configuration separately. Load the new image using the download and checksum steps above. Skip the new-install Compose command.
2. Adapt the [existing-installation template](docker-compose.yaml) to your **current** storage, service name and host port. Preserve the external URL. The new container port is `8282`. Ensure the container user, by default `82:82`, can write all three data paths. Set `WALLOS_REQUIRE_EXISTING_DB=1`.
3. Use the new Compose file for `docker compose run --rm --no-deps wallos preflight --keep`. It takes a consistent SQLite snapshot, migrates a second copy twice, compares every original field and checks integrity and foreign keys. The retained snapshot contains the database only.
4. Stop the old service and any external writers or duplicate scheduled jobs. With writes stopped, back up the entire database directory, uploaded files and configuration. Keep a second copy off the host. Run the following against the intended mounts.

```bash
docker compose run --rm --no-deps wallos migrate &&
docker compose run --rm --no-deps wallos verify &&
docker compose up -d --no-build --pull never wallos
```

5. Verify `/health` and the legacy `/health.php`, sign in, and check subscription counts, dates, history, media, calendar, MCP scopes and backups before reopening writes. Older browser sessions may need a fresh sign-in. CSRF protection remains active.
6. If checks fail, keep writes closed. Preserve the failed state separately, restore the pre-upgrade data **and** media to isolated paths and verify the previous image against them. Reconcile any post-upgrade writes before switching traffic. Never overwrite the live database with an old copy.

## Build from source

Build on the target architecture. The build downloads and verifies Go modules, then tests and compiles with networking disabled.

```bash
git clone --branch v6.2.1-remastered.4 --depth 1 https://github.com/KanameMadoka520/Wallos-Remastered.git
cd Wallos-Remastered
docker build --build-arg RELEASE_ID=v6.2.1-remastered.4 -t wallos-remastered:v6.2.1-remastered.4 .
docker compose -f docker/compose.new.yaml up -d
```

For local development see [contributing](CONTRIBUTING.md) and [security](SECURITY.md).

## License

This independent community fork of [ellite/Wallos](https://github.com/ellite/Wallos) is distributed under [GNU GPLv3](LICENSE.md). The version tracks the [upstream feature baseline](https://github.com/ellite/Wallos/releases/tag/v6.2.1) and a separate Remastered release number. Please report fork-specific issues [here](https://github.com/KanameMadoka520/Wallos-Remastered/issues) with sensitive data removed.
