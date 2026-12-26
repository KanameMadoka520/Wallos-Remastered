-- Additive Go extensions, independent of upstream and legacy migration numbers.
ALTER TABLE user ADD COLUMN budget_period_second_day INTEGER NOT NULL DEFAULT 16 CHECK(budget_period_second_day BETWEEN 1 AND 31);
ALTER TABLE user ADD COLUMN use_custom_period INTEGER NOT NULL DEFAULT 0 CHECK(use_custom_period IN (0,1));
ALTER TABLE subscriptions ADD COLUMN anchor_date TEXT;
CREATE TABLE native_migrations (
    revision INTEGER PRIMARY KEY,
    applied_at INTEGER NOT NULL
);
CREATE TABLE web_sessions (
    digest TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    session_version TEXT NOT NULL, csrf TEXT NOT NULL, expires_at INTEGER NOT NULL, created_at INTEGER NOT NULL
);
CREATE INDEX idx_web_sessions_expiry ON web_sessions(expires_at);
CREATE TABLE auth_challenges (
    digest TEXT PRIMARY KEY, purpose TEXT NOT NULL, payload TEXT NOT NULL, expires_at INTEGER NOT NULL
);
CREATE INDEX idx_auth_challenge_expiry ON auth_challenges(expires_at);
CREATE TABLE exchange_usage (user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE, used INTEGER NOT NULL, total INTEGER NOT NULL);
CREATE TABLE job_runs (
    job TEXT NOT NULL, scheduled_for TEXT NOT NULL, started_at INTEGER NOT NULL,
    finished_at INTEGER, outcome TEXT NOT NULL, PRIMARY KEY (job,scheduled_for)
);
CREATE TABLE instance_notifications (
    id INTEGER PRIMARY KEY CHECK(id=1), telegram_bot_token TEXT NOT NULL DEFAULT '',
    gotify_server TEXT NOT NULL DEFAULT '', pushover_token TEXT NOT NULL DEFAULT '',
    ntfy_server TEXT NOT NULL DEFAULT '', ntfy_headers TEXT NOT NULL DEFAULT ''
);
INSERT INTO instance_notifications(id) VALUES(1);
CREATE TABLE account_counters (id INTEGER PRIMARY KEY CHECK(id=1), high_water_mark INTEGER NOT NULL);
INSERT INTO account_counters SELECT 1,coalesce(max(id),0) FROM user;
CREATE TRIGGER native_account_created AFTER INSERT ON user
BEGIN
    UPDATE account_counters SET high_water_mark=max(high_water_mark,NEW.id) WHERE id=1;
END;
CREATE TRIGGER native_credentials_reset AFTER UPDATE OF session_version ON user
WHEN NEW.session_version IS NOT OLD.session_version
BEGIN
    DELETE FROM web_sessions WHERE user_id=NEW.id;
    DELETE FROM password_resets WHERE user_id=NEW.id;
END;
CREATE INDEX IF NOT EXISTS idx_web_sessions_owner ON web_sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_user_api_key ON user(api_key) WHERE api_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_due_paid_account ON subscription_payment_records(user_id,subscription_id,due_date,status);
CREATE INDEX IF NOT EXISTS idx_due_active_account ON subscriptions(user_id,lifecycle_status,inactive,next_payment);
CREATE INDEX IF NOT EXISTS idx_subs_by_page ON subscriptions(user_id,subscription_page_id,lifecycle_status);
CREATE INDEX IF NOT EXISTS idx_agent_key_owner_created ON agent_keys(user_id,created_at);
CREATE INDEX IF NOT EXISTS idx_request_log_owner_created ON request_logs(user_id,created_at);
CREATE TABLE federated_accounts (user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE, source TEXT NOT NULL);
CREATE TABLE app_access (
 id INTEGER PRIMARY KEY AUTOINCREMENT, digest TEXT NOT NULL UNIQUE,
 user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 session_version TEXT NOT NULL, device TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL
);
CREATE INDEX idx_app_devices ON app_access(user_id,expires_at);
CREATE TRIGGER native_device_revoke AFTER UPDATE OF session_version,api_key ON user
 WHEN OLD.session_version IS NOT NEW.session_version OR OLD.api_key IS NOT NEW.api_key
 BEGIN DELETE FROM app_access WHERE user_id=NEW.id;
 DELETE FROM app_calendars WHERE user_id=NEW.id; END;
CREATE TABLE app_calendars (
 user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 owner TEXT PRIMARY KEY, digest TEXT NOT NULL UNIQUE, salt TEXT NOT NULL
);
CREATE INDEX idx_app_calendars_owner ON app_calendars(user_id);
CREATE TABLE app_paid_marks (
 payment_id INTEGER PRIMARY KEY REFERENCES subscription_payment_records(id) ON DELETE CASCADE,
 after_hash TEXT NOT NULL
);
CREATE TRIGGER native_device_calendar_revoke AFTER DELETE ON app_access
 BEGIN DELETE FROM app_calendars WHERE user_id=OLD.user_id AND owner=OLD.digest; END;
-- Restoring an account must not re-enable bearer access or send notifications
-- to devices enrolled before it was trashed. Also covers accounts trashed by
-- earlier releases and recovered for the first time on this version.
CREATE TRIGGER native_account_trash AFTER UPDATE OF account_status ON user
WHEN OLD.account_status IS NOT NEW.account_status AND
     (NEW.account_status='trashed' OR OLD.account_status='trashed')
BEGIN
    UPDATE agent_keys SET revoked_at=unixepoch() WHERE user_id=NEW.id AND revoked_at IS NULL;
    DELETE FROM push_subscriptions WHERE user_id=NEW.id;
    DELETE FROM calendar_tokens WHERE user_id=NEW.id;
    UPDATE user SET api_key=NULL WHERE id=NEW.id AND api_key IS NOT NULL;
END;
CREATE TABLE google_search (
 user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
 api_key TEXT NOT NULL
);
INSERT INTO native_migrations(revision,applied_at) VALUES (1,unixepoch());
