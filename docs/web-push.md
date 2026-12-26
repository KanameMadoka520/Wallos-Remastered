# Web Push

Web Push is an optional notification channel. Open **Settings → Notifications → Web Push**, give the device a name, then choose **Enable this device**. The browser asks for permission only after that click. The subscription also enables this account's Web Push channel. Save the account toggle to pause reminders on all devices; revoke an individual device to remove its endpoint. Devices can be renamed and tested independently (maximum 20 per account).

HTTPS and a browser with Push API, Notifications API and Service Workers are required. iOS/iPadOS 16.4+ requires the web app to be added to the Home Screen. Browser/system policies, Focus modes, network access to the browser vendor and OS delivery scheduling affect notification arrival. A successful test means the vendor accepted the encrypted message; check the target device to verify delivery. Existing email/ntfy/other channels remain available.

Default notification text is generic. Opting into details adds the subscription name and date, which can be visible on the lock screen. No notes, credentials, prices or private images are sent. Notification clicks open this installation's authenticated index page; payloads cannot choose a destination URL. Notifications already accepted by a push service cannot be recalled, including after revocation.

## Account and device boundaries

Only a logged-in browser session with a valid CSRF token can register/list/rename/revoke/test its own devices. This is separate from MCP and does not add any Agent scopes. Device lists never expose endpoints, auth secrets or VAPID private keys. Device identity uses a random HttpOnly SameSite cookie stored as a SHA-256 hash. Logout (including OIDC redirects) revokes this browser on the server. On account change, the new browser session revokes any binding belonging to the previous account; enabling again creates a fresh browser subscription. Other devices remain bound. Account trashing revokes devices permanently; restoring an account requires re-enrollment. Permanent deletion removes settings, devices and delivery claims.

## Operations and security

The Rust service reuses the existing tables for VAPID keys, preferences, browser subscriptions and delivery claims. It accepts both supported PEM encodings of the original P-256 private key, checks that the public key matches and uses the pinned `web-push-native` dependency for delivery. Database backups contain the private VAPID key, vendor endpoints and authentication secrets. Store them securely. Losing or rotating the VAPID key requires devices to enroll again.

HTTPS on port 443 is required. The server recognizes `fcm.googleapis.com`, `push.services.mozilla.com`, `push.apple.com` and `notify.windows.com` and their subdomains. The sender checks each stored destination again, restricts resolved addresses, rejects redirects and uses the deployment's outbound proxy settings. Local webhook exceptions do not widen push permissions.

The built-in scheduler checks the account's reminder settings and subscription status. Delivery claims are keyed by device, event, subscription and date. A failed claim can be retried after five minutes, with up to three attempts if the reminder job runs again. Vendors can accept a message even if the client loses the response. Acknowledged messages are not retried. HTTP 404 and 410 remove the device. Old delivery claims expire during cleanup after 90 days. Test messages are limited to one per device per minute. Queued notifications have a 24-hour TTL.

Keep `service-worker.js` on the same origin. It handles push and notification clicks without adding private pages, media or API responses to the asset cache. Enrolling requires a valid browser subscription and a matching registration on the server.

## Verification

Run the following from the repository root in an isolated environment.

```bash
( cd core && cargo test --locked )
python3 tests/run.py webpush_smoke
```

Tests cover key handling, account isolation, enrollment, UI, revocation and service worker behavior. Browser tests do not send real vendor messages. To verify actual delivery, enroll a device you control on the HTTPS installation, send a test from Settings and check that device.
