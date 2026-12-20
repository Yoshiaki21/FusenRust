//! 同期の状態とイベントを Kotlin に知らせる

use fusen_client::{SyncEvent, SyncState, SyncStatus};

/// 同期のイベントを受け取る（Kotlin が実装する）。
/// 同期の専用スレッドとは別の、知らせるためのスレッドから呼ぶ。UI の更新は Kotlin 側でメインスレッドに移す
#[uniffi::export(foreign)]
pub trait SyncListener: Send + Sync {
    /// 接続の状態・未送信の件数が変わった
    fn on_status(&self, status: SyncStatusInfo);
    /// 付箋が変わった（他の端末からの変更の取り込み・送信で番号が確定した付箋）。`new_notes` はこの端末で初めて見る付箋
    fn on_notes_changed(&self, changed: Vec<String>, new_notes: Vec<String>);
    /// 全端末の貼ってある集合が変わった（D-024）
    fn on_devices_changed(&self);
    /// 添付の実体を取得した（画像を描き直す）
    fn on_blobs_fetched(&self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SyncStateKind {
    /// サーバーの URL・トークンが設定されていない
    NotConfigured,
    Connecting,
    Connected,
    /// つながらない（理由は `message`）。間隔を空けて再接続する
    Offline,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncStatusInfo {
    pub state: SyncStateKind,
    /// オフラインの理由
    pub message: Option<String>,
    /// 未送信の版の数
    pub pending: u32,
    /// 最後に同期できた時刻（エポックからのミリ秒）
    pub last_synced_ms: Option<i64>,
    /// 最後のエラー（つながった後も残す）
    pub last_error: Option<String>,
}

impl SyncStatusInfo {
    /// 同期サービスの状態を反映する（最後の同期の時刻・最後のエラーは前の値を引き継ぐ）
    fn update(&mut self, s: &SyncStatus) {
        let (state, message) = match &s.state {
            SyncState::NotConfigured => (SyncStateKind::NotConfigured, None),
            SyncState::Connecting => (SyncStateKind::Connecting, None),
            SyncState::Connected => (SyncStateKind::Connected, None),
            SyncState::Offline(m) => (SyncStateKind::Offline, Some(m.clone())),
        };
        if state == SyncStateKind::Connected {
            self.last_synced_ms = Some(chrono::Utc::now().timestamp_millis());
        }
        if let Some(m) = &message {
            self.last_error = Some(m.clone());
        }
        self.state = state;
        self.message = message;
        self.pending = s.pending as u32;
    }
}

/// 同期サービスのイベントを Kotlin に渡し続ける（同期サービスが止まってチャンネルが閉じたら終わる）
pub(crate) fn forward_events(
    rx: async_channel::Receiver<SyncEvent>,
    listener: std::sync::Arc<dyn SyncListener>,
    last_status: std::sync::Arc<std::sync::Mutex<SyncStatusInfo>>,
) {
    let spawned = std::thread::Builder::new()
        .name("fusen-sync-events".into())
        .spawn(move || {
            while let Ok(ev) = rx.recv_blocking() {
                match ev {
                    SyncEvent::Status(s) => {
                        let info = {
                            let mut last = last_status.lock().unwrap_or_else(|e| e.into_inner());
                            last.update(&s);
                            last.clone()
                        };
                        listener.on_status(info);
                    }
                    SyncEvent::RemoteChanges { changed, new } => listener.on_notes_changed(
                        changed.iter().map(ToString::to_string).collect(),
                        new.iter().map(ToString::to_string).collect(),
                    ),
                    SyncEvent::DevicesChanged => listener.on_devices_changed(),
                    SyncEvent::BlobsFetched => listener.on_blobs_fetched(),
                }
            }
        });
    if let Err(e) = spawned {
        tracing::error!("同期のイベントを知らせるスレッドを作れません: {e}");
    }
}
