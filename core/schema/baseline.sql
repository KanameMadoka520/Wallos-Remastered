-- Empty Remastered installation at legacy schema 87. No account data.
CREATE TABLE admin (
    id INTEGER PRIMARY KEY,
    registrations_open BOOLEAN DEFAULT 0,
    max_users INTEGER DEFAULT 0,
    require_email_verification BOOLEAN DEFAULT 0,
    server_url TEXT,
    smtp_address TEXT,
    smtp_port INTEGER DEFAULT 587,
    smtp_username TEXT,
    smtp_password TEXT,
    from_email TEXT,
    encryption TEXT DEFAULT "tls"
, login_disabled BOOLEAN DEFAULT 0, latest_version TEXT DEFAULT 'v2.21.1', update_notification BOOLEAN DEFAULT 0, oidc_oauth_enabled INTEGER DEFAULT 0, local_webhook_notifications_allowlist TEXT DEFAULT '', subscription_image_external_url_limit INTEGER DEFAULT 10, trusted_subscription_upload_limit INTEGER DEFAULT 1, subscription_image_max_size_mb INTEGER DEFAULT 10, invite_only_registration INTEGER DEFAULT 0, login_rate_limit_max_attempts INTEGER DEFAULT 8, backup_retention_days INTEGER DEFAULT 14, custom_edition_title TEXT DEFAULT 'Remastered', custom_edition_subtitle TEXT DEFAULT '基于wallos原版深度魔改', backup_timezone TEXT DEFAULT 'Asia/Shanghai', advanced_rate_limit_enabled INTEGER DEFAULT 0, backend_request_limit_per_minute INTEGER DEFAULT 240, backend_request_limit_per_hour INTEGER DEFAULT 3600, image_upload_limit_per_minute INTEGER DEFAULT 20, image_upload_limit_per_hour INTEGER DEFAULT 240, image_upload_mb_per_minute INTEGER DEFAULT 120, image_upload_mb_per_hour INTEGER DEFAULT 1200, image_download_limit_per_minute INTEGER DEFAULT 180, image_download_limit_per_hour INTEGER DEFAULT 2400, image_download_mb_per_minute INTEGER DEFAULT 300, image_download_mb_per_hour INTEGER DEFAULT 3000, login_rate_limit_block_minutes INTEGER DEFAULT 15, allow_standard_users_local_webhooks INTEGER DEFAULT 0);
CREATE TABLE agent_audit (
 id INTEGER PRIMARY KEY AUTOINCREMENT, user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 key_id INTEGER, tool TEXT NOT NULL, request_id TEXT NOT NULL,
 status TEXT NOT NULL, target_id INTEGER, changed_fields TEXT NOT NULL DEFAULT '[]',
 before_version TEXT, after_version TEXT, created_at INTEGER NOT NULL
);
CREATE TABLE agent_keys (
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 name TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE, token_prefix TEXT NOT NULL,
 scopes TEXT NOT NULL, expires_at INTEGER NOT NULL, revoked_at INTEGER,
 created_at INTEGER NOT NULL, last_used_at INTEGER,
 rate_limit INTEGER NOT NULL DEFAULT 120
);
CREATE TABLE agent_rate_limits (
 bucket TEXT PRIMARY KEY, window_start INTEGER NOT NULL, count INTEGER NOT NULL
);
CREATE TABLE agent_requests (
 key_id INTEGER NOT NULL REFERENCES agent_keys(id) ON DELETE CASCADE,
 request_id TEXT NOT NULL, request_hash TEXT NOT NULL, result_json TEXT NOT NULL,
 created_at INTEGER NOT NULL, PRIMARY KEY(key_id, request_id)
);
CREATE TABLE ai_recommendations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            type TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL,
            savings TEXT NOT NULL DEFAULT '',
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        );
CREATE TABLE ai_settings (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            type TEXT NOT NULL,
            enabled BOOLEAN NOT NULL DEFAULT 0,
            api_key TEXT,
            model TEXT NOT NULL,
            url TEXT,
            run_schedule TEXT NOT NULL DEFAULT 'manual',
            last_successful_run DATETIME,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
        , profile_name TEXT NOT NULL DEFAULT '', is_active INTEGER NOT NULL DEFAULT 0 CHECK(is_active IN (0,1)));
CREATE TABLE calendar_tokens (
    user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
    digest TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
CREATE TABLE categories (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL
                , `order` INTEGER DEFAULT 0, user_id INTEGER DEFAULT 1);
CREATE TABLE currencies (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    code TEXT NOT NULL,
                    rate TEXT NOT NULL
                , user_id INTEGER DEFAULT 1);
CREATE TABLE custom_colors (
        main_color TEXT NOT NULL,
        accent_color TEXT NOT NULL,
        hover_color TEXT NOT NULL
    , user_id INTEGER DEFAULT 1, text_color TEXT DEFAULT '');
CREATE TABLE custom_css_style (
    css TEXT DEFAULT "",
    user_id INTEGER,
    FOREIGN KEY (user_id) REFERENCES user(id)
);
CREATE TABLE cycles (
                    id INTEGER PRIMARY KEY,
                    days INTEGER NOT NULL,
                    name TEXT NOT NULL
                );
CREATE TABLE discord_notifications (
    enabled BOOLEAN DEFAULT 0,
    webhook_url TEXT DEFAULT "",
    bot_username TEXT DEFAULT "",
    bot_avatar_url TEXT DEFAULT ""
, user_id INTEGER DEFAULT 1);
CREATE TABLE email_notifications (
    enabled BOOLEAN DEFAULT 0,
    smtp_address TEXT DEFAULT "",
    smtp_port INTEGER DEFAULT 587,
    smtp_username TEXT DEFAULT "",
    smtp_password TEXT DEFAULT "",
    from_email TEXT DEFAULT "",
    encryption TEXT DEFAULT "tls"
, user_id INTEGER DEFAULT 1, other_emails TEXT DEFAULT "");
CREATE TABLE email_verification (
    id INTEGER PRIMARY KEY,
    user_id INTEGER,
    email TEXT,
    token TEXT,
    email_sent BOOLEAN DEFAULT 0);
CREATE TABLE fixer (
                    api_key TEXT NOT NULL
                , provider INT DEFAULT 0, user_id INTEGER DEFAULT 1);
CREATE TABLE frequencies (
                    id INTEGER PRIMARY KEY,
                    name INTEGER NOT NULL
                );
CREATE TABLE gotify_notifications (
    enabled BOOLEAN DEFAULT 0,
    url TEXT DEFAULT "",
    token TEXT DEFAULT ""
, user_id INTEGER DEFAULT 1, ignore_ssl INTEGER DEFAULT 0);
CREATE TABLE household (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL
                , email TEXT DEFAULT "", user_id INTEGER DEFAULT 1);
CREATE TABLE invite_code_usages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            invite_code_id INTEGER NOT NULL,
            used_by_user_id INTEGER DEFAULT 0,
            used_by_username TEXT DEFAULT '',
            used_by_email TEXT DEFAULT '',
            used_at TEXT DEFAULT CURRENT_TIMESTAMP
        );
CREATE TABLE invite_codes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            code TEXT NOT NULL,
            max_uses INTEGER DEFAULT 1,
            uses_count INTEGER DEFAULT 0,
            created_by INTEGER DEFAULT 1,
            deleted INTEGER DEFAULT 0,
            deleted_at TEXT DEFAULT '',
            created_at TEXT DEFAULT CURRENT_TIMESTAMP
        );
CREATE TABLE last_exchange_update (
                    date DATE NOT NULL
                , user_id INTEGER DEFAULT 1);
CREATE TABLE last_update_next_payment_date (
                    date DATE NOT NULL
                );
CREATE TABLE login_attempts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ip_address TEXT DEFAULT '',
            username TEXT DEFAULT '',
            success INTEGER DEFAULT 0,
            attempted_at TEXT DEFAULT CURRENT_TIMESTAMP,
            blocked_until TEXT DEFAULT ''
        );
CREATE TABLE login_tokens (
                    user_id INTEGER NOT NULL,
                    token TEXT NOT NULL,
                    timestamp TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                    FOREIGN KEY (user_id) REFERENCES user(id) ON DELETE CASCADE ON UPDATE CASCADE
                );
CREATE TABLE maintenance_action_logs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        admin_user_id INTEGER DEFAULT 0,
        action TEXT NOT NULL,
        success INTEGER DEFAULT 1,
        duration_ms INTEGER DEFAULT 0,
        summary TEXT DEFAULT "",
        created_at TEXT NOT NULL
    );
CREATE TABLE mattermost_notifications (
            enabled INTEGER NOT NULL DEFAULT 0,
            user_id INTEGER,
            webhook_url TEXT DEFAULT '',
            bot_username TEXT DEFAULT '',
            bot_icon_emoji TEXT DEFAULT ''
        );
CREATE TABLE migrations (
    id INTEGER PRIMARY KEY,
    migration TEXT NOT NULL,
    migrated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE notification_settings (
    days INTEGER DEFAULT 0
, user_id INTEGER DEFAULT 1, period_summary_at_period_start INTEGER DEFAULT 0);
CREATE TABLE "notifications_legacy_000016" (
                    id INTEGER PRIMARY KEY,
                    enabled BOOLEAN DEFAULT false,
                    days INTEGER,
                    smtp_address VARCHAR(255),
                    smtp_port INTEGER,
                    smtp_username VARCHAR(255),
                    smtp_password VARCHAR(255)
                , from_email VARCHAR(255), `encryption` TEXT DEFAULT "tls");
CREATE TABLE ntfy_notifications (
    enabled BOOLEAN DEFAULT 0,
    host TEXT DEFAULT "",
    topic TEXT DEFAULT "",
    headers TEXT DEFAULT "",
    user_id INTEGER, ignore_ssl INTEGER DEFAULT 0,
    FOREIGN KEY (user_id) REFERENCES user(id)
);
CREATE TABLE oauth_settings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        client_id TEXT NOT NULL,
        client_secret TEXT NOT NULL,
        authorization_url TEXT NOT NULL,
        token_url TEXT NOT NULL,
        user_info_url TEXT NOT NULL,
        redirect_url TEXT NOT NULL,
        logout_url TEXT,
        user_identifier_field TEXT NOT NULL DEFAULT 'sub',
        scopes TEXT NOT NULL DEFAULT 'openid email profile',
        auth_style TEXT DEFAULT 'auto',
        auto_create_user INTEGER DEFAULT 0,
        created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
        updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
    , password_login_disabled INTEGER DEFAULT 0, require_email_verified INTEGER DEFAULT 1);
CREATE TABLE password_resets (
    id INTEGER PRIMARY KEY,
    user_id INTEGER,
    email TEXT,
    token TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    email_sent BOOLEAN DEFAULT 0);
CREATE TABLE payment_methods (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    icon TEXT
                , enabled BOOLEAN DEFAULT 1, `order` INTEGER DEFAULT 0, user_id INTEGER DEFAULT 1);
CREATE TABLE push_delivery_claims (
 device_id INTEGER NOT NULL REFERENCES push_subscriptions(id) ON DELETE CASCADE,
 event_key TEXT NOT NULL, claimed_at INTEGER NOT NULL,
 delivered_at INTEGER, attempts INTEGER NOT NULL DEFAULT 1,
 PRIMARY KEY(device_id,event_key)
);
CREATE TABLE push_notifications (
 user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
 enabled INTEGER NOT NULL DEFAULT 0 CHECK(enabled IN (0,1)),
 show_details INTEGER NOT NULL DEFAULT 0 CHECK(show_details IN (0,1))
);
CREATE TABLE push_subscriptions (
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 endpoint TEXT NOT NULL UNIQUE, p256dh TEXT NOT NULL, auth TEXT NOT NULL,
 device_hash TEXT NOT NULL UNIQUE, device_name TEXT NOT NULL DEFAULT 'Browser',
 created_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL DEFAULT 0,
 last_attempt_at INTEGER NOT NULL DEFAULT 0, last_status INTEGER,
 failure_count INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE push_vapid (
 id INTEGER PRIMARY KEY CHECK(id = 1), public_key TEXT NOT NULL, private_key TEXT NOT NULL
);
CREATE TABLE pushover_notifications (
    enabled BOOLEAN DEFAULT 0,
    user_key TEXT DEFAULT "",
    token TEXT DEFAULT ""
, user_id INTEGER DEFAULT 1);
CREATE TABLE pushplus_notifications (
            enabled INTEGER NOT NULL DEFAULT 0,
            token TEXT,
            user_id INTEGER
        );
CREATE TABLE rate_limit_presets (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE,
        config_json TEXT NOT NULL,
        created_at TEXT DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT DEFAULT CURRENT_TIMESTAMP
    );
CREATE TABLE rate_limit_usage (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id INTEGER NOT NULL,
        username TEXT DEFAULT "",
        category TEXT NOT NULL,
        unit_count INTEGER DEFAULT 0,
        byte_count INTEGER DEFAULT 0,
        path TEXT DEFAULT "",
        created_at TEXT DEFAULT CURRENT_TIMESTAMP
    );
CREATE TABLE request_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER DEFAULT 0,
            username TEXT DEFAULT '',
            path TEXT NOT NULL,
            method TEXT NOT NULL,
            ip_address TEXT DEFAULT '',
            forwarded_for TEXT DEFAULT '',
            user_agent TEXT DEFAULT '',
            headers_json TEXT DEFAULT '',
            created_at TEXT DEFAULT CURRENT_TIMESTAMP
        , duration_ms INTEGER DEFAULT 0, status_code INTEGER DEFAULT 0, completed_at TEXT DEFAULT '');
CREATE TABLE security_anomalies (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id INTEGER DEFAULT 0,
        username TEXT DEFAULT "",
        anomaly_type TEXT NOT NULL,
        anomaly_code TEXT NOT NULL,
        message TEXT DEFAULT "",
        path TEXT DEFAULT "",
        method TEXT DEFAULT "",
        ip_address TEXT DEFAULT "",
        forwarded_for TEXT DEFAULT "",
        user_agent TEXT DEFAULT "",
        headers_json TEXT DEFAULT "{}",
        details_json TEXT DEFAULT "{}",
        created_at TEXT DEFAULT CURRENT_TIMESTAMP
    );
CREATE TABLE serverchan_notifications (
        enabled BOOLEAN DEFAULT 0,
        sendkey TEXT DEFAULT "",
        user_id INTEGER,
        FOREIGN KEY (user_id) REFERENCES user(id)
    );
CREATE TABLE settings (
    dark_theme BOOLEAN DEFAULT 0,
    monthly_price BOOLEAN DEFAULT 0,
    convert_currency BOOLEAN DEFAULT 0,
    remove_background BOOLEAN DEFAULT 0
, color_theme TEXT DEFAULT 'purple', hide_disabled BOOLEAN DEFAULT 0, user_id INTEGER DEFAULT 1, disabled_to_bottom BOOLEAN DEFAULT 0, show_original_price BOOLEAN DEFAULT 0, mobile_nav BOOLEAN DEFAULT 0, show_subscription_progress BOOLEAN DEFAULT 0, decorative_background BOOLEAN DEFAULT 1, dynamic_wallpaper BOOLEAN DEFAULT 0, dynamic_wallpaper_blur BOOLEAN DEFAULT 1, subscription_display_columns INTEGER DEFAULT 1, subscription_value_visibility TEXT DEFAULT '{"invested":true,"remaining":true,"used":true}', subscription_image_layout_form TEXT DEFAULT 'focus', subscription_image_layout_detail TEXT DEFAULT 'focus', page_transition_enabled BOOLEAN DEFAULT 1, page_transition_style TEXT DEFAULT 'bluearchive_theme', user_timezone TEXT DEFAULT 'Asia/Shanghai', week_starts_sunday BOOLEAN DEFAULT 0, screenshot_privacy_mode BOOLEAN DEFAULT 0, upcoming_payments_limit INTEGER DEFAULT 3);
CREATE TABLE subscription_bulk_requests (
 user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
 request_id TEXT NOT NULL, request_hash TEXT NOT NULL, result_json TEXT NOT NULL,
 created_at INTEGER NOT NULL, PRIMARY KEY(user_id, request_id)
);
CREATE TABLE subscription_categories (
        subscription_id INTEGER NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
        category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE RESTRICT,
        position INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(subscription_id,category_id)
    );
CREATE TABLE subscription_pages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, color TEXT NOT NULL DEFAULT '',
            FOREIGN KEY(user_id) REFERENCES user(id) ON DELETE CASCADE
        );
CREATE TABLE subscription_paid_actions (
    payment_id INTEGER PRIMARY KEY REFERENCES subscription_payment_records(id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    subscription_id INTEGER NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
    previous_state TEXT NOT NULL,
    after_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE subscription_payers (
        subscription_id INTEGER NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
        payer_id INTEGER NOT NULL REFERENCES household(id) ON DELETE RESTRICT,
        position INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(subscription_id,payer_id)
    );
CREATE TABLE subscription_payment_records (
        id INTEGER PRIMARY KEY,
        user_id INTEGER NOT NULL,
        subscription_id INTEGER NOT NULL,
        due_date TEXT NOT NULL,
        paid_at TEXT NOT NULL,
        amount_original REAL NOT NULL,
        currency_id INTEGER NOT NULL,
        currency_code_snapshot TEXT NOT NULL,
        main_currency_code_snapshot TEXT NOT NULL,
        fx_rate_to_main_snapshot REAL NOT NULL DEFAULT 1,
        amount_main_snapshot REAL NOT NULL,
        payment_method_id INTEGER DEFAULT 0,
        status TEXT NOT NULL DEFAULT "paid",
        note TEXT DEFAULT "",
        created_at TEXT DEFAULT CURRENT_TIMESTAMP
    );
CREATE TABLE subscription_price_rules (
        id INTEGER PRIMARY KEY,
        subscription_id INTEGER NOT NULL,
        user_id INTEGER NOT NULL,
        rule_type TEXT NOT NULL,
        price REAL NOT NULL,
        currency_id INTEGER NOT NULL,
        start_date TEXT DEFAULT "",
        end_date TEXT DEFAULT "",
        max_cycles INTEGER DEFAULT 0,
        priority INTEGER DEFAULT 1,
        note TEXT DEFAULT "",
        enabled BOOLEAN DEFAULT 1,
        created_at TEXT DEFAULT CURRENT_TIMESTAMP
    );
CREATE TABLE subscription_uploaded_images (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            subscription_id INTEGER NOT NULL,
            path TEXT NOT NULL,
            file_name TEXT NOT NULL,
            original_name TEXT DEFAULT '',
            mime_type TEXT DEFAULT '',
            file_size INTEGER DEFAULT 0,
            width INTEGER DEFAULT 0,
            height INTEGER DEFAULT 0,
            compressed INTEGER DEFAULT 1,
            upload_sequence INTEGER DEFAULT 0,
            created_at TEXT DEFAULT CURRENT_TIMESTAMP
        , preview_path TEXT DEFAULT '', thumbnail_path TEXT DEFAULT '', sort_order INTEGER DEFAULT 0);
CREATE TABLE subscriptions (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    logo TEXT,
                    price REAL NOT NULL,
                    currency_id INTEGER,
                    next_payment DATE,
                    cycle INTEGER,
                    frequency INTEGER,
                    notes TEXT,
                    payment_method_id INTEGER,
                    payer_user_id INTEGER,
                    category_id INTEGER,
                    notify BOOLEAN DEFAULT false, url VARCHAR(255), inactive BOOLEAN DEFAULT false, notify_days_before INTEGER DEFAULT 0, user_id INTEGER DEFAULT 1, cancellation_date DATE, replacement_subscription_id INTEGER DEFAULT NULL, start_date INTEGER DEFAULT NULL, auto_renew INTEGER DEFAULT 1, detail_image TEXT DEFAULT "", detail_image_urls TEXT DEFAULT "[]", sort_order INTEGER DEFAULT 0, lifecycle_status TEXT DEFAULT 'active', trashed_at TEXT DEFAULT '', scheduled_delete_at TEXT DEFAULT '', exclude_from_stats BOOLEAN DEFAULT 0, manual_cycle_used_value_main REAL DEFAULT 0, manual_cycle_used_value_cycle_start TEXT DEFAULT '', subscription_page_id INTEGER, logo_text_color TEXT DEFAULT NULL, logo_variant TEXT DEFAULT NULL,
                    FOREIGN KEY(currency_id) REFERENCES currencies(id),
                    FOREIGN KEY(cycle) REFERENCES cycles(id),
                    FOREIGN KEY(frequency) REFERENCES frequencies(id),
                    FOREIGN KEY(payment_method_id) REFERENCES payment_methods(id),
                    FOREIGN KEY(payer_user_id) REFERENCES household(id),
                    FOREIGN KEY(category_id) REFERENCES categories(id)
                );
CREATE TABLE telegram_notifications (
    enabled BOOLEAN DEFAULT 0,
    bot_token TEXT DEFAULT "",
    chat_id TEXT DEFAULT ""
, user_id INTEGER DEFAULT 1);
CREATE TABLE total_yearly_cost (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id INTEGER NOT NULL,
        date INTEGER NOT NULL,
        cost REAL NOT NULL,
        currency TEXT NOT NULL
    );
CREATE TABLE totp (
    user_id INTEGER NOT NULL,
    totp_secret TEXT NOT NULL,
    backup_codes TEXT NOT NULL,
    last_totp_used INTEGER DEFAULT 0, failed_attempts INTEGER DEFAULT 0, lockout_until INTEGER DEFAULT 0,
    FOREIGN KEY(user_id) REFERENCES user(id)
);
CREATE TABLE uploaded_avatars (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        user_id INTEGER NOT NULL,
        path TEXT NOT NULL
    );
CREATE TABLE user (
                    id INTEGER PRIMARY KEY,
                    username TEXT NOT NULL,
                    email TEXT NOT NULL,
                    password TEXT NOT NULL,
                    main_currency INTEGER NOT NULL,
                    avatar TEXT, language TEXT DEFAULT "en", budget INTEGER DEFAULT 0, totp_enabled BOOLEAN DEFAULT 0, api_key TEXT, firstname TEXT DEFAULT "", lastname TEXT DEFAULT "", oidc_sub TEXT, user_group TEXT DEFAULT "free", account_status TEXT DEFAULT "active", trash_reason TEXT DEFAULT "", trashed_at TEXT DEFAULT "", scheduled_delete_at TEXT DEFAULT "", yearly_budget REAL DEFAULT 0, period_budget REAL DEFAULT 0, budget_period_type TEXT DEFAULT 'monthly', budget_period_anchor_date TEXT DEFAULT '', session_version TEXT NOT NULL DEFAULT '',
                    FOREIGN KEY(main_currency) REFERENCES currencies(id)
                );
CREATE TABLE webhook_notifications (
    enabled BOOLEAN DEFAULT 0,
    headers TEXT DEFAULT "",
    url TEXT DEFAULT "",
    request_method TEXT DEFAULT "POST",
    payload TEXT DEFAULT "",
    iterator TEXT DEFAULT ""
, user_id INTEGER DEFAULT 1, ignore_ssl INTEGER DEFAULT 0, cancelation_payload TEXT DEFAULT '');
CREATE INDEX idx_agent_audit_user_id ON agent_audit(user_id, id);
CREATE INDEX idx_agent_keys_user ON agent_keys(user_id);
CREATE UNIQUE INDEX idx_ai_profiles_active ON ai_settings(user_id) WHERE is_active=1;
CREATE INDEX idx_ai_profiles_user ON ai_settings(user_id,id);
CREATE INDEX idx_invite_code_usages_invite ON invite_code_usages(invite_code_id);
CREATE INDEX idx_invite_code_usages_user ON invite_code_usages(used_by_user_id);
CREATE UNIQUE INDEX idx_invite_codes_code ON invite_codes(code);
CREATE INDEX idx_login_attempts_blocked_until ON login_attempts(blocked_until);
CREATE INDEX idx_login_attempts_ip_attempted ON login_attempts(ip_address, attempted_at);
CREATE INDEX idx_login_attempts_username_attempted ON login_attempts(username, attempted_at);
CREATE INDEX idx_login_tokens_lookup ON login_tokens(user_id,token,timestamp);
CREATE INDEX idx_maintenance_action_logs_action_created ON maintenance_action_logs(action, created_at);
CREATE INDEX idx_maintenance_action_logs_created_id ON maintenance_action_logs(created_at, id);
CREATE INDEX idx_paid_action_subscription ON subscription_paid_actions(subscription_id);
CREATE INDEX idx_paid_actions_latest ON subscription_paid_actions(user_id,subscription_id,payment_id);
CREATE INDEX idx_push_subscriptions_user ON push_subscriptions(user_id);
CREATE INDEX idx_rate_limit_usage_created_id ON rate_limit_usage(created_at, id);
CREATE INDEX idx_rate_limit_usage_lookup ON rate_limit_usage(user_id, category, created_at);
CREATE INDEX idx_rate_limit_usage_user_category_created ON rate_limit_usage(user_id, category, created_at);
CREATE INDEX idx_request_logs_created_at ON request_logs(created_at);
CREATE INDEX idx_request_logs_created_id ON request_logs(created_at, id);
CREATE INDEX idx_request_logs_duration_created_id ON request_logs(duration_ms, created_at, id);
CREATE INDEX idx_request_logs_method_created_id ON request_logs(method, created_at, id);
CREATE INDEX idx_request_logs_status_created_id ON request_logs(status_code, created_at, id);
CREATE INDEX idx_request_logs_user_created_id ON request_logs(user_id, created_at, id);
CREATE INDEX idx_request_logs_user_id ON request_logs(user_id);
CREATE INDEX idx_security_anomalies_created_at ON security_anomalies(created_at);
CREATE INDEX idx_security_anomalies_created_id ON security_anomalies(created_at, id);
CREATE INDEX idx_security_anomalies_type ON security_anomalies(anomaly_type, anomaly_code, created_at);
CREATE INDEX idx_security_anomalies_type_created_id ON security_anomalies(anomaly_type, created_at, id);
CREATE INDEX idx_security_anomalies_user_created_id ON security_anomalies(user_id, created_at, id);
CREATE INDEX idx_settings_user ON settings(user_id);
CREATE INDEX idx_subscription_categories_reference ON subscription_categories(category_id,subscription_id);
CREATE INDEX idx_subscription_pages_user_sort ON subscription_pages(user_id, sort_order, id);
CREATE INDEX idx_subscription_payers_reference ON subscription_payers(payer_id,subscription_id);
CREATE INDEX idx_subscription_payment_records_subscription_due_date ON subscription_payment_records(subscription_id, due_date);
CREATE INDEX idx_subscription_payment_records_subscription_due_status ON subscription_payment_records(subscription_id, user_id, due_date, status, paid_at, id);
CREATE INDEX idx_subscription_payment_records_subscription_paid_at ON subscription_payment_records(subscription_id, paid_at);
CREATE INDEX idx_subscription_payment_records_subscription_user_paid ON subscription_payment_records(subscription_id, user_id, paid_at, id);
CREATE INDEX idx_subscription_payment_records_user_paid_at ON subscription_payment_records(user_id, paid_at);
CREATE INDEX idx_subscription_payment_records_user_status_paid ON subscription_payment_records(user_id, status, paid_at, id);
CREATE INDEX idx_subscription_payment_records_user_subscription_paid ON subscription_payment_records(user_id, subscription_id, paid_at, id);
CREATE INDEX idx_subscription_price_rules_subscription_priority ON subscription_price_rules(subscription_id, priority);
CREATE INDEX idx_subscription_price_rules_user_subscription ON subscription_price_rules(user_id, subscription_id);
CREATE INDEX idx_subscription_price_rules_user_subscription_priority ON subscription_price_rules(user_id, subscription_id, enabled, priority, id);
CREATE UNIQUE INDEX idx_subscription_uploaded_images_path ON subscription_uploaded_images(path);
CREATE INDEX idx_subscription_uploaded_images_preview_path ON subscription_uploaded_images(preview_path);
CREATE INDEX idx_subscription_uploaded_images_subscription ON subscription_uploaded_images(subscription_id);
CREATE INDEX idx_subscription_uploaded_images_subscription_user_sort ON subscription_uploaded_images(subscription_id, user_id, sort_order, id);
CREATE INDEX idx_subscription_uploaded_images_thumbnail_path ON subscription_uploaded_images(thumbnail_path);
CREATE INDEX idx_subscription_uploaded_images_user ON subscription_uploaded_images(user_id);
CREATE INDEX idx_subscription_uploaded_images_user_sequence ON subscription_uploaded_images(user_id, upload_sequence);
CREATE INDEX idx_subscription_uploaded_images_user_subscription_sort ON subscription_uploaded_images(user_id, subscription_id, sort_order, id);
CREATE INDEX idx_subscriptions_status_scheduled_delete ON subscriptions(lifecycle_status, scheduled_delete_at, id);
CREATE INDEX idx_subscriptions_user_inactive_next_payment ON subscriptions(user_id, inactive, next_payment);
CREATE INDEX idx_subscriptions_user_notify_inactive ON subscriptions(user_id, notify, inactive);
CREATE INDEX idx_subscriptions_user_page_status ON subscriptions(user_id, subscription_page_id, lifecycle_status);
CREATE INDEX idx_subscriptions_user_page_status_sort ON subscriptions(user_id, subscription_page_id, lifecycle_status, sort_order, id);
CREATE INDEX idx_subscriptions_user_status_category ON subscriptions(user_id, lifecycle_status, category_id);
CREATE INDEX idx_subscriptions_user_status_next_payment ON subscriptions(user_id, lifecycle_status, inactive, next_payment, id);
CREATE INDEX idx_subscriptions_user_status_payer ON subscriptions(user_id, lifecycle_status, payer_user_id);
CREATE INDEX idx_subscriptions_user_status_payment ON subscriptions(user_id, lifecycle_status, payment_method_id);
CREATE INDEX idx_subscriptions_user_status_sort ON subscriptions(user_id, lifecycle_status, sort_order, id);
CREATE INDEX idx_subscriptions_user_status_stats ON subscriptions(user_id, lifecycle_status, inactive, exclude_from_stats, next_payment, id);
CREATE INDEX idx_subscriptions_user_status_trash ON subscriptions(user_id, lifecycle_status, trashed_at, id);
CREATE INDEX idx_user_status_scheduled_delete ON user(account_status, scheduled_delete_at, id);
CREATE TRIGGER push_device_cleanup AFTER DELETE ON push_subscriptions
 BEGIN DELETE FROM push_delivery_claims WHERE device_id = OLD.id; END;
CREATE TRIGGER subscription_categories_delete AFTER DELETE ON subscriptions BEGIN DELETE FROM subscription_categories WHERE subscription_id=OLD.id; END;
CREATE TRIGGER subscription_categories_insert AFTER INSERT ON subscriptions BEGIN INSERT OR IGNORE INTO subscription_categories(subscription_id,category_id,position) SELECT NEW.id,NEW.category_id,0 FROM categories WHERE id=NEW.category_id AND user_id=NEW.user_id; END;
CREATE TRIGGER subscription_categories_primary AFTER UPDATE OF category_id ON subscriptions WHEN OLD.category_id IS NOT NEW.category_id BEGIN INSERT OR IGNORE INTO subscription_categories(subscription_id,category_id,position) SELECT NEW.id,NEW.category_id,0 FROM categories WHERE id=NEW.category_id AND user_id=NEW.user_id; END;
CREATE TRIGGER subscription_payers_delete AFTER DELETE ON subscriptions BEGIN DELETE FROM subscription_payers WHERE subscription_id=OLD.id; END;
CREATE TRIGGER subscription_payers_insert AFTER INSERT ON subscriptions BEGIN INSERT OR IGNORE INTO subscription_payers(subscription_id,payer_id,position) SELECT NEW.id,NEW.payer_user_id,0 FROM household WHERE id=NEW.payer_user_id AND user_id=NEW.user_id; END;
CREATE TRIGGER subscription_payers_primary AFTER UPDATE OF payer_user_id ON subscriptions WHEN OLD.payer_user_id IS NOT NEW.payer_user_id BEGIN INSERT OR IGNORE INTO subscription_payers(subscription_id,payer_id,position) SELECT NEW.id,NEW.payer_user_id,0 FROM household WHERE id=NEW.payer_user_id AND user_id=NEW.user_id; END;
CREATE TRIGGER wallos_account_created AFTER INSERT ON user
BEGIN
    UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=NEW.id;
END;
CREATE TRIGGER wallos_account_deleted AFTER DELETE ON user
BEGIN
    DELETE FROM login_tokens WHERE user_id=OLD.id;
    DELETE FROM calendar_tokens WHERE user_id=OLD.id;
END;
CREATE TRIGGER wallos_account_revoke AFTER UPDATE OF password, oidc_sub, account_status ON user
WHEN NEW.password IS NOT OLD.password OR NEW.oidc_sub IS NOT OLD.oidc_sub OR NEW.account_status IS NOT OLD.account_status
BEGIN
    UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=NEW.id;
    DELETE FROM login_tokens WHERE user_id=NEW.id;
END;
CREATE TRIGGER wallos_payment_added AFTER INSERT ON subscription_payment_records
BEGIN
    DELETE FROM subscription_paid_actions WHERE subscription_id=NEW.subscription_id;
END;
CREATE TRIGGER wallos_payment_deleted AFTER DELETE ON subscription_payment_records
BEGIN
    DELETE FROM subscription_paid_actions WHERE subscription_id=OLD.subscription_id;
END;
CREATE TRIGGER wallos_payment_edited AFTER UPDATE ON subscription_payment_records
BEGIN
    DELETE FROM subscription_paid_actions WHERE subscription_id IN (NEW.subscription_id,OLD.subscription_id);
END;
CREATE TRIGGER wallos_payment_rescheduled
AFTER UPDATE OF next_payment,start_date,cycle,frequency,price,currency_id,payment_method_id,inactive,lifecycle_status ON subscriptions
WHEN NEW.next_payment IS NOT OLD.next_payment OR NEW.start_date IS NOT OLD.start_date
  OR NEW.cycle IS NOT OLD.cycle OR NEW.frequency IS NOT OLD.frequency OR NEW.price IS NOT OLD.price
  OR NEW.currency_id IS NOT OLD.currency_id OR NEW.payment_method_id IS NOT OLD.payment_method_id
  OR NEW.inactive IS NOT OLD.inactive OR NEW.lifecycle_status IS NOT OLD.lifecycle_status
BEGIN
    DELETE FROM subscription_paid_actions WHERE subscription_id=OLD.id;
END;
INSERT INTO payment_methods ("id","name","icon","enabled","order","user_id") VALUES
    (1,'PayPal','images/uploads/icons/paypal.png',1,1,1),
    (2,'Credit Card','images/uploads/icons/creditcard.png',1,2,1),
    (3,'Bank Transfer','images/uploads/icons/banktransfer.png',1,3,1),
    (4,'Direct Debit','images/uploads/icons/directdebit.png',1,4,1),
    (5,'Money','images/uploads/icons/money.png',1,5,1),
    (6,'Google Pay','images/uploads/icons/googlepay.png',1,6,1),
    (7,'Samsung Pay','images/uploads/icons/samsungpay.png',1,7,1),
    (8,'Apple Pay','images/uploads/icons/applepay.png',1,8,1),
    (9,'Crypto','images/uploads/icons/crypto.png',1,9,1),
    (10,'Klarna','images/uploads/icons/klarna.png',1,10,1),
    (11,'Amazon Pay','images/uploads/icons/amazonpay.png',1,11,1),
    (12,'SEPA','images/uploads/icons/sepa.png',1,12,1),
    (13,'Skrill','images/uploads/icons/skrill.png',1,13,1),
    (14,'Sofort','images/uploads/icons/sofort.png',1,14,1),
    (15,'Stripe','images/uploads/icons/stripe.png',1,15,1),
    (16,'Affirm','images/uploads/icons/affirm.png',1,16,1),
    (17,'AliPay','images/uploads/icons/alipay.png',1,17,1),
    (18,'Elo','images/uploads/icons/elo.png',1,18,1),
    (19,'Facebook Pay','images/uploads/icons/facebookpay.png',1,19,1),
    (20,'GiroPay','images/uploads/icons/giropay.png',1,20,1),
    (21,'iDeal','images/uploads/icons/ideal.png',1,21,1),
    (22,'Union Pay','images/uploads/icons/unionpay.png',1,22,1),
    (23,'Interac','images/uploads/icons/interac.png',1,23,1),
    (24,'WeChat','images/uploads/icons/wechat.png',1,24,1),
    (25,'Paysafe','images/uploads/icons/paysafe.png',1,25,1),
    (26,'Poli','images/uploads/icons/poli.png',1,26,1),
    (27,'Qiwi','images/uploads/icons/qiwi.png',1,27,1),
    (28,'ShopPay','images/uploads/icons/shoppay.png',1,28,1),
    (29,'Venmo','images/uploads/icons/venmo.png',1,29,1),
    (30,'VeriFone','images/uploads/icons/verifone.png',1,30,1),
    (31,'WebMoney','images/uploads/icons/webmoney.png',1,31,1);
INSERT INTO categories ("id","name","order","user_id") VALUES
    (1,'No category',1,1),
    (2,'Entertainment',2,1),
    (3,'Music',3,1),
    (4,'Utilities',4,1),
    (5,'Food & Beverages',5,1),
    (6,'Health & Wellbeing',6,1),
    (7,'Productivity',7,1),
    (8,'Banking',8,1),
    (9,'Transport',9,1),
    (10,'Education',10,1),
    (11,'Insurance',11,1),
    (12,'Gaming',12,1),
    (13,'News & Magazines',13,1),
    (14,'Software',14,1),
    (15,'Technology',15,1),
    (16,'Cloud Services',16,1),
    (17,'Charity & Donations',17,1);
INSERT INTO currencies ("id","name","symbol","code","rate","user_id") VALUES
    (1,'Euro','€','EUR','1',1),
    (2,'US Dollar','$','USD','1',1),
    (3,'Japanese Yen','¥','JPY','1',1),
    (4,'Bulgarian Lev','лв','BGN','1',1),
    (5,'Czech Republic Koruna','Kč','CZK','1',1),
    (6,'Danish Krone','kr','DKK','1',1),
    (7,'British Pound Sterling','£','GBP','1',1),
    (8,'Hungarian Forint','Ft','HUF','1',1),
    (9,'Polish Zloty','zł','PLN','1',1),
    (10,'Romanian Leu','lei','RON','1',1),
    (11,'Swedish Krona','kr','SEK','1',1),
    (12,'Swiss Franc','Fr','CHF','1',1),
    (13,'Icelandic Króna','kr','ISK','1',1),
    (14,'Norwegian Krone','kr','NOK','1',1),
    (15,'Russian Ruble','₽','RUB','1',1),
    (16,'Turkish Lira','₺','TRY','1',1),
    (17,'Australian Dollar','$','AUD','1',1),
    (18,'Brazilian Real','R$','BRL','1',1),
    (19,'Canadian Dollar','$','CAD','1',1),
    (20,'Chinese Yuan','¥','CNY','1',1),
    (21,'Hong Kong Dollar','HK$','HKD','1',1),
    (22,'Indonesian Rupiah','Rp','IDR','1',1),
    (23,'Israeli New Sheqel','₪','ILS','1',1),
    (24,'Indian Rupee','₹','INR','1',1),
    (25,'South Korean Won','₩','KRW','1',1),
    (26,'Mexican Peso','Mex$','MXN','1',1),
    (27,'Malaysian Ringgit','RM','MYR','1',1),
    (28,'New Zealand Dollar','NZ$','NZD','1',1),
    (29,'Philippine Peso','₱','PHP','1',1),
    (30,'Singapore Dollar','S$','SGD','1',1),
    (31,'Thai Baht','฿','THB','1',1),
    (32,'South African Rand','R','ZAR','1',1),
    (33,'Ukrainian Hryvnia','₴','UAH','1',1),
    (34,'New Taiwan Dollar','NT$','TWD','1',1);
INSERT INTO cycles ("id","days","name") VALUES
    (1,1,'Daily'),
    (2,7,'Weekly'),
    (3,30,'Monthly'),
    (4,365,'Yearly'),
    (5,0,'One-time');
INSERT INTO frequencies ("id","name") VALUES
    (1,1),
    (2,2),
    (3,3),
    (4,4),
    (5,5),
    (6,6),
    (7,7),
    (8,8),
    (9,9),
    (10,10),
    (11,11),
    (12,12),
    (13,13),
    (14,14),
    (15,15),
    (16,16),
    (17,17),
    (18,18),
    (19,19),
    (20,20),
    (21,21),
    (22,22),
    (23,23),
    (24,24),
    (25,25),
    (26,26),
    (27,27),
    (28,28),
    (29,29),
    (30,30),
    (31,31);
INSERT INTO settings ("dark_theme","monthly_price","convert_currency","remove_background","color_theme","hide_disabled","user_id","disabled_to_bottom","show_original_price","mobile_nav","show_subscription_progress","decorative_background","dynamic_wallpaper","dynamic_wallpaper_blur","subscription_display_columns","subscription_value_visibility","subscription_image_layout_form","subscription_image_layout_detail","page_transition_enabled","page_transition_style","user_timezone","week_starts_sunday","screenshot_privacy_mode","upcoming_payments_limit") VALUES
    (0,0,0,0,'purple',0,1,0,0,0,0,1,0,1,1,'{"invested":true,"remaining":true,"used":true}','focus','focus',1,'bluearchive_theme','Asia/Shanghai',0,0,3);
INSERT INTO admin ("id","registrations_open","max_users","require_email_verification","server_url","smtp_address","smtp_port","smtp_username","smtp_password","from_email","encryption","login_disabled","latest_version","update_notification","oidc_oauth_enabled","local_webhook_notifications_allowlist","subscription_image_external_url_limit","trusted_subscription_upload_limit","subscription_image_max_size_mb","invite_only_registration","login_rate_limit_max_attempts","backup_retention_days","custom_edition_title","custom_edition_subtitle","backup_timezone","advanced_rate_limit_enabled","backend_request_limit_per_minute","backend_request_limit_per_hour","image_upload_limit_per_minute","image_upload_limit_per_hour","image_upload_mb_per_minute","image_upload_mb_per_hour","image_download_limit_per_minute","image_download_limit_per_hour","image_download_mb_per_minute","image_download_mb_per_hour","login_rate_limit_block_minutes","allow_standard_users_local_webhooks") VALUES
    (1,0,0,0,'','',587,'','','','tls',0,'v2.21.1',0,0,'',10,1,10,0,8,14,'Remastered','基于wallos原版深度魔改','Asia/Shanghai',0,240,3600,20,240,120,1200,180,2400,300,3000,15,0);
INSERT INTO rate_limit_presets ("id","name","config_json","created_at","updated_at") VALUES
    (1,'测试用极低速率限制预设','{"advanced_rate_limit_enabled":1,"login_rate_limit_max_attempts":2,"login_rate_limit_block_minutes":2,"backend_request_limit_per_minute":3,"backend_request_limit_per_hour":10,"image_upload_limit_per_minute":1,"image_upload_limit_per_hour":3,"image_upload_mb_per_minute":5,"image_upload_mb_per_hour":20,"image_download_limit_per_minute":2,"image_download_limit_per_hour":5,"image_download_mb_per_minute":5,"image_download_mb_per_hour":20}','2026-12-26 08:06:59','2026-12-26 08:06:59'),
    (2,'常规速率限制预设','{"advanced_rate_limit_enabled":0,"login_rate_limit_max_attempts":8,"login_rate_limit_block_minutes":15,"backend_request_limit_per_minute":240,"backend_request_limit_per_hour":3600,"image_upload_limit_per_minute":20,"image_upload_limit_per_hour":240,"image_upload_mb_per_minute":120,"image_upload_mb_per_hour":1200,"image_download_limit_per_minute":180,"image_download_limit_per_hour":2400,"image_download_mb_per_minute":300,"image_download_mb_per_hour":3000}','2026-12-26 08:06:59','2026-12-26 08:06:59'),
    (3,'推荐常规速率限制预设','{"advanced_rate_limit_enabled":1,"login_rate_limit_max_attempts":6,"login_rate_limit_block_minutes":30,"backend_request_limit_per_minute":120,"backend_request_limit_per_hour":1800,"image_upload_limit_per_minute":4,"image_upload_limit_per_hour":40,"image_upload_mb_per_minute":40,"image_upload_mb_per_hour":320,"image_download_limit_per_minute":120,"image_download_limit_per_hour":1200,"image_download_mb_per_minute":180,"image_download_mb_per_hour":1800}','2026-12-26 08:06:59','2026-12-26 08:06:59');
WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<87)
INSERT INTO migrations(migration) SELECT printf('migrations/%06d.php',n) FROM seq;
