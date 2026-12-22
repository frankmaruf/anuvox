//! Repeating a part of the film (FR-PLAY-027), and the sleep timer (FR-PLAY-034).

use super::Controller;
use crate::control::{Command, Part, Sleep, Status};
use anyhow::{Result, bail};
use serde_json::json;
use std::time::{Duration, Instant};

/// A part shorter than this is a key pressed twice.
const SHORTEST: f64 = 0.5;

impl Controller {
    /// Start, end, off: one key for all three, as mpv has it.
    pub(super) fn mark_part(&mut self) -> Result<()> {
        if self.item.is_none() {
            bail!("nothing is open");
        }
        let at = self.number("time-pos")?;
        match self.state.part {
            None => {
                self.mpv.set("ab-loop-a", json!(at))?;
                self.state.part = Some(Part { from: at, to: None });
            }
            Some(Part { from, to: None }) => {
                if (at - from).abs() < SHORTEST {
                    bail!("the part to repeat is too short. Let the film run on to its end first");
                }
                // Marked backwards, it is the same part.
                let (from, to) = (from.min(at), from.max(at));
                self.mpv.set("ab-loop-a", json!(from))?;
                self.mpv.set("ab-loop-b", json!(to))?;
                self.state.part = Some(Part { from, to: Some(to) });
                // mpv goes back when the film reaches the end mark, and it has just passed it.
                self.carry_out(Command::Seek { to: from, rough: false })?;
            }
            Some(_) => self.forget_part()?,
        }
        Ok(())
    }

    /// A part belongs to one film.
    pub(super) fn forget_part(&mut self) -> Result<()> {
        self.state.part = None;
        self.mpv.set("ab-loop-b", json!("no"))?;
        self.mpv.set("ab-loop-a", json!("no"))
    }

    /// Also when mpv's own command or a script has set the marks. News of the player's own
    /// changes come here too, one mark after the other; what mpv has now is what counts.
    pub(super) fn saw_part(&mut self) {
        let mut mark = |name| self.mpv.get(name).ok().and_then(|v| v.as_f64());
        let (a, b) = (mark("ab-loop-a"), mark("ab-loop-b"));
        self.state.part = match (a, b) {
            (Some(a), Some(b)) => Some(Part { from: a.min(b), to: Some(a.max(b)) }),
            (Some(from), None) => Some(Part { from, to: None }),
            (None, _) => None,
        };
    }

    pub(super) fn sleep(&mut self, to: Sleep) {
        self.sleep_at = match to {
            Sleep::In(seconds) if seconds.is_finite() && seconds > 0.0 => Some(Instant::now() + Duration::from_secs_f64(seconds.min(86400.0))),
            _ => None,
        };
        self.state.sleep = if to == Sleep::End { Sleep::End } else { self.sleep_left() };
        self.notice(match self.state.sleep {
            Sleep::Off => "Sleep timer off".into(),
            Sleep::In(left) => format!("Pauses in {:.0} min", left / 60.0),
            Sleep::End => "Stops when this film ends".into(),
        });
    }

    /// Whole minutes, so that the state changes once a minute and not all the time.
    fn sleep_left(&self) -> Sleep {
        let left = |at: Instant| (at.saturating_duration_since(Instant::now()).as_secs_f64() / 60.0).ceil() * 60.0;
        self.sleep_at.map_or(Sleep::Off, |at| Sleep::In(left(at)))
    }

    pub(super) fn follow_sleep(&mut self) {
        let Some(at) = self.sleep_at else { return };
        if Instant::now() < at {
            let left = self.sleep_left();
            if left != self.state.sleep {
                (self.state.sleep, self.changed) = (left, true);
            }
            return;
        }
        // While a film opens, it would start in spite of the pause.
        if self.state.status == Status::Loading {
            return;
        }
        (self.sleep_at, self.state.sleep, self.changed) = (None, Sleep::Off, true);
        if self.state.status == Status::Playing {
            self.apply(Command::Pause); // which also saves the place
            self.notice("The sleep timer has paused the film");
        }
    }

    /// The film has ended and the timer waited for that. Playing goes on with the next one.
    pub(super) fn sleep_at_the_end(&mut self) -> Result<()> {
        self.state.sleep = Sleep::Off;
        self.choose_next(true);
        self.finished = true;
        self.stop()?;
        self.notice("The sleep timer has stopped after the film");
        Ok(())
    }
}
