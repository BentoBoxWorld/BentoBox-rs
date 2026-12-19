//! The plugin binary: picks the game modes and addons compiled in and hands them to the
//! adapter. Each is a cargo feature. The default build has them all; a build without an
//! addon names the tuple of the ones it wants here.

#[cfg(all(feature = "oneblock", feature = "level", feature = "warps"))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<(bentobox_level::Level, bentobox_warps::Warps)>);

#[cfg(all(feature = "oneblock", feature = "level", not(feature = "warps")))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<(bentobox_level::Level,)>);

#[cfg(all(feature = "oneblock", not(feature = "level"), feature = "warps"))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<(bentobox_warps::Warps,)>);

#[cfg(all(feature = "oneblock", not(feature = "level"), not(feature = "warps")))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlock);

#[cfg(not(feature = "oneblock"))]
compile_error!("enable at least one game mode feature, e.g. `oneblock`");
