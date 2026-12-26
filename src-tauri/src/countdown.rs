use crate::models::{CountdownState, CountdownStatus, PomodoroPhase};
use crate::storage::atomic_write_json;
use chrono::{DateTime, Duration, FixedOffset};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 倒计时 / 循环番茄钟单次归零流转事件
#[derive(Debug, Clone, PartialEq)]
pub struct CountdownTickTransition {
    pub finished: CountdownState,
    pub next_auto_started: Option<CountdownState>,
    pub completed_focus_secs: Option<u64>,
}

/// 内存态 + 磁盘持久化倒计时控制器
pub struct CountdownManager {
    state: Mutex<Vec<CountdownState>>,
}

impl Default for CountdownManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CountdownManager {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(vec![CountdownState::default()]),
        }
    }

    fn cache_file(storage_root: &Path) -> PathBuf {
        crate::history::cache_dir_for(storage_root).join("countdown.json")
    }

    pub fn load_from_dir(root: &Path) -> Result<Self, String> {
        let path = Self::cache_file(root);
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::new()),
            Err(e) => return Err(format!("读取倒计时失败：{e}")),
        };
        let raw = raw.trim_start_matches('\u{feff}').trim();
        let legacy = !raw.starts_with('[');
        let entries: Vec<CountdownState> = if !legacy {
            serde_json::from_str(raw)
        } else {
            serde_json::from_str(raw).map(|one| vec![one])
        }.map_err(|e| format!("倒计时损坏，已保留原文件：{e}"))?;
        if entries.is_empty() || entries.len() > 8 || entries.iter().enumerate().any(|(i,t)| {
            t.id.is_empty() || entries[..i].iter().any(|a| a.id == t.id)
                || (t.status == CountdownStatus::Running && t.end_at.is_none())
        }) {
            return Err("倒计时数量、标识或结束时间无效，已保留原文件".into());
        }
        if legacy {
            atomic_write_json(&path, &entries)?;
        }
        // 关机期间到期的计时器交给首轮调度，加载时不能直接标记完成。
        Ok(Self { state: Mutex::new(entries) })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Vec<CountdownState>>, String> {
        self.state.lock().map_err(|_| "获取倒计时状态锁失败".into())
    }

    fn commit(entries: &mut Vec<CountdownState>, next: Vec<CountdownState>, root: &Path) -> Result<(), String> {
        atomic_write_json(&Self::cache_file(root), &next)?;
        *entries = next;
        Ok(())
    }

    fn edit(&self, id: Option<&str>, root: &Path, action: impl FnOnce(&mut CountdownState) -> Result<CountdownState, String>) -> Result<CountdownState, String> {
        let mut entries = self.lock()?;
        let mut next = entries.clone();
        let active = match id {
            Some(key) => next.iter_mut().find(|t| t.id == key).ok_or("计时器已不存在")?,
            None => &mut next[0],
        };
        let result = action(active)?;
        Self::commit(&mut entries, next, root)?;
        Ok(result)
    }

    fn insert(&self, root: &Path, timer: CountdownState) -> Result<CountdownState, String> {
        let mut entries = self.lock()?;
        let mut next = entries.clone();
        if let Some(index) = next.iter().position(|t| matches!(t.status, CountdownStatus::Idle | CountdownStatus::Finished)) {
            next.remove(index);
        }
        if next.len() >= 8 {
            return Err("最多同时运行 8 个计时器，请先结束一个".into());
        }
        next.insert(0, timer.clone());
        Self::commit(&mut entries, next, root)?;
        Ok(timer)
    }

    pub fn list(&self, now: DateTime<FixedOffset>) -> Result<Vec<CountdownState>, String> {
        Ok(self.lock()?.iter().cloned().map(|t| Self::compute_snapshot(t, now)).collect())
    }

    pub fn select(&self, id: &str, now: DateTime<FixedOffset>, root: &Path) -> Result<CountdownState, String> {
        let mut entries = self.lock()?;
        let pos = entries.iter().position(|t| t.id == id).ok_or("该计时器已结束或不存在")?;
        if pos != 0 {
            let mut next = entries.clone();
            next.swap(0, pos);
            Self::commit(&mut entries, next, root)?;
        }
        Ok(Self::compute_snapshot(entries[0].clone(), now))
    }

    pub fn next_end(&self) -> Result<Option<DateTime<FixedOffset>>, String> {
        Ok(self.lock()?.iter().filter_map(|t| t.end_at).min())
    }

    fn compute_snapshot(mut st: CountdownState, now: DateTime<FixedOffset>) -> CountdownState {
        if st.status == CountdownStatus::Running {
            if let Some(end_at) = st.end_at {
                st.remaining_secs = (end_at - now).num_seconds().max(0) as u64;
            }
        }
        st
    }

    pub fn snapshot(&self, now: DateTime<FixedOffset>) -> Result<CountdownState, String> {
        let guard = self
            .state
            .lock()
            .map_err(|_| "获取倒计时状态锁失败".to_string())?;
        Ok(Self::compute_snapshot(guard[0].clone(), now))
    }

    pub fn start(
        &self,
        title: Option<String>,
        duration_secs: u64,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        if duration_secs == 0 {
            return Err("倒计时时长至少为 1 秒".to_string());
        }
        if duration_secs > 86_400 * 7 {
            return Err("单次倒计时不能超过 7 天".to_string());
        }

        let clean_title = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("专注倒计时")
            .to_string();

        self.insert(storage_root, CountdownState {
            id: uuid::Uuid::new_v4().to_string(),
            title: clean_title,
            total_secs: duration_secs,
            remaining_secs: duration_secs,
            status: CountdownStatus::Running,
            end_at: Some(now + Duration::seconds(duration_secs as i64)),
            updated_at: Some(now),
            linked_task_id: None,
            pomodoro_enabled: false,
            pomodoro_phase: PomodoroPhase::None,
            focus_secs: duration_secs,
            break_secs: crate::models::default_break_secs(),
            completed_pomodoros: 0,
        })
    }

    /// 绑定可选任务并开启循环番茄钟（专注 <-> 短休自动交替）
    pub fn start_pomodoro(
        &self,
        linked_task_id: Option<String>,
        title: Option<String>,
        focus_secs: u64,
        break_secs: u64,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        let focus = focus_secs.clamp(1, 86_400 * 7);
        let brk = break_secs.clamp(1, 86_400);
        let clean_title = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("番茄专注")
            .to_string();

        self.insert(storage_root, CountdownState {
            id: uuid::Uuid::new_v4().to_string(),
            title: clean_title,
            total_secs: focus,
            remaining_secs: focus,
            status: CountdownStatus::Running,
            end_at: Some(now + Duration::seconds(focus as i64)),
            updated_at: Some(now),
            linked_task_id: linked_task_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            pomodoro_enabled: true,
            pomodoro_phase: PomodoroPhase::Focus,
            focus_secs: focus,
            break_secs: brk,
            completed_pomodoros: 0,
        })
    }

    /// 切换是否开启「专注/休息自动循环番茄」模式
    pub fn set_pomodoro_cycle(
        &self,
        id: Option<&str>,
        enabled: bool,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            guard.pomodoro_enabled = enabled;
            if enabled {
                if guard.focus_secs == 0 {
                    guard.focus_secs = 1500;
                }
                if guard.break_secs == 0 {
                    guard.break_secs = 300;
                }
                if guard.pomodoro_phase == PomodoroPhase::None {
                    guard.pomodoro_phase = PomodoroPhase::Focus;
                }
            } else {
                guard.pomodoro_phase = PomodoroPhase::None;
            }
            guard.updated_at = Some(now);
            Ok(Self::compute_snapshot(guard.clone(), now))
        })
    }

    pub fn pause(
        &self,
        id: Option<&str>,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            if guard.status == CountdownStatus::Running {
                let rem = guard
                    .end_at
                    .map(|end_at| (end_at - now).num_seconds().max(1) as u64)
                    .unwrap_or(guard.remaining_secs.max(1));
                guard.remaining_secs = rem;
                guard.status = CountdownStatus::Paused;
                guard.end_at = None;
                guard.updated_at = Some(now);
            }
            Ok(guard.clone())
        })
    }

    pub fn resume(
        &self,
        id: Option<&str>,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            if guard.status == CountdownStatus::Paused && guard.remaining_secs > 0 {
                let rem = guard.remaining_secs as i64;
                guard.status = CountdownStatus::Running;
                guard.end_at = Some(now + Duration::seconds(rem));
                guard.updated_at = Some(now);
                return Ok(guard.clone());
            }

            if guard.status == CountdownStatus::Running {
                return Ok(Self::compute_snapshot(guard.clone(), now));
            }

            Err("当前没有可继续的倒计时".to_string())
        })
    }

    pub fn reset(
        &self,
        id: Option<&str>,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            let base_total = if guard.total_secs > 0 {
                guard.total_secs
            } else {
                1500
            };
            guard.total_secs = base_total;
            guard.remaining_secs = base_total;
            guard.status = CountdownStatus::Idle;
            guard.end_at = None;
            guard.updated_at = Some(now);
            Ok(guard.clone())
        })
    }

    pub fn add_seconds(
        &self,
        id: Option<&str>,
        delta_secs: i64,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            match guard.status {
                CountdownStatus::Running => {
                    let current_rem = guard
                        .end_at
                        .map(|e| (e - now).num_seconds().max(0))
                        .unwrap_or(guard.remaining_secs as i64);
                    let next_rem = (current_rem + delta_secs).clamp(1, 86_400 * 7) as u64;
                    if delta_secs > 0 {
                        guard.total_secs = (guard.total_secs + delta_secs as u64).max(next_rem);
                    }
                    guard.remaining_secs = next_rem;
                    guard.end_at = Some(now + Duration::seconds(next_rem as i64));
                    guard.updated_at = Some(now);
                }
                CountdownStatus::Paused | CountdownStatus::Idle => {
                    let next_rem = (guard.remaining_secs as i64 + delta_secs).clamp(1, 86_400 * 7) as u64;
                    guard.remaining_secs = next_rem;
                    if guard.status == CountdownStatus::Idle || next_rem > guard.total_secs {
                        guard.total_secs = next_rem;
                    }
                    guard.updated_at = Some(now);
                }
                CountdownStatus::Finished => {
                    if delta_secs <= 0 {
                        return Err("已结束的倒计时不能减少时长".to_string());
                    }
                    let next_rem = (delta_secs).clamp(1, 86_400 * 7) as u64;
                    guard.total_secs = next_rem;
                    guard.remaining_secs = next_rem;
                    guard.status = CountdownStatus::Running;
                    guard.end_at = Some(now + Duration::seconds(next_rem as i64));
                    guard.updated_at = Some(now);
                }
            }

            Ok(Self::compute_snapshot(guard.clone(), now))
        })
    }

    /// 精确设定倒计时剩余时间（点击输入或待机/已结束状态下滚轮调节时调用）
    pub fn set_duration(
        &self,
        id: Option<&str>,
        title: Option<String>,
        duration_secs: u64,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        if duration_secs == 0 {
            return Err("倒计时时长至少为 1 秒".to_string());
        }
        if duration_secs > 86_400 * 7 {
            return Err("单次倒计时不能超过 7 天".to_string());
        }

        self.edit(id, storage_root, |guard| {
            if let Some(clean_title) = title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                guard.title = clean_title.to_string();
            }

            match guard.status {
                CountdownStatus::Running => {
                    guard.total_secs = duration_secs;
                    guard.remaining_secs = duration_secs;
                    guard.end_at = Some(now + Duration::seconds(duration_secs as i64));
                }
                CountdownStatus::Paused => {
                    guard.total_secs = duration_secs;
                    guard.remaining_secs = duration_secs;
                    guard.end_at = None;
                }
                CountdownStatus::Idle | CountdownStatus::Finished => {
                    guard.total_secs = duration_secs;
                    guard.remaining_secs = duration_secs;
                    guard.status = CountdownStatus::Idle;
                    guard.end_at = None;
                }
            }
            guard.updated_at = Some(now);

            Ok(Self::compute_snapshot(guard.clone(), now))
        })
    }

    /// 原地修改倒计时标题
    pub fn set_title(
        &self,
        id: Option<&str>,
        title: String,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Result<CountdownState, String> {
        self.edit(id, storage_root, |guard| {
            let clean = title.trim();
            guard.title = if clean.is_empty() {
                "专注倒计时".to_string()
            } else {
                clean.to_string()
            };
            guard.updated_at = Some(now);

            Ok(Self::compute_snapshot(guard.clone(), now))
        })
    }

    /// 纯内存快速检查是否恰好到期；支持普通单次结束与循环番茄钟 Focus <-> ShortBreak 自动切换
    pub fn check_tick_transition(
        &self, now: DateTime<FixedOffset>, storage_root: &Path,
    ) -> Result<Option<CountdownTickTransition>, String> {
        let mut entries = self.lock()?;
        let Some(index) = entries.iter().position(|t| t.status == CountdownStatus::Running && t.end_at.is_some_and(|end| end <= now)) else {
            return Ok(None);
        };
        let mut next = entries.clone();
        let transition = Self::advance(&mut next[index], now);
        Self::commit(&mut entries, next, storage_root)?;
        Ok(Some(transition))
    }

    fn advance(guard: &mut CountdownState, now: DateTime<FixedOffset>) -> CountdownTickTransition {
        if !guard.pomodoro_enabled || guard.pomodoro_phase == PomodoroPhase::None {
            guard.status = CountdownStatus::Finished;
            guard.remaining_secs = 0;
            guard.end_at = None;
            guard.updated_at = Some(now);
            return CountdownTickTransition {
                finished: guard.clone(),
                next_auto_started: None,
                completed_focus_secs: None,
            };
        }

        let mut finished_snap = guard.clone();
        finished_snap.status = CountdownStatus::Finished;
        finished_snap.remaining_secs = 0;
        finished_snap.end_at = None;
        finished_snap.updated_at = Some(now);

        match guard.pomodoro_phase {
            PomodoroPhase::Focus => {
                let done_secs = guard.total_secs.max(guard.focus_secs);
                guard.completed_pomodoros = guard.completed_pomodoros.saturating_add(1);
                finished_snap.completed_pomodoros = guard.completed_pomodoros;
                let brk = guard.break_secs.clamp(1, 86_400);
                guard.pomodoro_phase = PomodoroPhase::ShortBreak;
                guard.total_secs = brk;
                guard.remaining_secs = brk;
                guard.status = CountdownStatus::Running;
                guard.end_at = Some(now + Duration::seconds(brk as i64));
                guard.updated_at = Some(now);
                CountdownTickTransition {
                    finished: finished_snap,
                    next_auto_started: Some(guard.clone()),
                    completed_focus_secs: Some(done_secs),
                }
            }
            PomodoroPhase::ShortBreak | PomodoroPhase::None => {
                let focus = guard.focus_secs.clamp(1, 86_400 * 7);
                guard.pomodoro_phase = PomodoroPhase::Focus;
                guard.total_secs = focus;
                guard.remaining_secs = focus;
                guard.status = CountdownStatus::Running;
                guard.end_at = Some(now + Duration::seconds(focus as i64));
                guard.updated_at = Some(now);
                CountdownTickTransition {
                    finished: finished_snap,
                    next_auto_started: Some(guard.clone()),
                    completed_focus_secs: None,
                }
            }
        }
    }

    /// 纯内存快速检查是否恰好到期；仅在刚好归零触发瞬间写盘并返回 Some
    #[cfg(test)]
    pub fn check_finished(
        &self,
        now: DateTime<FixedOffset>,
        storage_root: &Path,
    ) -> Option<CountdownState> {
        self.check_tick_transition(now, storage_root).unwrap()
            .map(|tr| tr.finished)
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
        let dir = std::env::temp_dir().join(format!("capsule_cd_test_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dt(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    #[test]
    fn reject_bad_timer_cache_and_preserve_state_after_failed_write() {
        let root = temp_dir("fail");
        let mgr = CountdownManager::new();
        let now = chrono::Local::now().fixed_offset();
        mgr.start(None, 10, now, &root).unwrap();
        let before = mgr.list(now).unwrap();
        let path = CountdownManager::cache_file(&root);
        std::fs::write(&path, "{").unwrap();
        assert!(CountdownManager::load_from_dir(&root).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(mgr.pause(None, now, &root).is_err());
        assert_eq!(mgr.list(now).unwrap(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_timer_has_its_own_focus_counter() {
        let root = temp_dir("counter");
        let mgr = CountdownManager::new();
        let now = chrono::Local::now().fixed_offset();
        mgr.start_pomodoro(None, None, 60, 15, now, &root).unwrap();
        let later = now + Duration::seconds(60);
        mgr.check_tick_transition(later, &root).unwrap().unwrap();
        let second = mgr.start(None, 300, later, &root).unwrap();
        let timers = mgr.list(later).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(timers[1].completed_pomodoros, 1);
        assert_eq!(second.completed_pomodoros, 0);
    }

    #[test]
    fn ordinary_timer_preserves_pomodoro() {
        let root = temp_dir("parallel");
        let mgr = CountdownManager::new();
        let now = chrono::Local::now().fixed_offset();
        mgr.start_pomodoro(None, Some("专注".into()), 60, 15, now, &root).unwrap();
        mgr.start(Some("喝水".into()), 300, now, &root).unwrap();
        let tick = mgr.check_tick_transition(now + Duration::seconds(60), &root).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(tick.unwrap().completed_focus_secs, Some(60));
    }

    #[test]
    fn countdown_lifecycle_pause_resume_add_reset_and_finish() {
        let root = temp_dir("life");
        let mgr = CountdownManager::new();
        let t0 = dt("2026-11-19T19:00:00+08:00");

        let started = mgr
            .start(Some("泡面计时".to_string()), 180, t0, &root)
            .unwrap();
        assert_eq!(started.status, CountdownStatus::Running);
        assert_eq!(started.title, "泡面计时");
        assert_eq!(started.remaining_secs, 180);

        // 30 秒后暂停，应冻结在 150 秒
        let t1 = t0 + Duration::seconds(30);
        let paused = mgr.pause(None, t1, &root).unwrap();
        assert_eq!(paused.status, CountdownStatus::Paused);
        assert_eq!(paused.remaining_secs, 150);
        assert!(paused.end_at.is_none());

        // 再过 60 秒恢复，结束时间顺延到 t2 + 150s
        let t2 = t1 + Duration::seconds(60);
        let resumed = mgr.resume(None, t2, &root).unwrap();
        assert_eq!(resumed.status, CountdownStatus::Running);
        assert_eq!(resumed.end_at, Some(t2 + Duration::seconds(150)));

        // 加 60 秒后变为 210 秒
        let added = mgr.add_seconds(None, 60, t2, &root).unwrap();
        assert_eq!(added.remaining_secs, 210);

        // 未到时间不触发 finished
        assert!(mgr
            .check_finished(t2 + Duration::seconds(100), &root)
            .is_none());

        // 归零触发 finished
        let fin = mgr
            .check_finished(t2 + Duration::seconds(210), &root)
            .expect("到达结束时间应返回 Finished");
        assert_eq!(fin.status, CountdownStatus::Finished);
        assert_eq!(fin.remaining_secs, 0);

        // 重载磁盘文件验证持久化
        let reloaded = CountdownManager::load_from_dir(&root).unwrap();
        let snap = reloaded.snapshot(t2 + Duration::seconds(220)).unwrap();
        assert_eq!(snap.title, "泡面计时");
        assert_eq!(snap.status, CountdownStatus::Finished);

        // 重置恢复待机并保留总时长
        let reset = mgr.reset(None, t2 + Duration::seconds(230), &root).unwrap();
        assert_eq!(reset.status, CountdownStatus::Idle);
        assert_eq!(reset.remaining_secs, reset.total_secs);

        // 精确调时与改标题
        let set_idle = mgr
            .set_duration(None, Some("深度专注".to_string()), 90, t2, &root)
            .unwrap();
        assert_eq!(set_idle.status, CountdownStatus::Idle);
        assert_eq!(set_idle.remaining_secs, 90);
        assert_eq!(set_idle.title, "深度专注");

        // 运行中调时应即时更新剩余与新结束时间
        mgr.start(None, 300, t2, &root).unwrap();
        let t3 = t2 + Duration::seconds(10);
        let set_run = mgr.set_duration(None, None, 45, t3, &root).unwrap();
        assert_eq!(set_run.status, CountdownStatus::Running);
        assert_eq!(set_run.remaining_secs, 45);
        assert_eq!(set_run.end_at, Some(t3 + Duration::seconds(45)));

        let renamed = mgr.set_title(None, "  学习冲刺  ".to_string(), t3, &root).unwrap();
        assert_eq!(renamed.title, "学习冲刺");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pomodoro_cycle_transitions_focus_break_focus_automatically() {
        let root = temp_dir("pomo");
        let mgr = CountdownManager::new();
        let t0 = dt("2026-11-24T14:00:00+08:00");

        let s0 = mgr
            .start_pomodoro(
                Some("task-1".to_string()),
                Some("写周报".to_string()),
                60,
                15,
                t0,
                &root,
            )
            .unwrap();
        assert!(s0.pomodoro_enabled);
        assert_eq!(s0.pomodoro_phase, PomodoroPhase::Focus);
        assert_eq!(s0.linked_task_id.as_deref(), Some("task-1"));

        // 专注归零 -> 计数 +1，自动切入 ShortBreak
        let tr1 = mgr
            .check_tick_transition(t0 + Duration::seconds(60), &root).unwrap()
            .expect("专注完成应流转至休息");
        assert_eq!(tr1.completed_focus_secs, Some(60));
        assert_eq!(tr1.finished.completed_pomodoros, 1);
        let brk = tr1.next_auto_started.expect("应自动开始短休");
        assert_eq!(brk.pomodoro_phase, PomodoroPhase::ShortBreak);
        assert_eq!(brk.remaining_secs, 15);
        assert_eq!(brk.status, CountdownStatus::Running);

        // 短休归零 -> 自动开始下一轮 Focus
        let tr2 = mgr
            .check_tick_transition(t0 + Duration::seconds(75), &root).unwrap()
            .expect("休息完成应流转回下一轮专注");
        assert!(tr2.completed_focus_secs.is_none());
        let f2 = tr2.next_auto_started.expect("应自动开始第2轮专注");
        assert_eq!(f2.pomodoro_phase, PomodoroPhase::Focus);
        assert_eq!(f2.remaining_secs, 60);

        let _ = std::fs::remove_dir_all(&root);
    }
}
