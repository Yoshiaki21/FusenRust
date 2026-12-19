//! 同期サービスの結合テスト。実際に HTTP で待ち受けるサーバーを立てて確かめる:
//! 貼ってある集合（D-024）を接続時・変更時に送ること、他の端末の変更を `DevicesChanged` で知らせること

use std::sync::Arc;
use std::time::Duration;

use fusen_client::{ServerConfig, SyncEvent, SyncService, SyncState};
use fusen_core::{Placement, Store, color};
use fusen_server::{AppState, Db, db, router};
use uuid::Uuid;

struct TestServer {
    base: String,
    db: Db,
    _dir: tempfile::TempDir,
}

async fn start_server() -> TestServer {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(dir.path()).unwrap();
    let state = AppState::new(db.clone(), dir.path(), 1024 * 1024).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    TestServer {
        base: format!("http://{addr}"),
        db,
        _dir: dir,
    }
}

/// サーバーに保存されている、ある端末の集合
fn server_placed(srv: &TestServer, token_id: &str) -> Vec<Uuid> {
    let other = srv.db.with(|c| db::create_token(c, "probe")).unwrap().0;
    let d = srv.db.with(|c| db::devices(c, &other)).unwrap();
    d.devices
        .into_iter()
        .find(|x| x.device_key == token_id)
        .map(|x| x.placed_note_ids)
        .unwrap_or_default()
}

/// 条件を満たすまで待つ（10 秒で失敗）
async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{what} にならない");
}

/// イベントを待つ
async fn wait_event(rx: &async_channel::Receiver<SyncEvent>, f: impl Fn(&SyncEvent) -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if f(&ev) {
                return;
            }
        }
    })
    .await
    .expect("イベントが届かない");
}

#[tokio::test(flavor = "multi_thread")]
async fn placed_set_is_sent_and_other_devices_are_notified() {
    let srv = start_server().await;
    let (id_a, tok_a) = srv.db.with(|c| db::create_token(c, "a")).unwrap();
    let (_, tok_b) = srv.db.with(|c| db::create_token(c, "b")).unwrap();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let a = Arc::new(Store::open(dir_a.path()).unwrap());
    let b = Arc::new(Store::open(dir_b.path()).unwrap());

    // 接続前に貼っておいた付箋は、接続したときに送られる
    let n1 = a.create_note("1", color::DEFAULT).unwrap().note_id;
    a.ensure_placement(n1, 300.0, 200.0).unwrap();

    let (ev_a, rx_a) = async_channel::unbounded();
    let (ev_b, rx_b) = async_channel::unbounded();
    let cfg = |token: &str| {
        Some(ServerConfig {
            url: srv.base.clone(),
            token: token.to_string(),
        })
    };
    let sa = SyncService::start(a.clone(), cfg(&tok_a), u64::MAX, ev_a);
    let connected =
        |ev: &SyncEvent| matches!(ev, SyncEvent::Status(s) if s.state == SyncState::Connected);
    wait_event(&rx_a, connected).await;
    assert_eq!(server_placed(&srv, &id_a), vec![n1]);

    let sb = SyncService::start(b.clone(), cfg(&tok_b), u64::MAX, ev_b);
    wait_event(&rx_b, connected).await;
    // B は A の集合を取得している
    let devices = b.remote_devices().unwrap();
    let da = devices.iter().find(|d| d.device_name == "a").unwrap();
    assert_eq!(da.device_key, id_a);
    // 付箋自体も同期済みなので数に入る
    assert_eq!(da.placed_count, 1);

    // A で外すと、少し後にまとめて送られ、B に DevicesChanged が届く
    let p = a.placement(n1).unwrap().unwrap();
    a.set_placement(&Placement {
        visible: false,
        ..p
    })
    .unwrap();
    wait_event(&rx_b, |ev| matches!(ev, SyncEvent::DevicesChanged)).await;
    assert!(server_placed(&srv, &id_a).is_empty());
    wait_until("B の写しで A が 0 枚", || {
        b.remote_devices()
            .unwrap()
            .iter()
            .any(|d| d.device_key == id_a && d.placed_count == 0)
    })
    .await;
    assert!(!a.is_placed_dirty().unwrap());

    sa.shutdown();
    sb.shutdown();
}
