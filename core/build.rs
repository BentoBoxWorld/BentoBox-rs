//! Packs the folders built into the plugin. See `bentobox_embed`.

fn main() {
    bentobox_embed::pack("locales");
    bentobox_embed::pack("locales-rs");
}
