//! Kotlin に渡すエラー（Kotlin では例外 `FfiException` になる）

use fusen_core::CoreError;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FfiError {
    /// 付箋・版・添付などのデータの処理（core のエラー）
    #[error("{0}")]
    Data(String),
    /// サーバーとの通信
    #[error("{0}")]
    Network(String),
    /// 引数の誤り（ID の形式など）
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    Other(String),
}

impl From<CoreError> for FfiError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Transport(m) => Self::Network(m),
            other => Self::Data(other.to_string()),
        }
    }
}
