//! The plugin binary: picks the game modes compiled in and hands them to the adapter.

#[cfg(feature = "oneblock")]
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlock);

#[cfg(not(feature = "oneblock"))]
compile_error!("enable at least one game mode feature, e.g. `oneblock`");
