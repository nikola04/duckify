//! HTTP clients for the login; the session makes its own from the same proxy.

/// `proxy`: see [`crate::LibrespotConfig::proxy`].
pub(crate) fn client(proxy: Option<&str>) -> reqwest::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder();
    if let Some(proxy) = proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    builder.build()
}

/// The same for the `oauth2` crate, which has an older `reqwest`.
pub(crate) fn oauth_client(
    proxy: Option<&str>,
) -> oauth2::reqwest::Result<oauth2::reqwest::Client> {
    let mut builder = oauth2::reqwest::Client::builder()
        .timeout(crate::browser::REQUEST_TIMEOUT)
        .redirect(oauth2::reqwest::redirect::Policy::none());
    if let Some(proxy) = proxy {
        builder = builder.proxy(oauth2::reqwest::Proxy::all(proxy)?);
    }
    builder.build()
}
