//! 添付（docs/android-spec.md 6.2・7.4）。
//!
//! - 取り込みは Kotlin がコピーした一時ファイルのパスで受け取る（大きなファイルを JNI のバイト列で渡さないため）
//! - 画像は Android で表示できる PNG に変換し、縮小してキャッシュする（JXL は Android で表示できないので jxl-oxide で変換する）
//! - 実体がまだない添付は、同期サービスでサーバーから取得する（[`FusenCore::fetch_attachment`]）

use std::io::BufReader;
use std::path::{Path, PathBuf};

use fusen_core::{AttachmentMeta, markdown};
use image::ImageDecoder as _;

use crate::FusenCore;
use crate::edit::parse_id;
use crate::error::FfiError;

/// 1 ファイルの上限（デスクトップの既定と同じ 500 MB）
pub const MAX_ATTACHMENT_BYTES: u64 = 500 * 1024 * 1024;

/// 縮小した画像のキャッシュの置き場所（データの場所の下）
const PREVIEW_DIR: &str = "previews";

/// 添付 1 つ
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentInfo {
    pub id: String,
    pub file_name: String,
    pub mime: String,
    pub size: u64,
    /// 本文中に画像として表示する形式か（PNG / JPEG / JXL）
    pub is_image: bool,
    /// この端末に実体があるか
    pub available: bool,
    /// 本文に書く参照（`![名前](attachment://id)` など）
    pub reference: String,
}

impl FusenCore {
    fn info(&self, meta: &AttachmentMeta) -> AttachmentInfo {
        let available = self
            .store
            .blobs()
            .path_for(&meta.sha256)
            .is_ok_and(|p| p.is_file());
        AttachmentInfo {
            id: meta.attachment_id.to_string(),
            file_name: meta.file_name.clone(),
            mime: meta.mime.clone(),
            size: meta.size,
            is_image: markdown::is_inline_image(&meta.mime),
            available,
            reference: markdown::reference_for(meta),
        }
    }

    fn preview_dir(&self) -> PathBuf {
        let root = self.store.blobs().root();
        root.parent().unwrap_or(root).join(PREVIEW_DIR)
    }
}

#[uniffi::export]
impl FusenCore {
    /// ファイルを添付として取り込む（版は作らない）。`file_name` が添付の名前になる。
    /// 付箋に付けるには、編集中なら本文に `reference` を挿入して保存し、整形表示中なら [`FusenCore::attach_to_note`] を呼ぶ
    pub fn import_attachment(
        &self,
        note_id: String,
        path: String,
        file_name: String,
    ) -> Result<AttachmentInfo, FfiError> {
        let meta = self.store.import_attachment_file_as(
            parse_id(&note_id)?,
            Path::new(&path),
            &file_name,
            MAX_ATTACHMENT_BYTES,
        )?;
        Ok(self.info(&meta))
    }

    /// 取り込んだ添付を付箋の末尾に付ける（整形表示中の操作。`attach` 版を作る）
    pub fn attach_to_note(&self, note_id: String, attachment_id: String) -> Result<(), FfiError> {
        let note_id = parse_id(&note_id)?;
        let attachment_id = parse_id(&attachment_id)?;
        let meta = self.store.attachment(attachment_id)?;
        let n = self.store.note(note_id)?;
        let content = markdown::append_reference(&n.content, &markdown::reference_for(&meta));
        if self
            .store
            .add_attachment(note_id, attachment_id, Some(&content))?
            .is_some()
        {
            self.sync_now();
        }
        Ok(())
    }

    /// 添付を付箋から外す（本文の参照も消す。`detach` 版を作る。実体は消さないので履歴から戻せる）
    pub fn detach_attachment(
        &self,
        note_id: String,
        attachment_id: String,
    ) -> Result<(), FfiError> {
        let note_id = parse_id(&note_id)?;
        let attachment_id = parse_id(&attachment_id)?;
        let n = self.store.note(note_id)?;
        let content = markdown::remove_reference(&n.content, attachment_id);
        if self
            .store
            .remove_attachment(note_id, attachment_id, Some(&content))?
            .is_some()
        {
            self.sync_now();
        }
        Ok(())
    }

    /// 付箋に付いている添付（本文から参照されていないものも含む）
    pub fn attachments(&self, note_id: String) -> Result<Vec<AttachmentInfo>, FfiError> {
        let n = self.store.note(parse_id(&note_id)?)?;
        Ok(self
            .store
            .attachments_of(&n)?
            .iter()
            .map(|m| self.info(m))
            .collect())
    }

    /// 添付 1 つの情報。メタデータがまだ届いていなければ None
    pub fn attachment(&self, attachment_id: String) -> Result<Option<AttachmentInfo>, FfiError> {
        match self.store.attachment(parse_id(&attachment_id)?) {
            Ok(m) => Ok(Some(self.info(&m))),
            Err(fusen_core::CoreError::AttachmentNotFound(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// 添付の実体のパス。この端末になければサーバーから取得して返す（終わるまで待つので IO スレッドから呼ぶ）
    pub fn fetch_attachment(&self, attachment_id: String) -> Result<String, FfiError> {
        let id = parse_id(&attachment_id)?;
        if let Some(p) = self.store.blob_path(id)? {
            return Ok(p.to_string_lossy().into_owned());
        }
        let rx = {
            let sync = self.sync.lock().unwrap_or_else(|e| e.into_inner());
            match sync.as_ref() {
                Some(s) => s.fetch(id),
                None => return Err(FfiError::Network("同期が動いていません".into())),
            }
        };
        let path = rx
            .recv_blocking()
            .map_err(|e| FfiError::Network(e.to_string()))?
            .map_err(FfiError::Network)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// 画像の添付を、縦横とも `max_px` 以下の PNG にしたファイルのパス（キャッシュする）。
    /// 実体がまだこの端末になければ None（[`FusenCore::fetch_attachment`] で取得してから呼び直す）
    pub fn image_preview(
        &self,
        attachment_id: String,
        max_px: u32,
    ) -> Result<Option<String>, FfiError> {
        let meta = self.store.attachment(parse_id(&attachment_id)?)?;
        let src = self.store.blobs().path_for(&meta.sha256)?;
        if !src.is_file() {
            return Ok(None);
        }
        // 中身（SHA-256）と大きさが同じなら同じ画像なので、それをキャッシュの名前にする
        let dir = self.preview_dir();
        let out = dir.join(format!("{}-{max_px}.png", meta.sha256));
        if !out.is_file() {
            std::fs::create_dir_all(&dir).map_err(|e| FfiError::Other(e.to_string()))?;
            let img = decode(&src, meta.mime == "image/jxl", max_px)
                .map_err(|e| FfiError::Other(format!("画像を読めません: {e}")))?;
            // 書きかけのファイルを読まないよう、別の名前で書いてから置き換える
            let tmp = dir.join(format!("{}-{max_px}.tmp", meta.sha256));
            img.save_with_format(&tmp, image::ImageFormat::Png)
                .map_err(|e| FfiError::Other(e.to_string()))?;
            std::fs::rename(&tmp, &out).map_err(|e| FfiError::Other(e.to_string()))?;
        }
        Ok(Some(out.to_string_lossy().into_owned()))
    }
}

/// 画像を読み、EXIF の向きに直し、縦横とも `max_px` 以下に縮める
fn decode(path: &Path, is_jxl: bool, max_px: u32) -> Result<image::DynamicImage, String> {
    let mut img = if is_jxl {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let decoder = jxl_oxide::integration::JxlDecoder::new(BufReader::new(file))
            .map_err(|e| e.to_string())?;
        image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?
    } else {
        let mut decoder = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_decoder()
            .map_err(|e| e.to_string())?;
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        img.apply_orientation(orientation);
        img
    };
    if img.width() > max_px || img.height() > max_px {
        img = img.resize(max_px, max_px, image::imageops::FilterType::Triangle);
    }
    // PNG で保存できる形にそろえる（16 ビットや浮動小数の JXL もあるため）
    Ok(image::DynamicImage::ImageRgba8(img.to_rgba8()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &Path, w: u32, h: u32) {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]));
        img.save_with_format(path, image::ImageFormat::Png)
            .expect("PNG を書けない");
    }

    #[test]
    fn import_attach_and_preview() {
        let dir = tempfile::tempdir().expect("一時フォルダ");
        let core = FusenCore::open(dir.path().join("data").to_string_lossy().into_owned())
            .expect("開けない");
        let id = core
            .create_note(String::new(), "本文".into(), "yellow".into(), false)
            .expect("作れない");
        let png = dir.path().join("tmp-upload");
        write_png(&png, 800, 400);

        let a = core
            .import_attachment(
                id.clone(),
                png.to_string_lossy().into_owned(),
                "写真.png".into(),
            )
            .expect("取り込めない");
        assert_eq!(a.file_name, "写真.png");
        assert_eq!(a.mime, "image/png");
        assert!(a.is_image && a.available);
        assert_eq!(a.reference, format!("![写真.png](attachment://{})", a.id));

        // 整形表示中に付ける → 本文の末尾に参照、添付の一覧に出る
        core.attach_to_note(id.clone(), a.id.clone())
            .expect("付けられない");
        let n = core.get_note(id.clone()).expect("読めない");
        assert!(n.content.ends_with(&format!("{}\n", a.reference)));
        assert_eq!(core.attachments(id.clone()).expect("一覧").len(), 1);

        // 縮小した PNG（長い辺が max_px）
        let p = core
            .image_preview(a.id.clone(), 200)
            .expect("変換できない")
            .expect("実体がない");
        let small = image::open(&p).expect("読めない");
        assert_eq!((small.width(), small.height()), (200, 100));
        // 2 回目はキャッシュを返す
        assert_eq!(
            core.image_preview(a.id.clone(), 200)
                .expect("変換")
                .as_deref(),
            Some(p.as_str())
        );

        // 外すと本文の参照も消える
        core.detach_attachment(id.clone(), a.id).expect("外せない");
        let n = core.get_note(id.clone()).expect("読めない");
        assert_eq!(n.content.trim(), "本文");
        assert!(core.attachments(id).expect("一覧").is_empty());
    }

    #[test]
    fn save_includes_attachments_inserted_while_editing() {
        let dir = tempfile::tempdir().expect("一時フォルダ");
        let core = FusenCore::open(dir.path().join("data").to_string_lossy().into_owned())
            .expect("開けない");
        let id = core
            .create_note(String::new(), "a".into(), "yellow".into(), false)
            .expect("作れない");
        let rev = core.get_note(id.clone()).expect("読めない").rev;
        let png = dir.path().join("x");
        write_png(&png, 4, 4);
        let a = core
            .import_attachment(
                id.clone(),
                png.to_string_lossy().into_owned(),
                "x.png".into(),
            )
            .expect("取り込めない");
        let content = format!("a\n{}\n", a.reference);
        assert!(
            core.save_note(id.clone(), String::new(), content, Some(rev))
                .expect("保存")
        );
        let n = core.get_note(id.clone()).expect("読めない");
        assert_eq!(n.attachment_count, 1);
    }
}
