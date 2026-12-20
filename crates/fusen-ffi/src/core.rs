//! 付箋のデータ（fusen-core の Store）と同期サービスを持つ窓口

use std::sync::{Arc, Mutex};

use fusen_client::{ServerConfig, SyncService};
use fusen_core::Store;

use crate::error::FfiError;
use crate::sync::{SyncListener, SyncStateKind, SyncStatusInfo, forward_events};

/// 添付の実体を先に取得する画像の上限（1 枚。大きすぎる画像はモバイル回線で先読みしない）
const PREFETCH_MAX_BYTES: u64 = 50 * 1024 * 1024;

/// アプリ全体で 1 つ持つ
#[derive(uniffi::Object)]
pub struct FusenCore {
    pub(crate) store: Arc<Store>,
    pub(crate) sync: Mutex<Option<SyncService>>,
    status: Arc<Mutex<SyncStatusInfo>>,
}

#[uniffi::export]
impl FusenCore {
    /// データの場所（`fusen.db` と `blobs/`）を開く。なければ作る
    #[uniffi::constructor]
    pub fn open(data_dir: String) -> Result<Arc<Self>, FfiError> {
        crate::init_logging();
        let store = Store::open(&data_dir)?;
        tracing::info!(
            "データを開きました: {data_dir}（端末 ID {}）",
            store.device_id()
        );
        Ok(Arc::new(Self {
            store: Arc::new(store),
            sync: Mutex::new(None),
            status: Arc::new(Mutex::new(SyncStatusInfo {
                state: SyncStateKind::NotConfigured,
                message: None,
                pending: 0,
            })),
        }))
    }

    /// この端末の ID（版の device_id）
    pub fn device_id(&self) -> String {
        self.store.device_id().to_string()
    }

    /// ごみ箱にない付箋の数
    pub fn note_count(&self) -> Result<u32, FfiError> {
        Ok(self.store.list_notes()?.len() as u32)
    }

    /// 同期を始める（動いていれば接続先を変える）。URL かトークンが空なら止める
    pub fn start_sync(&self, url: String, token: String, listener: Arc<dyn SyncListener>) {
        let config = (!url.trim().is_empty() && !token.trim().is_empty()).then(|| ServerConfig {
            url: url.trim().to_string(),
            token: token.trim().to_string(),
        });
        let mut sync = self.sync.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = sync.take() {
            old.shutdown();
        }
        let (tx, rx) = async_channel::unbounded();
        forward_events(rx, listener, self.status.clone());
        *sync = Some(SyncService::start(
            self.store.clone(),
            config,
            PREFETCH_MAX_BYTES,
            tx,
        ));
    }

    /// 同期を止める（アプリがバックグラウンドに回ったとき）
    pub fn stop_sync(&self) {
        if let Some(s) = self.sync.lock().unwrap_or_else(|e| e.into_inner()).take() {
            s.shutdown();
        }
    }

    /// 今すぐ同期する（下に引っ張ったとき・付箋を変更したとき）
    pub fn sync_now(&self) {
        if let Some(s) = self.sync.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            s.kick();
        }
    }

    /// 最後に知らせた同期の状態
    pub fn sync_status(&self) -> SyncStatusInfo {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Drop for FusenCore {
    fn drop(&mut self) {
        self.stop_sync();
    }
}
