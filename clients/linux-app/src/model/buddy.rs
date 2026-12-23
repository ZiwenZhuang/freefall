//! `BuddyState` (`Theme.swift:113-148`).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BuddyState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Working,
    Waiting,
    Paused,
    Error,
    Done,
}

impl BuddyState {
    pub const ALL: [BuddyState; 8] = [
        BuddyState::Idle,
        BuddyState::Listening,
        BuddyState::Thinking,
        BuddyState::Working,
        BuddyState::Waiting,
        BuddyState::Paused,
        BuddyState::Error,
        BuddyState::Done,
    ];

    /// From a protocol label (`computer.label.updated`).
    pub fn from_label(label: &str) -> Self {
        match label {
            "Listening" => Self::Listening,
            "Thinking" => Self::Thinking,
            "Working" => Self::Working,
            "Paused" => Self::Paused,
            "Waiting for you" => Self::Waiting,
            _ => Self::Idle,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Idle => "",
            Self::Listening => "Listening",
            Self::Thinking => "Thinking",
            Self::Working => "Working",
            Self::Waiting => "Waiting for you",
            Self::Paused => "Paused",
            Self::Error => "Error",
            Self::Done => "Done",
        }
    }

    /// Canopy states share the idle gradient (crossfade target).
    pub fn uses_canopy(self) -> bool {
        matches!(self, Self::Idle | Self::Listening | Self::Thinking | Self::Working | Self::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_map_to_buddy_states() {
        assert_eq!(BuddyState::from_label("Listening"), BuddyState::Listening);
        assert_eq!(BuddyState::from_label("Thinking"), BuddyState::Thinking);
        assert_eq!(BuddyState::from_label("Working"), BuddyState::Working);
        assert_eq!(BuddyState::from_label("Paused"), BuddyState::Paused);
        assert_eq!(BuddyState::from_label("Waiting for you"), BuddyState::Waiting);
        assert_eq!(BuddyState::from_label("Idle"), BuddyState::Idle);
        assert_eq!(BuddyState::from_label("whatever"), BuddyState::Idle);
        assert_eq!(BuddyState::Waiting.word(), "Waiting for you");
        assert_eq!(BuddyState::Idle.word(), "");
    }
}
