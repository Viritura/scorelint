//! Explicit beam groups from MuseScore beam modes.
//!
//! Chords without a beam mode are beamed automatically by MuseScore from the
//! time signature. Only runs that a beam mode explicitly joins are reported, so
//! the beam rule checks the beaming a person chose rather than a re-derivation.

use scorelint_core::model::{BeamGroup, Event, EventKind, SourceLocation};
use scorelint_core::Time;

#[derive(Default)]
pub(crate) struct BeamRun {
    starts: Vec<Time>,
    in_tuplet: bool,
    explicit: bool,
    location: Option<SourceLocation>,
}

impl BeamRun {
    fn start(&mut self, event: &Event, explicit: bool) {
        self.starts = vec![event.start];
        self.in_tuplet = event.in_tuplet;
        self.explicit = explicit;
        self.location = Some(event.location.clone());
    }

    fn join(&mut self, event: &Event) {
        if self.starts.is_empty() {
            self.start(event, true);
        } else {
            self.starts.push(event.start);
            self.in_tuplet |= event.in_tuplet;
            self.explicit = true;
        }
    }

    /// Add a non-grace chord or rest with its `<BeamMode>`. `beamable` is false
    /// for note values of a quarter or longer, which cannot carry a beam.
    pub(crate) fn step(
        &mut self,
        mode: Option<&str>,
        beamable: bool,
        event: &Event,
        out: &mut Vec<BeamGroup>,
    ) {
        if !beamable {
            self.flush(out);
            return;
        }
        match mode {
            Some("begin") => {
                self.flush(out);
                self.start(event, true);
            }
            Some("mid" | "end" | "begin16" | "begin32") => {
                self.join(event);
                if mode == Some("end") {
                    self.flush(out);
                }
            }
            Some("no") => self.flush(out),
            None if event.kind == EventKind::Rest => self.flush(out),
            _ => {
                self.flush(out);
                if event.kind != EventKind::Rest {
                    self.start(event, false);
                }
            }
        }
    }

    pub(crate) fn flush(&mut self, out: &mut Vec<BeamGroup>) {
        let run = std::mem::take(self);
        let Some(location) = run.location else {
            return;
        };
        if run.explicit && run.starts.len() >= 2 {
            out.push(BeamGroup {
                staff: location.staff.unwrap_or(1),
                voice: location.voice.clone().unwrap_or_else(|| "1".to_owned()),
                starts: run.starts,
                in_tuplet: run.in_tuplet,
                location,
            });
        }
    }
}
