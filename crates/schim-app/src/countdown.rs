//! Non-blocking timers. No frame or audio capture starts during a countdown.
use crate::{CaptureIntent, SchimApp};
use schim_core::{LogicalRect, MonitorInfo, i18n};
use schim_pal::{RecordingFormat, platform::PlatformStatusToast};
use std::time::{Duration, Instant};
use winit::event_loop::ActiveEventLoop;

pub enum Task {
    Screenshot,
    Recording(MonitorInfo, LogicalRect, RecordingFormat),
}

pub struct Countdown {
    task: Task,
    deadline: Instant,
    displayed: u64,
}

const CLEAR_BEFORE: Duration = Duration::from_millis(150);

fn remaining(deadline: Instant, now: Instant) -> (u64, Instant) {
    let left = deadline.saturating_duration_since(now);
    if left <= CLEAR_BEFORE {
        return (0, deadline);
    }
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() != 0);
    let next = if seconds == 1 {
        deadline - CLEAR_BEFORE
    } else {
        deadline - Duration::from_secs(seconds - 1)
    };
    (seconds, next)
}

impl SchimApp {
    pub(super) fn schedule_capture(
        &mut self,
        event_loop: &ActiveEventLoop,
        task: Task,
        seconds: u8,
        started: Instant,
    ) {
        if self.cancel_countdown() {
            return;
        }
        if seconds == 0 {
            self.run_task(event_loop, task, started);
            return;
        }
        self.recording_done = None;
        self.countdown = Some(Countdown {
            task,
            deadline: Instant::now() + Duration::from_secs(seconds.into()),
            displayed: 0,
        });
    }

    pub(super) fn cancel_countdown(&mut self) -> bool {
        if self.countdown.take().is_none() {
            return false;
        }
        self.status_toast = PlatformStatusToast::show(i18n::t().delay_cancelled, false)
            .ok()
            .map(|t| (t, Instant::now() + Duration::from_secs(1)));
        self.release_gpu_memory_if_idle();
        true
    }

    pub(super) fn tick_countdown(
        &mut self,
        event_loop: &ActiveEventLoop,
        now: Instant,
    ) -> Option<Instant> {
        let timer = self.countdown.as_mut()?;
        // Do not unexpectedly start recording after the machine resumes from sleep.
        if now.saturating_duration_since(timer.deadline) > Duration::from_secs(2) {
            self.cancel_countdown();
            return None;
        }
        if now >= timer.deadline {
            let timer = self.countdown.take()?;
            self.status_toast = None;
            self.run_task(event_loop, timer.task, now);
            return None;
        }
        let (value, next) = remaining(timer.deadline, now);
        if timer.displayed != value {
            timer.displayed = value;
            self.status_toast = None;
            if value > 0 {
                let t = i18n::t();
                let template = match timer.task {
                    Task::Screenshot => t.count_capture,
                    Task::Recording(..) => t.count_record,
                };
                let message = i18n::fill(template, &[&value.to_string()]);
                self.status_toast = PlatformStatusToast::show(&message, false)
                    .ok()
                    .map(|t| (t, next));
            }
        }
        Some(next)
    }

    fn run_task(&mut self, event_loop: &ActiveEventLoop, task: Task, started: Instant) {
        match task {
            Task::Screenshot => {
                self.start_capture_session(event_loop, CaptureIntent::Standard, started)
            }
            Task::Recording(monitor, region, format) => {
                self.start_recording_session(event_loop, &monitor, region, format)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_ticks_and_clears_before_capture() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(3);
        assert_eq!(remaining(deadline, now), (3, now + Duration::from_secs(1)));
        assert_eq!(
            remaining(deadline, now + Duration::from_millis(2100)),
            (1, deadline - CLEAR_BEFORE)
        );
        assert_eq!(remaining(deadline, deadline - CLEAR_BEFORE), (0, deadline));
        assert_eq!(
            remaining(deadline, deadline + Duration::from_secs(2)),
            (0, deadline)
        );
    }
}
