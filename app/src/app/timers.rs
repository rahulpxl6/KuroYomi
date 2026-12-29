//! Monotonic user-activity tracking, idle auto-lock polling, and quit-time flush.

use super::*;

static ACTIVITY_EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static LAST_ACTIVITY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Records monotonic user interaction from child views (e.g., Reader wheel/scrubber) that stop propagation.
pub(crate) fn note_activity() {
    let base = ACTIVITY_EPOCH.get_or_init(std::time::Instant::now);
    LAST_ACTIVITY_MS.store(base.elapsed().as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
}

fn idle_elapsed(local_last: std::time::Instant) -> std::time::Duration {
    let local = local_last.elapsed();
    if let Some(base) = ACTIVITY_EPOCH.get() {
        let now_ms = base.elapsed().as_millis() as u64;
        let shared = std::time::Duration::from_millis(now_ms.saturating_sub(LAST_ACTIVITY_MS.load(std::sync::atomic::Ordering::Relaxed)));
        local.min(shared)
    } else {
        local
    }
}

/// Returns `Some(now - last)` for normal monotonic progress, or `None` if the wall clock jumped backward (NTP/DST).
pub(super) fn elapsed_since_ms(now: i64, last: i64) -> Option<i64> {
    if last > now { None } else { Some(now - last) }
}

pub(super) fn is_window_minimized(hwnd: Option<isize>) -> bool {
    #[cfg(windows)]
    if let Some(h) = hwnd {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsIconic;
        return unsafe { IsIconic(HWND(h as *mut _)).as_bool() };
    }
    #[cfg(not(windows))]
    let _ = hwnd;
    false
}

impl Root {
    /// Starts the 15s idle-lock poller only while App Lock auto-lock is enabled; cancels it immediately when off.
    pub(super) fn sync_lock_timer(&mut self, cx: &mut Context<Self>) {
        let want = {
            let p = self.store.read(cx).prefs();
            p.app_lock_enabled && p.app_lock_idle_mins > 0 && can_lock_app(&p.privacy_pin_hash, p.app_lock_hello)
        };
        if want == self.lock_timer_on {
            return;
        }
        self.lock_timer_on = want;
        if !want {
            self.lock_timer_task = None;
            return;
        }
        self.lock_timer_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(15)).await;
                let keep = this.update(cx, |this, cx| {
                    if this.locked {
                        return;
                    }
                    let p = this.store.read(cx).prefs();
                    if p.app_lock_enabled && p.app_lock_idle_mins > 0 && can_lock_app(&p.privacy_pin_hash, p.app_lock_hello) {
                        let limit = std::time::Duration::from_secs(p.app_lock_idle_mins as u64 * 60);
                        if idle_elapsed(this.last_activity) >= limit {
                            this.locked = true;
                            this.lock_err.clear();
                            this.library.update(cx, |l, cx| l.set_locked(true, cx));
                            cx.notify();
                        }
                    }
                });
                if keep.is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn flush_on_quit(&mut self, cx: &mut Context<Self>) {
        self.check.take();
        self.check_sub.take();
        self.ext_check.take();
        if let Some(settings) = self.settings.as_ref() {
            settings.update(cx, |s, cx| s.flush_pending_inputs(cx));
        }
        if let Some((es, _)) = self.ext_settings.as_ref() {
            es.update(cx, |v, cx| v.flush_dirty_texts(cx));
        }
        if let Some((mig, _)) = self.migrate.as_ref() {
            mig.update(cx, |m, cx| m.flush_settings(cx));
        }
        if let Some((reader, _)) = self.reader.as_ref() {
            reader.update(cx, |r, cx| r.flush_session(cx));
        }
        self.store.update(cx, |s, _| s.flush());
    }

    pub(super) fn touch_activity(&mut self) {
        if !self.locked {
            self.last_activity = std::time::Instant::now();
            note_activity();
        }
    }

}
