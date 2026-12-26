<?php
// Additive upgrade for the Remastered schema. The caller owns the transaction.
// Never replay upstream migration numbers on a Remastered database.
(static function (SQLite3 $db): void {
    foreach ([
        ['user', 'session_version', "TEXT NOT NULL DEFAULT ''"],
        ['subscription_pages', 'color', "TEXT NOT NULL DEFAULT ''"],
        ['ai_settings', 'profile_name', "TEXT NOT NULL DEFAULT ''"],
        ['ai_settings', 'is_active', 'INTEGER NOT NULL DEFAULT 0 CHECK(is_active IN (0,1))'],
    ] as [$table, $column, $definition]) {
        if (!$db->querySingle("SELECT 1 FROM pragma_table_info('$table') WHERE name='$column'")) {
            $db->exec("ALTER TABLE $table ADD COLUMN $column $definition");
        }
    }

    $db->exec(<<<'SQL'
        UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE session_version='';
        CREATE INDEX IF NOT EXISTS idx_login_tokens_lookup ON login_tokens(user_id,token,timestamp);
        CREATE INDEX IF NOT EXISTS idx_settings_user ON settings(user_id);
        CREATE TRIGGER IF NOT EXISTS wallos_account_created AFTER INSERT ON user
        BEGIN
            UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=NEW.id;
        END;
        CREATE TRIGGER IF NOT EXISTS wallos_account_revoke AFTER UPDATE OF password, oidc_sub, account_status ON user
        WHEN NEW.password IS NOT OLD.password OR NEW.oidc_sub IS NOT OLD.oidc_sub OR NEW.account_status IS NOT OLD.account_status
        BEGIN
            UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=NEW.id;
            DELETE FROM login_tokens WHERE user_id=NEW.id;
        END;
        CREATE TABLE IF NOT EXISTS calendar_tokens (
            user_id INTEGER PRIMARY KEY REFERENCES user(id) ON DELETE CASCADE,
            digest TEXT NOT NULL UNIQUE,
            created_at INTEGER NOT NULL
        );
        CREATE TRIGGER IF NOT EXISTS wallos_account_deleted AFTER DELETE ON user
        BEGIN
            DELETE FROM login_tokens WHERE user_id=OLD.id;
            DELETE FROM calendar_tokens WHERE user_id=OLD.id;
        END;
        CREATE INDEX IF NOT EXISTS idx_ai_profiles_user ON ai_settings(user_id,id);
        UPDATE ai_settings SET is_active=1
          WHERE id IN (SELECT max(id) FROM ai_settings GROUP BY user_id HAVING max(is_active)=0);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_ai_profiles_active ON ai_settings(user_id) WHERE is_active=1;
        CREATE TABLE IF NOT EXISTS subscription_paid_actions (
            payment_id INTEGER PRIMARY KEY REFERENCES subscription_payment_records(id) ON DELETE CASCADE,
            user_id INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
            subscription_id INTEGER NOT NULL REFERENCES subscriptions(id) ON DELETE CASCADE,
            previous_state TEXT NOT NULL,
            after_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_paid_actions_latest ON subscription_paid_actions(user_id,subscription_id,payment_id);
        -- A later ledger or schedule edit retires the shortcut. Its financial
        -- records remain ordinary payments and stay available in the history.
        CREATE TRIGGER IF NOT EXISTS wallos_payment_deleted AFTER DELETE ON subscription_payment_records
        BEGIN
            DELETE FROM subscription_paid_actions WHERE subscription_id=OLD.subscription_id;
        END;
        CREATE TRIGGER IF NOT EXISTS wallos_payment_added AFTER INSERT ON subscription_payment_records
        BEGIN
            DELETE FROM subscription_paid_actions WHERE subscription_id=NEW.subscription_id;
        END;
        CREATE TRIGGER IF NOT EXISTS wallos_payment_edited AFTER UPDATE ON subscription_payment_records
        BEGIN
            DELETE FROM subscription_paid_actions WHERE subscription_id IN (NEW.subscription_id,OLD.subscription_id);
        END;
        CREATE TRIGGER IF NOT EXISTS wallos_payment_rescheduled
        AFTER UPDATE OF next_payment,start_date,cycle,frequency,price,currency_id,payment_method_id,inactive,lifecycle_status ON subscriptions
        WHEN NEW.next_payment IS NOT OLD.next_payment OR NEW.start_date IS NOT OLD.start_date
          OR NEW.cycle IS NOT OLD.cycle OR NEW.frequency IS NOT OLD.frequency OR NEW.price IS NOT OLD.price
          OR NEW.currency_id IS NOT OLD.currency_id OR NEW.payment_method_id IS NOT OLD.payment_method_id
          OR NEW.inactive IS NOT OLD.inactive OR NEW.lifecycle_status IS NOT OLD.lifecycle_status
        BEGIN
            DELETE FROM subscription_paid_actions WHERE subscription_id=OLD.id;
        END;
        CREATE INDEX IF NOT EXISTS idx_paid_action_subscription ON subscription_paid_actions(subscription_id);
        SQL);
})($db);
