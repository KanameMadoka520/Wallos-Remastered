//! Browser endpoint dispatch after session, method and CSRF validation.
use crate::*;
impl Page<'_> {
    pub fn endpoint(&mut self) -> Web {
        let route = self.path.strip_prefix("endpoints/").unwrap_or_default();
        let (area, op) = route.split_once('/').unwrap_or((route, ""));
        match (area, op) {
            ("settings", "subscription_preferences") => self.save_subscription_preferences(),
            ("media", "subscriptionimage") => self.serve_image(),
            ("subscription", "reorderimages") => self.sort_media(),
            ("user", "export_uploaded_images") => self.export_images(),
            ("logos", "search" | "icon_search" | "google_search") | ("payments", "search") => {
                self.search_icons()
            }
            ("user", "export_data") => self.export_data(),
            ("user", "import_data") => self.import_data(),
            ("subscriptions", "export") => self.export_subscriptions(),
            ("subscriptions", "get") => self.list_fragment(),
            ("subscription", "exportcalendar") => {
                self.require_post()?;
                self.private_guard()?;
                let data = self.read(|u| u.icalendar(self.input["id"].id()?, false))?;
                self.success(json!({"ics": data, "name": "Wallos"}))
            }
            ("user", "enable_totp" | "disable_totp") => self.enroll_otp(op == "enable_totp"),
            ("agent", "keys") => self.manage_keys(),
            ("subscriptionpages", "") => self.pages(),
            ("subscriptions", "bulkedit") => self.bulk(),
            ("user", "calendar_token") => self.calendar_token(),
            (
                "subscription",
                "paid" | "recordpayment" | "updatepayment" | "deletepayment" | "renew"
                | "paymenthistory",
            ) => self.payment_endpoint(op),
            (
                "subscription",
                "add"
                | "clone"
                | "get"
                | "getcalendar"
                | "delete"
                | "restore"
                | "permanentdelete"
                | "reordersubscriptions",
            ) => self.subscription_endpoint(op),
            ("subscription", "generatevariants") => self.generate_variants(),
            ("cronjobs", job) => {
                self.require_admin()?;
                self.private_guard()?;
                self.input["job"] = job.into();
                self.maintenance_task()
            }
            ("client", "loganomaly") => self.client_anomaly(),
            ("admin", action) if action.contains("backup") => self.backup_endpoint(action),
            ("admin", _) => self.admin_endpoint(),
            ("db", "backup" | "restore") => self.backup_endpoint(op),
            ("settings", "google_search" | "google_search_usage") => {
                self.google_settings(if op == "google_search" {
                    "set_google_search_key"
                } else {
                    "get_search_usage"
                })
            }
            ("settings", "fixer_usage") | ("currency", "fixer_api_key" | "update_exchange") => {
                self.exchange()
            }
            ("notifications", "webpush") => self.web_push(),
            ("notifications", _) => self.notifications(),
            ("ai", _) => self.ai_endpoint(),
            ("payments", _) => self.payment_methods(),
            ("categories", "category") => self.manage_dictionary("categories"),
            ("household", "household") => self.manage_dictionary("household"),
            ("currency", "currency") => self.manage_dictionary("currencies"),
            ("user", "save_user" | "saveuser") => self.save_profile(),
            ("user", "delete_avatar") => self.delete_avatar(),
            ("user", "revoke_device") => self.revoke_app(),
            ("user", "regenerateapikey") => self.regenerate_key(),
            ("settings", "deleteaccount") => self.delete_self(),
            ("settings", _) => self.save_setting(),
            ("user", "budget") => self.save_budget(),
            _ => Ok(not_found()),
        }
    }
}
