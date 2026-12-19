use std::fmt;

macro_rules! string_id {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_string())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_id!(OutputId);
string_id!(WindowId);
string_id!(WorkspaceId);
string_id!(AppId);
string_id!(SharingId);
string_id!(VolumeId);
string_id!(DesktopItemId);
string_id!(SettingsSubpanelId);
string_id!(AudioDeviceId);
string_id!(MediaPlayerId);
string_id!(ControlId);

/// Opaque login instance and generation. Never derived from a UID or seat.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoginRef {
    pub id: String,
    pub generation: u64,
}

impl LoginRef {
    pub fn new(id: impl Into<String>, generation: u64) -> Self {
        Self {
            id: id.into(),
            generation,
        }
    }
}

/// Opaque seat and binding generation. Never shown as taskbar identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SeatRef {
    pub id: String,
    pub generation: u64,
}

impl SeatRef {
    pub fn new(id: impl Into<String>, generation: u64) -> Self {
        Self {
            id: id.into(),
            generation,
        }
    }
}

/// Reference to a compositor view generation. Old generations never target
/// new facts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViewRef {
    pub generation: u64,
    pub revision: u64,
}

impl ViewRef {
    pub fn new(generation: u64, revision: u64) -> Self {
        Self {
            generation,
            revision,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowRef {
    pub window_id: WindowId,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceRef {
    pub workspace_id: WorkspaceId,
    pub generation: u64,
}
