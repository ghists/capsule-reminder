use crate::config::Config;
use crate::models::{
    validate_and_prepare_task, HistoryEntry, ScheduleType, Task, TaskStatus,
};
use crate::storage::{atomic_write_json, sort_tasks};
use std::path::Path;
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const BEFORE_RESTORE: &str = "before-restore.json";

pub fn daily_names(dir: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("读取备份目录失败：{e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.len() == 21 && chrono::NaiveDate::parse_from_str(&name, "tasks-%Y-%m-%d.json").is_ok()
            && entry.file_type().map_err(|e| e.to_string())?.is_file() {
            names.push(name);
        }
    }
    names.sort_unstable_by(|a,b| b.cmp(a));
    Ok(names)
}

pub fn daily_snapshot(dir: &Path, tasks: &[Task], today: chrono::NaiveDate) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let path = dir.join(format!("tasks-{today}.json"));
    if !path.try_exists().map_err(|e| e.to_string())? {
        atomic_write_json(&path, tasks)?;
    }
    for name in daily_names(dir)?.iter().skip(7) {
        std::fs::remove_file(dir.join(name)).map_err(|e| format!("清理旧快照失败：{e}"))?;
    }
    Ok(())
}

pub fn read_snapshot(dir: &Path, name: &str) -> Result<Vec<Task>, String> {
    if name != BEFORE_RESTORE && !daily_names(dir)?.iter().any(|v| v == name) {
        return Err("请选择列表中的任务快照".into());
    }
    let path = dir.join(name);
    let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("无法读取快照：{e}"))?;
    if !meta.file_type().is_file() {
        return Err("快照必须为普通文件".into());
    }
    let raw = std::fs::read(&path).map_err(|e| e.to_string())?;
    let mut tasks: Vec<Task> = serde_json::from_slice(&raw).map_err(|e| format!("快照解析失败：{e}"))?;
    let now = chrono::Local::now().fixed_offset();
    let mut ids = HashSet::new();
    for task in &mut tasks {
        if task.id.trim().is_empty() || !ids.insert(task.id.clone()) {
            return Err("快照中存在空白或重复的任务编号".into());
        }
        // 恢复历史快照时不重放过期自动化动作。
        if task.schedule.schedule_type == ScheduleType::Once && task.schedule.run_at.is_some_and(|t| t <= now) {
            task.enabled = false;
        }
        if task.state.snooze_until.is_some_and(|t| t <= now) {
            task.state.snooze_until = None;
        }
        let next = task.state.next_run_at;
        validate_and_prepare_task(task, now)?;
        if task.enabled && task.status == TaskStatus::Active && next.is_some_and(|at| at > now)
            && task.schedule.schedule_type != ScheduleType::Once {
            task.state.next_run_at = next;
        }
    }
    Ok(tasks)
}

pub const BACKUP_SCHEMA_V1: &str = "capsule-reminder-backup-v1";

/// 全量快照备份包（涵盖配置、活跃/待确认任务、归档任务、操作历史与桌宠互动存档）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullBackupBundle {
    pub schema: String,
    pub app_version: String,
    pub exported_at: DateTime<FixedOffset>,
    #[serde(default)]
    pub includes_secrets: bool,
    pub config: Config,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub archived_tasks: Vec<Task>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pet_progress: Option<serde_json::Value>,
}

/// 备份恢复结果摘要
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRestoreResult {
    pub restored_tasks: usize,
    pub restored_history: usize,
    pub preserved_local_secrets: bool,
    #[serde(default)]
    pub restored_pet_progress: bool,
}

/// 导出备份时清除敏感凭据（默认开启，防止将 API Key/Webhook 密钥/接入令牌明文带出）
pub fn redact_config_secrets(cfg: &mut Config) {
    cfg.llm.api_key.clear();
    for prov in &mut cfg.llm.custom_providers {
        prov.api_key.clear();
    }
    cfg.notify.webhook_secret.clear();
    cfg.ingest.auth_token.clear();
}

/// 恢复备份时保留本机已配置且非空的敏感密钥，避免被脱敏备份清空
pub fn preserve_existing_secrets(incoming: &mut Config, existing: &Config) -> bool {
    let mut preserved = false;
    if !existing.llm.api_key.trim().is_empty() {
        incoming.llm.api_key = existing.llm.api_key.clone();
        preserved = true;
    }
    for prov in &mut incoming.llm.custom_providers {
        if let Some(local) = existing
            .llm
            .custom_providers
            .iter()
            .find(|p| p.id == prov.id && !p.api_key.trim().is_empty())
        {
            prov.api_key = local.api_key.clone();
            preserved = true;
        }
    }
    if !existing.notify.webhook_secret.trim().is_empty() {
        incoming.notify.webhook_secret = existing.notify.webhook_secret.clone();
        preserved = true;
    }
    if !existing.ingest.auth_token.trim().is_empty() {
        incoming.ingest.auth_token = existing.ingest.auth_token.clone();
        preserved = true;
    }
    preserved
}

/// 构建完整备份快照结构
#[cfg(test)]
pub fn build_backup_bundle(
    config: Config,
    tasks: Vec<Task>,
    archived_tasks: Vec<Task>,
    history: Vec<HistoryEntry>,
    include_secrets: bool,
    now: DateTime<FixedOffset>,
) -> FullBackupBundle {
    build_backup_bundle_with_pet(config, tasks, archived_tasks, history, None, include_secrets, now)
}

/// 构建含桌宠互动存档的完整备份快照结构
pub fn build_backup_bundle_with_pet(
    mut config: Config,
    tasks: Vec<Task>,
    archived_tasks: Vec<Task>,
    history: Vec<HistoryEntry>,
    pet_progress: Option<serde_json::Value>,
    include_secrets: bool,
    now: DateTime<FixedOffset>,
) -> FullBackupBundle {
    if !include_secrets {
        redact_config_secrets(&mut config);
    }
    FullBackupBundle {
        schema: BACKUP_SCHEMA_V1.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: now,
        includes_secrets: include_secrets,
        config,
        tasks,
        archived_tasks,
        history,
        pet_progress,
    }
}

fn normalize_imported_tasks(tasks: Vec<Task>, now: DateTime<FixedOffset>) -> Vec<Task> {
    let mut out = Vec::with_capacity(tasks.len());
    for mut t in tasks {
        if t.title.trim().is_empty() || t.actions.is_empty() {
            continue;
        }
        if t.schedule.schedule_type == ScheduleType::Once {
            if let Some(run_at) = t.schedule.run_at {
                if t.enabled && run_at <= now {
                    t.enabled = false;
                    t.state.next_run_at = None;
                }
            }
        }
        if validate_and_prepare_task(&mut t, now).is_ok() {
            out.push(t);
        }
    }
    sort_tasks(&mut out);
    out
}

fn deduplicate_tasks_by_id(tasks: Vec<Task>) -> Vec<Task> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tasks.len());
    for t in tasks {
        if !t.id.trim().is_empty() && seen.insert(t.id.clone()) {
            out.push(t);
        }
    }
    sort_tasks(&mut out);
    out
}

pub type PreparedBackupPayload = (
    Config,
    Vec<Task>,
    Vec<Task>,
    Vec<HistoryEntry>,
    Option<serde_json::Value>,
    BackupRestoreResult,
);

/// 解析备份 JSON 并按合并/覆盖模式准备恢复后的配置、任务、归档、历史与桌宠互动存档
pub fn parse_and_prepare_backup(
    raw_json: &str,
    existing_cfg: &Config,
    existing_tasks: &[Task],
    existing_archive: &[Task],
    merge_tasks: bool,
    keep_current_secrets: bool,
    now: DateTime<FixedOffset>,
) -> Result<PreparedBackupPayload, String> {
    let trimmed = raw_json.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("备份文件内容为空".to_string());
    }
    let bundle: FullBackupBundle =
        serde_json::from_str(trimmed).map_err(|e| format!("解析备份文件失败: {e}"))?;
    if bundle.schema != BACKUP_SCHEMA_V1 {
        return Err(format!(
            "不支持的备份格式版本号：{}（期望 {}）",
            bundle.schema, BACKUP_SCHEMA_V1
        ));
    }

    let mut incoming_cfg = bundle.config;
    incoming_cfg.validate()?;
    let preserved_local_secrets = if !bundle.includes_secrets || keep_current_secrets {
        preserve_existing_secrets(&mut incoming_cfg, existing_cfg)
    } else {
        false
    };

    let normalized_tasks = normalize_imported_tasks(bundle.tasks, now);
    let normalized_archive = deduplicate_tasks_by_id(bundle.archived_tasks);

    let (final_tasks, final_archive, restored_tasks) = if merge_tasks {
        let mut merged = existing_tasks.to_vec();
        let mut seen_ids: HashSet<String> = merged.iter().map(|t| t.id.clone()).collect();
        let mut seen_fps: HashSet<String> = merged
            .iter()
            .filter(|t| t.status != TaskStatus::Dismissed)
            .filter_map(|t| {
                t.fingerprint
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .collect();

        let mut added = 0usize;
        for t in normalized_tasks {
            if seen_ids.contains(&t.id) {
                continue;
            }
            let fp_opt = t
                .fingerprint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if t.status != TaskStatus::Dismissed && fp_opt.is_some_and(|fp| seen_fps.contains(fp))
            {
                continue;
            }
            seen_ids.insert(t.id.clone());
            if t.status != TaskStatus::Dismissed {
                if let Some(fp) = fp_opt {
                    seen_fps.insert(fp.to_string());
                }
            }
            merged.push(t);
            added += 1;
        }
        sort_tasks(&mut merged);

        let mut merged_arch = existing_archive.to_vec();
        let mut seen_arch_ids: HashSet<String> =
            merged_arch.iter().map(|t| t.id.clone()).collect();
        for arch in normalized_archive {
            if seen_arch_ids.insert(arch.id.clone()) {
                merged_arch.push(arch);
            }
        }
        sort_tasks(&mut merged_arch);
        (merged, merged_arch, added)
    } else {
        let count = normalized_tasks.len();
        (normalized_tasks, normalized_archive, count)
    };

    let restored_history = bundle.history.len();
    let restored_pet_progress = bundle.pet_progress.as_ref().is_some_and(|v| v.is_object());
    Ok((
        incoming_cfg,
        final_tasks,
        final_archive,
        bundle.history,
        bundle.pet_progress.filter(|v| v.is_object()),
        BackupRestoreResult {
            restored_tasks,
            restored_history,
            preserved_local_secrets,
            restored_pet_progress,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CustomLlmProvider;
    use crate::models::{Action, HolidayMode, MissedPolicy, Schedule, TaskSource, TaskState};
    use chrono::Duration;

    fn make_task(id: &str, title: &str, run_at: DateTime<FixedOffset>, enabled: bool) -> Task {
        Task {
            id: id.to_string(),
            title: title.to_string(),
            enabled,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: Some(format!("fp-{id}")),
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(run_at),
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: title.to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(run_at - Duration::hours(1)),
                last_run_at: None,
                next_run_at: Some(run_at),
                snooze_until: None,
                paused: false,
            },
            suggest_reason: None,
            category: None,
            priority: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            provenance: None,
        }
    }

    #[test]
    fn backup_redacts_secrets_by_default_and_preserves_local_keys_on_restore() {
        let now = DateTime::parse_from_rfc3339("2026-11-24T12:00:00+08:00").unwrap();
        let mut cfg = Config::default();
        cfg.llm.api_key = "sk-exported-secret".to_string();
        cfg.llm.custom_providers.push(CustomLlmProvider {
            id: "my-prov".to_string(),
            name: "私有模型".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            api_key: "sk-custom-secret".to_string(),
            model: "qwen-plus".to_string(),
        });
        cfg.notify.webhook_secret = "wh-secret".to_string();
        cfg.ingest.auth_token = "ingest-secret".to_string();
        cfg.ui.dock_edge = "left".to_string();

        let bundle = build_backup_bundle(cfg, Vec::new(), Vec::new(), Vec::new(), false, now);
        assert!(!bundle.includes_secrets);
        assert!(bundle.config.llm.api_key.is_empty());
        assert!(bundle.config.llm.custom_providers[0].api_key.is_empty());
        assert!(bundle.config.notify.webhook_secret.is_empty());
        assert!(bundle.config.ingest.auth_token.is_empty());

        let json_raw = serde_json::to_string_pretty(&bundle).unwrap();

        let mut local_cfg = Config::default();
        local_cfg.llm.api_key = "sk-local-keep".to_string();
        local_cfg.llm.custom_providers.push(CustomLlmProvider {
            id: "my-prov".to_string(),
            name: "私有模型".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            api_key: "sk-local-custom".to_string(),
            model: "qwen-plus".to_string(),
        });
        local_cfg.ingest.auth_token = "local-token".to_string();

        let (restored_cfg, _, _, _, _, res) =
            parse_and_prepare_backup(&json_raw, &local_cfg, &[], &[], true, true, now).unwrap();
        assert!(res.preserved_local_secrets);
        assert_eq!(restored_cfg.ui.dock_edge, "left");
        assert_eq!(restored_cfg.llm.api_key, "sk-local-keep");
        assert_eq!(
            restored_cfg.llm.custom_providers[0].api_key,
            "sk-local-custom"
        );
        assert_eq!(restored_cfg.ingest.auth_token, "local-token");
    }

    #[test]
    fn backup_merge_and_replace_modes_handle_past_once_and_cron_tasks_safely() {
        let now = DateTime::parse_from_rfc3339("2026-11-24T12:00:00+08:00").unwrap();
        let past_once = make_task("past-1", "已过期旧提醒", now - Duration::hours(3), true);
        let future_once = make_task("future-1", "未来新提醒", now + Duration::hours(2), true);
        let dup_fp_task = Task {
            id: "different-id-same-fp".to_string(),
            fingerprint: Some("fp-existing".to_string()),
            ..make_task("different-id-same-fp", "重复指纹提醒", now + Duration::hours(4), true)
        };

        let bundle = build_backup_bundle(
            Config::default(),
            vec![past_once, future_once, dup_fp_task],
            Vec::new(),
            vec![HistoryEntry {
                id: "hist-1".to_string(),
                timestamp: now,
                kind: "task_exec".to_string(),
                title: "历史记录".to_string(),
                detail: "ok".to_string(),
                ok: true,
            }],
            false,
            now,
        );
        let raw = serde_json::to_string(&bundle).unwrap();

        let existing = Task {
            fingerprint: Some("fp-existing".to_string()),
            ..make_task("existing-1", "本地已有提醒", now + Duration::hours(1), true)
        };

        // 合并模式：保留本地已有 + 仅新增未去重的导入任务，且过去的单次任务自动置为未启用不报错
        let (_, merged_tasks, _, _, _, merge_res) =
            parse_and_prepare_backup(&raw, &Config::default(), &[existing.clone()], &[], true, true, now)
                .unwrap();
        assert_eq!(merge_res.restored_tasks, 2);
        assert_eq!(merged_tasks.len(), 3);
        let restored_past = merged_tasks.iter().find(|t| t.id == "past-1").unwrap();
        assert!(!restored_past.enabled);
        assert!(restored_past.state.next_run_at.is_none());

        // 覆盖模式：完全替换为备份任务
        let (_, replaced_tasks, _, _, _, replace_res) = parse_and_prepare_backup(
            &raw,
            &Config::default(),
            &[existing],
            &[],
            false,
            true,
            now,
        )
        .unwrap();
        assert_eq!(replace_res.restored_tasks, 3);
        assert_eq!(replaced_tasks.len(), 3);
        assert!(replaced_tasks.iter().all(|t| t.id != "existing-1"));
    }

    #[test]
    fn backup_roundtrips_pet_progress_cleanly() {
        let now = DateTime::parse_from_rfc3339("2026-12-08T12:00:00+08:00").unwrap();
        let pet_prog = serde_json::json!({
            "affinity": 245,
            "treatsFed": 12,
            "fishSnacks": 9,
            "crownUnlocked": true,
            "wearCrown": true
        });
        let bundle = build_backup_bundle_with_pet(
            Config::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Some(pet_prog.clone()),
            false,
            now,
        );
        let raw = serde_json::to_string(&bundle).unwrap();
        let (_, _, _, _, restored_pet, res) =
            parse_and_prepare_backup(&raw, &Config::default(), &[], &[], true, true, now).unwrap();
        assert!(res.restored_pet_progress);
        assert_eq!(restored_pet, Some(pet_prog));
    }
}
