// SPDX-License-Identifier: MIT
//! Table component records.
//!
//! P1 keeps the component *data* the table graph needs (identity, visuals,
//! collision fields and edges); the behavioral `Message`/`Collision` ports
//! of the reference `T*` classes arrive in P2 on top of these records.

/// Component class identifiers, matching the reference's most-derived-first
/// `dynamic_cast` chain used by the table dump (`ComponentTypeId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind {
    Ball,
    Flipper,
    Plunger,
    Drain,
    Demo,
    FlagSpinner,
    Gate,
    Hole,
    Kickback,
    Kickout,
    Bumper,
    Blocker,
    Sink,
    Oneway,
    SoloTarget,
    PopupTarget,
    Tripwire,
    LightRollover,
    Rollover,
    Wall,
    Ramp,
    TableLayer,
    LightBargraph,
    LightGroup,
    ComponentGroup,
    Light,
    TextBox,
    Timer,
    Sound,
    PinballTable,
    PinballComponent,
}

impl ComponentKind {
    /// Stable C++ class name used in the dump and trace headers.
    pub fn as_str(self) -> &'static str {
        match self {
            ComponentKind::Ball => "TBall",
            ComponentKind::Flipper => "TFlipper",
            ComponentKind::Plunger => "TPlunger",
            ComponentKind::Drain => "TDrain",
            ComponentKind::Demo => "TDemo",
            ComponentKind::FlagSpinner => "TFlagSpinner",
            ComponentKind::Gate => "TGate",
            ComponentKind::Hole => "THole",
            ComponentKind::Kickback => "TKickback",
            ComponentKind::Kickout => "TKickout",
            ComponentKind::Bumper => "TBumper",
            ComponentKind::Blocker => "TBlocker",
            ComponentKind::Sink => "TSink",
            ComponentKind::Oneway => "TOneway",
            ComponentKind::SoloTarget => "TSoloTarget",
            ComponentKind::PopupTarget => "TPopupTarget",
            ComponentKind::Tripwire => "TTripwire",
            ComponentKind::LightRollover => "TLightRollover",
            ComponentKind::Rollover => "TRollover",
            ComponentKind::Wall => "TWall",
            ComponentKind::Ramp => "TRamp",
            ComponentKind::TableLayer => "TTableLayer",
            ComponentKind::LightBargraph => "TLightBargraph",
            ComponentKind::LightGroup => "TLightGroup",
            ComponentKind::ComponentGroup => "TComponentGroup",
            ComponentKind::Light => "TLight",
            ComponentKind::TextBox => "TTextBox",
            ComponentKind::Timer => "TTimer",
            ComponentKind::Sound => "TSound",
            ComponentKind::PinballTable => "TPinballTable",
            ComponentKind::PinballComponent => "TPinballComponent",
        }
    }

    /// True for `TCollisionComponent` subclasses (the dump prints their
    /// elasticity/smoothness/boost/threshold and edge list).
    pub fn is_collision_component(self) -> bool {
        matches!(
            self,
            ComponentKind::Ball
                | ComponentKind::Flipper
                | ComponentKind::Plunger
                | ComponentKind::Drain
                | ComponentKind::Demo
                | ComponentKind::FlagSpinner
                | ComponentKind::Gate
                | ComponentKind::Hole
                | ComponentKind::Kickback
                | ComponentKind::Kickout
                | ComponentKind::Bumper
                | ComponentKind::Blocker
                | ComponentKind::Sink
                | ComponentKind::Oneway
                | ComponentKind::SoloTarget
                | ComponentKind::PopupTarget
                | ComponentKind::Tripwire
                | ComponentKind::LightRollover
                | ComponentKind::Rollover
                | ComponentKind::Wall
                | ComponentKind::Ramp
                | ComponentKind::TableLayer
        )
    }
}
