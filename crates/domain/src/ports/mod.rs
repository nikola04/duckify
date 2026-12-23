//! Portovi (Interface Segregation): mali traitovi koje implementiraju adapteri.
//!
//! Sinhroni portovi (zvuk) se koriste iz običnih niti. Async portovi vraćaju
//! `impl Future + Send`, pa implementacija može da piše običan `async fn`, a
//! pozivalac može da ih pokrene u `tokio::spawn`. Takvi traitovi se koriste preko
//! generika (dekoratori, servisi), ne kao `dyn`.

pub mod auth;
pub mod catalog;
pub mod library;
pub mod output;
pub mod playback;
pub mod recommendations;
pub mod remote;
pub mod storage;
pub mod system;

pub use auth::*;
pub use catalog::*;
pub use library::*;
pub use output::*;
pub use playback::*;
pub use recommendations::*;
pub use remote::*;
pub use storage::*;
pub use system::*;
