//! Tauri 前端命令层（按业务域拆分：任务/配置与存储/皮肤/桌宠/诊断）

pub mod config_storage;
pub mod diagnostics;
pub mod pet;
pub mod skins;
pub mod tasks;

#[cfg(test)]
pub use config_storage::*;
#[cfg(test)]
use tasks::{
    compute_focus_stats_from_history, compute_skipped_occurrence, decode_base64_standard,
    parse_clarified_run_at,
};

/// 构建全量 Tauri 前端 IPC 命令处理器（集中注册全部子模块命令，避免 main.rs 膨胀）
pub fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        tasks::mark_ui_ready,
        tasks::parse_natural_language,
        tasks::parse_image_natural_language,
        tasks::save_task,
        tasks::save_tasks_batch,
        tasks::list_tasks,
        tasks::toggle_task,
        tasks::delete_task,
        tasks::snooze_task,
        tasks::snooze_task_preset,
        tasks::skip_task_occurrence,
        tasks::create_followup_reminder,
        config_storage::get_config,
        config_storage::save_config,
        skins::list_skins,
        skins::get_active_skin,
        skins::set_active_skin,
        skins::import_skin_zip,
        skins::install_skin_from_url,
        skins::fetch_skin_catalog,
        skins::delete_skin,
        pet::show_pet_context_menu,
        pet::hide_pet_context_menu,
        pet::get_pet_menu_state,
        pet::pet_menu_action,
        pet::set_capsule_window_state,
        pet::set_floating_mode,
        pet::set_click_through,
        pet::set_countdown_mode,
        pet::begin_capsule_drag,
        pet::update_capsule_drag,
        pet::end_capsule_drag,
        pet::set_pet_auto_peek,
        pet::set_pet_passthrough,
        pet::set_hide_in_game,
        pet::get_game_hide_status,
        pet::get_pet_game_progress,
        pet::save_pet_game_progress,
        config_storage::open_data_dir,
        config_storage::open_skins_dir,
        config_storage::open_settings_window,
        config_storage::test_llm_connection,
        config_storage::fetch_llm_models,
        config_storage::get_parse_stats,
        config_storage::send_system_notification,
        tasks::list_countdowns,
        tasks::select_countdown,
        tasks::get_countdown,
        tasks::start_countdown,
        tasks::pause_countdown,
        tasks::resume_countdown,
        tasks::reset_countdown,
        tasks::add_countdown_seconds,
        tasks::set_countdown_time,
        tasks::set_countdown_title,
        config_storage::pick_storage_dir,
        config_storage::get_storage_info,
        config_storage::open_storage_dir,
        config_storage::list_history,
        config_storage::clear_history,
        config_storage::clear_parse_cache,
        tasks::list_suggestions,
        tasks::confirm_suggestion,
        tasks::dismiss_suggestion,
        tasks::run_watch_now,
        config_storage::toggle_dnd,
        config_storage::get_ingest_info,
        config_storage::get_fatigue_status,
        config_storage::clear_muted_sources,
        config_storage::unmute_source,
        config_storage::mute_task_source,
        config_storage::set_category_policy,
        config_storage::get_ocr_status,
        config_storage::list_open_windows,
        config_storage::scan_screen_now,
        tasks::undo_auto_reminder,
        tasks::resolve_fuzzy_reminder,
        tasks::adjust_task_lead_minutes,
        config_storage::list_calendar_month,
        config_storage::export_calendar_ics,
        config_storage::import_calendar_ics,
        config_storage::test_webhook_notify,
        config_storage::open_provenance_url,
        tasks::execute_open_target,
        tasks::cancel_companion_reminder,
        config_storage::complete_onboarding,
        diagnostics::get_hotkey_status,
        diagnostics::get_app_diagnostics,
        diagnostics::run_reminder_checks,
        diagnostics::export_diagnostic_report,
        diagnostics::check_github_update,
        config_storage::get_companion_extension_status,
        config_storage::install_companion_extension,
        config_storage::open_companion_extension_dir,
        tasks::list_missed_digest,
        tasks::dismiss_missed_digest,
        tasks::snooze_missed_digest,
        tasks::run_missed_digest_now,
        tasks::shift_task_time,
        tasks::start_task_pomodoro,
        tasks::set_pomodoro_cycle,
        tasks::get_focus_stats,
        config_storage::list_task_snapshots,
        config_storage::restore_task_snapshot,
        config_storage::export_full_backup,
        config_storage::import_full_backup,
    ]
}

#[cfg(test)]
mod tests {
    use super::parse_clarified_run_at;
    use crate::commands::build_harness_prompt;
    use crate::models::strip_lead_suffix;
    use chrono::Local;

    #[test]
    fn harness_prompt_covers_routing_schema_and_conditional_auth() {
        let base = "http://127.0.0.1:17321";

        let no_auth = build_harness_prompt(base, false);
        assert!(no_auth.contains("POST http://127.0.0.1:17321/api/v1/suggest"));
        assert!(no_auth.contains("GET http://127.0.0.1:17321/api/v1/tasks"));
        assert!(no_auth.contains("schedule.type = \"once\""));
        assert!(no_auth.contains("schedule.type = \"cron\""));
        assert!(no_auth.contains("schedule.type = \"watch\""));
        assert!(no_auth.contains("probe_type: \"url_fetch\""));
        assert!(no_auth.contains("\"agent_search\""));
        assert!(no_auth.contains("\"shell\""));
        assert!(!no_auth.contains("X-Capsule-Token"));

        // 校验模板末尾 JSON 骨架为合法 JSON
        let json_line = no_auth.lines().last().unwrap_or("");
        let parsed: serde_json::Value =
            serde_json::from_str(json_line).expect("Harness 模板中的 JSON 骨架应可解析");
        assert_eq!(parsed["source"], "passive_harness");
        assert_eq!(parsed["mode"], "structured");

        let with_auth = build_harness_prompt(base, true);
        assert!(with_auth.contains("X-Capsule-Token"));
        assert!(with_auth.contains("POST http://127.0.0.1:17321/api/v1/suggest"));
    }

    #[test]
    fn clarify_time_parser_and_lead_suffix_helper_behave_cleanly() {
        let now = Local::now().fixed_offset();
        let hhmm = parse_clarified_run_at("23:58", now).unwrap();
        assert!(hhmm > now);
        assert_eq!(strip_lead_suffix("腾讯会议周报评审（提前15分钟）"), "腾讯会议周报评审");
        assert_eq!(strip_lead_suffix("产品评审 (提前30分钟)"), "产品评审");
    }

    #[test]
    fn base64_decoder_handles_padding_whitespace_and_rejects_invalid() {
        use super::decode_base64_standard;
        assert_eq!(decode_base64_standard("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(decode_base64_standard("SGVs\nbG8").unwrap(), b"Hello");
        assert_eq!(decode_base64_standard("QUI=").unwrap(), b"AB");
        assert_eq!(decode_base64_standard("QQ==").unwrap(), b"A");
        assert_eq!(decode_base64_standard("").unwrap(), b"");
        assert!(decode_base64_standard("A").is_err());
        assert!(decode_base64_standard("SGVs$G8=").is_err());
    }

    #[test]
    fn focus_stats_aggregates_today_and_total_sessions_accurately() {
        use super::compute_focus_stats_from_history;
        use crate::models::HistoryEntry;
        use chrono::Duration;
        let now = Local::now().fixed_offset();
        let today = now.date_naive();
        let yesterday = now - Duration::days(1);
        let entries = vec![
            HistoryEntry {
                id: "1".to_string(),
                timestamp: now,
                kind: "focus_completed".to_string(),
                title: "写周报".to_string(),
                detail: "完成第 1 个番茄专注 [secs=1500]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "2".to_string(),
                timestamp: now,
                kind: "focus_completed".to_string(),
                title: "读文档".to_string(),
                detail: "完成第 2 个番茄专注 [secs=900]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "3".to_string(),
                timestamp: yesterday,
                kind: "focus_completed".to_string(),
                title: "昨日任务".to_string(),
                detail: "完成第 1 个番茄专注 [secs=1500]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "4".to_string(),
                timestamp: now,
                kind: "task_exec".to_string(),
                title: "普通提醒".to_string(),
                detail: "不计入番茄".to_string(),
                ok: true,
            },
        ];

        let stats = compute_focus_stats_from_history(&entries, today);
        assert_eq!(stats.today_pomodoros, 2);
        assert_eq!(stats.today_focus_minutes, 40);
        assert_eq!(stats.total_focus_sessions, 3);
    }

    #[test]
    fn skip_task_occurrence_and_safe_wemeet_protocol_behave_cleanly() {
        use super::compute_skipped_occurrence;
        use crate::executor::is_safe_wemeet_protocol;
        use crate::models::{Action, MissedPolicy, Schedule, ScheduleType, Task, TaskSource, TaskState, TaskStatus};
        use chrono::DateTime;

        let now = DateTime::parse_from_rfc3339("2026-11-26T10:00:00+08:00").unwrap();
        let make_cron = |next_iso: &str, snooze_iso: Option<&str>| Task {
            id: "c1".to_string(),
            title: "每日打卡".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some("0 18 * * *".to_string()),
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "打卡".to_string(),
                sound: true,
            }],
            state: TaskState {
                next_run_at: Some(DateTime::parse_from_rfc3339(next_iso).unwrap()),
                snooze_until: snooze_iso.map(|s| DateTime::parse_from_rfc3339(s).unwrap()),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        // 1. 常规跳过今天 18:00 -> 推到明天 18:00
        let t1 = make_cron("2026-11-26T18:00:00+08:00", None);
        let (s1, n1) = compute_skipped_occurrence(&t1, now).unwrap();
        assert!(s1.is_none());
        assert_eq!(n1, DateTime::parse_from_rfc3339("2026-11-27T18:00:00+08:00").unwrap());

        // 2. 若已延后且 next_run_at 已指明明天 18:00 -> 仅清 snooze，绝不连跳至后天
        let t2 = make_cron("2026-11-27T18:00:00+08:00", Some("2026-11-26T18:15:00+08:00"));
        let (s2, n2) = compute_skipped_occurrence(&t2, now).unwrap();
        assert!(s2.is_none());
        assert_eq!(n2, DateTime::parse_from_rfc3339("2026-11-27T18:00:00+08:00").unwrap());

        // 3. 安全腾讯会议协议校验
        assert!(is_safe_wemeet_protocol("wemeet://page/inmeeting?meeting_code=123456789"));
        assert!(!is_safe_wemeet_protocol("wemeet://page/inmeeting?meeting_code=123&cmd=calc"));
        assert!(!is_safe_wemeet_protocol("cmd://calc.exe"));
    }

    #[test]
    fn semver_compare_and_skin_catalog_merge_behave_cleanly() {
        assert!(super::diagnostics::is_version_newer("v1.3.0", "1.2.3"));
        assert!(super::diagnostics::is_version_newer("2.0.0", "1.9.9"));
        assert!(!super::diagnostics::is_version_newer("1.3.0", "1.3.0"));
        assert!(!super::diagnostics::is_version_newer("1.2.9", "1.3.0"));

        let catalog = vec![
            super::skins::SkinCatalogEntry {
                id: "star-neko".to_string(),
                name: "星夜猫娘".to_string(),
                version: "1.2.0".to_string(),
                author: "Official".to_string(),
                description: "demo".to_string(),
                idle_mode: "pet".to_string(),
                has_rig: false,
                preview_url: None,
                download_url: "https://example.com/star-neko.zip".to_string(),
                tags: vec!["单图桌宠".to_string()],
                installed: false,
                installed_version: None,
                has_update: false,
            },
            super::skins::SkinCatalogEntry {
                id: "new-skin".to_string(),
                name: "新皮肤".to_string(),
                version: "1.0.0".to_string(),
                author: "Official".to_string(),
                description: "demo".to_string(),
                idle_mode: "pet".to_string(),
                has_rig: true,
                preview_url: None,
                download_url: "https://example.com/new.zip".to_string(),
                tags: vec!["15层骨骼".to_string()],
                installed: false,
                installed_version: None,
                has_update: false,
            },
        ];
        let installed = vec![crate::models::SkinSummary {
            id: "star-neko".to_string(),
            name: "星夜猫娘".to_string(),
            version: "1.1.0".to_string(),
            description: String::new(),
            is_builtin: false,
            idle_mode: "pet".to_string(),
            has_rig: false,
        }];
        let merged = super::skins::merge_catalog_with_installed(catalog, &installed);
        assert!(merged[0].installed);
        assert_eq!(merged[0].installed_version.as_deref(), Some("1.1.0"));
        assert!(merged[0].has_update);
        assert!(!merged[1].installed);
        assert!(!merged[1].has_update);
    }
}
