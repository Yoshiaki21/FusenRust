//! 貼ってある集合（docs/decisions.md D-024）。
//!
//! - この端末の集合: `placements` に行があり `visible = 1` の付箋（D-022 で一時的に隠している間も含む）
//! - 集合が変わったら `sync_state` の `placed_dirty` を立て、同期でサーバーに丸ごと送る
//! - 他の端末を含む全端末の集合は、サーバーの `GET /devices` の写しを `remote_devices` / `remote_placed` に持つ
//! - 自分の端末の集合は、写しではなく手元の `placements` を使う（送信前の変更も反映するため）

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use fusen_proto::DevicesResponse;
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::{NoteSnapshot, Store, col_time, fmt_time, get_state, parse_uuid_str, set_state};
use crate::Result;

/// sync_state のキー: 貼ってある集合をまだサーバーに送っていない
const KEY_PLACED_DIRTY: &str = "placed_dirty";

/// 端末（サーバーのトークン）と、その端末に貼ってある付箋の数
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDevice {
    /// 端末キー（サーバーのトークン ID）
    pub device_key: String,
    /// トークンを発行したときの端末名
    pub device_name: String,
    /// この端末自身か
    pub is_self: bool,
    /// 貼ってある付箋の数（ごみ箱・この端末にない付箋は数えない）
    pub placed_count: usize,
    /// 集合を最後にサーバーへ送った時刻。`None` なら一度も送っていない（絞り込みの結果が不完全かもしれない）
    pub placed_updated_at: Option<DateTime<Utc>>,
    /// 最後にサーバーへ接続した時刻
    pub last_seen_at: Option<DateTime<Utc>>,
}

/// 端末での絞り込み。何も選んでいなければ全部
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlacedFilter {
    /// どれかの端末に貼ってある付箋（OR）
    pub device_keys: Vec<String>,
    /// どの端末にも貼っていない付箋も含める
    pub unplaced: bool,
}

impl PlacedFilter {
    /// 絞り込まない（全部）
    pub fn is_empty(&self) -> bool {
        self.device_keys.is_empty() && !self.unplaced
    }
}

/// 集合が変わった印を立てる（同じトランザクションの中から呼ぶ）
pub(super) fn mark_dirty(conn: &Connection) -> Result<()> {
    set_state(conn, KEY_PLACED_DIRTY, "1")
}

impl Store {
    /// この端末に貼ってある付箋（ごみ箱の付箋も含む。表示側で除く）
    pub fn placed_note_ids(&self) -> Result<Vec<Uuid>> {
        let conn = self.lock();
        local_placed(&conn).map(|s| s.into_iter().collect())
    }

    /// 貼ってある集合をまだサーバーに送っていないか
    pub fn is_placed_dirty(&self) -> Result<bool> {
        let conn = self.lock();
        Ok(get_state(&conn, KEY_PLACED_DIRTY)?.as_deref() == Some("1"))
    }

    /// 貼ってある集合を送り直す印を立てる（送信に失敗したとき・接続し直したとき）
    pub fn mark_placed_dirty(&self) -> Result<()> {
        mark_dirty(&self.lock())
    }

    /// 送信の前に印を下ろし、送る集合を返す。印が立っていなければ `None`（`force` なら必ず返す）。
    ///
    /// 送っている間に集合が変わると印が立ち直るので、次の同期で送り直される。
    /// 送信に失敗したら呼び出し側が [`Store::mark_placed_dirty`] で印を戻す。
    pub fn take_placed_for_send(&self, force: bool) -> Result<Option<Vec<Uuid>>> {
        let conn = self.lock();
        let dirty = get_state(&conn, KEY_PLACED_DIRTY)?.as_deref() == Some("1");
        if !dirty && !force {
            return Ok(None);
        }
        set_state(&conn, KEY_PLACED_DIRTY, "0")?;
        local_placed(&conn).map(|s| Some(s.into_iter().collect()))
    }

    /// サーバーの `GET /devices` の結果で、全端末の集合の写しを置き換える。内容が変わったら true
    pub fn replace_remote_devices(&self, resp: &DevicesResponse) -> Result<bool> {
        let mut conn = self.lock();
        let before = dump_remote(&conn)?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM remote_devices", [])?;
        tx.execute("DELETE FROM remote_placed", [])?;
        for d in &resp.devices {
            tx.execute(
                "INSERT OR REPLACE INTO remote_devices
                   (device_key, device_name, is_self, placed_updated_at, last_seen_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    d.device_key,
                    d.device_name,
                    d.is_self,
                    d.placed_updated_at.map(fmt_time),
                    d.last_seen_at.map(fmt_time)
                ],
            )?;
            for id in &d.placed_note_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO remote_placed (device_key, note_id) VALUES (?1, ?2)",
                    params![d.device_key, id.to_string()],
                )?;
            }
        }
        let after = dump_remote(&tx)?;
        tx.commit()?;
        Ok(before != after)
    }

    /// この端末の端末キー（一度も `GET /devices` を取得していなければ `None`）
    pub fn self_device_key(&self) -> Result<Option<String>> {
        let conn = self.lock();
        self_key(&conn)
    }

    /// 全端末の一覧（サーバーのトークンの発行順ではなく、自分を先頭にした名前順）
    pub fn remote_devices(&self) -> Result<Vec<RemoteDevice>> {
        let conn = self.lock();
        let map = placed_map(&conn)?;
        let alive = alive_notes(&conn)?;
        let mut stmt = conn.prepare(
            "SELECT device_key, device_name, is_self, placed_updated_at, last_seen_at
             FROM remote_devices ORDER BY is_self DESC, device_name, device_key",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(RemoteDevice {
                    device_key: r.get(0)?,
                    device_name: r.get(1)?,
                    is_self: r.get(2)?,
                    placed_count: 0,
                    placed_updated_at: opt_time(r, 3)?,
                    last_seen_at: opt_time(r, 4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|mut d| {
                d.placed_count = map
                    .iter()
                    .filter(|(id, keys)| alive.contains(id) && keys.contains(&d.device_key))
                    .count();
                d
            })
            .collect())
    }

    /// 付箋ごとに、貼ってある端末キーの一覧（端末の一覧の順）
    pub fn placed_devices(&self) -> Result<HashMap<Uuid, Vec<String>>> {
        let conn = self.lock();
        placed_map(&conn)
    }

    /// 1 枚の付箋が貼ってある端末キーの一覧
    pub fn placed_devices_of(&self, note_id: Uuid) -> Result<Vec<String>> {
        Ok(self.placed_devices()?.remove(&note_id).unwrap_or_default())
    }

    /// 検索（[`Store::search`] と同じ範囲）と端末での絞り込み
    pub fn search_filtered(&self, query: &str, filter: &PlacedFilter) -> Result<Vec<NoteSnapshot>> {
        let notes = self.search(query)?;
        if filter.is_empty() {
            return Ok(notes);
        }
        let map = self.placed_devices()?;
        Ok(notes
            .into_iter()
            .filter(|n| match map.get(&n.note_id) {
                Some(keys) if !keys.is_empty() => {
                    keys.iter().any(|k| filter.device_keys.contains(k))
                }
                _ => filter.unplaced,
            })
            .collect())
    }
}

/// この端末の集合（placements の visible = 1）
fn local_placed(conn: &Connection) -> Result<BTreeSet<Uuid>> {
    let ids: Vec<String> = conn
        .prepare("SELECT note_id FROM placements WHERE visible = 1")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.iter().map(|s| parse_uuid_str(s)).collect()
}

fn self_key(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT device_key FROM remote_devices WHERE is_self = 1 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
}

/// 付箋 → 貼ってある端末キー。自分の端末は手元の配置で置き換える
fn placed_map(conn: &Connection) -> Result<HashMap<Uuid, Vec<String>>> {
    let self_key = self_key(conn)?;
    let rows: Vec<(String, String)> = conn
        .prepare(
            "SELECT p.note_id, p.device_key FROM remote_placed p
             JOIN remote_devices d ON d.device_key = p.device_key
             WHERE d.is_self = 0
             ORDER BY d.device_name, d.device_key",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut map: HashMap<Uuid, Vec<String>> = HashMap::new();
    if let Some(key) = &self_key {
        for id in local_placed(conn)? {
            map.entry(id).or_default().push(key.clone());
        }
    }
    for (note_id, key) in rows {
        map.entry(parse_uuid_str(&note_id)?).or_default().push(key);
    }
    Ok(map)
}

/// ごみ箱にない付箋
fn alive_notes(conn: &Connection) -> Result<BTreeSet<Uuid>> {
    let ids: Vec<String> = conn
        .prepare("SELECT note_id FROM notes WHERE deleted = 0")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.iter().map(|s| parse_uuid_str(s)).collect()
}

/// 写しの中身（変わったかの比較用）
type RemoteDump = (Vec<(String, String, bool, bool)>, Vec<(String, String)>);

fn dump_remote(conn: &Connection) -> Result<RemoteDump> {
    // 時刻は送信・接続のたびに変わるので比べない（「一度でも送ったか」だけ比べる）
    let devices = conn
        .prepare(
            "SELECT device_key, device_name, is_self, placed_updated_at IS NOT NULL FROM remote_devices
             ORDER BY device_key",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let placed = conn
        .prepare("SELECT device_key, note_id FROM remote_placed ORDER BY device_key, note_id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((devices, placed))
}

fn opt_time(r: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<Option<DateTime<Utc>>> {
    let s: Option<String> = r.get(idx)?;
    match s {
        None => Ok(None),
        Some(_) => col_time(r, idx).map(Some),
    }
}
