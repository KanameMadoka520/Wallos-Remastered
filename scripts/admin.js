function makeFetchCall(url, data, button) {
  return window.WallosApi.postJson(url, data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
      button.disabled = false;
    })
    .catch((error) => {
      showErrorMessage(window.WallosApi.getErrorMessage(error, translate("error")));
      button.disabled = false;
    });

}

function getAdminRequestErrorMessage(error) {
  return window.WallosApi.getErrorMessage(error, translate("error"));
}

function adminPostJson(url, data, options = {}) {
  return window.WallosApi.postJson(url, data, {
    fallbackErrorMessage: translate("error"),
    ...options,
  });
}

function adminGetText(url, options = {}) {
  return window.WallosApi.getText(url, {
    fallbackErrorMessage: translate("error"),
    ...options,
  });
}

function adminPostText(url, options = {}) {
  return window.WallosApi.requestText(url, {
    method: "POST",
    body: new URLSearchParams(),
    fallbackErrorMessage: translate("error"),
    ...options,
  });
}

function adminTranslateWithFallback(key, fallback) {
  if (typeof translateWithFallback === "function") {
    return translateWithFallback(key, fallback);
  }

  if (typeof translate === "function") {
    const value = translate(key);
    if (value && value !== "[Translation Missing]") {
      return value;
    }
  }

  return fallback;
}

let latestAdminSubscriptionImageAudit = null;
let latestAdminMaintenanceActionLogs = [];
let latestAdminMaintenanceActionSummary = null;
let latestAdminMaintenanceActionLogFilter = "all";

function escapeAdminHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

function formatAdminNumber(value) {
  const numericValue = Number(value ?? 0);
  if (!Number.isFinite(numericValue)) {
    return "0";
  }

  return numericValue.toLocaleString();
}

function getAdminLogRiskLabel(risk) {
  const normalizedRisk = String(risk || "normal");
  const labels = {
    normal: adminTranslateWithFallback("log_growth_risk_normal", "Normal"),
    watch: adminTranslateWithFallback("log_growth_risk_watch", "Watch"),
    high: adminTranslateWithFallback("log_growth_risk_high", "High"),
  };

  return labels[normalizedRisk] || labels.normal;
}

function getAdminSubscriptionImageAuditSeverity(audit) {
  const orphanBytes = Number(audit?.orphan_bytes ?? 0);
  const orphanFiles = Number(audit?.orphan_files ?? 0);
  const missingVariantRows = Number(audit?.missing_variant_rows ?? 0);
  const missingVariantFiles = Number(audit?.missing_variant_files ?? 0);
  const missingOriginalRows = Number(audit?.missing_original_rows ?? 0);
  const oversizedVariants = Number(audit?.oversized_variants ?? 0);

  if (missingOriginalRows > 0 || orphanBytes >= 100 * 1024 * 1024) {
    return "action";
  }

  if (orphanFiles > 0 || missingVariantRows > 0 || missingVariantFiles > 0 || oversizedVariants > 0) {
    return "watch";
  }

  return "ok";
}

function getAdminSubscriptionImageAuditSeverityLabel(severity) {
  const labels = {
    ok: adminTranslateWithFallback("subscription_image_audit_status_ok", "Healthy"),
    watch: adminTranslateWithFallback("subscription_image_audit_status_watch", "Needs Review"),
    action: adminTranslateWithFallback("subscription_image_audit_status_action", "Needs Action"),
  };

  return labels[String(severity || "ok")] || labels.ok;
}

function formatAdminSubscriptionImageUserIssueSummary(audit, limit = 3) {
  const groups = Array.isArray(audit?.user_issue_summary) ? audit.user_issue_summary : [];
  if (groups.length === 0) {
    return adminTranslateWithFallback("subscription_image_audit_no_affected_users", "No affected users");
  }

  return groups.slice(0, limit).map((group) => {
    const userId = Number(group?.user_id ?? 0);
    const label = userId > 0
      ? `${adminTranslateWithFallback("user_id", "User ID")} ${userId}`
      : adminTranslateWithFallback("subscription_image_audit_unknown_user", "Unknown User");
    return `${label}: ${formatAdminNumber(group?.total_issues ?? 0)}`;
  }).join(" · ");
}

function renderAdminMaintenanceStorageCard(label, value, detail, iconClass = "fa-solid fa-hard-drive") {
  return `
    <div class="backup-summary-card maintenance-storage-card">
      <span><i class="${escapeAdminHtml(iconClass)}"></i> ${escapeAdminHtml(label)}</span>
      <strong>${escapeAdminHtml(value)}</strong>
      ${detail ? `<small>${escapeAdminHtml(detail)}</small>` : ""}
    </div>
  `;
}

function buildAdminDirectoryStorageDetail(directory) {
  const fileCount = formatAdminNumber(directory?.file_count ?? 0);
  const directoryCount = formatAdminNumber(directory?.directory_count ?? 0);
  const scanErrors = Number(directory?.scan_errors ?? 0);
  const detail = `${adminTranslateWithFallback("file_count", "Files")}: ${fileCount} · ${adminTranslateWithFallback("directory_count", "Directories")}: ${directoryCount}`;

  if (scanErrors > 0) {
    return `${detail} · ${adminTranslateWithFallback("scan_errors", "Scan Errors")}: ${formatAdminNumber(scanErrors)}`;
  }

  return detail;
}

function buildAdminLogStorageDetail(logInfo) {
  const retentionDays = Number(logInfo?.retention_days ?? 0);
  const last24hRows = logInfo?.last_24h_rows_label || formatAdminNumber(logInfo?.last_24h_rows ?? 0);
  const dailyAverageRows = logInfo?.daily_average_rows_label || formatAdminNumber(logInfo?.daily_average_rows ?? 0);
  const riskLabel = getAdminLogRiskLabel(logInfo?.risk);
  const timeParts = [];

  if (logInfo?.oldest_at) {
    timeParts.push(`${adminTranslateWithFallback("log_oldest_at", "Oldest")}: ${logInfo.oldest_at}`);
  }
  if (logInfo?.latest_at) {
    timeParts.push(`${adminTranslateWithFallback("log_latest_at", "Latest")}: ${logInfo.latest_at}`);
  }

  const parts = [
    `${adminTranslateWithFallback("retention_days", "Retention Days")}: ${formatAdminNumber(retentionDays)}`,
    `${adminTranslateWithFallback("log_rows_last_24h", "Last 24h Rows")}: ${last24hRows}`,
    `${adminTranslateWithFallback("log_rows_daily_average", "Daily Average")}: ${dailyAverageRows}`,
    `${adminTranslateWithFallback("log_growth_risk", "Log Growth Risk")}: ${riskLabel}`,
  ];

  if (timeParts.length > 0) {
    parts.push(timeParts.join(" · "));
  }

  return parts.join(" · ");
}

function renderAdminMaintenanceStorageSummary(storage) {
  const container = document.getElementById("adminMaintenanceStorageSummary");
  if (!container || !storage || typeof storage !== "object") {
    return;
  }

  const database = storage.database || {};
  const directories = storage.directories || {};
  const logs = storage.logs || {};
  const databaseDetail = [
    `${adminTranslateWithFallback("sqlite_page_count", "SQLite Pages")}: ${formatAdminNumber(database.page_count ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_free_pages", "Free Pages")}: ${formatAdminNumber(database.freelist_count ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_free_size", "Free Size")}: ${database.free_size_label || "0 B"}`,
  ].join(" · ");

  const cards = [
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("storage_usage_generated_at", "Storage Snapshot Generated At"),
      storage.generated_at || "-",
      adminTranslateWithFallback("storage_usage_generated_at_detail", "This timestamp is generated by the server when the storage scan finishes."),
      "fa-solid fa-clock"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("database_file_size", "Database File Size"),
      database.size_label || "0 B",
      databaseDetail,
      "fa-solid fa-database"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("logos_storage_size", "Upload Root Storage"),
      directories.logos?.size_label || "0 B",
      buildAdminDirectoryStorageDetail(directories.logos),
      "fa-solid fa-folder-open"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("subscription_media_storage_size", "Subscription Media Storage"),
      directories.subscription_media?.size_label || "0 B",
      buildAdminDirectoryStorageDetail(directories.subscription_media),
      "fa-solid fa-images"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("backup_storage_size", "Backup Storage"),
      directories.backups?.size_label || "0 B",
      buildAdminDirectoryStorageDetail(directories.backups),
      "fa-solid fa-box-archive"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("request_log_rows", "Request Log Rows"),
      logs.request_logs?.rows_label || formatAdminNumber(logs.request_logs?.rows ?? 0),
      buildAdminLogStorageDetail(logs.request_logs),
      "fa-solid fa-list"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("security_anomaly_rows", "Security Anomaly Rows"),
      logs.security_anomalies?.rows_label || formatAdminNumber(logs.security_anomalies?.rows ?? 0),
      buildAdminLogStorageDetail(logs.security_anomalies),
      "fa-solid fa-shield-halved"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("rate_limit_usage_rows", "Rate-Limit Usage Rows"),
      logs.rate_limit_usage?.rows_label || formatAdminNumber(logs.rate_limit_usage?.rows ?? 0),
      buildAdminLogStorageDetail(logs.rate_limit_usage),
      "fa-solid fa-gauge-high"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_log_rows", "Maintenance Action Rows"),
      logs.maintenance_action_logs?.rows_label || formatAdminNumber(logs.maintenance_action_logs?.rows ?? 0),
      buildAdminLogStorageDetail(logs.maintenance_action_logs),
      "fa-solid fa-screwdriver-wrench"
    ),
  ];

  container.innerHTML = cards.join("");
}

function getAdminMaintenanceRecommendationSeverityLabel(severity) {
  const normalizedSeverity = String(severity || "watch");
  const labels = {
    ok: adminTranslateWithFallback("maintenance_recommendation_status_ok", "OK"),
    watch: adminTranslateWithFallback("maintenance_recommendation_status_watch", "Watch"),
    action: adminTranslateWithFallback("maintenance_recommendation_status_action", "Action"),
  };

  return labels[normalizedSeverity] || labels.watch;
}

function renderAdminSystemOverview(summary) {
  const panel = document.getElementById("adminSystemOverviewPanel");
  const grid = document.querySelector("[data-system-overview-grid]");
  if (!panel || !grid || !summary || typeof summary !== "object") {
    return;
  }

  const status = String(summary.status || "watch");
  panel.dataset.systemOverviewStatus = status;
  const statusBadge = panel.querySelector("[data-system-overview-status-badge]");
  if (statusBadge) {
    statusBadge.textContent = getAdminMaintenanceRecommendationSeverityLabel(status);
  }

  const cards = Array.isArray(summary.cards) ? summary.cards : [];
  grid.innerHTML = cards.map((card) => {
    const tone = String(card?.tone || "watch");
    const detail = String(card?.detail || "");
    return `
      <article class="system-overview-card severity-${escapeAdminHtml(tone)}">
        <span>
          <i class="${escapeAdminHtml(card?.icon || "fa-solid fa-circle-info")}"></i>
          ${escapeAdminHtml(card?.label || "-")}
        </span>
        <strong>${escapeAdminHtml(card?.value || "-")}</strong>
        ${detail.trim() !== "" ? `<small>${escapeAdminHtml(detail)}</small>` : ""}
      </article>
    `;
  }).join("");
}

function refreshAdminSystemOverview(button) {
  const panel = document.getElementById("adminSystemOverviewPanel");
  if (button) {
    button.disabled = true;
  }

  adminPostJson("endpoints/admin/systemmaintenance.php", { action: "get_system_overview" })
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || panel?.dataset.refreshFailed || translate("error"));
      }

      renderAdminSystemOverview(data.system_overview);
      showSuccessMessage(data.message || panel?.dataset.refreshSuccess || translate("success"));
    })
    .catch((error) => {
      showErrorMessage(getAdminRequestErrorMessage(error) || panel?.dataset.refreshFailed || translate("error"));
    })
    .finally(() => {
      if (button) {
        button.disabled = false;
      }
    });
}

function renderAdminMaintenanceRecommendations(summary) {
  const container = document.getElementById("adminMaintenanceRecommendations");
  if (!container || !summary || typeof summary !== "object") {
    return;
  }

  const recommendations = Array.isArray(summary.recommendations) ? summary.recommendations : [];
  const generatedCard = `
    <article class="maintenance-recommendation-card severity-ok">
      <div class="runtime-anomaly-card-header">
        <span class="maintenance-recommendation-badge">${escapeAdminHtml(getAdminMaintenanceRecommendationSeverityLabel("ok"))}</span>
        <strong>${escapeAdminHtml(adminTranslateWithFallback("maintenance_recommendations_generated_at", "Recommendations Generated At"))}</strong>
      </div>
      <p>${escapeAdminHtml(summary.generated_at || "-")}</p>
    </article>
  `;
  const cards = recommendations.map((item) => {
    const severity = String(item?.severity || "watch");
    const details = Array.isArray(item?.details) ? item.details : [];
    const action = String(item?.action || "");
    const actionLabel = String(item?.action_label || "");
    const isConfirmAction = ["cleanup_subscription_image_orphans", "run_sqlite_maintenance", "reuse_oversized_subscription_image_variants"].includes(action);
    const confirmTemplate = container.dataset.confirmTemplate || "Run maintenance action: %s?";
    const confirmMessage = isConfirmAction ? confirmTemplate.replace("%s", actionLabel || action) : "";
    const detailHtml = details.length > 0
      ? `<ul>${details.map((detail) => `<li>${escapeAdminHtml(detail)}</li>`).join("")}</ul>`
      : "";
    const actionHtml = action && actionLabel
      ? `<button type="button" class="secondary-button tiny" data-maintenance-recommendation-action="${escapeAdminHtml(action)}" data-confirm-message="${escapeAdminHtml(confirmMessage)}">${escapeAdminHtml(actionLabel)}</button>`
      : "";

    return `
      <article class="maintenance-recommendation-card severity-${escapeAdminHtml(severity)}">
        <div class="runtime-anomaly-card-header">
          <span class="maintenance-recommendation-badge">${escapeAdminHtml(getAdminMaintenanceRecommendationSeverityLabel(severity))}</span>
          <strong>${escapeAdminHtml(item?.title || "-")}</strong>
        </div>
        <p>${escapeAdminHtml(item?.message || "-")}</p>
        ${detailHtml}
        ${actionHtml ? `<div class="maintenance-recommendation-actions">${actionHtml}</div>` : ""}
      </article>
    `;
  });

  container.innerHTML = generatedCard + (cards.join("") || `
    <article class="maintenance-recommendation-card severity-ok">
      <div class="runtime-anomaly-card-header">
        <span class="maintenance-recommendation-badge">${escapeAdminHtml(getAdminMaintenanceRecommendationSeverityLabel("ok"))}</span>
        <strong>${escapeAdminHtml(adminTranslateWithFallback("maintenance_recommendation_ok_title", "No maintenance action needed"))}</strong>
      </div>
      <p>${escapeAdminHtml(adminTranslateWithFallback("maintenance_recommendation_ok_message", "Current maintenance signals are within range."))}</p>
    </article>
  `);

  container.querySelectorAll("[data-maintenance-recommendation-action]").forEach((button) => {
    button.addEventListener("click", () => executeAdminMaintenanceRecommendation(button.dataset.maintenanceRecommendationAction || "", button));
  });
}

function formatAdminMaintenanceRecommendations(summary) {
  if (!summary || typeof summary !== "object") {
    return translate("success");
  }

  const recommendations = Array.isArray(summary.recommendations) ? summary.recommendations : [];
  const lines = [
    `${adminTranslateWithFallback("generated_at", "Generated At")}: ${summary.generated_at || "-"}`,
    `${adminTranslateWithFallback("maintenance_recommendation_status", "Status")}: ${getAdminMaintenanceRecommendationSeverityLabel(summary.status)}`,
    `${adminTranslateWithFallback("slow_request_threshold", "Slow Request Threshold")}: ${formatAdminNumber(summary.slow_request_threshold_ms ?? 0)} ms`,
  ];

  recommendations.forEach((item, index) => {
    lines.push("");
    lines.push(`${index + 1}. [${getAdminMaintenanceRecommendationSeverityLabel(item?.severity)}] ${item?.title || "-"}`);
    lines.push(String(item?.message || "-"));
    if (Array.isArray(item?.details)) {
      item.details.forEach((detail) => lines.push(`- ${detail}`));
    }
  });

  return lines.join("\n");
}

function getAdminMaintenanceActionLabel(action) {
  const normalizedAction = String(action || "");
  const labels = {
    get_system_overview: adminTranslateWithFallback("maintenance_action_get_system_overview", "Refresh System Overview"),
    get_storage_usage: adminTranslateWithFallback("maintenance_action_get_storage_usage", "Refresh Storage Usage"),
    get_maintenance_recommendations: adminTranslateWithFallback("maintenance_action_get_maintenance_recommendations", "Refresh Maintenance Recommendations"),
    get_maintenance_action_logs: adminTranslateWithFallback("maintenance_action_get_maintenance_action_logs", "Refresh Maintenance Action Logs"),
    scan_subscription_images: adminTranslateWithFallback("scan_subscription_images", "Scan Subscription Images"),
    reuse_oversized_subscription_image_variants: adminTranslateWithFallback("reuse_oversized_subscription_image_variants", "Reuse Oversized Variants"),
    cleanup_subscription_image_orphans: adminTranslateWithFallback("cleanup_subscription_image_orphans", "Clean Orphan Images"),
    run_sqlite_maintenance: adminTranslateWithFallback("run_sqlite_maintenance", "Run SQLite Maintenance"),
    check_sqlite_indexes: adminTranslateWithFallback("check_sqlite_indexes", "Check SQLite Indexes"),
  };

  return labels[normalizedAction] || normalizedAction || "-";
}

function renderAdminMaintenanceActionSummary(summary) {
  const container = document.getElementById("adminMaintenanceActionSummary");
  if (!container || !summary || typeof summary !== "object") {
    return;
  }

  latestAdminMaintenanceActionSummary = summary;
  const slowestAction = summary.slowest_action
    ? `${getAdminMaintenanceActionLabel(summary.slowest_action)} · ${summary.slowest_duration_label || "0 ms"}`
    : "-";
  const cards = [
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_summary_generated_at", "Action Summary Generated At"),
      summary.generated_at || "-",
      adminTranslateWithFallback("maintenance_action_summary_window", "Recent window") + `: ${formatAdminNumber(summary.window_hours ?? 24)}h`,
      "fa-solid fa-clock"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_recent_rows", "Recent Actions"),
      summary.recent_rows_label || formatAdminNumber(summary.recent_rows ?? 0),
      `${adminTranslateWithFallback("maintenance_action_total_rows", "Total Rows")}: ${summary.total_rows_label || formatAdminNumber(summary.total_rows ?? 0)}`,
      "fa-solid fa-screwdriver-wrench"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_recent_failures", "Recent Failures"),
      summary.recent_failed_rows_label || formatAdminNumber(summary.recent_failed_rows ?? 0),
      `${adminTranslateWithFallback("maintenance_action_recent_successes", "Recent Successes")}: ${summary.recent_success_rows_label || formatAdminNumber(summary.recent_success_rows ?? 0)}`,
      "fa-solid fa-triangle-exclamation"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_recent_slow", "Recent Slow Actions"),
      summary.recent_slow_rows_label || formatAdminNumber(summary.recent_slow_rows ?? 0),
      `${adminTranslateWithFallback("maintenance_action_slow_threshold", "Slow Threshold")}: ${formatAdminNumber(summary.slow_threshold_ms ?? 0)} ms`,
      "fa-solid fa-stopwatch"
    ),
    renderAdminMaintenanceStorageCard(
      adminTranslateWithFallback("maintenance_action_slowest_action", "Slowest Action"),
      slowestAction,
      summary.slowest_at
        ? `${adminTranslateWithFallback("log_latest_at", "Latest")}: ${summary.slowest_at}`
        : "",
      "fa-solid fa-gauge-high"
    ),
  ];

  container.innerHTML = cards.join("");
}

function getAdminMaintenanceActionLogFilterLabel(filter) {
  const normalizedFilter = String(filter || "all");
  const labels = {
    all: adminTranslateWithFallback("maintenance_action_filter_all", "All"),
    failed: adminTranslateWithFallback("maintenance_action_filter_failed", "Failed"),
    slow: adminTranslateWithFallback("maintenance_action_filter_slow", "Slow"),
  };

  return labels[normalizedFilter] || labels.all;
}

function getFilteredAdminMaintenanceActionLogs(items) {
  const allItems = Array.isArray(items) ? items : [];
  const slowThreshold = Number(latestAdminMaintenanceActionSummary?.slow_threshold_ms ?? 5000);
  if (latestAdminMaintenanceActionLogFilter === "failed") {
    return allItems.filter((item) => !(item?.success === true || item?.success === 1 || item?.success === "1"));
  }

  if (latestAdminMaintenanceActionLogFilter === "slow") {
    return allItems.filter((item) => Number(item?.duration_ms ?? 0) >= slowThreshold);
  }

  return allItems;
}

function updateAdminMaintenanceActionLogFilterButtons() {
  document.querySelectorAll("[data-maintenance-action-log-filter]").forEach((button) => {
    const isActive = button.dataset.maintenanceActionLogFilter === latestAdminMaintenanceActionLogFilter;
    button.classList.toggle("is-active", isActive);
    button.setAttribute("aria-pressed", isActive ? "true" : "false");
  });
}

function setAdminMaintenanceActionLogFilter(filter, button) {
  const normalizedFilter = ["all", "failed", "slow"].includes(String(filter || "")) ? String(filter) : "all";
  latestAdminMaintenanceActionLogFilter = normalizedFilter;
  if (button) {
    updateAdminMaintenanceActionLogFilterButtons();
  }
  renderAdminMaintenanceActionLogs(latestAdminMaintenanceActionLogs);
}

function renderAdminMaintenanceActionLogs(logs) {
  const container = document.getElementById("adminMaintenanceActionLogs");
  if (!container) {
    return;
  }

  const items = Array.isArray(logs) ? logs : [];
  latestAdminMaintenanceActionLogs = items;
  const filteredItems = getFilteredAdminMaintenanceActionLogs(items);
  updateAdminMaintenanceActionLogFilterButtons();
  if (items.length === 0 || filteredItems.length === 0) {
    const emptyMessage = items.length === 0
      ? adminTranslateWithFallback("maintenance_action_log_empty", "No maintenance actions recorded yet.")
      : adminTranslateWithFallback("maintenance_action_log_filter_empty", "No maintenance actions match the current filter.");
    container.innerHTML = `
      <article class="maintenance-action-log-card is-empty">
        <div class="runtime-anomaly-card-header">
          <span class="maintenance-recommendation-badge">${escapeAdminHtml(adminTranslateWithFallback("maintenance_action_log_empty_status", "Empty"))}</span>
          <strong>${escapeAdminHtml(emptyMessage)}</strong>
        </div>
        ${items.length > 0 ? `<p>${escapeAdminHtml(adminTranslateWithFallback("maintenance_action_log_filter_active", "Active filter"))}: ${escapeAdminHtml(getAdminMaintenanceActionLogFilterLabel(latestAdminMaintenanceActionLogFilter))}</p>` : ""}
      </article>
    `;
    return;
  }

  container.innerHTML = filteredItems.map((item) => {
    const success = item?.success === true || item?.success === 1 || item?.success === "1";
    const isSlow = Number(item?.duration_ms ?? 0) >= Number(latestAdminMaintenanceActionSummary?.slow_threshold_ms ?? 5000);
    const statusKey = success ? "maintenance_action_success" : "maintenance_action_failed";
    const statusFallback = success ? "Success" : "Failed";
    const statusClass = success ? "success" : "failed";
    const summary = String(item?.summary || "");
    return `
      <article class="maintenance-action-log-card status-${statusClass}${isSlow ? " is-slow" : ""}">
        <div class="runtime-anomaly-card-header">
          <span class="maintenance-recommendation-badge">${escapeAdminHtml(adminTranslateWithFallback(statusKey, statusFallback))}</span>
          <strong>${escapeAdminHtml(getAdminMaintenanceActionLabel(item?.action))}</strong>
        </div>
        <div class="maintenance-action-log-meta">
          <span><i class="fa-regular fa-clock"></i>${escapeAdminHtml(item?.created_at || "-")}</span>
          <span><i class="fa-solid fa-stopwatch"></i>${escapeAdminHtml(formatAdminNumber(item?.duration_ms ?? 0))} ms</span>
          ${isSlow ? `<span class="maintenance-action-log-slow-badge"><i class="fa-solid fa-gauge-high"></i>${escapeAdminHtml(adminTranslateWithFallback("maintenance_action_slow_badge", "Slow"))}</span>` : ""}
          <span><i class="fa-solid fa-user-shield"></i>#${escapeAdminHtml(item?.admin_user_id ?? 0)}</span>
        </div>
        ${summary.trim() !== "" ? `<p>${escapeAdminHtml(summary)}</p>` : ""}
      </article>
    `;
  }).join("");
}

function exportAdminMaintenanceActionLogsCsv() {
  const allItems = Array.isArray(latestAdminMaintenanceActionLogs) ? latestAdminMaintenanceActionLogs : [];
  const items = getFilteredAdminMaintenanceActionLogs(allItems);
  if (items.length === 0) {
    showErrorMessage(adminTranslateWithFallback("maintenance_action_logs_export_empty", "No maintenance action logs to export."));
    return;
  }

  const rows = [
    ["meta", "generated_at", new Date().toISOString()],
    ["meta", "active_filter", getAdminMaintenanceActionLogFilterLabel(latestAdminMaintenanceActionLogFilter)],
    ["meta", "exported_rows", items.length],
    ["meta", "available_rows", allItems.length],
    [],
    [
    "id",
    "created_at",
    "admin_user_id",
    "action",
    "action_label",
    "success",
    "duration_ms",
    "summary",
    ],
  ];

  items.forEach((item) => {
    rows.push([
      item?.id ?? "",
      item?.created_at || "",
      item?.admin_user_id ?? "",
      item?.action || "",
      getAdminMaintenanceActionLabel(item?.action),
      item?.success ? "1" : "0",
      item?.duration_ms ?? 0,
      item?.summary || "",
    ]);
  });

  downloadAdminCsvFile(`wallos-maintenance-actions-${Date.now()}.csv`, rows);
  showSuccessMessage(adminTranslateWithFallback("maintenance_action_logs_exported", "Maintenance action logs exported."));
}

function formatAdminMaintenanceActionLogsForCopy() {
  const allItems = Array.isArray(latestAdminMaintenanceActionLogs) ? latestAdminMaintenanceActionLogs : [];
  const items = getFilteredAdminMaintenanceActionLogs(allItems);
  const summary = latestAdminMaintenanceActionSummary || {};
  const lines = [
    adminTranslateWithFallback("maintenance_action_logs", "Recent Maintenance Actions"),
    `${adminTranslateWithFallback("generated_at", "Generated At")}: ${summary.generated_at || new Date().toISOString()}`,
    `${adminTranslateWithFallback("maintenance_action_log_filter_active", "Active filter")}: ${getAdminMaintenanceActionLogFilterLabel(latestAdminMaintenanceActionLogFilter)}`,
    `${adminTranslateWithFallback("maintenance_action_recent_rows", "Recent Actions")}: ${summary.recent_rows_label || formatAdminNumber(summary.recent_rows ?? allItems.length)}`,
    `${adminTranslateWithFallback("maintenance_action_recent_failures", "Recent Failures")}: ${summary.recent_failed_rows_label || formatAdminNumber(summary.recent_failed_rows ?? 0)}`,
    `${adminTranslateWithFallback("maintenance_action_recent_slow", "Recent Slow Actions")}: ${summary.recent_slow_rows_label || formatAdminNumber(summary.recent_slow_rows ?? 0)}`,
    `${adminTranslateWithFallback("maintenance_action_exported_rows", "Exported Rows")}: ${formatAdminNumber(items.length)}`,
    "",
  ];

  items.forEach((item, index) => {
    const success = item?.success === true || item?.success === 1 || item?.success === "1";
    lines.push(`${index + 1}. [${adminTranslateWithFallback(success ? "maintenance_action_success" : "maintenance_action_failed", success ? "Success" : "Failed")}] ${getAdminMaintenanceActionLabel(item?.action)}`);
    lines.push(`   ${adminTranslateWithFallback("generated_at", "Generated At")}: ${item?.created_at || "-"}`);
    lines.push(`   ${adminTranslateWithFallback("duration", "Duration")}: ${formatAdminNumber(item?.duration_ms ?? 0)} ms`);
    if (item?.summary) {
      lines.push(`   ${adminTranslateWithFallback("details", "Details")}: ${item.summary}`);
    }
  });

  return lines.join("\n").trim();
}

function copyAdminMaintenanceActionLogs(button) {
  const text = formatAdminMaintenanceActionLogsForCopy();
  if (!text) {
    showErrorMessage(adminTranslateWithFallback("maintenance_action_logs_export_empty", "No maintenance action logs to export."));
    return;
  }

  const finish = () => {
    showSuccessMessage(adminTranslateWithFallback("maintenance_action_logs_copied", "Maintenance action logs copied."));
    if (button) {
      button.blur();
    }
  };

  if (navigator.clipboard?.writeText) {
    navigator.clipboard.writeText(text).then(finish).catch(() => {
      showErrorMessage(adminTranslateWithFallback("maintenance_action_logs_copy_failed", "Copy failed."));
    });
    return;
  }

  const textArea = document.createElement("textarea");
  textArea.value = text;
  textArea.setAttribute("readonly", "readonly");
  textArea.style.position = "fixed";
  textArea.style.left = "-9999px";
  document.body.appendChild(textArea);
  textArea.select();
  try {
    document.execCommand("copy");
    finish();
  } catch (error) {
    showErrorMessage(adminTranslateWithFallback("maintenance_action_logs_copy_failed", "Copy failed."));
  } finally {
    document.body.removeChild(textArea);
  }
}

function executeAdminMaintenanceRecommendation(action, button) {
  const normalizedAction = String(action || "");
  if (normalizedAction === "open_slow_requests") {
    const threshold = document.getElementById("adminMaintenanceRecommendations")?.dataset.slowRequestThreshold || "1500";
    window.WallosAdminAccessLogs?.openAccessLogsModal?.({ min_duration_ms: threshold });
    return;
  }

  if (normalizedAction === "open_failed_maintenance_actions") {
    setAdminMaintenanceActionLogFilter("failed");
    document.getElementById("adminMaintenanceActionLogs")?.scrollIntoView({ behavior: "smooth", block: "start" });
    return;
  }

  if (normalizedAction === "open_slow_maintenance_actions") {
    setAdminMaintenanceActionLogFilter("slow");
    document.getElementById("adminMaintenanceActionLogs")?.scrollIntoView({ behavior: "smooth", block: "start" });
    return;
  }

  if (normalizedAction !== "") {
    runAdminMaintenanceAction(normalizedAction, button);
  }
}

function formatAdminStorageSummary(storage) {
  if (!storage || typeof storage !== "object") {
    return translate("success");
  }

  const directories = storage.directories || {};
  const logs = storage.logs || {};

  return [
    `${adminTranslateWithFallback("generated_at", "Generated At")}: ${storage.generated_at || "-"}`,
    `${adminTranslateWithFallback("database_file_size", "Database File Size")}: ${storage.database?.size_label || "0 B"}`,
    `${adminTranslateWithFallback("sqlite_page_count", "SQLite Pages")}: ${formatAdminNumber(storage.database?.page_count ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_free_pages", "Free Pages")}: ${formatAdminNumber(storage.database?.freelist_count ?? 0)}`,
    `${adminTranslateWithFallback("logos_storage_size", "Upload Root Storage")}: ${directories.logos?.size_label || "0 B"}`,
    `${adminTranslateWithFallback("subscription_media_storage_size", "Subscription Media Storage")}: ${directories.subscription_media?.size_label || "0 B"}`,
    `${adminTranslateWithFallback("backup_storage_size", "Backup Storage")}: ${directories.backups?.size_label || "0 B"}`,
    `${adminTranslateWithFallback("request_log_rows", "Request Log Rows")}: ${logs.request_logs?.rows_label || "0"} (${getAdminLogRiskLabel(logs.request_logs?.risk)})`,
    `${adminTranslateWithFallback("security_anomaly_rows", "Security Anomaly Rows")}: ${logs.security_anomalies?.rows_label || "0"} (${getAdminLogRiskLabel(logs.security_anomalies?.risk)})`,
    `${adminTranslateWithFallback("rate_limit_usage_rows", "Rate-Limit Usage Rows")}: ${logs.rate_limit_usage?.rows_label || "0"} (${getAdminLogRiskLabel(logs.rate_limit_usage?.risk)})`,
    `${adminTranslateWithFallback("maintenance_action_log_rows", "Maintenance Action Rows")}: ${logs.maintenance_action_logs?.rows_label || "0"} (${getAdminLogRiskLabel(logs.maintenance_action_logs?.risk)})`,
  ].join("\n");
}

function formatAdminSqliteMaintenanceResult(result) {
  if (!result || typeof result !== "object") {
    return translate("success");
  }

  const before = result.before || {};
  const after = result.after || {};

  return [
    adminTranslateWithFallback("sqlite_maintenance_completed", "SQLite maintenance completed."),
    `${adminTranslateWithFallback("sqlite_before_size", "Before Size")}: ${before.size_label || "0 B"}`,
    `${adminTranslateWithFallback("sqlite_after_size", "After Size")}: ${after.size_label || "0 B"}`,
    `${adminTranslateWithFallback("sqlite_before_free_pages", "Before Free Pages")}: ${formatAdminNumber(before.freelist_count ?? 0)} (${before.free_size_label || "0 B"})`,
    `${adminTranslateWithFallback("sqlite_after_free_pages", "After Free Pages")}: ${formatAdminNumber(after.freelist_count ?? 0)} (${after.free_size_label || "0 B"})`,
    `${adminTranslateWithFallback("sqlite_page_count", "SQLite Pages")}: ${formatAdminNumber(before.page_count ?? 0)} -> ${formatAdminNumber(after.page_count ?? 0)}`,
    `${adminTranslateWithFallback("duration", "Duration")}: ${formatAdminNumber(result.duration_ms ?? 0)} ms`,
  ].join("\n");
}

function formatAdminSqliteIndexHealthResult(result) {
  if (!result || typeof result !== "object") {
    return translate("success");
  }

  const lines = [
    result.success
      ? adminTranslateWithFallback("sqlite_index_health_ok", "SQLite index health check passed.")
      : adminTranslateWithFallback("sqlite_index_health_problem", "SQLite index health check found problems."),
    `${adminTranslateWithFallback("generated_at", "Generated At")}: ${result.checked_at || "-"}`,
    `${adminTranslateWithFallback("sqlite_index_total", "Expected Indexes")}: ${formatAdminNumber(result.total_indexes ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_index_existing", "Existing Indexes")}: ${formatAdminNumber(result.existing_indexes ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_index_missing", "Missing Indexes")}: ${formatAdminNumber(result.missing_indexes ?? 0)}`,
    `${adminTranslateWithFallback("sqlite_index_invalid", "Invalid Indexes")}: ${formatAdminNumber(result.invalid_indexes ?? 0)}`,
  ];

  const appendSamples = (label, samples) => {
    if (!Array.isArray(samples) || samples.length === 0) {
      return;
    }

    lines.push("");
    lines.push(label);
    samples.forEach((item) => {
      const expectedColumns = Array.isArray(item?.expected_columns)
        ? item.expected_columns.join(", ")
        : "";
      const actualColumns = Array.isArray(item?.actual_columns)
        ? item.actual_columns.join(", ")
        : "";
      lines.push(`- ${item?.table || "-"} :: ${item?.index || "-"} | expected: ${expectedColumns || "-"} | actual: ${actualColumns || "-"}`);
    });
  };

  appendSamples(
    adminTranslateWithFallback("sqlite_index_missing_samples", "Missing Index Samples"),
    result.missing_samples
  );
  appendSamples(
    adminTranslateWithFallback("sqlite_index_invalid_samples", "Invalid Index Samples"),
    result.invalid_samples
  );

  return lines.join("\n");
}

function escapeAdminCsvCell(value) {
  const text = String(value ?? "");
  if (/[",\r\n]/.test(text)) {
    return `"${text.replace(/"/g, '""')}"`;
  }

  return text;
}

function downloadAdminCsvFile(fileName, rows) {
  const csvContent = "\uFEFF" + rows.map((row) => row.map(escapeAdminCsvCell).join(",")).join("\r\n");
  const blob = new Blob([csvContent], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}

function exportAdminSubscriptionImageAuditCsv() {
  const audit = latestAdminSubscriptionImageAudit;
  if (!audit || typeof audit !== "object") {
    showErrorMessage(adminTranslateWithFallback("subscription_image_audit_export_empty", "Run an image audit before exporting CSV."));
    return;
  }

  const rows = [
    ["section", "key", "value", "size_bytes", "size_label", "path"],
    ["summary", "generated_at", audit.generated_at || "", "", "", ""],
    ["summary", "indexed_rows", audit.indexed_rows ?? 0, "", "", ""],
    ["summary", "indexed_files", audit.indexed_files ?? 0, "", "", ""],
    ["summary", "disk_files", audit.disk_files ?? 0, "", "", ""],
    ["summary", "orphan_files", audit.orphan_files ?? 0, audit.orphan_bytes ?? 0, audit.orphan_size_label || "", ""],
    ["summary", "missing_variant_rows", audit.missing_variant_rows ?? 0, "", "", ""],
    ["summary", "missing_variant_files", audit.missing_variant_files ?? 0, "", "", ""],
    ["summary", "missing_original_rows", audit.missing_original_rows ?? 0, "", "", ""],
    ["summary", "oversized_variant_rows", audit.oversized_variant_rows ?? 0, "", "", ""],
    ["summary", "oversized_variants", audit.oversized_variants ?? 0, audit.oversized_variant_bytes ?? 0, audit.oversized_variant_size_label || "", ""],
    ["summary", "reclaimable_size_estimate", "", audit.reclaimable_bytes_estimate ?? 0, audit.reclaimable_size_estimate_label || "", ""],
  ];

  if (Array.isArray(audit.orphan_details)) {
    audit.orphan_details.forEach((item) => {
      rows.push([
        "orphan_file",
        "path",
        "",
        item?.size_bytes ?? 0,
        item?.size_label || "",
        item?.path || "",
      ]);
    });
  }

  if (Array.isArray(audit.orphan_largest_samples)) {
    audit.orphan_largest_samples.forEach((item) => {
      rows.push([
        "largest_orphan_sample",
        "path",
        "",
        item?.size_bytes ?? 0,
        item?.size_label || "",
        item?.path || "",
      ]);
    });
  }

  if (Array.isArray(audit.missing_original_samples)) {
    audit.missing_original_samples.forEach((item) => {
      rows.push([
        "missing_original",
        `image_id:${item?.image_id || ""}`,
        item?.subscription_id || "",
        "",
        "",
        item?.path || "",
      ]);
    });
  }

  if (Array.isArray(audit.missing_variant_file_samples)) {
    audit.missing_variant_file_samples.forEach((item) => {
      rows.push([
        "missing_variant_file",
        item?.variant || "",
        item?.subscription_id || "",
        "",
        "",
        item?.path || "",
      ]);
    });
  }

  if (Array.isArray(audit.oversized_variant_samples)) {
    audit.oversized_variant_samples.forEach((item) => {
      rows.push([
        "oversized_variant",
        item?.variant || "",
        item?.subscription_id || "",
        item?.variant_size_bytes ?? 0,
        `${item?.variant_size_label || ""} >= ${item?.original_size_label || ""}`,
        item?.path || "",
      ]);
    });
  }

  if (Array.isArray(audit.user_issue_summary)) {
    audit.user_issue_summary.forEach((item) => {
      rows.push([
        "affected_user",
        `user-${item?.user_id || "unknown"}`,
        item?.total_issues ?? 0,
        item?.orphan_bytes ?? 0,
        item?.orphan_size_label || "",
        [
          `orphan=${item?.orphan_files ?? 0}`,
          `missing_original=${item?.missing_original_rows ?? 0}`,
          `missing_variant=${item?.missing_variant_files ?? 0}`,
          `oversized=${item?.oversized_variants ?? 0}`,
        ].join("; "),
      ]);
    });
  }

  downloadAdminCsvFile(`wallos-subscription-image-audit-${Date.now()}.csv`, rows);
  showSuccessMessage(adminTranslateWithFallback("subscription_image_audit_exported", "Subscription image audit CSV exported."));
}

function initializeAdminMaintenanceStorageSummary() {
  const container = document.getElementById("adminMaintenanceStorageSummary");
  if (!container?.dataset.storageSummary) {
    return;
  }

  try {
    renderAdminMaintenanceStorageSummary(JSON.parse(container.dataset.storageSummary));
  } catch (error) {
    console.warn("Unable to render maintenance storage summary:", error);
  }
}

function initializeAdminMaintenanceRecommendations() {
  const container = document.getElementById("adminMaintenanceRecommendations");
  if (!container?.dataset.maintenanceRecommendations) {
    return;
  }

  try {
    renderAdminMaintenanceRecommendations(JSON.parse(container.dataset.maintenanceRecommendations));
  } catch (error) {
    console.warn("Unable to render maintenance recommendations:", error);
  }
}

function initializeAdminMaintenanceActionLogs() {
  const container = document.getElementById("adminMaintenanceActionLogs");
  if (!container?.dataset.maintenanceActionLogs) {
    return;
  }

  try {
    renderAdminMaintenanceActionLogs(JSON.parse(container.dataset.maintenanceActionLogs));
  } catch (error) {
    console.warn("Unable to render maintenance action logs:", error);
  }
}

function initializeAdminMaintenanceActionSummary() {
  const container = document.getElementById("adminMaintenanceActionSummary");
  if (!container?.dataset.maintenanceActionSummary) {
    return;
  }

  try {
    renderAdminMaintenanceActionSummary(JSON.parse(container.dataset.maintenanceActionSummary));
  } catch (error) {
    console.warn("Unable to render maintenance action summary:", error);
  }
}

function initializeAdminMaintenancePanels() {
  initializeAdminMaintenanceStorageSummary();
  initializeAdminMaintenanceRecommendations();
  initializeAdminMaintenanceActionSummary();
  initializeAdminMaintenanceActionLogs();
}

function testSmtpSettingsButton() {
  const button = document.getElementById("testSmtpSettingsButton");
  button.disabled = true;

  const smtpAddress = document.getElementById("smtpaddress").value;
  const smtpPort = document.getElementById("smtpport").value;
  const encryption = document.querySelector('input[name="encryption"]:checked').value;
  const smtpUsername = document.getElementById("smtpusername").value;
  const smtpPassword = document.getElementById("smtppassword").value;
  const fromEmail = document.getElementById("fromemail").value;

  const data = {
    instance_smtp: true,
    smtpaddress: smtpAddress,
    smtpport: smtpPort,
    encryption: encryption,
    smtpusername: smtpUsername,
    smtppassword: smtpPassword,
    fromemail: fromEmail
  };

  makeFetchCall('endpoints/notifications/testemailnotifications.php', data, button);
}

function saveSmtpSettingsButton() {
  const button = document.getElementById("saveSmtpSettingsButton");
  button.disabled = true;

  const smtpAddress = document.getElementById("smtpaddress").value;
  const smtpPort = document.getElementById("smtpport").value;
  const encryption = document.querySelector('input[name="encryption"]:checked').value;
  const smtpUsername = document.getElementById("smtpusername").value;
  const smtpPassword = document.getElementById("smtppassword").value;
  const fromEmail = document.getElementById("fromemail").value;

  const data = {
    smtpaddress: smtpAddress,
    smtpport: smtpPort,
    encryption: encryption,
    smtpusername: smtpUsername,
    smtppassword: smtpPassword,
    fromemail: fromEmail
  };

  window.WallosApi.postJson('endpoints/admin/savesmtpsettings.php', data)
    .then(data => {
      if (data.success) {
        const emailVerificationCheckbox = document.getElementById('requireEmail');
        emailVerificationCheckbox.disabled = false;
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
      button.disabled = false;
    })
    .catch((error) => {
      showErrorMessage(window.WallosApi.getErrorMessage(error, translate("error")));
      button.disabled = false;
    });

}

function backupDB() {
  window.WallosAdminBackups?.backupDB?.();
}

function runPostRestoreActions() {
  window.WallosAdminBackups?.runPostRestoreActions?.();
}

function updateBackupCardStatus(button, statusLabel, statusTone = "pending") {
  window.WallosAdminBackups?.updateBackupCardStatus?.(button, statusLabel, statusTone);
}

function verifyBackup(backupName, button) {
  window.WallosAdminBackups?.verifyBackup?.(backupName, button);
}

function restoreBackup(backupName, button) {
  window.WallosAdminBackups?.restoreBackup?.(backupName, button);
}

function openRestoreDBFileSelect() {
  window.WallosAdminBackups?.openRestoreDBFileSelect?.();
}

function restoreDB() {
  window.WallosAdminBackups?.restoreDB?.();
}
function saveAccountRegistrationsButton() {
  window.WallosAdminRegistration?.saveAccountRegistrationsButton?.();
}

function saveSecuritySettingsButton() {
  const button = document.getElementById('saveSecuritySettingsButton');
  button.disabled = true;

  const allowlist = document.getElementById('local_webhook_notifications_allowlist').value;
  const loginRateLimitMaxAttempts = document.getElementById('login_rate_limit_max_attempts').value;
  const advancedRateLimitEnabled = document.getElementById('advancedRateLimitEnabled').checked ? 1 : 0;

  const data = {
    local_webhook_notifications_allowlist: allowlist,
    login_rate_limit_max_attempts: loginRateLimitMaxAttempts,
    login_rate_limit_block_minutes: document.getElementById('login_rate_limit_block_minutes').value,
    advanced_rate_limit_enabled: advancedRateLimitEnabled,
    backend_request_limit_per_minute: document.getElementById('backend_request_limit_per_minute').value,
    backend_request_limit_per_hour: document.getElementById('backend_request_limit_per_hour').value,
    image_upload_limit_per_minute: document.getElementById('image_upload_limit_per_minute').value,
    image_upload_limit_per_hour: document.getElementById('image_upload_limit_per_hour').value,
    image_upload_mb_per_minute: document.getElementById('image_upload_mb_per_minute').value,
    image_upload_mb_per_hour: document.getElementById('image_upload_mb_per_hour').value,
    image_download_limit_per_minute: document.getElementById('image_download_limit_per_minute').value,
    image_download_limit_per_hour: document.getElementById('image_download_limit_per_hour').value,
    image_download_mb_per_minute: document.getElementById('image_download_mb_per_minute').value,
    image_download_mb_per_hour: document.getElementById('image_download_mb_per_hour').value,
  };

  adminPostJson('endpoints/admin/savesecuritysettings.php', data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      showErrorMessage(getAdminRequestErrorMessage(error));
    })
    .finally(() => {
      button.disabled = false;
    });
}

function getRateLimitPresetUi() {
  return document.getElementById('admin-rate-limit-preset-ui');
}

function getCurrentRateLimitConfig() {
  return {
    advanced_rate_limit_enabled: document.getElementById('advancedRateLimitEnabled').checked ? 1 : 0,
    login_rate_limit_max_attempts: document.getElementById('login_rate_limit_max_attempts').value,
    login_rate_limit_block_minutes: document.getElementById('login_rate_limit_block_minutes').value,
    backend_request_limit_per_minute: document.getElementById('backend_request_limit_per_minute').value,
    backend_request_limit_per_hour: document.getElementById('backend_request_limit_per_hour').value,
    image_upload_limit_per_minute: document.getElementById('image_upload_limit_per_minute').value,
    image_upload_limit_per_hour: document.getElementById('image_upload_limit_per_hour').value,
    image_upload_mb_per_minute: document.getElementById('image_upload_mb_per_minute').value,
    image_upload_mb_per_hour: document.getElementById('image_upload_mb_per_hour').value,
    image_download_limit_per_minute: document.getElementById('image_download_limit_per_minute').value,
    image_download_limit_per_hour: document.getElementById('image_download_limit_per_hour').value,
    image_download_mb_per_minute: document.getElementById('image_download_mb_per_minute').value,
    image_download_mb_per_hour: document.getElementById('image_download_mb_per_hour').value,
  };
}

function applyRateLimitConfigToForm(config) {
  if (!config || typeof config !== 'object') {
    return;
  }

  const mappings = {
    advancedRateLimitEnabled: 'advanced_rate_limit_enabled',
    login_rate_limit_max_attempts: 'login_rate_limit_max_attempts',
    login_rate_limit_block_minutes: 'login_rate_limit_block_minutes',
    backend_request_limit_per_minute: 'backend_request_limit_per_minute',
    backend_request_limit_per_hour: 'backend_request_limit_per_hour',
    image_upload_limit_per_minute: 'image_upload_limit_per_minute',
    image_upload_limit_per_hour: 'image_upload_limit_per_hour',
    image_upload_mb_per_minute: 'image_upload_mb_per_minute',
    image_upload_mb_per_hour: 'image_upload_mb_per_hour',
    image_download_limit_per_minute: 'image_download_limit_per_minute',
    image_download_limit_per_hour: 'image_download_limit_per_hour',
    image_download_mb_per_minute: 'image_download_mb_per_minute',
    image_download_mb_per_hour: 'image_download_mb_per_hour',
  };

  Object.entries(mappings).forEach(([elementId, configKey]) => {
    const element = document.getElementById(elementId);
    if (!element || !(configKey in config)) {
      return;
    }

    if (element.type === 'checkbox') {
      element.checked = Number(config[configKey]) === 1;
    } else {
      element.value = config[configKey];
    }
  });
}

function getRateLimitPresetsMap() {
  const ui = getRateLimitPresetUi();
  if (!ui) {
    return new Map();
  }

  let presets = [];
  try {
    presets = JSON.parse(ui.dataset.presets || '[]');
  } catch (error) {
    presets = [];
  }

  return new Map((presets || []).map((preset) => [String(preset.id), preset]));
}

function getSelectedRateLimitPreset() {
  const select = document.getElementById('rateLimitPresetSelect');
  const presets = getRateLimitPresetsMap();
  if (!select || !select.value || !presets.has(select.value)) {
    return null;
  }

  return presets.get(select.value);
}

function applyRateLimitPresetButton() {
  const ui = getRateLimitPresetUi();
  const preset = getSelectedRateLimitPreset();
  if (!preset) {
    showErrorMessage(ui?.dataset.noSelection || translate('error'));
    return;
  }

  applyRateLimitConfigToForm(preset.config || {});
  showSuccessMessage(ui?.dataset.applyNotice || translate('success'));
}

function addRateLimitPresetButton() {
  const ui = getRateLimitPresetUi();
  const presetName = prompt(ui?.dataset.namePrompt || 'Preset name');
  if (presetName === null) {
    return;
  }

  const normalizedName = String(presetName).trim();
  if (!normalizedName) {
    showErrorMessage(translate('error'));
    return;
  }

  adminPostJson('endpoints/admin/ratelimitpresets.php', {
      action: 'create',
      name: normalizedName,
      config: getCurrentRateLimitConfig(),
    })
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || translate('error'));
      }

      showSuccessMessage(data.message);
      window.location.reload();
    })
    .catch((error) => showErrorMessage(getAdminRequestErrorMessage(error)));
}

function saveRateLimitPresetButton() {
  const ui = getRateLimitPresetUi();
  const preset = getSelectedRateLimitPreset();
  if (!preset) {
    showErrorMessage(ui?.dataset.noSelection || translate('error'));
    return;
  }

  adminPostJson('endpoints/admin/ratelimitpresets.php', {
      action: 'update',
      preset_id: preset.id,
      config: getCurrentRateLimitConfig(),
    })
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || translate('error'));
      }

      showSuccessMessage(data.message);
      window.location.reload();
    })
    .catch((error) => showErrorMessage(getAdminRequestErrorMessage(error)));
}

function deleteRateLimitPresetButton() {
  window.WallosAdminRateLimit?.deleteRateLimitPresetButton?.();
}

function removeSecurityAnomaliesModal() { window.WallosAdminAccessLogs?.removeSecurityAnomaliesModal?.(); }
function renderSecurityAnomalyEntries(items, resultContainer, ui) { window.WallosAdminAccessLogs?.renderSecurityAnomalyEntries?.(items, resultContainer, ui); }
function fetchSecurityAnomalies(filters, resultSummary, resultContainer, searchButton, ui) { window.WallosAdminAccessLogs?.fetchSecurityAnomalies?.(filters, resultSummary, resultContainer, searchButton, ui); }
function openSecurityAnomaliesModal() { window.WallosAdminAccessLogs?.openSecurityAnomaliesModal?.(); }
function removeAccessLogsModal() { window.WallosAdminAccessLogs?.removeAccessLogsModal?.(); }
function renderAccessLogEntries(logs, resultContainer, ui) { window.WallosAdminAccessLogs?.renderAccessLogEntries?.(logs, resultContainer, ui); }
function exportAdminAccessLogs(logs, filters, ui) { window.WallosAdminAccessLogs?.exportAdminAccessLogs?.(logs, filters, ui); }
function fetchAdminAccessLogs(filters, resultSummary, resultContainer, searchButton, ui) { window.WallosAdminAccessLogs?.fetchAdminAccessLogs?.(filters, resultSummary, resultContainer, searchButton, ui); }
function openAccessLogsModal() { window.WallosAdminAccessLogs?.openAccessLogsModal?.(); }
function removeUser(userId) {
  window.WallosAdminUsers?.removeUser?.(userId);
}

function resetUserPassword(userId, button) {
  window.WallosAdminUsers?.resetUserPassword?.(userId, button);
}

function removeGeneratedPasswordModal() {
  window.WallosAdminUsers?.removeGeneratedPasswordModal?.();
}

function copyTextToClipboard(text, input = null) {
  window.WallosAdminUsers?.copyTextToClipboard?.(text, input);
}

function copyGeneratedPassword(password, input) {
  window.WallosAdminUsers?.copyGeneratedPassword?.(password, input);
}

function copyUserId(userId, button) {
  window.WallosAdminUsers?.copyUserId?.(userId, button);
}

function showGeneratedPasswordModal(username, temporaryPassword) {
  window.WallosAdminUsers?.showGeneratedPasswordModal?.(username, temporaryPassword);
}
function toggleAdminSection(button) {
  window.WallosAdminUsers?.toggleAdminSection?.(button);
}

function switchAdminTab(group, tabId, button) {
  window.WallosAdminUsers?.switchAdminTab?.(group, tabId, button);
}

function restoreUser(userId) {
  window.WallosAdminUsers?.restoreUser?.(userId);
}

function permanentlyDeleteUser(userId) {
  window.WallosAdminUsers?.permanentlyDeleteUser?.(userId);
}

function updateUserGroup(userId, selectElement) {
  window.WallosAdminUsers?.updateUserGroup?.(userId, selectElement);
}

function addUserButton() {
  window.WallosAdminUsers?.addUserButton?.();
}

function saveSubscriptionImageSettingsButton() {
  const button = document.getElementById('saveSubscriptionImageSettingsButton');
  button.disabled = true;

  const data = {
    subscription_image_external_url_limit: document.getElementById('subscriptionImageExternalUrlLimit').value,
    trusted_subscription_upload_limit: document.getElementById('trustedSubscriptionUploadLimit').value,
    subscription_image_max_size_mb: document.getElementById('subscriptionImageMaxSizeMb').value,
  };

  adminPostJson('endpoints/admin/saveimagesettings.php', data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message || translate('error'));
      }
    })
    .catch((error) => showErrorMessage(getAdminRequestErrorMessage(error)))
    .finally(() => {
      button.disabled = false;
    });
}

function saveBackupSettingsButton() {
  window.WallosAdminBackups?.saveBackupSettingsButton?.();
}

function cleanupOldBackupsButton(button) {
  window.WallosAdminBackups?.cleanupOldBackupsButton?.(button);
}

function generateInviteCode() {
  window.WallosAdminRegistration?.generateInviteCode?.();
}

function deleteInviteCode(inviteCodeId) {
  window.WallosAdminRegistration?.deleteInviteCode?.(inviteCodeId);
}

function permanentlyDeleteInviteCode(inviteCodeId, button) {
  window.WallosAdminRegistration?.permanentlyDeleteInviteCode?.(inviteCodeId, button);
}

function updateScheduledDeleteAt(userId, button) {
  window.WallosAdminUsers?.updateScheduledDeleteAt?.(userId, button);
}

function deleteUnusedLogos() {
  const button = document.getElementById('deleteUnusedLogos');
  button.disabled = true;

  adminPostJson('endpoints/admin/deleteunusedlogos.php', {})
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        const numberOfLogos = document.querySelector('.number-of-logos');
        numberOfLogos.innerText = '0';
      } else {
        showErrorMessage(data.message);
        button.disabled = false;
      }
    })
    .catch(error => {
      showErrorMessage(getAdminRequestErrorMessage(error));
    })
    .finally(() => {
      button.disabled = false;
    });
}

function formatAdminMaintenanceAudit(audit) {
  if (!audit || typeof audit !== "object") {
    return translate("success");
  }

  const lines = [
    `${adminTranslateWithFallback("generated_at", "Generated At")}: ${audit.generated_at || "-"}`,
    `${adminTranslateWithFallback("subscription_image_indexed_rows", "Indexed Image Rows")}: ${audit.indexed_rows ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_indexed_files", "Indexed Image Files")}: ${audit.indexed_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_disk_files", "Files On Disk")}: ${audit.disk_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_orphan_files", "Orphan Files")}: ${audit.orphan_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_orphan_bytes", "Orphan File Size")}: ${audit.orphan_size_label || "0 B"}`,
    `${adminTranslateWithFallback("subscription_image_missing_variants", "Rows Missing Variants")}: ${audit.missing_variant_rows ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_missing_variant_files", "Missing Variant Files")}: ${audit.missing_variant_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_missing_originals", "Missing Originals")}: ${audit.missing_original_rows ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_oversized_variants", "Oversized Variants")}: ${audit.oversized_variants ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_oversized_variant_bytes", "Oversized Variant Size")}: ${audit.oversized_variant_size_label || "0 B"}`,
    `${adminTranslateWithFallback("subscription_image_reclaimable_size_estimate", "Estimated Reclaimable Size")}: ${audit.reclaimable_size_estimate_label || "0 B"}`,
    `${adminTranslateWithFallback("subscription_image_audit_affected_users", "Affected Users")}: ${Array.isArray(audit.user_issue_summary) ? audit.user_issue_summary.length : 0}`,
  ];

  if (Array.isArray(audit.orphan_samples) && audit.orphan_samples.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_orphan_samples", "Orphan Samples") + ":");
    audit.orphan_samples.forEach((item) => lines.push(`- ${item}`));
  }

  if (Array.isArray(audit.orphan_largest_samples) && audit.orphan_largest_samples.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_largest_orphan_samples", "Largest Orphan Samples") + ":");
    audit.orphan_largest_samples.forEach((item) => {
      lines.push(`- ${item?.size_label || "0 B"} ${item?.path || "-"}`);
    });
  }

  if (Array.isArray(audit.missing_original_samples) && audit.missing_original_samples.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_missing_original_samples", "Missing Original Samples") + ":");
    audit.missing_original_samples.forEach((item) => {
      lines.push(`- #${item.image_id || "-"} ${item.path || "-"}`);
    });
  }

  if (Array.isArray(audit.missing_variant_file_samples) && audit.missing_variant_file_samples.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_missing_variant_file_samples", "Missing Variant File Samples") + ":");
    audit.missing_variant_file_samples.forEach((item) => {
      lines.push(`- #${item.image_id || "-"} ${item.variant || "-"} ${item.path || "-"}`);
    });
  }

  if (Array.isArray(audit.oversized_variant_samples) && audit.oversized_variant_samples.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_oversized_variant_samples", "Oversized Variant Samples") + ":");
    audit.oversized_variant_samples.forEach((item) => {
      lines.push(`- #${item.image_id || "-"} ${item.variant || "-"} ${item.variant_size_label || "0 B"} >= ${item.original_size_label || "0 B"} ${item.path || "-"}`);
    });
  }

  if (Array.isArray(audit.user_issue_summary) && audit.user_issue_summary.length > 0) {
    lines.push("");
    lines.push(adminTranslateWithFallback("subscription_image_audit_affected_users", "Affected Users") + ":");
    audit.user_issue_summary.slice(0, 10).forEach((item) => {
      lines.push(`- user-${item.user_id || "?"}: ${item.total_issues || 0} · orphan=${item.orphan_files || 0} · missing_original=${item.missing_original_rows || 0} · missing_variant=${item.missing_variant_files || 0} · oversized=${item.oversized_variants || 0}`);
    });
  }

  return lines.join("\n");
}

function renderAdminSubscriptionImageAuditCard(label, value, detail, severity = "ok", iconClass = "fa-solid fa-circle-check") {
  return `
    <article class="subscription-image-audit-card severity-${escapeAdminHtml(severity)}">
      <span><i class="${escapeAdminHtml(iconClass)}"></i> ${escapeAdminHtml(label)}</span>
      <strong>${escapeAdminHtml(value)}</strong>
      ${detail ? `<small>${escapeAdminHtml(detail)}</small>` : ""}
    </article>
  `;
}

function renderAdminSubscriptionImageAuditSummary(audit) {
  const container = document.getElementById("adminSubscriptionImageAuditSummary");
  if (!container) {
    return;
  }

  if (!audit || typeof audit !== "object") {
    container.className = "subscription-image-audit-summary is-empty";
    container.innerHTML = `
      <p>
        <i class="fa-solid fa-images"></i>
        ${escapeAdminHtml(adminTranslateWithFallback("subscription_image_audit_summary_empty", "Run an image audit to see consistency cards."))}
      </p>
    `;
    return;
  }

  const severity = getAdminSubscriptionImageAuditSeverity(audit);
  const variantIssueCount = Number(audit.missing_variant_rows ?? 0)
    + Number(audit.missing_variant_files ?? 0)
    + Number(audit.missing_original_rows ?? 0);
  const cards = [
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_health", "Audit Health"),
      getAdminSubscriptionImageAuditSeverityLabel(severity),
      adminTranslateWithFallback(
        severity === "ok"
          ? "subscription_image_audit_health_ok_detail"
          : "subscription_image_audit_health_problem_detail",
        severity === "ok"
          ? "No obvious media consistency issue was found."
          : "Review the cards below before running cleanup or variant repair actions."
      ),
      severity,
      severity === "ok" ? "fa-solid fa-shield-heart" : "fa-solid fa-triangle-exclamation"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_generated_at", "Audit Generated At"),
      audit.generated_at || "-",
      adminTranslateWithFallback("subscription_image_audit_generated_at_detail", "This timestamp is generated by the server when the scan finishes."),
      "ok",
      "fa-solid fa-clock"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_reclaimable_status", "Estimated Reclaimable Size"),
      audit.reclaimable_size_estimate_label || "0 B",
      adminTranslateWithFallback("subscription_image_audit_reclaimable_detail", "Estimated from orphan files and oversized derived variants."),
      Number(audit.reclaimable_bytes_estimate ?? 0) > 0 ? "watch" : "ok",
      "fa-solid fa-hard-drive"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_affected_users", "Affected Users"),
      formatAdminNumber(Array.isArray(audit.user_issue_summary) ? audit.user_issue_summary.length : 0),
      formatAdminSubscriptionImageUserIssueSummary(audit, 4),
      Array.isArray(audit.user_issue_summary) && audit.user_issue_summary.length > 0 ? "watch" : "ok",
      "fa-solid fa-users-viewfinder"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_index_coverage", "Index Coverage"),
      `${formatAdminNumber(audit.indexed_rows ?? 0)} / ${formatAdminNumber(audit.disk_files ?? 0)}`,
      `${adminTranslateWithFallback("subscription_image_indexed_files", "Indexed Image Files")}: ${formatAdminNumber(audit.indexed_files ?? 0)}`,
      "ok",
      "fa-solid fa-database"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_orphan_status", "Orphan Files"),
      `${formatAdminNumber(audit.orphan_files ?? 0)} · ${audit.orphan_size_label || "0 B"}`,
      Array.isArray(audit.orphan_largest_samples) && audit.orphan_largest_samples.length > 0
        ? `${adminTranslateWithFallback("subscription_image_audit_largest_orphan", "Largest")}: ${audit.orphan_largest_samples[0]?.size_label || "0 B"}`
        : adminTranslateWithFallback("subscription_image_audit_orphan_detail", "Files on disk that are no longer referenced by the image index."),
      Number(audit.orphan_files ?? 0) > 0 ? "watch" : "ok",
      "fa-solid fa-broom"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_variant_status", "Variant Completeness"),
      formatAdminNumber(variantIssueCount),
      [
        `${adminTranslateWithFallback("subscription_image_missing_variants", "Rows Missing Variants")}: ${formatAdminNumber(audit.missing_variant_rows ?? 0)}`,
        `${adminTranslateWithFallback("subscription_image_missing_variant_files", "Missing Variant Files")}: ${formatAdminNumber(audit.missing_variant_files ?? 0)}`,
        `${adminTranslateWithFallback("subscription_image_missing_originals", "Missing Originals")}: ${formatAdminNumber(audit.missing_original_rows ?? 0)}`,
      ].join(" · "),
      variantIssueCount > 0 ? (Number(audit.missing_original_rows ?? 0) > 0 ? "action" : "watch") : "ok",
      "fa-solid fa-layer-group"
    ),
    renderAdminSubscriptionImageAuditCard(
      adminTranslateWithFallback("subscription_image_audit_oversized_status", "Oversized Variants"),
      `${formatAdminNumber(audit.oversized_variants ?? 0)} · ${audit.oversized_variant_size_label || "0 B"}`,
      `${adminTranslateWithFallback("subscription_image_oversized_variant_rows", "Rows With Oversized Variants")}: ${formatAdminNumber(audit.oversized_variant_rows ?? 0)}`,
      Number(audit.oversized_variants ?? 0) > 0 ? "watch" : "ok",
      "fa-solid fa-compress"
    ),
  ];

  container.className = "subscription-image-audit-summary";
  container.innerHTML = cards.join("");
}

function formatAdminOversizedVariantResult(result) {
  if (!result || typeof result !== "object") {
    return translate("success");
  }

  return [
    `${adminTranslateWithFallback("subscription_image_checked_rows", "Checked Image Rows")}: ${result.checked_rows ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_updated_rows", "Updated Image Rows")}: ${result.updated_rows ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_reused_variants", "Reused Variants")}: ${result.reused_variants ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_deleted_oversized_files", "Deleted Oversized Files")}: ${result.deleted_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_missing_originals", "Missing Originals")}: ${result.missing_originals ?? 0}`,
  ].join("\n");
}

function formatAdminOrphanCleanupResult(result) {
  if (!result || typeof result !== "object") {
    return translate("success");
  }

  const lines = [
    `${adminTranslateWithFallback("subscription_image_deleted_orphan_files", "Deleted Orphan Files")}: ${result.deleted_files ?? 0}`,
    `${adminTranslateWithFallback("subscription_image_deleted_orphan_bytes", "Deleted Orphan Size")}: ${result.deleted_size_label || "0 B"}`,
    `${adminTranslateWithFallback("subscription_image_failed_orphan_files", "Failed Orphan Files")}: ${result.failed_files ?? 0}`,
  ];

  if (Array.isArray(result.failed_samples) && result.failed_samples.length > 0) {
    lines.push("");
    lines.push("Failed samples:");
    result.failed_samples.forEach((item) => lines.push(`- ${item}`));
  }

  if (result.after) {
    lines.push("");
    lines.push(formatAdminMaintenanceAudit(result.after));
  }

  return lines.join("\n");
}

function copyAdminMaintenanceResult(button) {
  const resultTextArea = document.getElementById("adminMaintenanceResult");
  const text = String(resultTextArea?.value || "").trim();
  if (!text) {
    showErrorMessage(adminTranslateWithFallback("maintenance_result_empty", "No maintenance result to copy yet."));
    return;
  }

  const finish = () => {
    showSuccessMessage(adminTranslateWithFallback("maintenance_result_copied", "Maintenance result copied."));
    if (button) {
      button.blur();
    }
  };

  if (navigator.clipboard?.writeText) {
    navigator.clipboard.writeText(text).then(finish).catch(() => {
      resultTextArea.focus();
      resultTextArea.select();
      showErrorMessage(adminTranslateWithFallback("maintenance_result_copy_failed", "Copy failed. The result text has been selected."));
    });
    return;
  }

  resultTextArea.focus();
  resultTextArea.select();
  try {
    document.execCommand("copy");
    finish();
  } catch (error) {
    showErrorMessage(adminTranslateWithFallback("maintenance_result_copy_failed", "Copy failed. The result text has been selected."));
  }
}

function runAdminMaintenanceAction(action, button) {
  const resultTextArea = document.getElementById('adminMaintenanceResult');
  if (button?.dataset.confirmMessage && !confirm(button.dataset.confirmMessage)) {
    return;
  }

  if (button) {
    button.disabled = true;
  }
  if (resultTextArea) {
    resultTextArea.value = adminTranslateWithFallback("maintenance_running", "Maintenance task is running...");
  }

  adminPostJson('endpoints/admin/systemmaintenance.php', { action })
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || translate("error"));
      }

      showSuccessMessage(data.message || translate("success"));
      if (data.recommendations) {
        renderAdminMaintenanceRecommendations(data.recommendations);
      }
      if (data.system_overview) {
        renderAdminSystemOverview(data.system_overview);
      }
      if (data.maintenance_action_logs) {
        renderAdminMaintenanceActionLogs(data.maintenance_action_logs);
      }
      if (data.maintenance_action_summary) {
        renderAdminMaintenanceActionSummary(data.maintenance_action_summary);
      }
      if (data.audit) {
        latestAdminSubscriptionImageAudit = data.audit;
        renderAdminSubscriptionImageAuditSummary(data.audit);
      }
      if (resultTextArea) {
        if (data.storage) {
          renderAdminMaintenanceStorageSummary(data.storage);
          resultTextArea.value = formatAdminStorageSummary(data.storage);
        } else if (data.orphan_cleanup_result) {
          resultTextArea.value = formatAdminOrphanCleanupResult(data.orphan_cleanup_result);
        } else if (data.oversized_variant_result) {
          resultTextArea.value = formatAdminOversizedVariantResult(data.oversized_variant_result);
        } else if (data.audit) {
          resultTextArea.value = formatAdminMaintenanceAudit(data.audit);
        } else if (data.index_health) {
          resultTextArea.value = formatAdminSqliteIndexHealthResult(data.index_health);
        } else if (data.result) {
          resultTextArea.value = formatAdminSqliteMaintenanceResult(data.result);
        } else if (data.recommendations) {
          resultTextArea.value = formatAdminMaintenanceRecommendations(data.recommendations);
        } else {
          resultTextArea.value = data.message || translate("success");
        }
      }
    })
    .catch((error) => {
      const message = getAdminRequestErrorMessage(error);
      showErrorMessage(message);
      if (resultTextArea) {
        resultTextArea.value = message;
      }
    })
    .finally(() => {
      if (button) {
        button.disabled = false;
      }
    });
}

function toggleUpdateNotification() {
  const notificationEnabledCheckbox = document.getElementById('updateNotification');
  const notificationEnabled = notificationEnabledCheckbox.checked ? 1 : 0;

  const data = {
    notificationEnabled: notificationEnabled
  };

  adminPostJson('endpoints/admin/updatenotification.php', data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        if (notificationEnabled === 1) {
          adminPostText('endpoints/cronjobs/checkforupdates.php').catch(() => {
            // Keep this trigger fire-and-forget.
          });
        }
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => showErrorMessage(getAdminRequestErrorMessage(error)));

}

function executeCronJob(job) {
  const url = `endpoints/cronjobs/${job}.php`;
  const resultTextArea = document.getElementById('cronjobResult');

  adminPostText(url)
    .then(data => {
      const formattedData = data.replace(/<br\s*\/?>/gi, '\n');
      resultTextArea.value = formattedData;
    })
    .catch(error => {
      console.error('Fetch error:', error);
      showErrorMessage(getAdminRequestErrorMessage(error));
    });
}

function toggleOidcEnabled() {
  const toggle = document.getElementById("oidcEnabled");
  toggle.disabled = true;

  const oidcEnabled = toggle.checked ? 1 : 0;

  const data = {
    oidcEnabled: oidcEnabled
  };

  adminPostJson('endpoints/admin/enableoidc.php', data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
      toggle.disabled = false;
    })
    .catch(error => {
      showErrorMessage(getAdminRequestErrorMessage(error));
      toggle.disabled = false;
    });

}

function saveOidcSettingsButton() {
  const button = document.getElementById("saveOidcSettingsButton");
  button.disabled = true;

  const oidcName = document.getElementById("oidcName").value;
  const oidcClientId = document.getElementById("oidcClientId").value;
  const oidcClientSecret = document.getElementById("oidcClientSecret").value;
  const oidcAuthUrl = document.getElementById("oidcAuthUrl").value;
  const oidcTokenUrl = document.getElementById("oidcTokenUrl").value;
  const oidcUserInfoUrl = document.getElementById("oidcUserInfoUrl").value;
  const oidcRedirectUrl = document.getElementById("oidcRedirectUrl").value;
  const oidcLogoutUrl = document.getElementById("oidcLogoutUrl").value;
  const oidcUserIdentifierField = document.getElementById("oidcUserIdentifierField").value;
  const oidcScopes = document.getElementById("oidcScopes").value;
  const oidcAuthStyle = document.getElementById("oidcAuthStyle").value;
  const oidcAutoCreateUser = document.getElementById("oidcAutoCreateUser").checked ? 1 : 0;
  const oidcPasswordLoginDisabled = document.getElementById("oidcPasswordLoginDisabled").checked ? 1 : 0;
  const oidcRequireEmailVerified = document.getElementById("oidcRequireEmailVerified").checked ? 1 : 0;

  const data = {
    oidcName: oidcName,
    oidcClientId: oidcClientId,
    oidcClientSecret: oidcClientSecret,
    oidcAuthUrl: oidcAuthUrl,
    oidcTokenUrl: oidcTokenUrl,
    oidcUserInfoUrl: oidcUserInfoUrl,
    oidcRedirectUrl: oidcRedirectUrl,
    oidcLogoutUrl: oidcLogoutUrl,
    oidcUserIdentifierField: oidcUserIdentifierField,
    oidcScopes: oidcScopes,
    oidcAuthStyle: oidcAuthStyle,
    oidcAutoCreateUser: oidcAutoCreateUser,
    oidcPasswordLoginDisabled: oidcPasswordLoginDisabled,
    oidcRequireEmailVerified: oidcRequireEmailVerified
  };


  adminPostJson('endpoints/admin/saveoidcsettings.php', data)
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
      button.disabled = false;
    })
    .catch(error => {
      showErrorMessage(getAdminRequestErrorMessage(error));
      button.disabled = false;
    });
}

function initializeAdminServiceWorkerStatus() {
  const ui = document.getElementById("admin-service-worker-ui");
  const registrationNode = document.getElementById("admin-sw-registration-state");
  const controllerNode = document.getElementById("admin-sw-controller-state");
  const clientCacheNode = document.getElementById("admin-client-cache-state");

  if (!ui || !registrationNode || !controllerNode) {
    return;
  }

  if (!("serviceWorker" in navigator)) {
    registrationNode.textContent = ui.dataset.notSupported || "Not supported";
    controllerNode.textContent = ui.dataset.notSupported || "Not supported";
    return;
  }

  const controller = navigator.serviceWorker.controller;
  controllerNode.textContent = controller
    ? (ui.dataset.controlled || "Controlled")
    : (ui.dataset.uncontrolled || "Uncontrolled");

  navigator.serviceWorker.getRegistration()
    .then((registration) => {
      if (!registration) {
        registrationNode.textContent = ui.dataset.noRegistration || "No registration";
        return;
      }

      if (registration.waiting) {
        registrationNode.textContent = ui.dataset.waiting || "Waiting";
        return;
      }

      if (registration.installing) {
        registrationNode.textContent = ui.dataset.installing || "Installing";
        return;
      }

      if (registration.active) {
        registrationNode.textContent = ui.dataset.active || "Active";
        return;
      }

      registrationNode.textContent = ui.dataset.noRegistration || "No registration";
    })
    .catch(() => {
      registrationNode.textContent = ui.dataset.noRegistration || "No registration";
    });

  if (clientCacheNode && window.WallosClientCache?.status) {
    Promise.resolve(window.WallosClientCache.status())
      .then((status) => {
        if (!status?.supported) {
          clientCacheNode.textContent = ui.dataset.clientCacheStatusUnavailable || "Unavailable";
          return;
        }

        const cacheNames = Array.isArray(status.wallosCacheNames) ? status.wallosCacheNames : [];
        const cacheSummary = cacheNames.length > 0 ? cacheNames.join(" | ") : "-";
        const template = ui.dataset.clientCacheStatusTemplate || "%1$d caches: %2$s";
        clientCacheNode.textContent = template
          .replace("%1$d", String(status.wallosCacheCount || cacheNames.length || 0))
          .replace("%2$s", cacheSummary);
      })
      .catch(() => {
        clientCacheNode.textContent = ui.dataset.clientCacheStatusUnavailable || "Unavailable";
      });
  }
}

document.addEventListener("DOMContentLoaded", initializeAdminServiceWorkerStatus);

function clearClientCacheButton(button) {
  const ui = document.getElementById("admin-service-worker-ui");
  if (button) {
    button.disabled = true;
  }

  Promise.resolve(window.WallosClientCache?.clear?.())
    .then(() => {
      showSuccessMessage(ui?.dataset.cacheClearSuccess || translate("success"));
      initializeAdminServiceWorkerStatus();
    })
    .catch(() => showErrorMessage(ui?.dataset.cacheRefreshFailed || translate("error")))
    .finally(() => {
      if (button) {
        button.disabled = false;
      }
    });
}

function requestClientCacheRefreshButton(button) {
  const ui = document.getElementById("admin-service-worker-ui");
  if (button) {
    button.disabled = true;
  }

  adminPostJson('endpoints/admin/requestcacherefresh.php', {})
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || ui?.dataset.cacheRefreshFailed || translate("error"));
      }

      showSuccessMessage(data.message || ui?.dataset.cacheRefreshSuccess || translate("success"));
      return Promise.resolve(window.WallosClientCache?.clear?.());
    })
    .then(() => initializeAdminServiceWorkerStatus())
    .catch((error) => showErrorMessage(getAdminRequestErrorMessage(error)))
    .finally(() => {
      if (button) {
        button.disabled = false;
      }
    });
}

function createRuntimeAnomalyCard(item, ui) {
  const card = document.createElement("article");
  card.className = "runtime-anomaly-card";

  const header = document.createElement("div");
  header.className = "runtime-anomaly-card-header";

  const idBadge = document.createElement("span");
  idBadge.className = "access-log-id-badge";
  idBadge.textContent = `#${String(item?.id || "-")}`;

  const typeNode = document.createElement("strong");
  typeNode.textContent = String(item?.anomaly_type || "-");

  const codeNode = document.createElement("span");
  codeNode.textContent = String(item?.anomaly_code || "-");

  header.append(idBadge, typeNode, codeNode);

  const message = document.createElement("p");
  message.textContent = String(item?.message || "-");

  const meta = document.createElement("small");
  const user = String(item?.username || "-");
  const ip = String(item?.ip_address || "-");
  const path = String(item?.path || "");
  const time = String(item?.created_at_display || item?.created_at || "-");
  meta.textContent = path
    ? `${user} · ${ip} · ${ui?.dataset.pathLabel || "Path"}: ${path} · ${time}`
    : `${user} · ${ip} · ${time}`;

  card.append(header, message, meta);
  return card;
}

function createRuntimeSlowRequestCard(item, ui) {
  const card = document.createElement("article");
  card.className = "runtime-anomaly-card";

  const header = document.createElement("div");
  header.className = "runtime-anomaly-card-header";

  const idBadge = document.createElement("span");
  idBadge.className = "access-log-id-badge";
  idBadge.textContent = `#${String(item?.id || "-")}`;

  const typeNode = document.createElement("strong");
  typeNode.textContent = ui?.dataset.slowRequestLabel || "Slow Request";

  const codeNode = document.createElement("span");
  codeNode.textContent = `${String(item?.duration_ms || 0)} ms`;

  header.append(idBadge, typeNode, codeNode);

  const message = document.createElement("p");
  message.textContent = `${String(item?.method || "-")} ${String(item?.path || "-")} · ${ui?.dataset.statusCodeLabel || "Status"}: ${String(item?.status_code || "-")}`;

  const meta = document.createElement("small");
  const user = String(item?.username || "-");
  const ip = String(item?.ip_address || "-");
  const time = String(item?.created_at_display || item?.created_at || "-");
  meta.textContent = `${user} / ${ip} / ${time}`;

  card.append(header, message, meta);
  return card;
}

function openAdminSlowEndpointLogs(source) {
  const ui = document.getElementById("admin-runtime-observability-ui");
  const method = String(source?.dataset?.slowEndpointMethod ?? source?.method ?? "").trim();
  const path = String(source?.dataset?.slowEndpointPath ?? source?.path ?? "").trim();
  const threshold = ui?.dataset.slowRequestThreshold || "1500";

  window.WallosAdminAccessLogs?.openAccessLogsModal?.({
    method: method !== "-" ? method : "",
    keyword: path !== "-" ? path : "",
    min_duration_ms: threshold,
    limit: "100",
  });
}

function createRuntimeSlowEndpointCard(item, ui) {
  const card = document.createElement("article");
  card.className = "runtime-anomaly-card runtime-slow-endpoint-card";

  const header = document.createElement("div");
  header.className = "runtime-anomaly-card-header";

  const methodBadge = document.createElement("span");
  methodBadge.className = "access-log-id-badge";
  methodBadge.textContent = String(item?.method || "-");

  const pathNode = document.createElement("strong");
  pathNode.textContent = String(item?.path || "-");

  const countNode = document.createElement("span");
  countNode.textContent = `${ui?.dataset.slowEndpointCountLabel || "Count"}: ${String(item?.total || 0)}`;

  header.append(methodBadge, pathNode, countNode);

  const message = document.createElement("p");
  message.textContent = [
    `${ui?.dataset.avgDurationLabel || "Avg"}: ${String(item?.avg_duration_ms || 0)} ms`,
    `${ui?.dataset.maxDurationLabel || "Max"}: ${String(item?.max_duration_ms || 0)} ms`,
    `${ui?.dataset.totalDurationLabel || "Total"}: ${String(item?.total_duration_ms || 0)} ms`,
    `${ui?.dataset.failureCountLabel || "Failures"}: ${String(item?.failure_count || 0)}`,
    `${ui?.dataset.failureRateLabel || "Failure Rate"}: ${String(item?.failure_rate_percent || 0)}%`,
  ].join(" / ");

  const meta = document.createElement("small");
  meta.textContent = `${ui?.dataset.lastSeenLabel || "Last Seen"}: ${String(item?.last_seen_at_display || item?.last_seen_at || "-")}`;

  const actions = document.createElement("div");
  actions.className = "runtime-slow-endpoint-actions";
  const openLogsButton = document.createElement("button");
  openLogsButton.type = "button";
  openLogsButton.className = "secondary-button tiny";
  openLogsButton.textContent = ui?.dataset.slowEndpointLogsLabel || "Open Endpoint Logs";
  openLogsButton.dataset.slowEndpointMethod = String(item?.method || "");
  openLogsButton.dataset.slowEndpointPath = String(item?.path || "");
  openLogsButton.addEventListener("click", () => openAdminSlowEndpointLogs(openLogsButton));
  actions.appendChild(openLogsButton);

  card.append(header, message, meta, actions);
  return card;
}

function renderRuntimeSlowEndpointGroups(groups = []) {
  const ui = document.getElementById("admin-runtime-observability-ui");
  const grid = document.querySelector("[data-slow-endpoint-grid]");
  if (!grid) {
    return;
  }

  grid.innerHTML = "";
  const items = Array.isArray(groups) ? groups : [];
  if (items.length === 0) {
    const emptyState = document.createElement("div");
    emptyState.className = "settings-notes access-log-empty";
    const paragraph = document.createElement("p");
    const icon = document.createElement("i");
    icon.className = "fa-solid fa-circle-info";
    paragraph.append(icon, document.createTextNode(ui?.dataset.topSlowEndpointsEmptyLabel || "No slow endpoints detected."));
    emptyState.appendChild(paragraph);
    grid.appendChild(emptyState);
    return;
  }

  items.forEach((item) => {
    grid.appendChild(createRuntimeSlowEndpointCard(item, ui));
  });
}

function renderRuntimeObservabilityFeed(items, slowRequests = []) {
  const ui = document.getElementById("admin-runtime-observability-ui");
  const feed = document.querySelector("[data-observability-feed]");
  if (!feed) {
    return;
  }

  feed.innerHTML = "";
  const anomalyItems = Array.isArray(items) ? items : [];
  const slowRequestItems = Array.isArray(slowRequests) ? slowRequests : [];

  if (anomalyItems.length === 0 && slowRequestItems.length === 0) {
    const emptyState = document.createElement("div");
    emptyState.className = "settings-notes access-log-empty";
    const paragraph = document.createElement("p");
    const icon = document.createElement("i");
    icon.className = "fa-solid fa-circle-info";
    paragraph.append(icon, document.createTextNode(ui?.dataset.emptyLabel || "No recent anomalies."));
    emptyState.appendChild(paragraph);
    feed.appendChild(emptyState);
    return;
  }

  anomalyItems.forEach((item) => {
    feed.appendChild(createRuntimeAnomalyCard(item, ui));
  });
  slowRequestItems.forEach((item) => {
    feed.appendChild(createRuntimeSlowRequestCard(item, ui));
  });
}

function updateRuntimeObservabilitySummary(data) {
  const counts = data?.counts || {};
  document.querySelectorAll("[data-observability-count]").forEach((node) => {
    const key = node.getAttribute("data-observability-count");
    if (key && Object.prototype.hasOwnProperty.call(counts, key)) {
      node.textContent = String(counts[key] || 0);
    }
  });

  const typeSummary = document.querySelector("[data-observability-type-summary]");
  if (typeSummary) {
    typeSummary.textContent = data?.type_summary || "-";
  }

  const cacheRefresh = document.querySelector("[data-observability-cache-refresh]");
  if (cacheRefresh) {
    const ui = document.getElementById("admin-runtime-observability-ui");
    cacheRefresh.textContent = data?.cache_refresh?.token_short
      ? (data?.cache_refresh?.requested_at_display || "-")
      : (ui?.dataset.cacheEmptyLabel || "-");
  }

  const generatedAt = document.querySelector("[data-observability-generated-at]");
  if (generatedAt) {
    generatedAt.textContent = data?.generated_at_display || data?.generated_at || "-";
  }

  renderRuntimeObservabilityFeed(data?.recent_anomalies || [], data?.recent_slow_requests || []);
  renderRuntimeSlowEndpointGroups(data?.top_slow_request_groups || []);
}

function refreshRuntimeObservabilityButton(button) {
  const ui = document.getElementById("admin-runtime-observability-ui");
  if (button) {
    button.disabled = true;
  }

  window.WallosApi.postJson("endpoints/admin/runtimeobservability.php", {}, {
    fallbackErrorMessage: ui?.dataset.refreshFailed || translate("error"),
  })
    .then((data) => {
      if (!data.success) {
        throw new Error(data.message || ui?.dataset.refreshFailed || translate("error"));
      }

      updateRuntimeObservabilitySummary(data);
      showSuccessMessage(ui?.dataset.refreshSuccess || translate("success"));
      initializeAdminServiceWorkerStatus();
    })
    .catch((error) => showErrorMessage(window.WallosApi?.normalizeError?.(error, ui?.dataset.refreshFailed || translate("error")) || translate("error")))
    .finally(() => {
      if (button) {
        button.disabled = false;
      }
    });
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", initializeAdminMaintenancePanels);
} else {
  initializeAdminMaintenancePanels();
}

document.querySelectorAll('form[data-provider-settings]').forEach(form => {
  const button = form.querySelector('button');
  const secret = form.querySelector('input[type="password"],textarea');
  const clear = form.querySelector('[data-clear-secret]');
  const check = clear?.querySelector('input');
  if (check) check.addEventListener('change', () => { secret.disabled = check.checked; });
  form.addEventListener('submit', async event => {
    event.preventDefault();
    button.disabled = true;
    try {
      const fields = Object.fromEntries(new FormData(form));
      if (check) fields[check.name] = check.checked;
      const result = await adminPostJson('endpoints/admin/savenotificationproviders.php', fields);
      if (clear && (check.checked || secret.value !== '')) {
        clear.hidden = check.checked;
        secret.value = '';
        secret.disabled = false;
        secret.placeholder = check.checked ? '' : '••••••••';
        check.checked = false;
      }
      showSuccessMessage(result.message);
    } catch (error) {
      showErrorMessage(getAdminRequestErrorMessage(error));
    } finally {
      button.disabled = false;
    }
  });
});
