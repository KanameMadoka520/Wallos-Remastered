package main

import (
	"net/http"
	"strings"
)

func (p *page) otherEndpoint() {
	switch {
	case strings.HasPrefix(p.path, "endpoints/cronjobs/"):
		p.requireAdmin()
		p.privateGuard()
		p.rowIn["job"] = strings.TrimPrefix(p.path, "endpoints/cronjobs/")
		p.maintenanceTask()
	case p.path == "endpoints/client/loganomaly":
		p.clientAnomaly()
	case strings.HasPrefix(p.path, "endpoints/admin/") && strings.Contains(p.path, "backup"):
		p.backupEndpoint(strings.TrimPrefix(p.path, "endpoints/admin/"))
	case strings.HasPrefix(p.path, "endpoints/admin/"):
		p.adminEndpoint()
	case p.path == "endpoints/subscription/generatevariants":
		p.generateVariants()
	case p.path == "endpoints/db/backup" || p.path == "endpoints/db/restore":
		p.backupEndpoint(strings.TrimPrefix(p.path, "endpoints/db/"))
	case p.path == "endpoints/settings/google_search":
		p.googleSettings("set_google_search_key")
	case p.path == "endpoints/settings/google_search_usage":
		p.googleSettings("get_search_usage")
	case p.path == "endpoints/settings/fixer_usage" || p.path == "endpoints/currency/fixer_api_key" || p.path == "endpoints/currency/update_exchange":
		p.exchange()
	case p.path == "endpoints/notifications/webpush":
		p.webPush()
	case strings.HasPrefix(p.path, "endpoints/notifications/"):
		p.notifications()
	case strings.HasPrefix(p.path, "endpoints/ai/"):
		p.aiEndpoint()
	case strings.HasPrefix(p.path, "endpoints/payments/"):
		p.paymentMethods()
	case p.path == "endpoints/categories/category":
		p.manageDictionary("categories")
	case p.path == "endpoints/household/household":
		p.manageDictionary("household")
	case p.path == "endpoints/currency/currency":
		p.manageDictionary("currencies")
	case p.path == "endpoints/user/save_user" || p.path == "endpoints/user/saveuser":
		p.saveProfile()
	case p.path == "endpoints/user/delete_avatar":
		p.deleteAvatar()
	case p.path == "endpoints/user/revoke_device":
		p.revokeApp()
	case p.path == "endpoints/user/regenerateapikey":
		p.regenerateKey()
	case p.path == "endpoints/settings/deleteaccount":
		p.deleteSelf()
	case strings.HasPrefix(p.path, "endpoints/settings/"):
		p.saveSetting()
	case p.path == "endpoints/user/budget":
		p.saveBudget()
	default:
		http.NotFound(p.w, p.r)
	}
}
