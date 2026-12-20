//! 履歴（版の一覧・過去の版に戻す）とごみ箱の完全削除。docs/android-spec.md 7.6・7.7

use fusen_core::CoreError;
use fusen_proto::{Revision, RevisionKind};

use crate::FusenCore;
use crate::edit::parse_id;
use crate::error::FfiError;

/// 版の操作の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RevisionKindInfo {
    Edit,
    Color,
    Attach,
    Detach,
    Delete,
    Restore,
    Revert,
    Title,
    Other,
}

impl From<RevisionKind> for RevisionKindInfo {
    fn from(k: RevisionKind) -> Self {
        match k {
            RevisionKind::Edit => Self::Edit,
            RevisionKind::Color => Self::Color,
            RevisionKind::Attach => Self::Attach,
            RevisionKind::Detach => Self::Detach,
            RevisionKind::Delete => Self::Delete,
            RevisionKind::Restore => Self::Restore,
            RevisionKind::Revert => Self::Revert,
            RevisionKind::Title => Self::Title,
            RevisionKind::Other => Self::Other,
        }
    }
}

/// 履歴の 1 行（版 1 つ）
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RevisionInfo {
    /// 版の番号（未送信の間は負の仮番号。同期で変わるので、戻すときはすぐ使う）
    pub rev: i64,
    pub kind: RevisionKindInfo,
    /// この端末で作った版か
    pub here: bool,
    /// 作った端末の表示名（他の端末の名前は版にないので、端末 ID の先頭で見分ける）
    pub device_label: String,
    /// 端末の時刻（エポックからのミリ秒）
    pub edited_at_ms: i64,
    pub conflict: bool,
    /// まだサーバーに送っていない
    pub pending: bool,
    pub title: String,
    pub content: String,
    pub color: String,
    pub deleted: bool,
    /// 最新の版か
    pub is_head: bool,
}

/// 完全削除の結果
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PurgeResult {
    pub purged: u32,
    /// 未送信の版があって削除しなかった付箋（同期してからもう一度）
    pub skipped_unsent: u32,
}

#[uniffi::export]
impl FusenCore {
    /// 付箋の全版（新しい順）
    pub fn history(&self, note_id: String) -> Result<Vec<RevisionInfo>, FfiError> {
        let revs = self.store.history(parse_id(&note_id)?)?;
        let last = revs.len().saturating_sub(1);
        let me = self.store.device_id();
        Ok(revs
            .into_iter()
            .enumerate()
            .map(|(i, r)| self.revision_info(r, i == last, me))
            .rev()
            .collect())
    }

    /// 過去の版に戻す（その版の本文・色・添付で `revert` 版を作る）
    pub fn revert_note(&self, note_id: String, rev: i64) -> Result<(), FfiError> {
        self.store.revert(parse_id(&note_id)?, rev)?;
        self.sync_now();
        Ok(())
    }

    /// ごみ箱の付箋をこの端末から完全に削除する（D-014）。
    /// 同期している端末では、未送信の版がある付箋は削除しない（他の端末でごみ箱に入らないままになるため）
    pub fn purge_notes(&self, ids: Vec<String>) -> Result<PurgeResult, FfiError> {
        let allow_unsent = !self.sync_configured();
        let mut result = PurgeResult {
            purged: 0,
            skipped_unsent: 0,
        };
        for id in ids {
            match self.store.purge(parse_id(&id)?, allow_unsent) {
                Ok(()) => result.purged += 1,
                Err(CoreError::UnsentRevisions(_)) => result.skipped_unsent += 1,
                Err(e) => return Err(e.into()),
            }
        }
        if result.purged > 0 {
            self.sync_now();
        }
        Ok(result)
    }

    /// ごみ箱を空にする
    pub fn empty_trash(&self) -> Result<PurgeResult, FfiError> {
        let ids = self
            .store
            .list_trash()?
            .into_iter()
            .map(|n| n.note_id.to_string())
            .collect();
        self.purge_notes(ids)
    }
}

impl FusenCore {
    fn revision_info(&self, r: Revision, is_head: bool, me: uuid::Uuid) -> RevisionInfo {
        let here = r.device_id == me;
        RevisionInfo {
            rev: r.rev,
            kind: r.kind.into(),
            here,
            device_label: if here {
                "この端末".to_string()
            } else {
                format!("端末 {}", &r.device_id.to_string()[..8])
            },
            edited_at_ms: r.edited_at.timestamp_millis(),
            conflict: r.conflict,
            pending: r.server_seq.is_none(),
            title: r.title,
            content: r.content,
            color: r.color,
            deleted: r.deleted,
            is_head,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_revert_and_purge() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let core = FusenCore::open(dir.path().to_string_lossy().into_owned())?;
        let id = core.create_note(String::new(), "最初".into(), "yellow".into(), false)?;
        let n = core.get_note(id.clone())?;
        core.save_note(id.clone(), String::new(), "二番目".into(), Some(n.op_id))?;

        let h = core.history(id.clone())?;
        assert_eq!(h.len(), 2);
        assert!(h[0].is_head && h[0].here && h[0].pending);
        assert_eq!(h[0].content, "二番目");
        assert_eq!(h[1].kind, RevisionKindInfo::Edit);

        core.revert_note(id.clone(), h[1].rev)?;
        let h = core.history(id.clone())?;
        assert_eq!(h[0].kind, RevisionKindInfo::Revert);
        assert_eq!(core.get_note(id.clone())?.content, "最初");

        // 同期していない端末では、未送信でも完全に削除できる
        core.trash_note(id.clone())?;
        let r = core.empty_trash()?;
        assert_eq!((r.purged, r.skipped_unsent), (1, 0));
        assert!(core.list_trash()?.is_empty());
        Ok(())
    }
}
