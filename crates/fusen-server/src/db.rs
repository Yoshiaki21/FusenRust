//! サーバー側の SQLite。
//!
//! - 版は追記のみ。順序は受付番号 `server_seq`（全付箋で通し番号）で決める（後勝ち）
//! - 受付番号は `meta.last_server_seq` で採番し、版を消しても使い回さない（D-015）
//! - 受け取った版の `base_rev` が最新版と違えば `conflict = 1`（docs/spec.md 4.3）
//! - 同じ `op_id` の版は 1 度だけ受け付け、2 回目以降は前回と同じ応答を返す（冪等。docs/decisions.md D-004）
//! - トークンはハッシュ（SHA-256）だけを保存する
//! - 完全削除: 有効なトークン全部から票が届いた付箋は、版・添付を消して墓標だけ残す（D-014）
//!
//! rusqlite は同期 API なので、[`Db::call`] で tokio のブロッキング用スレッドに渡して使う。

use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, SecondsFormat, Utc};
use fusen_proto::{
    AttachmentMeta, ChangesResponse, DeviceInfo, DevicesResponse, NoteHistoryResponse,
    PurgeResponse, PurgeState, PushRevisionRequest, PushRevisionResponse, Revision,
};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;

const MIGRATIONS: &[&str] = &[
    // v1: 初期スキーマ
    r#"
CREATE TABLE notes (
  note_id      TEXT PRIMARY KEY,
  latest_rev   INTEGER NOT NULL,
  deleted      INTEGER NOT NULL DEFAULT 0,
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL
);

CREATE TABLE revisions (
  note_id      TEXT NOT NULL,
  rev          INTEGER NOT NULL,
  server_seq   INTEGER NOT NULL UNIQUE,
  op_id        TEXT NOT NULL UNIQUE,
  device_id    TEXT NOT NULL,
  edited_at    TEXT NOT NULL,
  kind         TEXT NOT NULL,
  content      TEXT NOT NULL,
  color        TEXT NOT NULL,
  attachments  TEXT NOT NULL,
  deleted      INTEGER NOT NULL,
  base_rev     INTEGER,
  conflict     INTEGER NOT NULL DEFAULT 0,
  received_at  TEXT NOT NULL,
  token_id     TEXT,
  PRIMARY KEY (note_id, rev)
);

CREATE TABLE attachments (
  attachment_id TEXT PRIMARY KEY,
  note_id       TEXT NOT NULL,
  sha256        TEXT NOT NULL,
  file_name     TEXT NOT NULL,
  mime          TEXT NOT NULL,
  size          INTEGER NOT NULL,
  created_at    TEXT NOT NULL
);

CREATE TABLE tokens (
  token_id     TEXT PRIMARY KEY,
  device_name  TEXT NOT NULL,
  token_hash   TEXT NOT NULL UNIQUE,
  created_at   TEXT NOT NULL,
  last_used_at TEXT,
  revoked_at   TEXT
);
"#,
    // v2: 付箋のタイトル（docs/decisions.md D-013）
    r#"
ALTER TABLE revisions ADD COLUMN title TEXT NOT NULL DEFAULT '';
"#,
    // v3: 完全削除の票と墓標（docs/decisions.md D-014）
    r#"
CREATE TABLE purge_votes (
  note_id   TEXT NOT NULL,
  token_id  TEXT NOT NULL,
  voted_at  TEXT NOT NULL,
  PRIMARY KEY (note_id, token_id)
);

CREATE TABLE purged_notes (
  note_id   TEXT PRIMARY KEY,
  purged_at TEXT NOT NULL
);
"#,
    // v4: 受付番号の採番（docs/decisions.md D-015）。MAX(server_seq) + 1 だと、完全削除で最大の番号の版を
    // 消したときに配り済みの番号を使い回してしまうため
    r#"
CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);
INSERT INTO meta (key, value)
  SELECT 'last_server_seq', COALESCE(MAX(server_seq), 0) FROM revisions;
"#,
    // v5: 端末（トークン）ごとの貼ってある集合（docs/decisions.md D-024）。
    // 集合が空でも「送ったことがある」と分かるよう、更新日時は別のテーブルに置く
    r#"
CREATE TABLE placed_sets (
  token_id  TEXT NOT NULL,
  note_id   TEXT NOT NULL,
  PRIMARY KEY (token_id, note_id)
);

CREATE TABLE placed_set_meta (
  token_id    TEXT PRIMARY KEY,
  updated_at  TEXT NOT NULL
);
"#,
];

/// SQLite の接続（全リクエストで共有。書き込みは 1 つずつ）
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    /// `<data_dir>/fusen.db` を開く（なければ作る）
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let mut conn = Connection::open(data_dir.join("fusen.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// 同期の処理を tokio のブロッキング用スレッドで実行する
    pub async fn call<R, F>(&self, f: F) -> Result<R, ApiError>
    where
        F: FnOnce(&mut Connection) -> Result<R, ApiError> + Send + 'static,
        R: Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard)
        })
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("内部の処理が中断しました: {e}")))?
    }

    /// ブロッキングのまま使う（トークン管理のコマンドなど、非同期でない場所から）
    pub fn with<R>(&self, f: impl FnOnce(&mut Connection) -> R) -> R {
        let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}

fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let version = i as i64 + 1;
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!("DB をバージョン {version} に更新しました");
    }
    Ok(())
}

pub(crate) fn fmt_time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

// ----------------------------------------------------------------------
// 版
// ----------------------------------------------------------------------

/// 版を受け付ける。
///
/// `blob_exists` は添付の実体がサーバーにあるかを調べる関数（実体のない添付を参照する版は受け付けない）。
pub fn push_revision(
    conn: &mut Connection,
    note_id: Uuid,
    req: &PushRevisionRequest,
    token_id: &str,
    blob_exists: impl Fn(&str) -> bool,
) -> Result<(PushRevisionResponse, bool), ApiError> {
    let tx = conn.transaction()?;

    // 同じ操作の再送: 前回の応答を返す（新しい版は作らない）
    let existing: Option<(String, i64, i64, bool)> = tx
        .query_row(
            "SELECT note_id, rev, server_seq, conflict FROM revisions WHERE op_id = ?1",
            [req.op_id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if let Some((nid, rev, server_seq, conflict)) = existing {
        if nid != note_id.to_string() {
            return Err(ApiError::Conflict(format!(
                "op_id {} は別の付箋で使われています",
                req.op_id
            )));
        }
        return Ok((
            PushRevisionResponse {
                rev,
                server_seq,
                conflict,
            },
            false,
        ));
    }

    // 完全に削除した付箋には版を追加しない
    let purged: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM purged_notes WHERE note_id = ?1)",
        [note_id.to_string()],
        |r| r.get(0),
    )?;
    if purged {
        return Err(ApiError::Gone(format!(
            "付箋 {note_id} は完全に削除されています"
        )));
    }

    // 版が参照する添付は、メタデータと実体が先に届いていなければならない
    for id in &req.attachments {
        let sha: Option<String> = tx
            .query_row(
                "SELECT sha256 FROM attachments WHERE attachment_id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        match sha {
            None => {
                return Err(ApiError::UnprocessableEntity(format!(
                    "添付 {id} のメタデータが登録されていません"
                )));
            }
            Some(sha) if !blob_exists(&sha) => {
                return Err(ApiError::UnprocessableEntity(format!(
                    "添付 {id} の実体（{sha}）がありません"
                )));
            }
            Some(_) => {}
        }
    }

    let latest: Option<i64> = tx
        .query_row(
            "SELECT latest_rev FROM notes WHERE note_id = ?1",
            [note_id.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    let rev = latest.unwrap_or(0) + 1;
    // 編集を始めたときの版が最新でなければ競合（後勝ちで受け付けるが印を付ける）
    let conflict = latest.is_some() && req.base_rev != latest;
    let server_seq = last_server_seq(&tx)? + 1;
    tx.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'last_server_seq'",
        [server_seq],
    )?;
    let edited_at = fmt_time(req.edited_at);
    tx.execute(
        "INSERT INTO revisions (note_id, rev, server_seq, op_id, device_id, edited_at, kind, content,
           color, attachments, deleted, base_rev, conflict, received_at, token_id, title)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            note_id.to_string(),
            rev,
            server_seq,
            req.op_id.to_string(),
            req.device_id.to_string(),
            edited_at,
            req.kind.as_str(),
            req.content,
            req.color,
            serde_json::to_string(&req.attachments)
                .map_err(|e| ApiError::Internal(e.into()))?,
            req.deleted,
            req.base_rev,
            conflict,
            fmt_time(Utc::now()),
            token_id,
            req.title,
        ],
    )?;
    tx.execute(
        "INSERT INTO notes (note_id, latest_rev, deleted, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(note_id) DO UPDATE SET
           latest_rev = excluded.latest_rev, deleted = excluded.deleted, updated_at = excluded.updated_at",
        params![note_id.to_string(), rev, req.deleted, edited_at],
    )?;
    // 新しい版が来たら完全削除の票は数え直す（復元された・別の端末がまた変えた）
    tx.execute(
        "DELETE FROM purge_votes WHERE note_id = ?1",
        [note_id.to_string()],
    )?;
    tx.commit()?;
    Ok((
        PushRevisionResponse {
            rev,
            server_seq,
            conflict,
        },
        true,
    ))
}

const REV_COLS: &str = "note_id, rev, server_seq, op_id, device_id, edited_at, kind, content, \
                        color, attachments, deleted, base_rev, conflict, title";

/// 指定の受付番号より後の版（最大 `limit` 件）と、それらが参照する添付のメタデータ
pub fn changes(conn: &Connection, since: i64, limit: u32) -> Result<ChangesResponse, ApiError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REV_COLS} FROM revisions WHERE server_seq > ?1 ORDER BY server_seq LIMIT ?2"
    ))?;
    let mut revisions: Vec<Revision> = stmt
        .query_map(params![since, limit as i64 + 1], row_to_revision)?
        .collect::<rusqlite::Result<_>>()?;
    let has_more = revisions.len() > limit as usize;
    revisions.truncate(limit as usize);

    let mut ids: Vec<Uuid> = Vec::new();
    for r in &revisions {
        for a in &r.attachments {
            if !ids.contains(a) {
                ids.push(*a);
            }
        }
    }
    let mut attachments = Vec::new();
    for id in ids {
        if let Some(m) = attachment(conn, id)? {
            attachments.push(m);
        }
    }
    let last_server_seq = revisions.last().and_then(|r| r.server_seq).unwrap_or(since);
    Ok(ChangesResponse {
        revisions,
        attachments,
        last_server_seq,
        has_more,
        max_server_seq: Some(self::last_server_seq(conn)?),
    })
}

/// 今までに配った最大の受付番号
fn last_server_seq(conn: &Connection) -> Result<i64, ApiError> {
    Ok(conn.query_row(
        "SELECT value FROM meta WHERE key = 'last_server_seq'",
        [],
        |r| r.get(0),
    )?)
}

/// 付箋の全版（版番号の順）と、それらが参照する添付のメタデータ
pub fn note_history(conn: &Connection, note_id: Uuid) -> Result<NoteHistoryResponse, ApiError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REV_COLS} FROM revisions WHERE note_id = ?1 ORDER BY rev"
    ))?;
    let revisions: Vec<Revision> = stmt
        .query_map([note_id.to_string()], row_to_revision)?
        .collect::<rusqlite::Result<_>>()?;
    if revisions.is_empty() {
        return Err(ApiError::NotFound(format!("付箋 {note_id} がありません")));
    }
    let mut ids: Vec<Uuid> = Vec::new();
    for r in &revisions {
        for a in &r.attachments {
            if !ids.contains(a) {
                ids.push(*a);
            }
        }
    }
    let mut attachments = Vec::new();
    for id in ids {
        if let Some(m) = attachment(conn, id)? {
            attachments.push(m);
        }
    }
    Ok(NoteHistoryResponse {
        revisions,
        attachments,
    })
}

// ----------------------------------------------------------------------
// 完全削除（docs/decisions.md D-014）
// ----------------------------------------------------------------------

/// 端末（トークン）から完全削除の票を受け付ける。
///
/// 有効なトークン（無効にしておらず、一度でも使われたもの）全部の票がそろったら、付箋の版・添付の
/// メタデータを消して墓標を残す。戻り値の 2 つ目は、どこからも参照されなくなった blob の sha256
/// （ファイルは呼び出し側が消す）。
pub fn vote_purge(
    conn: &mut Connection,
    note_id: Uuid,
    token_id: &str,
) -> Result<(PurgeResponse, Vec<String>), ApiError> {
    let tx = conn.transaction()?;
    let id = note_id.to_string();
    let purged: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM purged_notes WHERE note_id = ?1)",
        [&id],
        |r| r.get(0),
    )?;
    let deleted: Option<bool> = tx
        .query_row("SELECT deleted FROM notes WHERE note_id = ?1", [&id], |r| {
            r.get(0)
        })
        .optional()?;
    let done = |state| PurgeResponse {
        state,
        remaining: 0,
    };
    let resp = match (purged, deleted) {
        // 削除済み、またはサーバーが知らない付箋（この端末でしか作られなかった）
        (true, _) | (false, None) => (done(PurgeState::Purged), Vec::new()),
        (false, Some(false)) => (done(PurgeState::NotDeleted), Vec::new()),
        (false, Some(true)) => {
            tx.execute(
                "INSERT OR IGNORE INTO purge_votes (note_id, token_id, voted_at) VALUES (?1, ?2, ?3)",
                params![id, token_id, fmt_time(Utc::now())],
            )?;
            let remaining = remaining_voters(&tx, note_id)?;
            if remaining == 0 {
                (done(PurgeState::Purged), purge_note_rows(&tx, note_id)?)
            } else {
                (
                    PurgeResponse {
                        state: PurgeState::Waiting,
                        remaining,
                    },
                    Vec::new(),
                )
            }
        }
    };
    tx.commit()?;
    Ok(resp)
}

/// 票がそろった付箋をすべて削除する（トークンを無効にした後に使う）。
/// 戻り値は（削除した付箋の数、参照されなくなった blob の sha256）
pub fn purge_ready_notes(conn: &mut Connection) -> Result<(usize, Vec<String>), ApiError> {
    let tx = conn.transaction()?;
    let ids: Vec<String> = tx
        .prepare(
            "SELECT DISTINCT v.note_id FROM purge_votes v
             JOIN notes n ON n.note_id = v.note_id WHERE n.deleted = 1",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut count = 0;
    let mut unused = Vec::new();
    for id in ids {
        let note_id: Uuid = id
            .parse()
            .map_err(|e| ApiError::Internal(anyhow::anyhow!("不正な付箋 ID {id}: {e}")))?;
        if remaining_voters(&tx, note_id)? == 0 {
            unused.extend(purge_note_rows(&tx, note_id)?);
            count += 1;
        }
    }
    tx.commit()?;
    Ok((count, unused))
}

/// まだ票を入れていない有効なトークンの数
fn remaining_voters(conn: &Connection, note_id: Uuid) -> Result<u32, ApiError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM tokens t
         WHERE t.revoked_at IS NULL AND t.last_used_at IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM purge_votes v
                           WHERE v.note_id = ?1 AND v.token_id = t.token_id)",
        [note_id.to_string()],
        |r| r.get(0),
    )?)
}

/// 付箋の版・添付のメタデータ・票を消して墓標を入れ、どこからも参照されなくなった blob を返す。
/// 他の付箋の版が参照している添付は残す（メタデータの note_id は最初に添付した付箋なので）。
fn purge_note_rows(tx: &Connection, note_id: Uuid) -> Result<Vec<String>, ApiError> {
    let id = note_id.to_string();
    let targets: Vec<(String, String)> = tx
        .prepare(
            "SELECT attachment_id, sha256 FROM attachments
             WHERE (note_id = ?1 OR attachment_id IN
                     (SELECT j.value FROM revisions r, json_each(r.attachments) j WHERE r.note_id = ?1))
               AND attachment_id NOT IN
                     (SELECT j.value FROM revisions r, json_each(r.attachments) j WHERE r.note_id <> ?1)",
        )?
        .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut shas: Vec<String> = Vec::new();
    for (attachment_id, sha) in targets {
        tx.execute(
            "DELETE FROM attachments WHERE attachment_id = ?1",
            [&attachment_id],
        )?;
        if !shas.contains(&sha) {
            shas.push(sha);
        }
    }
    // 全端末の貼ってある集合からも消す（D-024）
    for table in ["revisions", "notes", "purge_votes", "placed_sets"] {
        tx.execute(&format!("DELETE FROM {table} WHERE note_id = ?1"), [&id])?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO purged_notes (note_id, purged_at) VALUES (?1, ?2)",
        params![id, fmt_time(Utc::now())],
    )?;
    let mut unused = Vec::new();
    for sha in shas {
        let used: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM attachments WHERE sha256 = ?1)",
            [&sha],
            |r| r.get(0),
        )?;
        if !used {
            unused.push(sha);
        }
    }
    tracing::info!("付箋を完全に削除しました: {note_id}");
    Ok(unused)
}

// ----------------------------------------------------------------------
// 添付
// ----------------------------------------------------------------------

pub fn attachment(conn: &Connection, id: Uuid) -> Result<Option<AttachmentMeta>, ApiError> {
    Ok(conn
        .query_row(
            "SELECT attachment_id, note_id, sha256, file_name, mime, size, created_at
             FROM attachments WHERE attachment_id = ?1",
            [id.to_string()],
            |r| {
                Ok(AttachmentMeta {
                    attachment_id: col_uuid(r, 0)?,
                    note_id: col_uuid(r, 1)?,
                    sha256: r.get(2)?,
                    file_name: r.get(3)?,
                    mime: r.get(4)?,
                    size: r.get::<_, i64>(5)? as u64,
                    created_at: col_time(r, 6)?,
                })
            },
        )
        .optional()?)
}

/// 添付のメタデータを登録する。同じ内容なら何もしない（冪等）。違う内容で同じ ID なら競合。
pub fn register_attachment(conn: &Connection, meta: &AttachmentMeta) -> Result<bool, ApiError> {
    if let Some(existing) = attachment(conn, meta.attachment_id)? {
        // 時刻の精度の違いは無視して比べる
        let same = existing.note_id == meta.note_id
            && existing.sha256 == meta.sha256
            && existing.file_name == meta.file_name
            && existing.mime == meta.mime
            && existing.size == meta.size;
        return if same {
            Ok(false)
        } else {
            Err(ApiError::Conflict(format!(
                "添付 {} は別の内容で登録済みです",
                meta.attachment_id
            )))
        };
    }
    conn.execute(
        "INSERT INTO attachments (attachment_id, note_id, sha256, file_name, mime, size, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            meta.attachment_id.to_string(),
            meta.note_id.to_string(),
            meta.sha256,
            meta.file_name,
            meta.mime,
            meta.size as i64,
            fmt_time(meta.created_at),
        ],
    )?;
    Ok(true)
}

// ----------------------------------------------------------------------
// トークン
// ----------------------------------------------------------------------

/// トークンの一覧の 1 行（ハッシュは含めない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenInfo {
    pub token_id: String,
    pub device_name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

/// 認証済みの端末
#[derive(Debug, Clone)]
pub struct AuthDevice {
    pub token_id: String,
    pub device_name: String,
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// 新しいトークンを作り、`(トークンID, トークン)` を返す。トークン自体は保存しない（表示は 1 回だけ）
pub fn create_token(conn: &Connection, device_name: &str) -> anyhow::Result<(String, String)> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("乱数を作れません: {e}"))?;
    let token = format!("fsn_{}", hex::encode(bytes));
    let token_id = Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO tokens (token_id, device_name, token_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![token_id, device_name, token_hash(&token), fmt_time(Utc::now())],
    )?;
    Ok((token_id, token))
}

pub fn list_tokens(conn: &Connection) -> anyhow::Result<Vec<TokenInfo>> {
    let mut stmt = conn.prepare(
        "SELECT token_id, device_name, created_at, last_used_at, revoked_at FROM tokens ORDER BY created_at",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(TokenInfo {
                token_id: r.get(0)?,
                device_name: r.get(1)?,
                created_at: r.get(2)?,
                last_used_at: r.get(3)?,
                revoked_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// トークンを無効にする。ID の先頭だけでも、1 つに決まれば受け付ける。無効にしたら true
pub fn revoke_token(conn: &Connection, id_or_prefix: &str) -> anyhow::Result<bool> {
    let ids: Vec<String> = conn
        .prepare(
            "SELECT token_id FROM tokens WHERE token_id LIKE ?1 || '%' AND revoked_at IS NULL",
        )?
        .query_map([id_or_prefix], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    match ids.as_slice() {
        [] => Ok(false),
        [id] => {
            conn.execute(
                "UPDATE tokens SET revoked_at = ?1 WHERE token_id = ?2",
                params![fmt_time(Utc::now()), id],
            )?;
            // 無効な端末を絞り込みに出さないよう、貼ってある集合も消す（D-024）
            delete_placed_set(conn, id)?;
            Ok(true)
        }
        _ => anyhow::bail!(
            "ID「{id_or_prefix}」に当てはまるトークンが複数あります。もっと長く指定してください"
        ),
    }
}

/// トークンを確かめる（有効なら最終使用日時を更新する）
pub fn verify_token(conn: &Connection, token: &str) -> Result<Option<AuthDevice>, ApiError> {
    let found: Option<AuthDevice> = conn
        .query_row(
            "SELECT token_id, device_name FROM tokens WHERE token_hash = ?1 AND revoked_at IS NULL",
            [token_hash(token)],
            |r| {
                Ok(AuthDevice {
                    token_id: r.get(0)?,
                    device_name: r.get(1)?,
                })
            },
        )
        .optional()?;
    if let Some(d) = &found {
        conn.execute(
            "UPDATE tokens SET last_used_at = ?1 WHERE token_id = ?2",
            params![fmt_time(Utc::now()), d.token_id],
        )?;
    }
    Ok(found)
}

// ----------------------------------------------------------------------
// 貼ってある集合（docs/decisions.md D-024）
// ----------------------------------------------------------------------

/// 端末の貼ってある集合を丸ごと置き換える。サーバーが知らない付箋 ID もそのまま保存する。
/// 集合が変わった（初めて送られた場合を含む）なら true
pub fn put_placed(
    conn: &mut Connection,
    token_id: &str,
    note_ids: &[Uuid],
) -> Result<bool, ApiError> {
    let tx = conn.transaction()?;
    let had_meta: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM placed_set_meta WHERE token_id = ?1)",
        [token_id],
        |r| r.get(0),
    )?;
    let mut old: Vec<String> = tx
        .prepare("SELECT note_id FROM placed_sets WHERE token_id = ?1")?
        .query_map([token_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut new: Vec<String> = note_ids.iter().map(Uuid::to_string).collect();
    old.sort();
    new.sort();
    new.dedup();
    let changed = !had_meta || old != new;
    if changed {
        tx.execute("DELETE FROM placed_sets WHERE token_id = ?1", [token_id])?;
        let mut stmt = tx.prepare("INSERT INTO placed_sets (token_id, note_id) VALUES (?1, ?2)")?;
        for id in &new {
            stmt.execute(params![token_id, id])?;
        }
    }
    tx.execute(
        "INSERT INTO placed_set_meta (token_id, updated_at) VALUES (?1, ?2)
         ON CONFLICT(token_id) DO UPDATE SET updated_at = excluded.updated_at",
        params![token_id, fmt_time(Utc::now())],
    )?;
    tx.commit()?;
    Ok(changed)
}

/// 有効な全端末と、それぞれの貼ってある集合。
/// 「有効」は完全削除の票と同じく、無効にしておらず一度でも使われたトークン（D-014）
pub fn devices(conn: &Connection, self_token_id: &str) -> Result<DevicesResponse, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT t.token_id, t.device_name, m.updated_at, t.last_used_at
         FROM tokens t LEFT JOIN placed_set_meta m ON m.token_id = t.token_id
         WHERE t.revoked_at IS NULL AND t.last_used_at IS NOT NULL
         ORDER BY t.created_at",
    )?;
    let rows: Vec<(String, String, Option<String>, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut ids_stmt =
        conn.prepare("SELECT note_id FROM placed_sets WHERE token_id = ?1 ORDER BY note_id")?;
    let mut devices = Vec::with_capacity(rows.len());
    for (token_id, device_name, updated_at, last_used_at) in rows {
        let placed_note_ids = ids_stmt
            .query_map([&token_id], |r| col_uuid(r, 0))?
            .collect::<rusqlite::Result<_>>()?;
        devices.push(DeviceInfo {
            is_self: token_id == self_token_id,
            device_key: token_id,
            device_name,
            placed_note_ids,
            placed_updated_at: updated_at.as_deref().map(parse_time).transpose()?,
            last_seen_at: last_used_at.as_deref().map(parse_time).transpose()?,
        });
    }
    Ok(DevicesResponse { devices })
}

fn delete_placed_set(conn: &Connection, token_id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM placed_sets WHERE token_id = ?1", [token_id])?;
    conn.execute(
        "DELETE FROM placed_set_meta WHERE token_id = ?1",
        [token_id],
    )?;
    Ok(())
}

fn parse_time(s: &str) -> Result<DateTime<Utc>, ApiError> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("不正な日時 {s}: {e}")))
}

// ----------------------------------------------------------------------
// 管理画面（docs/decisions.md D-016）
// ----------------------------------------------------------------------

/// 管理画面に出すトークンの情報
#[derive(Debug, Clone)]
pub struct TokenDetail {
    pub info: TokenInfo,
    /// このトークンで受け付けた版の数
    pub revisions: i64,
}

/// トークンの一覧（受け付けた版の数つき。発行順）
pub fn token_details(conn: &Connection) -> Result<Vec<TokenDetail>, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT t.token_id, t.device_name, t.created_at, t.last_used_at, t.revoked_at,
                (SELECT COUNT(*) FROM revisions r WHERE r.token_id = t.token_id)
         FROM tokens t ORDER BY t.created_at",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(TokenDetail {
                info: TokenInfo {
                    token_id: r.get(0)?,
                    device_name: r.get(1)?,
                    created_at: r.get(2)?,
                    last_used_at: r.get(3)?,
                    revoked_at: r.get(4)?,
                },
                revisions: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// 端末名を変える。変えたら true
pub fn rename_token(
    conn: &Connection,
    token_id: &str,
    device_name: &str,
) -> Result<bool, ApiError> {
    Ok(conn.execute(
        "UPDATE tokens SET device_name = ?1 WHERE token_id = ?2",
        params![device_name, token_id],
    )? == 1)
}

/// 無効にしたトークンを一覧から消す（有効なトークンは消さない）。消したら true。
/// 版の `token_id` はそのまま残る（どのトークンで受け付けたかの記録）
pub fn delete_revoked_token(conn: &mut Connection, token_id: &str) -> Result<bool, ApiError> {
    let tx = conn.transaction()?;
    let n = tx.execute(
        "DELETE FROM tokens WHERE token_id = ?1 AND revoked_at IS NOT NULL",
        [token_id],
    )?;
    if n == 1 {
        tx.execute("DELETE FROM purge_votes WHERE token_id = ?1", [token_id])?;
        delete_placed_set(&tx, token_id)?;
    }
    tx.commit()?;
    Ok(n == 1)
}

/// 完全削除の票を待っている付箋
#[derive(Debug, Clone)]
pub struct PurgeWaiting {
    pub note_id: String,
    /// 付箋の名前（タイトル、なければ本文の最初の行）
    pub title: String,
    /// 票を入れた端末名
    pub voted: Vec<String>,
    /// まだ票を入れていない有効な端末名
    pub waiting: Vec<String>,
}

/// 完全削除の票が入っていて、まだ削除していない付箋の一覧
pub fn purge_waiting(conn: &Connection) -> Result<Vec<PurgeWaiting>, ApiError> {
    let ids: Vec<String> = conn
        .prepare(
            "SELECT v.note_id FROM purge_votes v JOIN notes n ON n.note_id = v.note_id
             WHERE n.deleted = 1 GROUP BY v.note_id ORDER BY MIN(v.voted_at)",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for id in ids {
        let (title, content): (String, String) = conn.query_row(
            "SELECT r.title, r.content FROM revisions r JOIN notes n
               ON n.note_id = r.note_id AND n.latest_rev = r.rev WHERE r.note_id = ?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let voted: Vec<String> = conn
            .prepare(
                "SELECT COALESCE(t.device_name, '（消したトークン）') FROM purge_votes v
                 LEFT JOIN tokens t ON t.token_id = v.token_id
                 WHERE v.note_id = ?1 ORDER BY v.voted_at",
            )?
            .query_map([&id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let waiting: Vec<String> = conn
            .prepare(
                "SELECT t.device_name FROM tokens t
                 WHERE t.revoked_at IS NULL AND t.last_used_at IS NOT NULL
                   AND NOT EXISTS (SELECT 1 FROM purge_votes v
                                   WHERE v.note_id = ?1 AND v.token_id = t.token_id)
                 ORDER BY t.created_at",
            )?
            .query_map([&id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        out.push(PurgeWaiting {
            note_id: id,
            title: note_label(&title, &content),
            voted,
            waiting,
        });
    }
    Ok(out)
}

/// 付箋の名前: タイトル、なければ本文の最初の空でない行（見出しなどの記号を落とし、60 文字まで）
fn note_label(title: &str, content: &str) -> String {
    let base = if !title.trim().is_empty() {
        title.trim()
    } else {
        content
            .lines()
            .map(|l| {
                l.trim()
                    .trim_start_matches(['#', '-', '*', '>', ' '])
                    .trim()
            })
            .find(|l| !l.is_empty())
            .unwrap_or("（空の付箋）")
    };
    let mut label: String = base.chars().take(60).collect();
    if base.chars().count() > 60 {
        label.push('…');
    }
    label
}

/// サーバーの使用量
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub notes: i64,
    pub trashed: i64,
    pub revisions: i64,
    pub attachments: i64,
    /// 添付の実体（同じ中身は 1 つ）の数と合計サイズ
    pub blobs: i64,
    pub blob_bytes: i64,
    pub purged: i64,
    pub last_server_seq: i64,
}

pub fn usage(conn: &Connection) -> Result<Usage, ApiError> {
    let count = |sql: &str| -> Result<i64, ApiError> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    let (blobs, blob_bytes): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(size), 0)
         FROM (SELECT sha256, MAX(size) AS size FROM attachments GROUP BY sha256)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Usage {
        notes: count("SELECT COUNT(*) FROM notes WHERE deleted = 0")?,
        trashed: count("SELECT COUNT(*) FROM notes WHERE deleted = 1")?,
        revisions: count("SELECT COUNT(*) FROM revisions")?,
        attachments: count("SELECT COUNT(*) FROM attachments")?,
        blobs,
        blob_bytes,
        purged: count("SELECT COUNT(*) FROM purged_notes")?,
        last_server_seq: last_server_seq(conn)?,
    })
}

// ----------------------------------------------------------------------
// 行の変換
// ----------------------------------------------------------------------

fn conv_err(idx: usize, e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e))
}

fn col_uuid(r: &Row<'_>, idx: usize) -> rusqlite::Result<Uuid> {
    let s: String = r.get(idx)?;
    Uuid::parse_str(&s).map_err(|e| conv_err(idx, e))
}

fn col_time(r: &Row<'_>, idx: usize) -> rusqlite::Result<DateTime<Utc>> {
    let s: String = r.get(idx)?;
    DateTime::parse_from_rfc3339(&s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| conv_err(idx, e))
}

fn row_to_revision(r: &Row<'_>) -> rusqlite::Result<Revision> {
    let kind: String = r.get(6)?;
    let attachments: String = r.get(9)?;
    Ok(Revision {
        note_id: col_uuid(r, 0)?,
        rev: r.get(1)?,
        server_seq: Some(r.get(2)?),
        op_id: col_uuid(r, 3)?,
        device_id: col_uuid(r, 4)?,
        edited_at: col_time(r, 5)?,
        kind: kind.parse().map_err(|e| conv_err(6, e))?,
        content: r.get(7)?,
        color: r.get(8)?,
        attachments: serde_json::from_str(&attachments).map_err(|e| conv_err(9, e))?,
        deleted: r.get(10)?,
        base_rev: r.get(11)?,
        conflict: r.get(12)?,
        title: r.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fusen_proto::RevisionKind;

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path()).unwrap();
        (dir, db)
    }

    fn req(base_rev: Option<i64>, content: &str) -> PushRevisionRequest {
        PushRevisionRequest {
            op_id: Uuid::now_v7(),
            device_id: Uuid::now_v7(),
            edited_at: Utc::now(),
            kind: RevisionKind::Edit,
            title: String::new(),
            content: content.into(),
            color: "yellow".into(),
            attachments: vec![],
            deleted: false,
            base_rev,
        }
    }

    #[test]
    fn last_writer_wins_and_conflict_flag() {
        let (_d, db) = db();
        let note = Uuid::now_v7();
        db.with(|c| {
            let (r1, _) = push_revision(c, note, &req(None, "1"), "t", |_| true).unwrap();
            assert_eq!((r1.rev, r1.server_seq, r1.conflict), (1, 1, false));
            let (r2, _) = push_revision(c, note, &req(Some(1), "2"), "t", |_| true).unwrap();
            assert_eq!((r2.rev, r2.conflict), (2, false));
            // 古い版（1）をもとにした編集 → 競合の印、ただし後勝ちで最新になる
            let (r3, _) = push_revision(c, note, &req(Some(1), "3"), "t", |_| true).unwrap();
            assert_eq!((r3.rev, r3.server_seq, r3.conflict), (3, 3, true));
            let all = note_history(c, note).unwrap().revisions;
            assert_eq!(all.len(), 3);
            assert_eq!(all[2].content, "3");
            // 新しい付箋を base_rev なしで作るのは競合ではない。受付番号は全付箋で通し
            let (other, _) =
                push_revision(c, Uuid::now_v7(), &req(None, "x"), "t", |_| true).unwrap();
            assert_eq!((other.rev, other.server_seq, other.conflict), (1, 4, false));
        });
    }

    #[test]
    fn same_op_id_is_idempotent() {
        let (_d, db) = db();
        let note = Uuid::now_v7();
        let r = req(None, "once");
        db.with(|c| {
            let (a, created_a) = push_revision(c, note, &r, "t", |_| true).unwrap();
            let (b, created_b) = push_revision(c, note, &r, "t", |_| true).unwrap();
            assert_eq!(a, b);
            assert!(created_a && !created_b);
            assert_eq!(note_history(c, note).unwrap().revisions.len(), 1);
            // 同じ op_id を別の付箋で使うのは不正
            assert!(matches!(
                push_revision(c, Uuid::now_v7(), &r, "t", |_| true),
                Err(ApiError::Conflict(_))
            ));
        });
    }

    #[test]
    fn tokens_are_hashed_and_revocable() {
        let (_d, db) = db();
        db.with(|c| {
            let (id, token) = create_token(c, "cachyos-main").unwrap();
            assert!(token.starts_with("fsn_"));
            // トークンそのものは保存しない
            let stored: String = c
                .query_row("SELECT token_hash FROM tokens", [], |r| r.get(0))
                .unwrap();
            assert_ne!(stored, token);
            assert_eq!(stored, token_hash(&token));

            assert_eq!(
                verify_token(c, &token).unwrap().unwrap().device_name,
                "cachyos-main"
            );
            assert!(verify_token(c, "fsn_wrong").unwrap().is_none());
            assert!(list_tokens(c).unwrap()[0].last_used_at.is_some());

            assert!(revoke_token(c, &id[..13]).unwrap());
            assert!(verify_token(c, &token).unwrap().is_none());
            assert!(!revoke_token(c, &id).unwrap(), "無効化済み");
        });
    }
}
