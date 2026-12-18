//! Physics-based scrolling for HarmonyOS: inertia, rubber-band overscroll and spring rebound.

use super::*;

use std::time::{Duration, Instant};

use crate::app::scroll::fling::MIN_FLING_SPEED;

/// Time window used to estimate touchpad release velocity.
const VELOCITY_WINDOW: Duration = Duration::from_millis(100);
/// Maximum time between the last sample and a release event to still produce inertia.
const STOPPED: Duration = Duration::from_millis(80);
/// Rubber-band resistance factor while dragging past an edge.
const RUBBER_BAND: f32 = 0.36;
/// Spring stiffness for returning from overscroll (1/s²).
const SPRING_K: f32 = 260.0;
/// Spring damping for returning from overscroll (1/s).
const SPRING_C: f32 = 30.0;
/// Maximum horizontal overscroll in logical pixels.
const MAX_BOUNCE_X: f32 = 80.0;
/// Maximum absolute overscroll in logical pixels.
const MAX_BOUNCE_ABS: f32 = 140.0;

/// Per-window HarmonyOS scroll physics state.
#[derive(Default)]
pub(crate) struct OhosScroll {
    /// Cumulative scroll positions sampled during a touchpad gesture.
    samples: Vec<(Instant, (f32, f32))>,
    /// Last pointer origin of a scroll gesture.
    last_origin: (f32, f32),
    /// Document currently rendered with a bounce offset.
    bounce_doc: Option<DocumentId>,
    /// Visual overscroll offset in logical pixels (positive x moves content right,
    /// positive y moves content down).
    bounce_offset: (f32, f32),
    /// Spring velocity of the bounce offset (logical pixels/second).
    bounce_velocity: (f32, f32),
    /// Which side each axis is bouncing from: +1 for top/left, -1 for bottom/right, 0 inactive.
    bounce_sign: (i8, i8),
    /// Last time the bounce state was advanced.
    bounce_at: Option<Instant>,
}

impl OhosScroll {
    /// Returns the visual bounce offset for `doc`, or zero when no bounce is active there.
    pub(crate) fn bounce_for(&self, doc: DocumentId) -> (f32, f32) {
        if self.bounce_doc == Some(doc) {
            self.bounce_offset
        } else {
            (0.0, 0.0)
        }
    }

    /// Whether the spring still has motion to animate.
    pub(crate) fn bounce_active(&self) -> bool {
        self.bounce_sign != (0, 0)
            || self.bounce_offset != (0.0, 0.0)
            || self.bounce_velocity != (0.0, 0.0)
    }
}

fn add_bounce_axis(offset: &mut f32, sign: &mut i8, velocity: &mut f32, excess: f32, max: f32) {
    if excess.abs() < 0.01 {
        return;
    }
    let side = excess.signum() as i8;
    if *sign != 0 && *sign != side {
        *offset = 0.0;
        *velocity = 0.0;
    }
    *sign = side;
    let room = (1.0 - offset.abs() / max).max(0.12);
    *offset += excess * RUBBER_BAND * room;
    if offset.abs() > max {
        *offset = max * f32::from(side);
    }
    *velocity = 0.0;
}

fn spring_step(offset: &mut f32, sign: &mut i8, velocity: &mut f32, h: f32) {
    if *sign == 0 {
        return;
    }
    let accel = -SPRING_K * *offset - SPRING_C * *velocity;
    *velocity += accel * h;
    *offset += *velocity * h;
    let side = f32::from(*sign);
    if *offset * side <= 0.0 {
        *offset = 0.0;
        *velocity = 0.0;
        *sign = 0;
    } else if offset.abs() > MAX_BOUNCE_ABS {
        *offset = MAX_BOUNCE_ABS * side;
        *velocity = 0.0;
    } else if offset.abs() < 0.05 && velocity.abs() < 0.5 {
        *offset = 0.0;
        *velocity = 0.0;
        *sign = 0;
    }
}

impl App {
    /// Resets any active overscroll bounce.
    pub(in crate::app) fn ohos_reset_bounce(&mut self) {
        let bounce = &mut self.scroll.ohos_scroll;
        bounce.bounce_doc = None;
        bounce.bounce_offset = (0.0, 0.0);
        bounce.bounce_velocity = (0.0, 0.0);
        bounce.bounce_sign = (0, 0);
        bounce.bounce_at = None;
    }

    /// Starts a new touchpad scroll gesture.
    pub(in crate::app) fn ohos_begin_scroll_gesture(&mut self) {
        self.scroll.fling = None;
        self.scroll.ohos_scroll.samples.clear();
    }

    /// Records a touchpad scroll delta for release velocity estimation.
    pub(in crate::app) fn ohos_record_scroll_sample(
        &mut self,
        delta: (f32, f32),
        origin: (f32, f32),
    ) {
        if delta == (0.0, 0.0) {
            return;
        }
        let now = Instant::now();
        let state = &mut self.scroll.ohos_scroll;
        state.last_origin = origin;
        let previous = state
            .samples
            .last()
            .map_or((0.0, 0.0), |(_, position)| *position);
        let position = (previous.0 + delta.0, previous.1 + delta.1);
        state
            .samples
            .retain(|(at, _)| now.saturating_duration_since(*at) <= VELOCITY_WINDOW);
        state.samples.push((now, position));
    }

    /// Ends a touchpad scroll gesture and starts inertial scrolling with the release velocity.
    pub(in crate::app) fn ohos_finish_scroll_gesture(&mut self) {
        let now = Instant::now();
        let (velocity, origin) = self.take_scroll_velocity(now, true);
        if let Some(velocity) = velocity
            && velocity.0.hypot(velocity.1) >= MIN_FLING_SPEED
        {
            self.start_fling(origin, velocity);
        }
    }

    /// Finishes a touchpad gesture when no more axis events arrive for a while.
    pub(in crate::app) fn ohos_finish_stale_scroll_gesture(&mut self, now: Instant) {
        let stale = self
            .scroll
            .ohos_scroll
            .samples
            .last()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > STOPPED);
        if stale {
            let (velocity, origin) = self.take_scroll_velocity(now, false);
            if let Some(velocity) = velocity
                && velocity.0.hypot(velocity.1) >= MIN_FLING_SPEED
            {
                self.start_fling(origin, velocity);
            }
        }
    }

    fn take_scroll_velocity(
        &mut self,
        now: Instant,
        check_stopped: bool,
    ) -> (Option<(f32, f32)>, (f32, f32)) {
        let state = &mut self.scroll.ohos_scroll;
        let origin = state.last_origin;
        state
            .samples
            .retain(|(at, _)| now.saturating_duration_since(*at) <= VELOCITY_WINDOW);
        let velocity = if state.samples.len() >= 2 {
            let (last_at, last) = state.samples[state.samples.len() - 1];
            let stopped = check_stopped && now.saturating_duration_since(last_at) > STOPPED;
            if stopped {
                None
            } else {
                let (first_at, first) = state.samples[0];
                let seconds = last_at.saturating_duration_since(first_at).as_secs_f32();
                (seconds > 0.0)
                    .then(|| ((last.0 - first.0) / seconds, (last.1 - first.1) / seconds))
            }
        } else {
            None
        };
        state.samples.clear();
        (velocity, origin)
    }

    /// Applies a scroll delta to `target`, handling overscroll for the active editor.
    ///
    /// When `fling_velocity` is `Some`, hitting an edge starts an elastic bounce and returns
    /// `true` so the caller can stop the inertial scroll. Otherwise the excess delta is absorbed
    /// into a damped rubber-band offset.
    pub(in crate::app) fn ohos_scroll_target_by(
        &mut self,
        target: ScrollTarget,
        origin: (f32, f32),
        shift: bool,
        delta: (f32, f32),
        fling_velocity: Option<(f32, f32)>,
    ) -> bool {
        let before_editor = self
            .editor
            .active()
            .map(|doc| (doc.id, doc.scroll_line, doc.scroll_x));
        let before_pane = self.pane_scroll(target);
        self.scroll_target_by(target, origin, shift, delta);
        if let Some((doc_id, before_line, before_x)) = before_editor
            && matches!(target, ScrollTarget::Editor(id) if id == doc_id)
            && let Some(doc) = self.editor.active().filter(|doc| doc.id == doc_id)
        {
            let lh = f64::from(self.fonts.line_height);
            let applied_y = if lh > 0.0 {
                (before_line - doc.scroll_line) * lh
            } else {
                0.0
            };
            let applied_x = f64::from(before_x) - f64::from(doc.scroll_x);
            let excess = (
                (f64::from(delta.0) - applied_x) as f32,
                (f64::from(delta.1) - applied_y) as f32,
            );
            if excess.0.abs() > 0.01 || excess.1.abs() > 0.01 {
                if let Some(velocity) = fling_velocity {
                    self.ohos_bounce_from_fling(doc_id, excess, velocity);
                    return true;
                }
                self.ohos_add_bounce(doc_id, excess);
            }
            return false;
        }
        if fling_velocity.is_some()
            && let (Some(before), Some(after)) = (before_pane, self.pane_scroll(target))
            && before == after
        {
            return true;
        }
        false
    }

    fn ohos_add_bounce(&mut self, doc: DocumentId, excess: (f32, f32)) {
        let now = Instant::now();
        let max_y = (self.layout.text.h * 0.16).clamp(28.0, MAX_BOUNCE_ABS);
        let bounce = &mut self.scroll.ohos_scroll;
        if bounce.bounce_doc != Some(doc) {
            bounce.bounce_doc = Some(doc);
            bounce.bounce_offset = (0.0, 0.0);
            bounce.bounce_velocity = (0.0, 0.0);
            bounce.bounce_sign = (0, 0);
        }
        bounce.bounce_at = Some(now);
        add_bounce_axis(
            &mut bounce.bounce_offset.0,
            &mut bounce.bounce_sign.0,
            &mut bounce.bounce_velocity.0,
            excess.0,
            MAX_BOUNCE_X,
        );
        add_bounce_axis(
            &mut bounce.bounce_offset.1,
            &mut bounce.bounce_sign.1,
            &mut bounce.bounce_velocity.1,
            excess.1,
            max_y,
        );
    }

    fn ohos_bounce_from_fling(
        &mut self,
        doc: DocumentId,
        excess: (f32, f32),
        velocity: (f32, f32),
    ) {
        let now = Instant::now();
        let bounce = &mut self.scroll.ohos_scroll;
        if bounce.bounce_doc != Some(doc) {
            bounce.bounce_doc = Some(doc);
            bounce.bounce_offset = (0.0, 0.0);
            bounce.bounce_velocity = (0.0, 0.0);
            bounce.bounce_sign = (0, 0);
        }
        bounce.bounce_at = Some(now);
        if excess.0.abs() > 0.01 {
            let side = excess.0.signum() as i8;
            if bounce.bounce_sign.0 != 0 && bounce.bounce_sign.0 != side {
                bounce.bounce_offset.0 = 0.0;
                bounce.bounce_velocity.0 = 0.0;
            }
            bounce.bounce_sign.0 = side;
            bounce.bounce_velocity.0 += velocity.0 * 0.55;
        }
        if excess.1.abs() > 0.01 {
            let side = excess.1.signum() as i8;
            if bounce.bounce_sign.1 != 0 && bounce.bounce_sign.1 != side {
                bounce.bounce_offset.1 = 0.0;
                bounce.bounce_velocity.1 = 0.0;
            }
            bounce.bounce_sign.1 = side;
            bounce.bounce_velocity.1 += velocity.1 * 0.55;
        }
    }

    /// Advances the overscroll spring simulation before rendering a frame.
    pub(in crate::app) fn ohos_advance_bounce(&mut self, now: Instant) {
        let bounce = &mut self.scroll.ohos_scroll;
        if !bounce.bounce_active() {
            bounce.bounce_at = Some(now);
            return;
        }
        let last = bounce.bounce_at.unwrap_or(now);
        let mut remaining = now.saturating_duration_since(last).as_secs_f32().min(0.1);
        bounce.bounce_at = Some(now);
        while remaining > 0.0 {
            let step = remaining.min(1.0 / 240.0);
            remaining -= step;
            spring_step(
                &mut bounce.bounce_offset.0,
                &mut bounce.bounce_sign.0,
                &mut bounce.bounce_velocity.0,
                step,
            );
            spring_step(
                &mut bounce.bounce_offset.1,
                &mut bounce.bounce_sign.1,
                &mut bounce.bounce_velocity.1,
                step,
            );
            if bounce.bounce_sign == (0, 0) {
                break;
            }
        }
        if bounce.bounce_sign == (0, 0) {
            bounce.bounce_doc = None;
            bounce.bounce_offset = (0.0, 0.0);
            bounce.bounce_velocity = (0.0, 0.0);
        }
    }
}
