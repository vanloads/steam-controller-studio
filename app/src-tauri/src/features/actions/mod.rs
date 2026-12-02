//! Advanced button actions: the data model saved in `bindings.json` (version 2) and the
//! deterministic engine that turns physical button states plus time into held outputs.
//!
//! A button binding has *activators*. Each activator says **when** it fires (`on`: press,
//! release, long press, double tap), **how** its outputs behave (`style`: held, toggled,
//! turbo, latched to a layer) and **what** it produces (`outputs`, up to 4 at once, and/or a timed `macro`).
//! Chords bind 2 or 3 buttons pressed together. Layers are just outputs (`Layer:N`):
//! while one is held or toggled on, bindings saved on that layer replace the base ones.
//!
//! Output ids are strings: controller buttons for the virtual pad (`"X"`, `"Lb"`),
//! `Key:<KeyboardEvent.code>`, `Mouse:<Left|Right|Middle|Back|Forward|WheelUp|WheelDown>`,
//! `Layer:<1..=3>`, `Profile:<1..=4>`, `Sound:<snippet id>` (a saved haptic-audio snippet
//! played on the grip motors once, each time the activator fires; see `features/snippets.rs`),
//! `Jingle:<id>` (a trackpad jingle, `features/jingles.rs`) and the OS shortcuts `Sys:<name>`,
//! `Url:<url>` and `Run:<program>` (`features/shortcuts.rs`).
//!
//! The engine is pure: [`Engine::update`] takes the raw button field and a time in
//! milliseconds, so tests drive it with simulated timelines.

mod engine;
mod model;

pub use engine::*;
pub use model::*;
