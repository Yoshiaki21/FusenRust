//! Android（Kotlin）から UniFFI で使う窓口（`docs/android-spec.md` 6 章）。
//!
//! - Kotlin からはここで公開する API だけを使う。SQLite・版・同期は Rust 側（fusen-core / fusen-client）が持つ
//! - 重い呼び出しがあるので、Kotlin 側では必ず `Dispatchers.IO` から呼ぶ
//! - 同期は fusen-client の同期サービス（専用スレッドの tokio）で動かし、状態とイベントは
//!   [`SyncListener`]（Kotlin が実装する）で知らせる
//! - UniFFI の属性はこのクレートにだけ書く（core の API を FFI の都合で歪めないため）

mod attach;
mod core;
mod edit;
mod error;
mod history;
mod notes;
mod sync;

pub use crate::core::FusenCore;
pub use attach::AttachmentInfo;
pub use edit::{DraftInfo, MdBlock, MdMarker, MdSpan, NoteDetail, SnippetKind, SnippetResult};
pub use error::FfiError;
pub use history::{PurgeResult, RevisionInfo, RevisionKindInfo};
pub use notes::{CardLine, DeviceOverview, DeviceSummary, LineKind, NoteFilter, NoteSummary};
pub use sync::{SyncListener, SyncStateKind, SyncStatusInfo};

uniffi::setup_scaffolding!();

/// ログの出力先を設定する（最初の 1 回だけ有効）。Android では logcat（タグ `fusen`）に出す
#[uniffi::export]
pub fn init_logging() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[cfg(target_os = "android")]
        {
            use tracing_subscriber::prelude::*;
            let _ = tracing_subscriber::registry()
                .with(tracing_subscriber::EnvFilter::new("info"))
                // logcat に色の制御文字が混ざらないよう ANSI を切る
                .with(paranoid_android::layer("fusen").with_ansi(false))
                .try_init();
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(tracing_subscriber::EnvFilter::new("info"))
                .try_init();
        }
        // rustls が使う暗号の実装（WebSocket の TLS が既定の実装を使うため）
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        fusen_client::set_user_agent(concat!("fusen-android/", env!("CARGO_PKG_VERSION")));
    });
}

/// サーバーにつながるか（TLS を含む）・トークンが使えるかを確かめる（設定画面の「接続の確認」）。
/// 成功したらサーバーに登録されている端末の数を返す
#[uniffi::export]
pub fn check_connection(url: String, token: String) -> Result<u32, FfiError> {
    init_logging();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| FfiError::Other(e.to_string()))?;
    let cfg = fusen_client::ServerConfig { url, token };
    rt.block_on(fusen_client::check_connection(&cfg))
        .map(|n| n as u32)
        .map_err(FfiError::Network)
}
