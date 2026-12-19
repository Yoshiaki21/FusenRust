//! TLS の設定。
//!
//! - デスクトップ: reqwest の既定（rustls ＋ OS の証明書の検証）。WebSocket は OS の証明書ストア
//! - Android: OS の証明書ストアを rustls から直接読めない（rustls-platform-verifier は JNI の初期化が要る）ので、
//!   webpki-roots（Mozilla のルート証明書）で検証する。本番は公開の証明書（Let's Encrypt）なので十分。
//!   WebSocket は tokio-tungstenite の `rustls-tls-webpki-roots` で同じルート証明書を使う（Cargo.toml で切り替え）

use fusen_core::Result;

#[cfg(not(target_os = "android"))]
pub(crate) fn configure(builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder> {
    Ok(builder)
}

#[cfg(target_os = "android")]
pub(crate) fn configure(builder: reqwest::ClientBuilder) -> Result<reqwest::ClientBuilder> {
    use std::sync::Arc;

    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| fusen_core::CoreError::Transport(format!("TLS の設定を作れません: {e}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(builder.tls_backend_preconfigured(config))
}
