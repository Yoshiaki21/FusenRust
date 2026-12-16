//! 付箋の本文に書いたスライドショウの状態と表示（D-021）。
//!
//! - 命令の読み取りは `fusen_core::slideshow`。ここでは画像の一覧・順番・切り替え・表示を扱う
//! - 表示用の本文では、命令の行を独立した段落の `![スライドショウ](fusen-slideshow:<番号>)` に
//!   置き換え、TextView の独自のブロック（`parse_block` / `render_block`）として描く。
//!   TextView の画像ではクリックを受け取れないため
//! - 場所は `添付`・`local:`（ローカルフォルダ）・`nextcloud:`（通信は `nextcloud.rs`）

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fusen_core::slideshow::{SlideSource, Slideshow, SlideshowLine, matches_pattern, natural_cmp};
use fusen_core::{AttachmentMeta, Store};
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, markdown_ast};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uuid::Uuid;

use crate::app;
use crate::nextcloud::RemoteFile;

/// 表示用の本文でスライドショウを指す URL の接頭辞
pub const SCHEME: &str = "fusen-slideshow:";
/// TextView の独自のブロックの名前
pub const BLOCK_NAME: &str = "fusen-slideshow";

/// スライドショウに使える画像の形式（gif は 1 枚目だけ）
pub fn is_slide_image(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/jxl" | "image/webp" | "image/gif"
    )
}

/// 表示用の本文で、命令の行を独立した段落の画像の記法に置き換える指定を作る。
///
/// 前の行の改行・行頭の空白・行末の改行も含めて置き換え、前後に空行を入れて段落を分ける
/// （同じ段落の中の文字と一緒にならないよう。独自のブロックは段落 1 つ分を置き換えるため）。
pub fn display_replacements(content: &str, lines: &[SlideshowLine]) -> Vec<(Range<usize>, String)> {
    let mut out: Vec<(Range<usize>, String)> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let before = &content[..l.range.start];
        let indent = before.trim_end_matches([' ', '\t']);
        let start = if let Some(s) = indent.strip_suffix("\r\n") {
            s.len()
        } else if let Some(s) = indent.strip_suffix('\n') {
            s.len()
        } else {
            l.range.start
        };
        // 命令が続けて並ぶと、前の命令の行末の改行と重なるので、前の置き換えの後ろから始める
        let start = out.last().map_or(start, |(r, _)| start.max(r.end));
        let rest = &content[l.range.end..];
        let newline = if rest.starts_with("\r\n") {
            2
        } else if rest.starts_with('\n') {
            1
        } else {
            0
        };
        out.push((
            start..l.range.end + newline,
            format!("\n\n![スライドショウ]({SCHEME}{i})\n\n"),
        ));
    }
    out
}

/// スライドショウの 1 枚
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// 画像を区別する鍵（添付は添付の ID、ローカルフォルダはファイルのパス、Nextcloud はパスと etag）
    pub key: String,
    /// ファイル名（順番と「続きから」に使う）
    pub name: String,
    /// この端末のファイル（Nextcloud は取ってくるまで分からないので空）
    pub path: PathBuf,
    pub mime: String,
    /// Nextcloud の画像（表示する前に取ってくる）
    pub remote: Option<RemoteFile>,
}

impl Item {
    /// Nextcloud の一覧の 1 つから作る
    pub fn from_remote(file: RemoteFile) -> Self {
        Self {
            key: format!("nextcloud:{}#{}", file.href, file.etag),
            name: file.name.clone(),
            path: PathBuf::new(),
            mime: file.mime.clone(),
            remote: Some(file),
        }
    }
}

/// 添付からスライドショウの画像を選ぶ。戻り値の 2 つ目は、条件に合うが実体がまだこの端末にない数
pub fn attachment_items(
    store: &Store,
    attachments: &[AttachmentMeta],
    patterns: &[String],
) -> (Vec<Item>, usize) {
    let mut missing = 0;
    let items = attachments
        .iter()
        .filter(|a| is_slide_image(&a.mime))
        .filter(|a| {
            patterns.is_empty() || patterns.iter().any(|p| matches_pattern(p, &a.file_name))
        })
        .filter_map(|a| match store.blob_path(a.attachment_id) {
            Ok(Some(path)) => Some(Item {
                key: a.attachment_id.to_string(),
                name: a.file_name.clone(),
                path,
                mime: a.mime.clone(),
                remote: None,
            }),
            _ => {
                missing += 1;
                None
            }
        })
        .collect();
    (items, missing)
}

/// ファイル名の拡張子から、スライドショウに使える画像の形式を返す
pub fn slide_mime_for(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "jxl" => "image/jxl",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    })
}

/// ローカルフォルダの画像を集める（サブフォルダは読まない。隠しファイルは除く）。
/// フォルダの中身が多いときやネットワークのフォルダもあるので、バックグラウンドで呼ぶ
pub fn scan_folder(dir: &Path) -> std::io::Result<Vec<Item>> {
    let mut items = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Some(mime) = slide_mime_for(&path) else {
            continue;
        };
        // リンクの先がファイルかも確かめる
        if !path.is_file() {
            continue;
        }
        items.push(Item {
            key: path.to_string_lossy().to_string(),
            name,
            path,
            mime: mime.to_string(),
            remote: None,
        });
    }
    Ok(items)
}

/// 1 つのスライドショウの状態
pub struct Show {
    /// この付箋の中で区別するための番号（同じ命令を 2 回書いても別のものとして扱う）
    pub id: u64,
    /// 本文に書いた命令
    pub line: SlideshowLine,
    items: Vec<Item>,
    /// 表示する順番（`items` の添字）
    order: Vec<usize>,
    /// `order` の中の今の位置
    pos: usize,
    /// 条件に合うが実体がまだない添付の数（届いたら一覧を作り直す）
    pub missing: usize,
    /// 画像がないときに枠に出す案内
    pub status: Option<String>,
    /// ローカルフォルダ: 読んでいるフォルダ
    pub folder: Option<PathBuf>,
    /// Nextcloud: 読んでいるアカウントとパス（設定が変わったら読み直すための目印）
    pub remote: Option<String>,
    /// Nextcloud につながらず、前回の一覧で表示しているときの理由
    pub offline: Option<String>,
    /// フォルダの一覧を最後に読んだ時刻（読み直しの判断に使う）
    pub scanned_at: Option<Instant>,
    pub scanning: bool,
    pub paused: bool,
    next_at: Instant,
    /// 表示中の画像と、その鍵
    pub frame: Option<(String, Arc<RenderImage>)>,
    /// 表示中の画像をデコードしたときの枠の幅（物理ピクセル）。付箋が広がったら読み直す
    pub frame_width: u32,
    /// 読み込みの世代（古い読み込みの結果を捨てるため）
    pub generation: u64,
    /// 画像の一覧が届いたら続きの位置にする名前（ローカルフォルダは一覧が後から届くため）
    resume: Option<String>,
    /// 読み込み中の添付と、デコードしている幅（同じ読み込みを重ねないため）
    pub loading: Option<(String, u32)>,
    rng: u64,
}

impl Show {
    /// `saved` は前回最後に表示したファイルの名前（続きから表示する。ランダムのときは使わない）
    pub fn new(line: SlideshowLine, items: Vec<Item>, missing: usize, saved: Option<&str>) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            ^ (line.range.start as u64).wrapping_mul(0x2545_F491_4F6C_DD1D);
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut show = Self {
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            line,
            items: Vec::new(),
            order: Vec::new(),
            pos: 0,
            missing,
            status: None,
            folder: None,
            remote: None,
            offline: None,
            scanned_at: None,
            scanning: false,
            paused: false,
            next_at: Instant::now(),
            frame: None,
            frame_width: 0,
            generation: 0,
            loading: None,
            resume: None,
            rng: seed | 1,
        };
        if show.config().is_some_and(|c| !c.random) {
            show.resume = saved.map(str::to_string);
        }
        show.set_items(items);
        show.restart_timer();
        show
    }

    /// 読み取れた命令（書き間違いなら `None`）
    pub fn config(&self) -> Option<&Slideshow> {
        self.line.parsed.as_ref().ok()
    }

    /// 画像の一覧を入れ替える。表示中の画像が残っていれば、その位置から続ける
    pub fn set_items(&mut self, mut items: Vec<Item>) {
        items.sort_by(|a, b| natural_cmp(&a.name, &b.name).then_with(|| a.key.cmp(&b.key)));
        if items == self.items {
            return;
        }
        let current = self.current().map(|i| i.key.clone());
        self.items = items;
        self.order = (0..self.items.len()).collect();
        if self.config().is_some_and(|c| c.random) {
            self.shuffle(None);
        }
        self.pos = current
            .and_then(|id| self.order.iter().position(|&i| self.items[i].key == id))
            .unwrap_or(0);
        // 初めて画像がそろったときは、前回の続きから
        if !self.items.is_empty()
            && let Some(saved) = self.resume.take()
        {
            self.pos = resume_position(&self.items, &self.order, &saved);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 今表示する画像
    pub fn current(&self) -> Option<&Item> {
        self.order.get(self.pos).and_then(|&i| self.items.get(i))
    }

    /// 次へ進める時刻になったか（止めている・1 枚以下なら進めない）
    pub fn is_due(&self, now: Instant) -> bool {
        !self.paused && self.items.len() > 1 && self.config().is_some() && now >= self.next_at
    }

    /// 次の画像へ進む。ランダムなら一周するたびに並べ直す（同じ画像が続かないように）
    pub fn advance(&mut self) {
        if self.order.is_empty() {
            return;
        }
        self.pos += 1;
        if self.pos >= self.order.len() {
            self.pos = 0;
            if self.config().is_some_and(|c| c.random) {
                let last = self.order.last().copied();
                self.shuffle(last);
            }
        }
        self.restart_timer();
    }

    /// 一時停止 ⇔ 再開。再開したら、そこから間隔をあけて次へ進む
    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.restart_timer();
    }

    fn restart_timer(&mut self) {
        let secs = self.config().map_or(5, |c| c.interval_secs);
        self.next_at = Instant::now() + Duration::from_secs(u64::from(secs));
    }

    /// 順番をばらばらにする（Fisher–Yates）。`avoid_first` は先頭に来ないようにする画像
    fn shuffle(&mut self, avoid_first: Option<usize>) {
        for i in (1..self.order.len()).rev() {
            let j = (self.next_random() % (i as u64 + 1)) as usize;
            self.order.swap(i, j);
        }
        if self.order.len() > 1 && self.order.first().copied() == avoid_first {
            self.order.swap(0, 1);
        }
    }

    /// xorshift64（依存を増やさないため。順番を混ぜるだけなので質は問わない）
    fn next_random(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }
}

/// 前回最後に表示した名前から、続きの位置を探す。なくなっていたら名前順でその次のもの
fn resume_position(items: &[Item], order: &[usize], saved: &str) -> usize {
    order
        .iter()
        .position(|&i| items[i].name == saved)
        .or_else(|| {
            order
                .iter()
                .position(|&i| natural_cmp(&items[i].name, saved).is_gt())
        })
        .unwrap_or(0)
}

/// 命令の場所を表示用の文字にする（画像がないときの案内に使う）
pub fn describe_source(source: &SlideSource) -> String {
    match source {
        SlideSource::Attachments { patterns } if patterns.is_empty() => "添付".into(),
        SlideSource::Attachments { patterns } => format!("添付:{}", patterns.join("|")),
        SlideSource::Nextcloud { path } => format!("nextcloud:{path}"),
        SlideSource::Local { name } => format!("local:{name}"),
    }
}

// ----------------------------------------------------------------------
// 表示
// ----------------------------------------------------------------------

/// 独自のブロックを描くための、スライドショウ 1 つ分の表示の内容
#[derive(Clone)]
pub enum SlideView {
    /// 画像（読み込み中は `None`）
    Frame {
        image: Option<Arc<RenderImage>>,
        aspect: (u32, u32),
        /// 付箋に収めるために縮めた幅（論理ピクセル。`None` なら本文の幅いっぱい。D-020）
        width: Option<f32>,
        paused: bool,
        /// Nextcloud につながらず、前回の一覧とキャッシュで表示している
        offline: bool,
    },
    /// 枠の中に案内を出す（画像がない・まだ使えない場所）
    Message {
        aspect: (u32, u32),
        width: Option<f32>,
        text: String,
    },
    /// 書き間違い: 命令の文字と理由を出す
    Error { text: String, message: String },
}

/// 表示用の本文の `![スライドショウ](fusen-slideshow:<番号>)` だけの段落を、独自のブロックにする
pub fn parse_block(
    node: &markdown_ast::Node,
    _cx: &MarkdownParseContext<'_>,
) -> Option<MarkdownNode> {
    let markdown_ast::Node::Paragraph(p) = node else {
        return None;
    };
    let [markdown_ast::Node::Image(img)] = p.children.as_slice() else {
        return None;
    };
    let index: usize = img.url.strip_prefix(SCHEME)?.parse().ok()?;
    Some(MarkdownNode::new(BLOCK_NAME, index).text("スライドショウ"))
}

/// 独自のブロックを描く。クリック（1 回目）で一時停止 ⇔ 再開
pub fn render_block(
    node: &MarkdownNode,
    views: &HashMap<usize, SlideView>,
    note_id: Uuid,
) -> AnyElement {
    let Some(&index) = node.data::<usize>() else {
        return div().into_any_element();
    };
    let Some(view) = views.get(&index) else {
        return div().into_any_element();
    };
    let frame_box = |aspect: (u32, u32), width: Option<f32>| {
        div()
            .relative()
            .my_1()
            .when_some(width, |d, w| d.w(px(w)))
            .when(width.is_none(), |d| d.w_full())
            .aspect_ratio(aspect.0 as f32 / aspect.1 as f32)
            .overflow_hidden()
    };
    match view {
        SlideView::Frame {
            image,
            aspect,
            width,
            paused,
            offline,
        } => frame_box(*aspect, *width)
            .id(("slideshow", index))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                // ダブルクリック（2 回目）は付箋の編集に回す
                if ev.click_count != 1 {
                    return;
                }
                cx.stop_propagation();
                app::toggle_slideshow_pause(cx, note_id, index);
            })
            .when_some(image.clone(), |d, image| {
                d.child(
                    // 枠に対して絶対配置にして枠いっぱいに広げる。流れの中に置くと、高さの 100% が
                    // 縦横比で決めた枠の高さにならず、縦長の画像が枠からはみ出して下が切れるため
                    img(ImageSource::Render(image))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
            .when(*paused, |d| d.child(pause_mark()))
            .when(*offline, |d| d.child(offline_mark()))
            .into_any_element(),
        SlideView::Message {
            aspect,
            width,
            text,
        } => frame_box(*aspect, *width)
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(rgba(0x0000000d))
            .px_2()
            .text_xs()
            .text_color(rgba(0x00000099))
            .child(div().w_full().text_center().child(text.clone()))
            .into_any_element(),
        SlideView::Error { text, message } => div()
            .my_1()
            .flex()
            .flex_col()
            .child(text.clone())
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0xc62828))
                    .child(format!("⚠ {message}")),
            )
            .into_any_element(),
    }
}

/// Nextcloud につながらないときの印（左下）
fn offline_mark() -> impl IntoElement {
    div()
        .absolute()
        .bottom_1()
        .left_1()
        .px_1()
        .rounded_md()
        .bg(rgba(0x00000080))
        .text_color(rgb(0xffffff))
        .text_xs()
        .whitespace_nowrap()
        .child("オフライン")
}

/// 一時停止中の印（右上の縦棒 2 本）
fn pause_mark() -> impl IntoElement {
    let bar = || div().w(px(3.)).h(px(10.)).rounded_sm().bg(rgb(0xffffff));
    div()
        .absolute()
        .top_1()
        .right_1()
        .flex()
        .gap(px(3.))
        .p(px(4.))
        .rounded_md()
        .bg(rgba(0x00000080))
        .child(bar())
        .child(bar())
}

#[cfg(test)]
mod tests {
    // gpui_kit::* には gpui の test 属性マクロが含まれ、#[test] と衝突するので必要なものだけ使う
    use super::{Item, SCHEME, Show, display_replacements, resume_position};
    use fusen_core::slideshow::parse_slideshows;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn items(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|n| Item {
                key: Uuid::now_v7().to_string(),
                name: n.to_string(),
                path: PathBuf::from(n),
                mime: "image/png".into(),
                remote: None,
            })
            .collect()
    }

    fn show(directive: &str, names: &[&str], saved: Option<&str>) -> Show {
        let line = parse_slideshows(directive).remove(0);
        Show::new(line, items(names), 0, saved)
    }

    fn sequence(s: &mut Show, n: usize) -> Vec<String> {
        (0..n)
            .map(|_| {
                let name = s.current().unwrap().name.clone();
                s.advance();
                name
            })
            .collect()
    }

    #[test]
    fn shows_in_natural_order_and_wraps() {
        let mut s = show(
            "slideshow(添付)",
            &["画像10.png", "画像2.png", "画像1.png"],
            None,
        );
        assert_eq!(
            sequence(&mut s, 4),
            ["画像1.png", "画像2.png", "画像10.png", "画像1.png"]
        );
    }

    #[test]
    fn resumes_from_saved_name() {
        let names = ["a1.png", "a2.png", "a3.png"];
        let s = show("slideshow(添付)", &names, Some("a2.png"));
        assert_eq!(s.current().unwrap().name, "a2.png");
        // なくなっていたら名前順でその次
        let s = show("slideshow(添付)", &["a1.png", "a3.png"], Some("a2.png"));
        assert_eq!(s.current().unwrap().name, "a3.png");
        // 最後より後ろなら最初から
        let s = show("slideshow(添付)", &names, Some("z.png"));
        assert_eq!(s.current().unwrap().name, "a1.png");
        assert_eq!(resume_position(&[], &[], "x"), 0);
    }

    #[test]
    fn random_visits_every_image_each_round() {
        let names = ["1.png", "2.png", "3.png", "4.png", "5.png"];
        let mut s = show("slideshow(添付, ランダム)", &names, Some("3.png"));
        for _ in 0..3 {
            let mut round = sequence(&mut s, names.len());
            round.sort();
            assert_eq!(round, names);
        }
    }

    #[test]
    fn keeps_current_image_when_items_change() {
        let mut s = show("slideshow(添付)", &["a.png", "b.png", "c.png"], None);
        s.advance();
        assert_eq!(s.current().unwrap().name, "b.png");
        let mut next = items(&["0.png"]);
        next.extend(s.items.clone());
        s.set_items(next);
        assert_eq!(s.current().unwrap().name, "b.png");
    }

    #[test]
    fn pause_and_single_image_do_not_advance() {
        let far = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        let mut s = show("slideshow(添付, 1秒)", &["a.png", "b.png"], None);
        assert!(s.is_due(far));
        s.toggle_pause();
        assert!(!s.is_due(far));
        let one = show("slideshow(添付, 1秒)", &["a.png"], None);
        assert!(!one.is_due(far));
        let bad = show("slideshow(写真)", &["a.png", "b.png"], None);
        assert!(!bad.is_due(far));
    }

    #[test]
    fn directive_lines_become_standalone_paragraphs() {
        let content = "前\nslideshow(添付)\n後";
        let lines = parse_slideshows(content);
        let r = display_replacements(content, &lines);
        let d = fusen_core::markdown::display_text(content, |_| None, &r);
        assert_eq!(d.text, format!("前\n\n![スライドショウ]({SCHEME}0)\n\n後"));
        // 同じ命令が続けて並んでも、両方とも置き換える
        let content = "slideshow(添付)\nslideshow(添付)\r\nslideshow(添付)";
        let lines = parse_slideshows(content);
        let r = display_replacements(content, &lines);
        let d = fusen_core::markdown::display_text(content, |_| None, &r);
        for i in 0..3 {
            assert!(d.text.contains(&format!("({SCHEME}{i})")), "{:?}", d.text);
        }
        assert!(!d.text.contains("slideshow("));
        // 段落の先頭・最後・字下げ・CRLF
        for content in [
            "slideshow(添付)",
            "前\r\n  slideshow(添付)\r\n後",
            "- [ ] a\nslideshow(添付)",
        ] {
            let lines = parse_slideshows(content);
            let r = display_replacements(content, &lines);
            let d = fusen_core::markdown::display_text(content, |_| None, &r);
            assert!(!d.text.contains('\\'), "{content:?} → {:?}", d.text);
            assert!(
                d.text
                    .contains(&format!("\n\n![スライドショウ]({SCHEME}0)\n\n"))
            );
        }
    }

    #[test]
    fn scans_images_in_folder_only() {
        let dir = std::env::temp_dir().join(format!("fusen-scan-{}", Uuid::now_v7()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in [
            "a.JPG",
            "b.png",
            "c.txt",
            ".hidden.png",
            "sub/d.png",
            "e.webp",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let mut names: Vec<String> = super::scan_folder(&dir)
            .unwrap()
            .into_iter()
            .map(|i| format!("{} {}", i.name, i.mime))
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["a.JPG image/jpeg", "b.png image/png", "e.webp image/webp"]
        );
        assert!(super::scan_folder(&dir.join("ない")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resumes_when_items_arrive_later() {
        let line = parse_slideshows("slideshow(local:旅行)").remove(0);
        let mut s = Show::new(line, Vec::new(), 0, Some("b.png"));
        assert!(s.current().is_none());
        s.set_items(items(&["a.png", "b.png", "c.png"]));
        assert_eq!(s.current().unwrap().name, "b.png");
    }
}
