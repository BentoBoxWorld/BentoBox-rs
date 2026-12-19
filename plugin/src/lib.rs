//! The plugin binary: picks the game modes and addons compiled in and hands them to the
//! adapter. Each is a cargo feature, and the default build has them all. An addon whose
//! feature is off leaves its place in the tuple to `NoAddon`, which does nothing.

#[cfg(feature = "level")]
type Level = bentobox_level::Level;
#[cfg(not(feature = "level"))]
type Level = bentobox_core::NoAddon;

#[cfg(feature = "warps")]
type Warps = bentobox_warps::Warps;
#[cfg(not(feature = "warps"))]
type Warps = bentobox_core::NoAddon;

#[cfg(feature = "challenges")]
type Challenges = bentobox_challenges::Challenges;
#[cfg(not(feature = "challenges"))]
type Challenges = bentobox_core::NoAddon;

#[cfg(feature = "oneblock")]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<(Level, Warps, Challenges)>);

#[cfg(not(feature = "oneblock"))]
compile_error!("enable at least one game mode feature, e.g. `oneblock`");
