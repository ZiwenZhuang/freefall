//! Input for this milestone: dry run only. Nothing is ever injected.
//!
//! The core never calls `post` in dry-run mode (`Client::run` returns the
//! planned events before reaching the input backend; see the test in
//! `tests/dry_run.rs`). Background and drive modes are refused here until
//! AT-SPI actions and XTest land.

use freefall_client_core::backend::Input;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

/// `input_backend` name of [`DryRunInput`].
pub const DRY_RUN_INPUT: &str = "x11-dryrun";

/// Refuses every post.
#[derive(Debug, Default, Clone, Copy)]
pub struct DryRunInput;

impl Input for DryRunInput {
    fn name(&self) -> &'static str {
        DRY_RUN_INPUT
    }

    fn post(&mut self, events: &[PlannedEvent], mode: Mode, _target: Option<TargetBinding>) -> Result<&'static str, String> {
        // TODO(next milestone): background -> AT-SPI actions on the target;
        // drive -> XTest, refused while the user holds a modifier.
        Err(format!(
            "dry run: {} event(s) not posted; {} mode input is not enabled in this build of the Linux client",
            events.len(),
            mode.as_str()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_every_mode() {
        let mut i = DryRunInput;
        assert_eq!(i.name(), "x11-dryrun");
        for mode in [Mode::Background, Mode::Drive] {
            let e = i.post(&[PlannedEvent::Sleep { ms: 1 }], mode, None).unwrap_err();
            assert!(e.starts_with("dry run:") && e.contains("not posted"), "{e}");
        }
    }
}
