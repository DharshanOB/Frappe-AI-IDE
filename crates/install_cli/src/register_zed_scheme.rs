use gpui::{AsyncApp, actions};

actions!(
    cli,
    [
        /// Registers the zed:// URL scheme handler.
        RegisterZedScheme
    ]
);

/// Always fails: `zed://` links belong to the official Zed, which may be installed next to this app.
pub async fn register_zed_scheme(_: &AsyncApp) -> anyhow::Result<()> {
    anyhow::bail!("Benchpress does not take over zed:// links.")
}
