//! 付箋 1 枚の表示と編集（docs/android-spec.md 6.2・7.3）。
//!
//! 版を作ったら同期サービスに知らせて、すぐ送る。
//! 文字の位置は Kotlin（UTF-16）と Rust（UTF-8 のバイト）で違うので、`insert_snippet` は UTF-16 の位置でやりとりする。

use fusen_core::doc::{self, Block, ItemMarker, Span};
use fusen_core::snippet::{self, Snippet};
use fusen_core::{Placement, markdown};
use uuid::Uuid;

use crate::FusenCore;
use crate::error::FfiError;

/// 付箋 1 枚の最新の状態
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteDetail {
    pub id: String,
    pub title: String,
    pub content: String,
    pub color: String,
    /// 最新の版の番号
    pub rev: i64,
    /// 最新の版の操作 ID（編集を始めたときの版として保存に渡す。番号は同期で仮番号から変わるため。D-010）
    pub op_id: String,
    pub deleted: bool,
    pub pinned: bool,
    pub conflict: bool,
    pub updated_at_ms: i64,
    /// 最新の版をこの端末で作ったか
    pub edited_here: bool,
    pub attachment_count: u32,
    /// 貼ってある端末キー
    pub device_keys: Vec<String>,
}

/// 下書き（編集中にアプリが落ちたときの残り）
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DraftInfo {
    pub note_id: String,
    pub content: String,
}

/// 整形表示の文字の飾り
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MdSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    /// 画像の URL（`text` は説明の文字）。表のセルでは画像として描く
    pub image: Option<String>,
}

/// リストの項目の印。チェックボックスの `marker_start` / `marker_end` は [`FusenCore::toggle_task`] に渡す
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MdMarker {
    Bullet,
    Number {
        n: u32,
    },
    Task {
        checked: bool,
        marker_start: Option<u64>,
        marker_end: Option<u64>,
    },
}

/// 整形表示の 1 ブロック
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MdBlock {
    Heading {
        level: u8,
        spans: Vec<MdSpan>,
    },
    Paragraph {
        spans: Vec<MdSpan>,
    },
    Item {
        depth: u8,
        marker: MdMarker,
        spans: Vec<MdSpan>,
    },
    Quote {
        spans: Vec<MdSpan>,
    },
    Code {
        text: String,
    },
    Table {
        rows: Vec<Vec<Vec<MdSpan>>>,
    },
    Rule,
    Image {
        url: String,
        alt: String,
    },
}

/// 「＋」メニューで挿入するもの（D-023）
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SnippetKind {
    Checkbox,
    Bullet,
    Numbered,
    Table,
}

/// 挿入の結果（UTF-16 の位置）: 本文の `start..end` を `text` に置き換え、`sel_start..sel_end` を選ぶ
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SnippetResult {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub sel_start: u32,
    pub sel_end: u32,
}

fn spans(v: Vec<Span>) -> Vec<MdSpan> {
    v.into_iter()
        .map(|s| MdSpan {
            text: s.text,
            bold: s.bold,
            italic: s.italic,
            strike: s.strike,
            code: s.code,
            link: s.link,
            image: s.image,
        })
        .collect()
}

impl From<Block> for MdBlock {
    fn from(b: Block) -> Self {
        match b {
            Block::Heading { level, spans: s } => Self::Heading {
                level,
                spans: spans(s),
            },
            Block::Paragraph { spans: s } => Self::Paragraph { spans: spans(s) },
            Block::Item {
                depth,
                marker,
                spans: s,
            } => Self::Item {
                depth,
                marker: match marker {
                    ItemMarker::Bullet => MdMarker::Bullet,
                    ItemMarker::Number(n) => MdMarker::Number { n },
                    ItemMarker::Task { checked, marker } => MdMarker::Task {
                        checked,
                        marker_start: marker.as_ref().map(|r| r.start as u64),
                        marker_end: marker.as_ref().map(|r| r.end as u64),
                    },
                },
                spans: spans(s),
            },
            Block::Quote { spans: s } => Self::Quote { spans: spans(s) },
            Block::Code { text } => Self::Code { text },
            Block::Table { rows } => Self::Table {
                rows: rows
                    .into_iter()
                    .map(|r| r.into_iter().map(spans).collect())
                    .collect(),
            },
            Block::Rule => Self::Rule,
            Block::Image { url, alt } => Self::Image { url, alt },
        }
    }
}

pub(crate) fn parse_id(id: &str) -> Result<Uuid, FfiError> {
    Uuid::parse_str(id).map_err(|e| FfiError::InvalidArgument(format!("付箋の ID が不正です: {e}")))
}

/// UTF-16 の位置 → UTF-8 のバイト位置（文字の途中なら前の文字の境界）
fn utf16_to_byte(s: &str, pos: u32) -> usize {
    let mut units = 0u32;
    for (i, c) in s.char_indices() {
        if units >= pos {
            return i;
        }
        units += c.len_utf16() as u32;
    }
    s.len()
}

fn byte_to_utf16(s: &str, pos: usize) -> u32 {
    s.get(..pos)
        .unwrap_or(s)
        .chars()
        .map(|c| c.len_utf16() as u32)
        .sum()
}

/// 本文を整形表示のブロックにする（編集中の本文にも使えるよう、付箋ではなく本文を受け取る）
#[uniffi::export]
pub fn render_markdown(content: String) -> Vec<MdBlock> {
    doc::blocks(&content).into_iter().map(Into::into).collect()
}

/// 「＋」メニューの挿入（D-023）。位置は UTF-16
#[uniffi::export]
pub fn insert_snippet(
    content: String,
    sel_start: u32,
    sel_end: u32,
    kind: SnippetKind,
) -> SnippetResult {
    let start = utf16_to_byte(&content, sel_start);
    let end = utf16_to_byte(&content, sel_end);
    let snippet = match kind {
        SnippetKind::Checkbox => Snippet::Checkbox,
        SnippetKind::Bullet => Snippet::Bullet,
        SnippetKind::Numbered => Snippet::Numbered,
        SnippetKind::Table => Snippet::Table,
    };
    let edit = snippet::insert_snippet(&content, start..end, snippet);
    let mut after = content.clone();
    after.replace_range(edit.range.clone(), &edit.text);
    SnippetResult {
        start: byte_to_utf16(&content, edit.range.start),
        end: byte_to_utf16(&content, edit.range.end),
        sel_start: byte_to_utf16(&after, edit.selection.start),
        sel_end: byte_to_utf16(&after, edit.selection.end),
        text: edit.text,
    }
}

/// 添付の参照をカーソルの位置に入れる書き換え。表の行の中なら改行を足さない（D-031）。位置は UTF-16
#[uniffi::export]
pub fn insert_reference(
    content: String,
    sel_start: u32,
    sel_end: u32,
    reference: String,
) -> SnippetResult {
    let start = utf16_to_byte(&content, sel_start);
    let end = utf16_to_byte(&content, sel_end);
    let edit = snippet::insert_reference(&content, start..end, &reference);
    let mut after = content.clone();
    after.replace_range(edit.range.clone(), &edit.text);
    SnippetResult {
        start: byte_to_utf16(&content, edit.range.start),
        end: byte_to_utf16(&content, edit.range.end),
        sel_start: byte_to_utf16(&after, edit.selection.start),
        sel_end: byte_to_utf16(&after, edit.selection.end),
        text: edit.text,
    }
}

/// 一覧などに出す付箋の名前（タイトルがなければ本文の最初の行）
#[uniffi::export]
pub fn display_title(title: String, content: String) -> String {
    markdown::display_title(&title, &content)
}

#[uniffi::export]
impl FusenCore {
    /// 付箋 1 枚の最新の状態
    pub fn get_note(&self, id: String) -> Result<NoteDetail, FfiError> {
        let note_id = parse_id(&id)?;
        let n = self.store.note(note_id)?;
        let pinned = self.store.placed_note_ids()?.contains(&note_id);
        Ok(NoteDetail {
            id,
            title: n.title.clone(),
            content: n.content.clone(),
            color: n.color.clone(),
            rev: n.rev,
            op_id: n.op_id.to_string(),
            deleted: n.deleted,
            pinned,
            conflict: n.conflict,
            updated_at_ms: n.updated_at.timestamp_millis(),
            edited_here: n.edited_by == self.store.device_id(),
            attachment_count: n.attachments.len() as u32,
            device_keys: self.store.placed_devices_of(note_id)?,
        })
    }

    /// 新しい付箋を作る（編集画面で何か書いてから作る。空の付箋は作らない）。ID を返す
    pub fn create_note(
        &self,
        title: String,
        content: String,
        color: String,
        pinned: bool,
    ) -> Result<String, FfiError> {
        let r = self.store.create_note_titled(&title, &content, &color)?;
        if pinned {
            self.set_pinned_inner(r.note_id, true)?;
        }
        self.sync_now();
        Ok(r.note_id.to_string())
    }

    /// 編集を保存する。本文が変わっていれば（タイトルも含めた）edit 版、タイトルだけなら title 版。
    /// `base_op` は編集を始めたときの版の操作 ID（[`NoteDetail::op_id`]）。版を作ったら true（どちらの場合も下書きは消す）
    pub fn save_note(
        &self,
        id: String,
        title: String,
        content: String,
        base_op: Option<String>,
    ) -> Result<bool, FfiError> {
        let note_id = parse_id(&id)?;
        // 番号ではなく操作 ID で覚えておき、今の番号に直す（仮番号が同期で確定番号に変わっても追える。
        // 番号のままだと見つからず、自分の続きの編集なのにサーバーで競合の印が付く）
        let base_rev = match base_op {
            Some(op) => self.store.rev_of_op(note_id, parse_id(&op)?)?,
            None => None,
        };
        // 編集中に挿入した添付（本文に参照があり、まだ付箋に付いていないもの）も版に含める
        let mut attachments = self.store.note(note_id)?.attachments;
        for a in markdown::extract_attachment_refs(&content) {
            if !attachments.contains(&a) && self.store.attachment(a).is_ok() {
                attachments.push(a);
            }
        }
        let r = self.store.save_edit_titled(
            note_id,
            Some(&title),
            &content,
            Some(attachments),
            base_rev,
        )?;
        if r.is_some() {
            self.sync_now();
        }
        Ok(r.is_some())
    }

    /// 整形表示のチェックボックスを切り替える（すぐ edit 版を作る）。位置が古ければ何もしないで false
    pub fn toggle_task(
        &self,
        id: String,
        marker_start: u64,
        marker_end: u64,
        checked: bool,
    ) -> Result<bool, FfiError> {
        let note_id = parse_id(&id)?;
        let n = self.store.note(note_id)?;
        let Some(content) = doc::toggle_task(
            &n.content,
            marker_start as usize..marker_end as usize,
            checked,
        ) else {
            return Ok(false);
        };
        let r = self.store.save_edit(note_id, &content, None, Some(n.rev))?;
        self.sync_now();
        Ok(r.is_some())
    }

    pub fn set_color(&self, id: String, color: String) -> Result<(), FfiError> {
        if self.store.set_color(parse_id(&id)?, &color)?.is_some() {
            self.sync_now();
        }
        Ok(())
    }

    /// ごみ箱へ
    pub fn trash_note(&self, id: String) -> Result<(), FfiError> {
        if self.store.trash(parse_id(&id)?)?.is_some() {
            self.sync_now();
        }
        Ok(())
    }

    /// ごみ箱から戻す
    pub fn restore_note(&self, id: String) -> Result<(), FfiError> {
        if self.store.restore(parse_id(&id)?)?.is_some() {
            self.sync_now();
        }
        Ok(())
    }

    /// ピン留め（＝ この端末に貼る。D-024）
    pub fn set_pinned(&self, id: String, pinned: bool) -> Result<(), FfiError> {
        self.set_pinned_inner(parse_id(&id)?, pinned)?;
        self.sync_now();
        Ok(())
    }

    /// 下書きを保存する（編集中に数秒ごと）
    pub fn save_draft(&self, id: String, content: String) -> Result<(), FfiError> {
        Ok(self.store.save_draft(parse_id(&id)?, &content)?)
    }

    pub fn clear_draft(&self, id: String) -> Result<(), FfiError> {
        Ok(self.store.clear_draft(parse_id(&id)?)?)
    }

    /// 残っている下書き（ごみ箱・削除済みの付箋の分は除く）
    pub fn drafts(&self) -> Result<Vec<DraftInfo>, FfiError> {
        Ok(self
            .store
            .drafts()?
            .into_iter()
            .filter(|d| self.store.note(d.note_id).is_ok_and(|n| !n.deleted))
            .map(|d| DraftInfo {
                note_id: d.note_id.to_string(),
                content: d.content,
            })
            .collect())
    }
}

impl FusenCore {
    /// ピン留めは配置の行の visible（座標は使わないので 0）
    fn set_pinned_inner(&self, note_id: Uuid, pinned: bool) -> Result<(), FfiError> {
        let p = match self.store.placement(note_id)? {
            Some(mut p) => {
                p.visible = pinned;
                p
            }
            None if !pinned => return Ok(()),
            None => Placement {
                note_id,
                monitor_key: None,
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
                always_on_top: false,
                visible: true,
            },
        };
        Ok(self.store.set_placement(&p)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_positions_round_trip() {
        let s = "あ😀b";
        assert_eq!(utf16_to_byte(s, 0), 0);
        assert_eq!(utf16_to_byte(s, 1), 3);
        assert_eq!(utf16_to_byte(s, 3), 7);
        assert_eq!(utf16_to_byte(s, 99), s.len());
        assert_eq!(byte_to_utf16(s, 7), 3);
    }

    #[test]
    fn snippet_uses_utf16_positions() {
        // 「あ」の行の後ろにカーソル（UTF-16 で 1）
        let r = insert_snippet("あ".into(), 1, 1, SnippetKind::Checkbox);
        // 行ごと置き換える（「あ」は UTF-16 で 1、置き換えた後の行末は 7）
        assert_eq!((r.start, r.end, r.text.as_str()), (0, 1, "- [ ] あ"));
        assert_eq!((r.sel_start, r.sel_end), (7, 7));
    }

    #[test]
    fn edit_flow_creates_pins_saves_and_toggles() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let core = FusenCore::open(dir.path().to_string_lossy().into_owned())?;
        let id = core.create_note("買い物".into(), "- [ ] 牛乳".into(), "green".into(), true)?;
        let n = core.get_note(id.clone())?;
        assert!(n.pinned && n.edited_here);
        assert_eq!(n.title, "買い物");

        let blocks = render_markdown(n.content.clone());
        let Some(MdBlock::Item {
            marker:
                MdMarker::Task {
                    marker_start: Some(s),
                    marker_end: Some(e),
                    ..
                },
            ..
        }) = blocks.first()
        else {
            panic!("{blocks:?}")
        };
        assert!(core.toggle_task(id.clone(), *s, *e, true)?);
        assert_eq!(core.get_note(id.clone())?.content, "- [x] 牛乳");
        // 古い位置（文字の途中）は書き換えない
        assert!(!core.toggle_task(id.clone(), 1, 4, false)?);

        core.save_draft(id.clone(), "書きかけ".into())?;
        assert_eq!(core.drafts()?.len(), 1);
        assert!(core.save_note(
            id.clone(),
            "買い物".into(),
            "- [x] 牛乳\n- [ ] パン".into(),
            Some(n.op_id)
        )?);
        assert!(core.drafts()?.is_empty());

        // 送信が済んで仮番号が確定番号に変わっても、操作 ID で覚えた版を土台にできる
        // （番号のままだと見つからず、自分の続きの編集が競合になっていた）
        let head = core.get_note(id.clone())?;
        let note_id = parse_id(&id)?;
        for p in core.store.pending_revisions()? {
            core.store.confirm_revision(
                note_id,
                p.rev,
                fusen_proto::PushRevisionResponse {
                    rev: 100 + p.rev.abs(),
                    server_seq: 100 + p.rev.abs(),
                    conflict: false,
                },
            )?;
        }
        let confirmed = core.get_note(id.clone())?.rev;
        assert!(confirmed > 0);
        assert!(core.save_note(
            id.clone(),
            "買い物".into(),
            "- [ ] 卵".into(),
            Some(head.op_id)
        )?);
        let pending = core.store.pending_revisions()?;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].base_rev, Some(confirmed));

        core.set_pinned(id.clone(), false)?;
        assert!(!core.get_note(id.clone())?.pinned);
        core.trash_note(id.clone())?;
        assert!(core.get_note(id)?.deleted);
        Ok(())
    }
}
