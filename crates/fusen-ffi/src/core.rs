//! 付箋のデータ（fusen-core の Store）と同期サービスを持つ窓口

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    /// サーバーの URL とトークンが設定されているか（完全削除で未送信の版を許すかの判断に使う）
    configured: AtomicBool,
    /// 添付 1 ファイルの上限（設定画面で変える）
    pub(crate) max_attachment_bytes: AtomicU64,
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
                last_synced_ms: None,
                last_error: None,
            })),
            configured: AtomicBool::new(false),
            max_attachment_bytes: AtomicU64::new(fusen_core::DEFAULT_MAX_ATTACHMENT_BYTES),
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

    /// 同期を始める（動いていれば接続先を変える）。URL かトークンが空なら止める。
    /// `prefetch` が false なら画像を先に取得しない（モバイル回線のとき。開いたときに取得する）
    pub fn start_sync(
        &self,
        url: String,
        token: String,
        prefetch: bool,
        listener: Arc<dyn SyncListener>,
    ) {
        let config = server_config(&url, &token);
        self.configured.store(config.is_some(), Ordering::Relaxed);
        let mut sync = self.sync.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = sync.take() {
            old.shutdown();
        }
        let (tx, rx) = async_channel::unbounded();
        forward_events(rx, listener, self.status.clone());
        *sync = Some(SyncService::start(
            self.store.clone(),
            config,
            if prefetch { PREFETCH_MAX_BYTES } else { 0 },
            tx,
        ));
    }

    /// 1 回だけ同期する（バックグラウンドの定期実行。WebSocket はつながず、終わるまで戻らない）。
    /// 変わった付箋の数を返す
    pub fn sync_once(&self, url: String, token: String, prefetch: bool) -> Result<u32, FfiError> {
        let Some(cfg) = server_config(&url, &token) else {
            return Ok(0);
        };
        self.configured.store(true, Ordering::Relaxed);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| FfiError::Other(e.to_string()))?;
        let max = if prefetch { PREFETCH_MAX_BYTES } else { 0 };
        let result = rt.block_on(fusen_client::sync_once(&self.store, &cfg, max));
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        status.pending = self.store.outbox_len().unwrap_or(0) as u32;
        match result {
            Ok(n) => {
                status.last_synced_ms = Some(chrono::Utc::now().timestamp_millis());
                Ok(n as u32)
            }
            Err(e) => {
                status.last_error = Some(e.clone());
                Err(FfiError::Network(e))
            }
        }
    }

    /// 添付 1 ファイルの上限（MB）。0 なら既定の上限
    pub fn set_max_attachment_mb(&self, mb: u64) {
        let bytes = if mb == 0 {
            fusen_core::DEFAULT_MAX_ATTACHMENT_BYTES
        } else {
            mb.saturating_mul(1024 * 1024)
        };
        self.max_attachment_bytes.store(bytes, Ordering::Relaxed);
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

impl FusenCore {
    pub(crate) fn sync_configured(&self) -> bool {
        self.configured.load(Ordering::Relaxed)
    }
}

/// URL とトークンがそろっていれば接続先
fn server_config(url: &str, token: &str) -> Option<ServerConfig> {
    (!url.trim().is_empty() && !token.trim().is_empty()).then(|| ServerConfig {
        url: url.trim().to_string(),
        token: token.trim().to_string(),
    })
}

impl Drop for FusenCore {
    fn drop(&mut self) {
        self.stop_sync();
    }
}
