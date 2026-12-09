// SPDX-License-Identifier: MIT
//! Table components (flippers, bumpers, kickers, targets, ...).
//!
//! P2 ports the `TPinballComponent` family from the reference here — one
//! module per component family, all driven by the table and the rules
//! engine. This placeholder only names the kinds so later phases have a
//! fixed vocabulary.

/// Which component a placeholder instance stands for. The full set of ~38
/// component types from the reference arrives in P2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind {
    Flipper,
    Bumper,
    Plunger,
    TLightGroup,
    TWall,
}
