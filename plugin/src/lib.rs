//! The plugin binary: picks the game modes and addons compiled in and hands them to the
//! adapter. Each is a cargo feature; an addon is added to the tuple below.

#[cfg(all(feature = "oneblock", feature = "level"))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<(bentobox_level::Level,)>);

#[cfg(all(feature = "oneblock", not(feature = "level")))]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlock);

#[cfg(not(feature = "oneblock"))]
compile_error!("enable at least one game mode feature, e.g. `oneblock`");
