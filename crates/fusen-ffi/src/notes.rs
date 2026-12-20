//! 一覧（付箋の要約・端末の絞り込み・ごみ箱）。docs/android-spec.md 6.2・7.2

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use fusen_core::excerpt::{ExcerptKind, ExcerptLine, excerpt};
use fusen_core::{NoteSnapshot, PlacedFilter, RemoteDevice, markdown};
use uuid::Uuid;

use crate::FusenCore;
use crate::error::FfiError;

/// カードに出す本文の抜粋の行数（表示側でさらに切る）
const EXCERPT_LINES: usize = 10;

/// 抜粋の 1 行の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LineKind {
    Text,
    Heading,
    Bullet,
    CheckboxOff,
    CheckboxOn,
    Code,
}

/// カードに出す抜粋の 1 行
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CardLine {
    pub kind: LineKind,
    /// リストの深さ（0 から）
    pub indent: u8,
    pub text: String,
}

impl From<ExcerptLine> for CardLine {
    fn from(l: ExcerptLine) -> Self {
        let kind = match l.kind {
            ExcerptKind::Text => LineKind::Text,
            ExcerptKind::Heading => LineKind::Heading,
            ExcerptKind::Bullet => LineKind::Bullet,
            ExcerptKind::Checkbox { checked: false } => LineKind::CheckboxOff,
            ExcerptKind::Checkbox { checked: true } => LineKind::CheckboxOn,
            ExcerptKind::Code => LineKind::Code,
        };
        Self {
            kind,
            indent: l.indent,
            text: l.text,
        }
    }
}

/// 一覧のカード 1 枚ぶんの要約
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteSummary {
    pub id: String,
    /// 付けたタイトル（空なら付けていない。カードでは太字で出す）
    pub title: String,
    /// 一覧などに出す名前（タイトルがなければ本文の最初の行）
    pub display_title: String,
    pub lines: Vec<CardLine>,
    /// 色のキー（`fusen_core::color`）
    pub color: String,
    /// 最新の版の時刻（エポックからのミリ秒）
    pub updated_at_ms: i64,
    pub attachment_count: u32,
    /// 本文で最初に参照している画像の添付 ID（カードの上部に出す）
    pub first_image: Option<String>,
    /// この端末にピン留め（＝ 貼ってある）しているか
    pub pinned: bool,
    /// 最新の版に競合の印があるか
    pub conflict: bool,
    /// 最新の版をまだサーバーに送っていないか
    pub pending: bool,
    /// 貼ってある端末キー（端末の一覧の順）
    pub device_keys: Vec<String>,
}

/// 端末の絞り込み（何も選ばなければ全部）
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct NoteFilter {
    /// どれかの端末に貼ってある付箋（OR）
    pub device_keys: Vec<String>,
    /// どの端末にも貼っていない付箋も含める
    pub unplaced: bool,
}

/// 絞り込みのチップに出す端末
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceSummary {
    pub device_key: String,
    pub name: String,
    pub is_self: bool,
    pub placed_count: u32,
    /// 一度も集合を送っていない（古いデスクトップ版など。絞り込みの結果が不完全かもしれない）
    pub never_sent: bool,
    /// 最後にサーバーへ接続した時刻（エポックからのミリ秒）
    pub last_seen_ms: Option<i64>,
}

/// 絞り込みのチップ全体
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeviceOverview {
    pub devices: Vec<DeviceSummary>,
    /// どの端末にも貼っていない付箋の数（ごみ箱を除く）
    pub unplaced_count: u32,
}

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

impl From<RemoteDevice> for DeviceSummary {
    fn from(d: RemoteDevice) -> Self {
        Self {
            device_key: d.device_key,
            name: d.device_name,
            is_self: d.is_self,
            placed_count: d.placed_count as u32,
            never_sent: d.placed_updated_at.is_none(),
            last_seen_ms: d.last_seen_at.map(ms),
        }
    }
}

#[uniffi::export]
impl FusenCore {
    /// 一覧（更新が新しい順）。検索語はタイトル・本文・添付のファイル名
    pub fn list_notes(
        &self,
        query: String,
        filter: NoteFilter,
    ) -> Result<Vec<NoteSummary>, FfiError> {
        let filter = PlacedFilter {
            device_keys: filter.device_keys,
            unplaced: filter.unplaced,
        };
        let notes = self.store.search_filtered(&query, &filter)?;
        self.summaries(notes)
    }

    /// ごみ箱の付箋（更新が新しい順）
    pub fn list_trash(&self) -> Result<Vec<NoteSummary>, FfiError> {
        let notes = self.store.list_trash()?;
        self.summaries(notes)
    }

    /// 絞り込みのチップに出す端末と、どこにも貼っていない付箋の数
    pub fn device_overview(&self) -> Result<DeviceOverview, FfiError> {
        let devices = self.store.remote_devices()?;
        let placed = self.store.placed_devices()?;
        let unplaced_count = self
            .store
            .list_notes()?
            .iter()
            .filter(|n| placed.get(&n.note_id).is_none_or(Vec::is_empty))
            .count() as u32;
        Ok(DeviceOverview {
            devices: devices.into_iter().map(Into::into).collect(),
            unplaced_count,
        })
    }
}

impl FusenCore {
    fn summaries(&self, notes: Vec<NoteSnapshot>) -> Result<Vec<NoteSummary>, FfiError> {
        let mut placed: HashMap<Uuid, Vec<String>> = self.store.placed_devices()?;
        let pinned: HashSet<Uuid> = self.store.placed_note_ids()?.into_iter().collect();
        Ok(notes
            .into_iter()
            .map(|n| NoteSummary {
                id: n.note_id.to_string(),
                display_title: n.display_title(),
                lines: excerpt(&n.content, EXCERPT_LINES)
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                title: n.title.trim().to_string(),
                color: n.color,
                updated_at_ms: ms(n.updated_at),
                attachment_count: n.attachments.len() as u32,
                first_image: markdown::extract_attachment_refs(&n.content)
                    .into_iter()
                    .find(|a| {
                        self.store
                            .attachment(*a)
                            .is_ok_and(|m| markdown::is_inline_image(&m.mime))
                    })
                    .map(|a| a.to_string()),
                pinned: pinned.contains(&n.note_id),
                conflict: n.conflict,
                pending: n.pending,
                device_keys: placed.remove(&n.note_id).unwrap_or_default(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use fusen_core::Placement;
    use fusen_proto::{DeviceInfo, DevicesResponse};

    use super::*;

    #[test]
    fn list_is_filtered_by_device_and_marks_pinned_notes() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let core = FusenCore::open(dir.path().to_string_lossy().into_owned())?;
        let a = core
            .store
            .create_note("# 見出し\n- [x] 済み", "blue")?
            .note_id;
        let b = core
            .store
            .create_note("どこにも貼っていない", "yellow")?
            .note_id;
        let c = core.store.create_note("ピン留め", "pink")?.note_id;
        core.store.set_placement(&Placement {
            note_id: c,
            monitor_key: None,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            always_on_top: false,
            visible: true,
        })?;
        let device = |key: &str, is_self: bool, ids: Vec<Uuid>| DeviceInfo {
            device_key: key.into(),
            device_name: key.into(),
            is_self,
            placed_note_ids: ids,
            placed_updated_at: None,
            last_seen_at: None,
        };
        core.store.replace_remote_devices(&DevicesResponse {
            devices: vec![
                device("android", true, vec![]),
                device("pc", false, vec![a]),
            ],
        })?;

        let pc_only = core.list_notes(
            String::new(),
            NoteFilter {
                device_keys: vec!["pc".into()],
                unplaced: false,
            },
        )?;
        assert_eq!(pc_only.len(), 1);
        assert_eq!(pc_only[0].id, a.to_string());
        assert_eq!(pc_only[0].lines[1].kind, LineKind::CheckboxOn);
        assert_eq!(pc_only[0].device_keys, vec!["pc".to_string()]);

        let all = core.list_notes(String::new(), NoteFilter::default())?;
        assert_eq!(all.len(), 3);
        let pinned: Vec<_> = all
            .iter()
            .filter(|n| n.pinned)
            .map(|n| n.id.clone())
            .collect();
        assert_eq!(pinned, vec![c.to_string()]);

        let overview = core.device_overview()?;
        assert_eq!(overview.unplaced_count, 1);
        assert_eq!(overview.devices[0].placed_count, 1); // この端末（ピン留めの 1 枚）
        assert!(overview.devices[1].never_sent);
        assert_eq!(
            core.list_notes(
                String::new(),
                NoteFilter {
                    device_keys: vec![],
                    unplaced: true
                }
            )?[0]
                .id,
            b.to_string()
        );
        Ok(())
    }
}
