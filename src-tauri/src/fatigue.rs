use crate::config::FatigueConfig;
use crate::models::{FatigueStatus, TaskSource};
use crate::storage::atomic_write_json;
use chrono::{DateTime, Duration, FixedOffset, Local};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct FatigueState {
    today_date: String,
    today_suggestions: u32,
    recent_fingerprints: HashMap<String, DateTime<FixedOffset>>,
    ignore_streaks: HashMap<String, u32>,
    muted_buckets: HashSet<String>,
    #[serde(default)]
    today_passive_llm_calls: u32,
    /// 最近一次调用被动远程 LLM 的时间戳（纯内存，重启自动清零）
    #[serde(skip)]
    last_passive_llm_at: Option<DateTime<FixedOffset>>,
    /// 负结果缓存（worth_watching=false 后 15 分钟内同文本不再重复调用 API）
    #[serde(skip)]
    recent_negative_hashes: HashMap<String, DateTime<FixedOffset>>,
}

/// 归类来源与域名桶标识（用于按来源/域名/桌面应用统计连续忽略、降级与自动静默）
pub fn compute_source_bucket(source: TaskSource, target: Option<&str>) -> String {
    let prefix = source.as_str();
    if let Some(raw) = target.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        if let Some(after_scheme) = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
        {
            let host = after_scheme
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .trim();
            if !host.is_empty() {
                return format!("{prefix}:{host}");
            }
        }
        if let Some(after_app) = lower.strip_prefix("app:") {
            let app_key: String = after_app
                .trim()
                .chars()
                .map(|c| if c.is_whitespace() { '_' } else { c })
                .take(40)
                .collect();
            if !app_key.is_empty() {
                return format!("{prefix}:app:{app_key}");
            }
        }
    }
    prefix.to_string()
}

/// 从 URL 或窗口标题中派生用于疲劳度统计的桶目标（网页保留 URL，桌面端提取 `app:<name>`）
pub fn derive_bucket_target(url_or_target: Option<&str>, app_or_window: Option<&str>) -> Option<String> {
    if let Some(u) = url_or_target.map(str::trim).filter(|s| !s.is_empty()) {
        let low = u.to_ascii_lowercase();
        if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("app:") {
            return Some(u.to_string());
        }
    }
    if let Some(win) = app_or_window.map(str::trim).filter(|s| !s.is_empty()) {
        let candidate = if win.contains(" - ") {
            win.rsplit(" - ").next().unwrap_or(win).trim()
        } else {
            win.split_whitespace().next().unwrap_or(win).trim()
        };
        let norm: String = candidate
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-') || *c > '\u{7f}')
            .take(32)
            .collect();
        if !norm.is_empty() {
            return Some(format!("app:{norm}"));
        }
    }
    None
}

/// V2 防打扰与疲劳控制引擎（状态持久化至 <data_dir>/fatigue_state.json）
pub struct FatigueEngine {
    file_path: PathBuf,
    state: Mutex<FatigueState>,
}

impl FatigueEngine {
    pub fn load_from_dir(data_dir: &Path) -> Self {
        let file_path = data_dir.join("fatigue_state.json");
        let loaded = if let Ok(raw) = std::fs::read_to_string(&file_path) {
            let trimmed = raw.trim_start_matches('\u{feff}').trim();
            serde_json::from_str::<FatigueState>(trimmed).unwrap_or_default()
        } else {
            FatigueState::default()
        };
        Self {
            file_path,
            state: Mutex::new(loaded),
        }
    }

    fn persist_unlocked(&self, st: &FatigueState) {
        if let Err(e) = atomic_write_json(&self.file_path, st) {
            eprintln!("[fatigue] 持久化防打扰状态失败: {e}");
        }
    }

    fn rollover_day(st: &mut FatigueState, now: DateTime<FixedOffset>) {
        let today = now.format("%Y-%m-%d").to_string();
        if st.today_date != today {
            st.today_date = today;
            st.today_suggestions = 0;
            st.today_passive_llm_calls = 0;
        }
    }

    fn prune_negative_hashes(st: &mut FatigueState, now: DateTime<FixedOffset>) {
        let cutoff = now - Duration::minutes(15);
        st.recent_negative_hashes.retain(|_, ts| *ts > cutoff);
    }

    fn prune_fingerprints(st: &mut FatigueState, cooldown_hours: u32, now: DateTime<FixedOffset>) {
        let cutoff = now - Duration::hours(i64::from(cooldown_hours.max(1)));
        st.recent_fingerprints.retain(|_, ts| *ts >= cutoff);
    }

    /// 检查当前候选建议是否允许弹出提示；拦截时返回机器可读原因码
    pub fn check_can_suggest(
        &self,
        cfg: &FatigueConfig,
        source: TaskSource,
        target: Option<&str>,
        fingerprint: &str,
        now: DateTime<FixedOffset>,
    ) -> Result<(), &'static str> {
        if cfg.dnd_mode {
            return Err("dnd_mode");
        }

        let bucket = compute_source_bucket(source, target);
        let mut guard = self.state.lock().map_err(|_| "lock_error")?;
        Self::rollover_day(&mut guard, now);
        Self::prune_fingerprints(&mut guard, cfg.dedup_cooldown_hours, now);

        if guard.muted_buckets.contains(&bucket) {
            return Err("source_muted");
        }
        if guard.today_suggestions >= cfg.max_suggestions_per_day {
            return Err("daily_quota");
        }
        if !fingerprint.trim().is_empty() && guard.recent_fingerprints.contains_key(fingerprint) {
            return Err("dedup_cooldown");
        }

        Ok(())
    }

    /// 记录一条被动建议已推送（累加今日配额并登记冷却指纹）
    pub fn record_suggested(
        &self,
        cfg: &FatigueConfig,
        fingerprint: &str,
        now: DateTime<FixedOffset>,
    ) {
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        Self::rollover_day(&mut guard, now);
        Self::prune_fingerprints(&mut guard, cfg.dedup_cooldown_hours, now);

        guard.today_suggestions = guard.today_suggestions.saturating_add(1);
        if !fingerprint.trim().is_empty() {
            guard.recent_fingerprints.insert(fingerprint.to_string(), now);
        }
        self.persist_unlocked(&guard);
    }

    /// 用户点击“盯一下/确认”后清零该来源连续忽略次数
    pub fn record_confirmed(&self, source: TaskSource, target: Option<&str>) {
        let bucket = compute_source_bucket(source, target);
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        if guard.ignore_streaks.remove(&bucket).is_some() {
            self.persist_unlocked(&guard);
        }
    }

    /// 用户点“算了”或建议过期忽略，累计连续忽略次数并在达阈值时自动静默该来源
    pub fn record_ignored(
        &self,
        cfg: &FatigueConfig,
        source: TaskSource,
        target: Option<&str>,
    ) -> bool {
        if source == TaskSource::Manual {
            return false;
        }
        let bucket = compute_source_bucket(source, target);
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };

        let next_count = guard.ignore_streaks.get(&bucket).copied().unwrap_or(0) + 1;
        guard.ignore_streaks.insert(bucket.clone(), next_count);
        let threshold = cfg.auto_mute_after_ignores.max(1);
        let newly_muted = if next_count >= threshold {
            guard.muted_buckets.insert(bucket)
        } else {
            false
        };
        self.persist_unlocked(&guard);
        newly_muted
    }

    /// 来源级自适应降噪：连续忽略 >= 2 次但未满静默上限时，自动将直设降级为待确认轻建议
    pub fn is_source_downgraded(
        &self,
        _cfg: &FatigueConfig,
        source: TaskSource,
        target: Option<&str>,
    ) -> bool {
        if source == TaskSource::Manual {
            return false;
        }
        let bucket = compute_source_bucket(source, target);
        let Ok(guard) = self.state.lock() else {
            return false;
        };
        guard.ignore_streaks.get(&bucket).copied().unwrap_or(0) >= 2
    }

    /// 解除全部自动静默的来源/域名
    pub fn unmute_all(&self) {
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        guard.muted_buckets.clear();
        guard.ignore_streaks.clear();
        self.persist_unlocked(&guard);
    }

    /// 解除单个来源桶的静默与连续忽略降级观察状态
    pub fn unmute_source(&self, bucket: &str) -> bool {
        let key = bucket.trim();
        if key.is_empty() {
            return false;
        }
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        let removed_muted = guard.muted_buckets.remove(key);
        let removed_streak = guard.ignore_streaks.remove(key).is_some();
        if removed_muted || removed_streak {
            self.persist_unlocked(&guard);
            true
        } else {
            false
        }
    }

    /// 立即将指定来源/域名桶加入静默列表，返回 bucket 键以便前端 5 秒撤销
    pub fn mute_source_now(&self, source: TaskSource, target: Option<&str>) -> String {
        let bucket = compute_source_bucket(source, target);
        if let Ok(mut guard) = self.state.lock() {
            guard.muted_buckets.insert(bucket.clone());
            guard.ignore_streaks.remove(&bucket);
            self.persist_unlocked(&guard);
        }
        bucket
    }

    /// 判断该文本摘要近期（15 分钟内）是否刚被判定为无意图（防同一页面反复调用 API）
    pub fn is_recent_negative(&self, key: &str, now: DateTime<FixedOffset>) -> bool {
        if key.trim().is_empty() {
            return false;
        }
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        Self::prune_negative_hashes(&mut guard, now);
        guard.recent_negative_hashes.contains_key(key)
    }

    /// 记录一次负结果判定（纯内存缓存 15 分钟，零磁盘 I/O）
    pub fn record_negative(&self, key: &str, now: DateTime<FixedOffset>) {
        if key.trim().is_empty() {
            return;
        }
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        Self::prune_negative_hashes(&mut guard, now);
        if guard.recent_negative_hashes.len() >= 128 {
            if let Some(oldest_key) = guard
                .recent_negative_hashes
                .iter()
                .min_by_key(|(_, ts)| *ts)
                .map(|(k, _)| k.clone())
            {
                guard.recent_negative_hashes.remove(&oldest_key);
            }
        }
        guard.recent_negative_hashes.insert(key.to_string(), now);
    }

    /// 用户在自动设提醒后点击撤销/误报，记录任务指纹冷却并写入短时负缓存防止同类内容反复触发
    pub fn record_undone_negative(
        &self,
        cfg: &FatigueConfig,
        fingerprints: &[String],
        neg_keys: &[String],
        now: DateTime<FixedOffset>,
    ) {
        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        Self::rollover_day(&mut guard, now);
        Self::prune_fingerprints(&mut guard, cfg.dedup_cooldown_hours, now);
        Self::prune_negative_hashes(&mut guard, now);

        for fp in fingerprints {
            let trimmed = fp.trim();
            if !trimmed.is_empty() {
                guard.recent_fingerprints.insert(trimmed.to_string(), now);
            }
        }
        for key in neg_keys {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                guard.recent_negative_hashes.insert(trimmed.to_string(), now);
            }
        }
        self.persist_unlocked(&guard);
    }

    /// 申请一次被动感知调用远程付费 LLM 的配额与冷却许可
    pub fn try_acquire_passive_llm(
        &self,
        cooldown_secs: u64,
        daily_limit: u32,
        now: DateTime<FixedOffset>,
    ) -> Result<(), &'static str> {
        if daily_limit == 0 {
            return Err("passive_llm_disabled");
        }
        let mut guard = self.state.lock().map_err(|_| "lock_error")?;
        Self::rollover_day(&mut guard, now);

        if guard.today_passive_llm_calls >= daily_limit {
            return Err("passive_llm_daily_limit");
        }
        if cooldown_secs > 0 {
            if let Some(last) = guard.last_passive_llm_at {
                let cd = i64::try_from(cooldown_secs.min(86_400)).unwrap_or(86_400);
                if (now - last) < Duration::seconds(cd) {
                    return Err("passive_llm_cooldown");
                }
            }
        }

        guard.today_passive_llm_calls = guard.today_passive_llm_calls.saturating_add(1);
        guard.last_passive_llm_at = Some(now);
        self.persist_unlocked(&guard);
        Ok(())
    }

    /// 读取指定时刻下的防打扰与被动 AI 预算状态摘要
    pub fn status_at(
        &self,
        cfg: &FatigueConfig,
        passive_llm_daily_limit: u32,
        now: DateTime<FixedOffset>,
    ) -> FatigueStatus {
        let Ok(mut guard) = self.state.lock() else {
            return FatigueStatus {
                dnd_mode: cfg.dnd_mode,
                today_date: now.format("%Y-%m-%d").to_string(),
                today_suggestions: 0,
                max_suggestions_per_day: cfg.max_suggestions_per_day,
                muted_sources: Vec::new(),
                downgraded_sources: Vec::new(),
                today_passive_llm_calls: 0,
                passive_llm_daily_limit,
            };
        };
        Self::rollover_day(&mut guard, now);
        let mut muted: Vec<String> = guard.muted_buckets.iter().cloned().collect();
        muted.sort();
        let mut downgraded: Vec<String> = guard
            .ignore_streaks
            .iter()
            .filter(|(k, cnt)| **cnt >= 2 && !guard.muted_buckets.contains(*k))
            .map(|(k, _)| k.clone())
            .collect();
        downgraded.sort();
        FatigueStatus {
            dnd_mode: cfg.dnd_mode,
            today_date: guard.today_date.clone(),
            today_suggestions: guard.today_suggestions,
            max_suggestions_per_day: cfg.max_suggestions_per_day,
            muted_sources: muted,
            downgraded_sources: downgraded,
            today_passive_llm_calls: guard.today_passive_llm_calls,
            passive_llm_daily_limit,
        }
    }

    /// 读取防打扰引擎实时状态摘要
    pub fn status(&self, cfg: &FatigueConfig, passive_llm_daily_limit: u32) -> FatigueStatus {
        self.status_at(cfg, passive_llm_daily_limit, Local::now().fixed_offset())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("capsule_fatigue_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dedup_daily_quota_dnd_and_auto_mute_work() {
        let dir = temp_dir("rules");
        let engine = FatigueEngine::load_from_dir(&dir);
        let mut cfg = FatigueConfig {
            dnd_mode: false,
            suggest_auto_hide_ms: 6000,
            dedup_cooldown_hours: 24,
            max_suggestions_per_day: 2,
            auto_mute_after_ignores: 3,
        };
        let now = DateTime::parse_from_rfc3339("2026-11-20T12:00:00+08:00").unwrap();
        let url = Some("https://shop.example.com/item/1");

        // 1. 首次允许并记录指纹，随后 24h 内相同指纹被去重拦截
        assert!(engine
            .check_can_suggest(&cfg, TaskSource::PassiveBrowser, url, "fp-1", now)
            .is_ok());
        engine.record_suggested(&cfg, "fp-1", now);
        assert_eq!(
            engine.check_can_suggest(&cfg, TaskSource::PassiveBrowser, url, "fp-1", now),
            Err("dedup_cooldown")
        );

        // 2. 第 2 次不同指纹允许，第 3 次命中每日上限 2
        assert!(engine
            .check_can_suggest(&cfg, TaskSource::PassiveHarness, url, "fp-2", now)
            .is_ok());
        engine.record_suggested(&cfg, "fp-2", now);
        assert_eq!(
            engine.check_can_suggest(&cfg, TaskSource::PassiveHarness, url, "fp-3", now),
            Err("daily_quota")
        );

        // 3. 跨天后配额自动清零，即使连续忽略前两次点确认也能清零计数，连续 3 次忽略则自动静默
        let next_day = now + Duration::hours(25);
        engine.record_ignored(&cfg, TaskSource::PassiveClipboard, url);
        engine.record_ignored(&cfg, TaskSource::PassiveClipboard, url);
        engine.record_confirmed(TaskSource::PassiveClipboard, url);
        assert!(engine
            .check_can_suggest(&cfg, TaskSource::PassiveClipboard, url, "fp-4", next_day)
            .is_ok());

        for _ in 0..3 {
            engine.record_ignored(&cfg, TaskSource::PassiveClipboard, url);
        }
        assert_eq!(
            engine.check_can_suggest(&cfg, TaskSource::PassiveClipboard, url, "fp-5", next_day),
            Err("source_muted")
        );

        // 4. 解除静默与勿扰开关
        engine.unmute_all();
        assert!(engine
            .check_can_suggest(&cfg, TaskSource::PassiveClipboard, url, "fp-5", next_day)
            .is_ok());
        cfg.dnd_mode = true;
        assert_eq!(
            engine.check_can_suggest(&cfg, TaskSource::PassiveClipboard, url, "fp-5", next_day),
            Err("dnd_mode")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn passive_llm_budget_cooldown_zero_mode_and_negative_cache_work() {
        let dir = temp_dir("llm_guard");
        let engine = FatigueEngine::load_from_dir(&dir);
        let t0 = DateTime::parse_from_rfc3339("2026-11-21T10:00:00+08:00").unwrap();

        // 1. 设为 0 即纯本地模式，禁止被动调用远程 LLM
        assert_eq!(
            engine.try_acquire_passive_llm(120, 0, t0),
            Err("passive_llm_disabled")
        );

        // 2. 允许第 1 次后，120 秒内第 2 次命中冷却拦截；120 秒后放行第 2 次；第 3 次命中日上限 2
        assert!(engine.try_acquire_passive_llm(120, 2, t0).is_ok());
        assert_eq!(
            engine.try_acquire_passive_llm(120, 2, t0 + Duration::seconds(60)),
            Err("passive_llm_cooldown")
        );
        assert!(engine
            .try_acquire_passive_llm(120, 2, t0 + Duration::seconds(120))
            .is_ok());
        assert_eq!(
            engine.try_acquire_passive_llm(120, 2, t0 + Duration::seconds(300)),
            Err("passive_llm_daily_limit")
        );

        // 3. 跨天后日调用计数自动归零
        let next_day = t0 + Duration::hours(25);
        assert!(engine.try_acquire_passive_llm(120, 2, next_day).is_ok());
        let st = engine.status_at(&FatigueConfig::default(), 2, next_day);
        assert_eq!(st.today_passive_llm_calls, 1);
        assert_eq!(st.passive_llm_daily_limit, 2);

        // 4. 负结果 15 分钟缓存：14 分钟内命中，16 分钟后自动失效
        engine.record_negative("neg-hash-1", t0);
        assert!(engine.is_recent_negative("neg-hash-1", t0 + Duration::minutes(14)));
        assert!(!engine.is_recent_negative("neg-hash-1", t0 + Duration::minutes(16)));

        // 5. 撤销/误报负反馈同时登记指纹与负缓存键
        engine.record_undone_negative(
            &FatigueConfig::default(),
            &["undo-fp-1".to_string()],
            &["undo-neg-1".to_string()],
            t0,
        );
        assert!(engine.is_recent_negative("undo-neg-1", t0 + Duration::minutes(5)));
        assert_eq!(
            engine.check_can_suggest(
                &FatigueConfig::default(),
                TaskSource::PassiveScreen,
                None,
                "undo-fp-1",
                t0 + Duration::hours(1)
            ),
            Err("dedup_cooldown")
        );

        // 6. 桌面应用独立分桶与来源级自适应降噪：连续忽略 2 次触发降级、确认清零、第 3 次静默
        let app_tgt = derive_bucket_target(None, Some("Capsule Reminder - Antigravity"));
        assert_eq!(app_tgt.as_deref(), Some("app:antigravity"));
        assert_eq!(
            compute_source_bucket(TaskSource::PassiveScreen, app_tgt.as_deref()),
            "passive_screen:app:antigravity"
        );
        assert_eq!(
            compute_source_bucket(TaskSource::PassiveScreen, Some("app:discord")),
            "passive_screen:app:discord"
        );
        let cfg_mute = FatigueConfig {
            auto_mute_after_ignores: 3,
            ..Default::default()
        };
        assert!(!engine.record_ignored(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref()));
        assert!(!engine.is_source_downgraded(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref()));
        assert!(!engine.record_ignored(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref()));
        assert!(engine.is_source_downgraded(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref()));
        engine.record_confirmed(TaskSource::PassiveScreen, app_tgt.as_deref());
        assert!(!engine.is_source_downgraded(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref()));
        for _ in 0..3 {
            engine.record_ignored(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref());
        }
        assert_eq!(
            engine.check_can_suggest(&cfg_mute, TaskSource::PassiveScreen, app_tgt.as_deref(), "fp-ag", t0),
            Err("source_muted")
        );

        // 7. downgraded_sources 展示与单条精确 unmute_source（不影响其他静默来源）
        for _ in 0..2 {
            engine.record_ignored(&cfg_mute, TaskSource::PassiveBrowser, Some("https://noisy.example.com/a"));
        }
        let st_before = engine.status_at(&cfg_mute, 5, next_day);
        assert!(st_before.muted_sources.contains(&"passive_screen:app:antigravity".to_string()));
        assert!(st_before.downgraded_sources.contains(&"passive_browser:noisy.example.com".to_string()));
        assert!(engine.unmute_source("passive_browser:noisy.example.com"));
        let st_after = engine.status_at(&cfg_mute, 5, next_day);
        assert!(!st_after.downgraded_sources.contains(&"passive_browser:noisy.example.com".to_string()));
        assert!(st_after.muted_sources.contains(&"passive_screen:app:antigravity".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
