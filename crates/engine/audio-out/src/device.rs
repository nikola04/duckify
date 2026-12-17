//! Interna apstrakcija uređaja: pravi backend je cpal, a testovi koriste `FakeDevice`.

use crate::ring::RenderHandle;
use duckify_domain::{AudioFormat, OutputError};
use std::sync::Arc;

/// Kako stream javlja grešku (zove se iz niti backend-a).
pub(crate) type ErrorSink = Arc<dyn Fn(OutputError) + Send + Sync>;

/// Izvor uređaja (cpal host ili lažni uređaj u testovima).
pub(crate) trait Backend: Send + 'static {
    /// Imena dostupnih izlaznih uređaja.
    fn devices(&self) -> Result<Vec<String>, OutputError>;
    /// Ime trenutno podrazumevanog uređaja.
    fn default_device(&self) -> Option<String>;
    /// Otvara (još nepokrenut) stream na uređaju `name` (`None` = podrazumevani).
    /// Callback streama poziva `render.render(...)`.
    fn open(
        &self,
        name: Option<&str>,
        render: RenderHandle,
        on_error: ErrorSink,
    ) -> Result<Box<dyn OpenStream>, OutputError>;
}

/// Otvoren stream; zatvara se kad se drop-uje. Živi samo u kontrolnoj niti
/// (cpal `Stream` nije `Send`).
pub(crate) trait OpenStream {
    fn name(&self) -> Option<String>;
    /// Format uređaja (sample rate i broj kanala na izlazu).
    fn format(&self) -> AudioFormat;
    /// Pokreće callback.
    fn play(&mut self) -> Result<(), OutputError>;
}
