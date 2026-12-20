//! 付箋 1 枚のウィンドウ（`docs/spec.md` 5.1, 5.2）。
//!
//! - 上部のバー: ドラッグで移動。最前面の切り替え・タイトル（ダブルクリックで編集）・色・メニュー
//! - 本文: 整形表示（Markdown）⇔ ダブルクリックで編集。フォーカスが外れたら保存
//! - 本文の下: 添付の一覧（チップ）
//! - 右下のつまみ: サイズ変更
//!
//! 移動・サイズ変更はウィンドウマネージャーの機能を使う。位置は KWin の制御スクリプトから届く（app.rs）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fusen_core::markdown::{self, ImagePlace, SCHEME, TableCell};
use fusen_core::slideshow::SlideSource;
use fusen_core::snippet::{self, Snippet};
use fusen_core::{AttachmentMeta, NoteSnapshot, Placement};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    notification::Notification,
    text::{MarkdownNode, MarkdownParseContext, markdown_ast},
};
// 枠線・表の色を変えられる gpui-base の TextView を使う（component の TextView の書式には枠線の色がない。D-031）
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uuid::Uuid;

use crate::nextcloud::{self, hash_of};
use crate::settings::{DEFAULT_NOTE_HEIGHT, DEFAULT_NOTE_WIDTH};
use crate::slideshow::{self, Show, SlideView};
use crate::{app, images, palette};

gpui_kit::actions!(fusen_note, [PasteAttachment]);

/// 区切り線の独自のブロックの名前
const RULE_BLOCK: &str = "fusen-rule";

/// 区切り線（`---`）を独自のブロックにする。
///
/// TextView は区切り線をテーマの枠線の色（ごく薄い灰色）で描き、色を変える設定がないため、
/// 淡い付箋の色の上では見えない。付箋の文字色を基にした色で自分で描く。
fn parse_rule(node: &markdown_ast::Node, _cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
    matches!(node, markdown_ast::Node::ThematicBreak(_))
        .then(|| MarkdownNode::new(RULE_BLOCK, ()).text("---"))
}

/// 区切り線を描く
fn render_rule() -> AnyElement {
    div()
        .py(rems(0.4))
        .child(div().h(px(1.)).bg(palette::rule()))
        .into_any_element()
}

/// 編集中の下書きを保存する間隔
const DRAFT_INTERVAL: Duration = Duration::from_secs(3);
/// スライドショウの切り替えを確かめる間隔
const SLIDESHOW_TICK: Duration = Duration::from_secs(1);
/// スライドショウのローカルフォルダを読み直す間隔
const LOCAL_RESCAN: Duration = Duration::from_secs(3 * 60);
/// Nextcloud のフォルダを読み直す間隔と、読めなかったときに読み直すまでの時間
const NEXTCLOUD_RESCAN: Duration = Duration::from_secs(10 * 60);
const NEXTCLOUD_RETRY: Duration = Duration::from_secs(60);

/// 本文の画像を付箋に収めるとき、これより低くは縮めない（論理ピクセル。D-020）
const MIN_IMAGE_HEIGHT: f32 = 48.0;
/// 表のセルの左右の余白と区切り線の幅（論理ピクセル。gpui-base の表の `px_3` と 1px の線）
const TABLE_CELL_PAD_X: f32 = 25.0;
/// 表の外枠の左右の線の幅
const TABLE_FRAME_X: f32 = 2.0;

/// 「＋」メニューの項目
#[derive(Clone, Copy, PartialEq, Eq)]
enum InsertItem {
    /// 画像・ファイルを選んで添付し、カーソルの位置に参照を挿入する
    /// （gpui のファイルを選ぶ画面は種類で絞れないので、Android の「画像を挿入」「ファイルを添付」を 1 つにまとめる）
    Attach,
    /// Markdown の挿入（D-023）
    Snippet(Snippet),
}

/// 編集の状態
struct EditSession {
    /// 編集を始めたときの版の操作 ID（競合の検出用）。
    /// 版の番号は同期で仮番号から確定番号に変わるので、番号ではなく操作 ID で覚える
    base_op: Uuid,
    /// 編集中に増減した添付（編集終了時の版にまとめる）
    attachments: Vec<Uuid>,
    /// 最後に保存した下書き
    last_draft: String,
}

pub struct NoteWindow {
    note_id: Uuid,
    snapshot: Option<NoteSnapshot>,
    /// 整形表示に渡す本文（改行をそのまま見せ、画像の幅を指定したもの。D-019, D-020）
    display: Option<markdown::DisplayText>,
    /// 付箋に収めるために画像に指定している幅（画像の URL → 論理ピクセル）。空なら縮めていない（D-020）
    image_widths: HashMap<String, u32>,
    /// 本文に出てくる画像とその場所（表のセルか。D-031）。本文を読んだときに作る
    image_places: Vec<ImagePlace>,
    /// 「＋」メニューから画像・ファイルを選んでいる（選ぶ画面にフォーカスが移っても編集を終えない）
    choosing_files: bool,
    /// 整形表示のスクロール（表示の高さを測るのに使う）
    body_scroll: ScrollHandle,
    /// 前回の描画で測った本文の大きさ
    last_measure: Option<FitMeasure>,
    /// ウィンドウの拡大率（スライドショウの画像をデコードする大きさに使う）
    scale_factor: f32,
    /// 本文に書いたスライドショウ（現れた順。D-021）
    slideshows: Vec<Show>,
    attachments: Vec<AttachmentMeta>,
    always_on_top: bool,
    editing: Option<EditSession>,
    editor: Entity<EditorState>,
    /// タイトルの入力欄（バーの中。編集中だけ表示する）
    title_input: Entity<InputState>,
    editing_title: bool,
    focus_handle: FocusHandle,
    /// 編集中の「＋」メニュー（Markdown の挿入。D-023）を開いている
    insert_menu_open: bool,
    /// 「＋」メニューを外側の押下で閉じた時刻（同じ押下で「＋」が開き直さないように）
    insert_menu_closed_at: Option<Instant>,
    /// 管理画面から一時的に前面に出した（フォーカスが外れたら元の層に戻す）
    temporarily_raised: bool,
    _subscriptions: Vec<Subscription>,
}

impl NoteWindow {
    pub fn new(
        note_id: Uuid,
        draft: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .soft_wrap(true)
        });
        let editor_focus = editor.read(cx).focus_handle(cx);
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("タイトル"));

        let subscriptions = vec![
            // 編集中にフォーカスが外れたら保存して整形表示に戻す
            cx.on_blur(&editor_focus, window, |this, _, cx| {
                if !this.choosing_files {
                    this.finish_editing(cx)
                }
            }),
            // タイトル: Enter かフォーカスが外れたら確定する
            cx.subscribe(&title_input, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_title(cx);
                }
            }),
            // 他のウィンドウをクリックしてこのウィンドウが非アクティブになったとき
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    return;
                }
                if !this.choosing_files {
                    this.commit_title(cx);
                    this.finish_editing(cx);
                }
                if std::mem::take(&mut this.temporarily_raised) {
                    app::apply_layer(cx, this.note_id, this.always_on_top);
                }
            }),
            // ウィンドウが閉じられたら一覧から外す
            cx.on_release(|this, cx| app::forget_note_window(cx, this.note_id)),
        ];

        // 編集中は数秒ごとに下書きを保存する（クラッシュ対策）
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(DRAFT_INTERVAL).await;
                if this.update(cx, |this, cx| this.save_draft(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // スライドショウの切り替え（ウィンドウを閉じると止まる）
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SLIDESHOW_TICK).await;
                if this
                    .update(cx, |this, cx| this.tick_slideshows(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            note_id,
            snapshot: None,
            display: None,
            image_widths: HashMap::new(),
            image_places: Vec::new(),
            choosing_files: false,
            body_scroll: ScrollHandle::new(),
            last_measure: None,
            scale_factor: window.scale_factor(),
            slideshows: Vec::new(),
            attachments: Vec::new(),
            always_on_top: false,
            editing: None,
            editor,
            title_input,
            editing_title: false,
            focus_handle: cx.focus_handle(),
            temporarily_raised: false,
            insert_menu_open: false,
            insert_menu_closed_at: None,
            _subscriptions: subscriptions,
        };
        this.load(cx);

        if let Some(draft) = draft {
            // 下書きが残っていた（前回落ちた）か、新しい付箋: 編集状態で開く
            cx.defer_in(window, move |this, window, cx| {
                this.start_editing(Some(draft), window, cx)
            });
        }
        this
    }

    fn store(&self, cx: &App) -> Arc<fusen_core::Store> {
        app::store(cx)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let store = self.store(cx);
        match store.note(self.note_id) {
            Ok(n) => {
                self.attachments = store.attachments_of(&n).unwrap_or_default();
                self.image_places = markdown::image_places(&n.content);
                self.snapshot = Some(n);
                self.sync_slideshows(cx);
                self.rebuild_display();
            }
            Err(e) => tracing::error!("付箋を読めません: {e}"),
        }
        if let Ok(Some(p)) = store.placement(self.note_id) {
            self.always_on_top = p.always_on_top;
        }
    }

    /// 整形表示に渡す本文を作り直す（本文か画像の幅が変わったとき）
    fn rebuild_display(&mut self) {
        let Some(n) = &self.snapshot else { return };
        let widths = &self.image_widths;
        let lines: Vec<_> = self.slideshows.iter().map(|s| s.line.clone()).collect();
        let replace = slideshow::display_replacements(&n.content, &lines);
        self.display = Some(markdown::display_text(
            &n.content,
            |url| widths.get(url).copied(),
            &replace,
        ));
    }

    /// 前回の描画で測った高さから画像の幅を決め直す。変わったら描き直す（D-020）
    fn refit_images(&mut self, measure: FitMeasure, images: &[FitImage], cx: &mut Context<Self>) {
        let width_changed = self
            .last_measure
            .is_none_or(|m| (m.content_width - measure.content_width).abs() > 0.5);
        self.last_measure = Some(measure);
        if width_changed {
            // 付箋が広がったら、スライドショウの画像を大きくデコードし直す
            for i in 0..self.slideshows.len() {
                self.ensure_slide(i, cx);
            }
        }
        let next = fit_image_widths(images, &self.image_widths, measure);
        if !widths_differ(&next, &self.image_widths) {
            return;
        }
        tracing::debug!(?measure, ?next, "画像の幅を決め直す");
        self.image_widths = next;
        self.rebuild_display();
        cx.notify();
    }

    // ------------------------------------------------------------------
    // スライドショウ（D-021）
    // ------------------------------------------------------------------

    /// 本文の命令からスライドショウを作り直す。同じ命令のものは状態（位置・一時停止・画像）を引き継ぐ
    fn sync_slideshows(&mut self, cx: &mut Context<Self>) {
        let Some(n) = &self.snapshot else { return };
        let store = self.store(cx);
        let lines = fusen_core::slideshow::parse_slideshows(&n.content);
        let mut old = std::mem::take(&mut self.slideshows);
        let mut shows = Vec::with_capacity(lines.len());
        for line in lines {
            let mut show = match old.iter().position(|s| s.line.text == line.text) {
                Some(pos) => {
                    let mut show = old.remove(pos);
                    show.line = line;
                    show
                }
                None => {
                    let saved = store
                        .slideshow_position(self.note_id, &line.text)
                        .unwrap_or_else(|e| {
                            tracing::warn!("スライドショウの続きの位置を読めません: {e}");
                            None
                        });
                    Show::new(line, Vec::new(), 0, saved.as_deref())
                }
            };
            let Ok(config) = show.line.parsed.clone() else {
                shows.push(show);
                continue;
            };
            let place = slideshow::describe_source(&config.source);
            match &config.source {
                SlideSource::Attachments { patterns } => {
                    let (items, missing) =
                        slideshow::attachment_items(&store, &self.attachments, patterns);
                    show.missing = missing;
                    show.folder = None;
                    show.remote = None;
                    show.status = Some(if missing > 0 {
                        format!("画像を受信しています（{place}）")
                    } else {
                        format!("画像がありません（{place}）")
                    });
                    show.set_items(items);
                }
                SlideSource::Local { name } => match app::settings(cx).slideshow_folder(name) {
                    None => {
                        show.remote = None;
                        show.folder = None;
                        show.status = Some(format!(
                            "この PC では「{name}」が未登録です（管理画面の「フォルダ」で登録します）"
                        ));
                        show.set_items(Vec::new());
                    }
                    Some(dir) => {
                        show.remote = None;
                        if show.folder.as_ref() != Some(&dir) {
                            // フォルダが変わった（初めて・設定を変えた）: 読み直す
                            show.folder = Some(dir);
                            show.scanned_at = None;
                            show.status = Some(format!("フォルダを読み込んでいます（{place}）"));
                            show.set_items(Vec::new());
                        }
                    }
                },
                SlideSource::Nextcloud { name } => {
                    show.folder = None;
                    let settings = app::settings(cx);
                    let account = &settings.nextcloud;
                    // 別名なら登録したフォルダ、なければパスとして読む
                    let (path, _) = settings.nextcloud_folder(name);
                    if !account.is_configured() {
                        show.remote = None;
                        show.status = Some(
                            "Nextcloud が未設定です（管理画面の「フォルダ」で登録します）"
                                .to_string(),
                        );
                        show.set_items(Vec::new());
                    } else {
                        // アカウントかフォルダが変わった（初めて・設定を変えた）: 読み直す
                        let mark = format!("{:016x}{path}", hash_of(account));
                        if show.remote.as_ref() != Some(&mark) {
                            show.remote = Some(mark);
                            show.offline = None;
                            show.scanned_at = None;
                            show.status = Some(format!("Nextcloud を読み込んでいます（{place}）"));
                            show.set_items(Vec::new());
                        }
                    }
                }
            }
            shows.push(show);
        }
        self.slideshows = shows;
        for i in 0..self.slideshows.len() {
            if self.slideshows[i].scanned_at.is_none() {
                self.scan_source(i, cx);
            }
            self.ensure_slide(i, cx);
        }
    }

    /// ローカルフォルダか Nextcloud のフォルダを読む
    fn scan_source(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.slideshows.get(index) {
            Some(s) if s.folder.is_some() => self.scan_local(index, cx),
            Some(s) if s.remote.is_some() => self.scan_remote(index, cx),
            _ => {}
        }
    }

    /// Nextcloud のフォルダの一覧を取る。終わったら画像の一覧を入れ替える
    fn scan_remote(&mut self, index: usize, cx: &mut Context<Self>) {
        let settings = app::settings(cx);
        let account = settings.nextcloud.clone();
        let service = app::nextcloud(cx);
        let Some(show) = self.slideshows.get_mut(index) else {
            return;
        };
        let Some(SlideSource::Nextcloud { name }) = show.config().map(|c| c.source.clone()) else {
            return;
        };
        let (path, _) = settings.nextcloud_folder(&name);
        if show.scanning {
            return;
        }
        show.scanning = true;
        let id = show.id;
        let mark = show.remote.clone();
        let rx = service.list(account, path);
        cx.spawn(async move |this, cx| {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err("Nextcloud の通信が止まっています".into()));
            let _ = this.update(cx, |this, cx| this.remote_scanned(id, mark, result, cx));
        })
        .detach();
    }

    fn remote_scanned(
        &mut self,
        id: u64,
        mark: Option<String>,
        result: Result<nextcloud::Listing, String>,
        cx: &mut Context<Self>,
    ) {
        // 読んでいる間に本文や設定が変わっていたら捨てる
        let Some(index) = self
            .slideshows
            .iter()
            .position(|s| s.id == id && s.remote.is_some() && s.remote == mark)
        else {
            return;
        };
        let show = &mut self.slideshows[index];
        show.scanning = false;
        let place = show
            .config()
            .map(|c| slideshow::describe_source(&c.source))
            .unwrap_or_default();
        let now = Instant::now();
        // うまく読めなかったときは、少し後（1 分後）にもう一度読む
        let retry_soon = now
            .checked_sub(NEXTCLOUD_RESCAN - NEXTCLOUD_RETRY)
            .unwrap_or(now);
        match result {
            Ok(listing) => {
                show.scanned_at = Some(if listing.offline.is_some() {
                    retry_soon
                } else {
                    now
                });
                if let Some(why) = &listing.offline {
                    tracing::info!(
                        "Nextcloud につながらないので前回の一覧を使います（{place}）: {why}"
                    );
                }
                show.offline = listing.offline;
                show.status = Some(format!("画像がありません（{place}）"));
                show.set_items(
                    listing
                        .files
                        .into_iter()
                        .map(slideshow::Item::from_remote)
                        .collect(),
                );
            }
            Err(mut e) => {
                tracing::warn!("Nextcloud のフォルダを読めません（{place}）: {e}");
                // 登録していない別名を書いたときは、パスとして読んで見つからない
                if e.contains("404")
                    && let Some(SlideSource::Nextcloud { name }) = show.config().map(|c| &c.source)
                    && !name.trim().starts_with('/')
                {
                    e.push_str("。別名なら管理画面の「フォルダ」で登録します");
                }
                show.scanned_at = Some(retry_soon);
                show.offline = None;
                show.status = Some(format!("Nextcloud を読めません（{place}）: {e}"));
                show.set_items(Vec::new());
            }
        }
        self.ensure_slide(index, cx);
        cx.notify();
    }

    /// ローカルフォルダを読む（バックグラウンド）。終わったら画像の一覧を入れ替える
    fn scan_local(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(show) = self.slideshows.get_mut(index) else {
            return;
        };
        let Some(dir) = show.folder.clone() else {
            return;
        };
        if show.scanning {
            return;
        }
        show.scanning = true;
        let id = show.id;
        let task = cx.background_executor().spawn({
            let dir = dir.clone();
            async move { slideshow::scan_folder(&dir) }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.local_scanned(id, &dir, result, cx));
        })
        .detach();
    }

    fn local_scanned(
        &mut self,
        id: u64,
        dir: &std::path::Path,
        result: std::io::Result<Vec<slideshow::Item>>,
        cx: &mut Context<Self>,
    ) {
        // 読んでいる間に本文や設定が変わっていたら捨てる（同じスライドショウで、同じフォルダのときだけ使う）
        let Some(index) = self
            .slideshows
            .iter()
            .position(|s| s.id == id && s.folder.as_deref() == Some(dir))
        else {
            return;
        };
        let show = &mut self.slideshows[index];
        show.scanning = false;
        show.scanned_at = Some(Instant::now());
        let place = show
            .config()
            .map(|c| slideshow::describe_source(&c.source))
            .unwrap_or_default();
        match result {
            Ok(items) => {
                show.status = Some(format!("画像がありません（{place}）"));
                show.set_items(items);
            }
            Err(e) => {
                tracing::warn!("スライドショウのフォルダを読めません（{dir:?}）: {e}");
                show.status = Some(if e.kind() == std::io::ErrorKind::NotFound {
                    format!("フォルダが見つかりません（{}）", dir.display())
                } else {
                    format!("フォルダを読めません（{}）: {e}", dir.display())
                });
                show.set_items(Vec::new());
            }
        }
        self.ensure_slide(index, cx);
        cx.notify();
    }

    /// 1 秒ごと: 時間が来たスライドショウを次へ進める
    fn tick_slideshows(&mut self, cx: &mut Context<Self>) {
        if self.slideshows.is_empty() || self.editing.is_some() {
            return;
        }
        // 実体がまだなかった添付が届いたら、一覧を作り直す
        if self.slideshows.iter().any(|s| s.missing > 0) {
            self.sync_slideshows(cx);
            cx.notify();
        }
        let now = Instant::now();
        for i in 0..self.slideshows.len() {
            // フォルダは時々読み直す（画像を足した・消したときのため）
            let show = &self.slideshows[i];
            let every = if show.remote.is_some() {
                NEXTCLOUD_RESCAN
            } else {
                LOCAL_RESCAN
            };
            if show
                .scanned_at
                .is_some_and(|t| now.duration_since(t) >= every)
            {
                self.scan_source(i, cx);
            }
            if self.slideshows[i].is_due(now) {
                self.slideshows[i].advance();
                self.ensure_slide(i, cx);
            }
        }
    }

    /// スライドショウの画像をクリックした: 一時停止 ⇔ 再開
    pub fn toggle_slideshow_pause(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(show) = self.slideshows.get_mut(index) {
            show.toggle_pause();
            cx.notify();
        }
    }

    /// スライドショウの画像をデコードする大きさ（物理ピクセル）。
    /// 付箋の大きさを少し変えるたびに読み直さないよう、幅は 256 の倍数に切り上げる
    fn slide_decode_size(&self, aspect: (u32, u32)) -> (u32, u32) {
        let logical = self.last_measure.map_or(400.0, |m| m.content_width);
        let w = ((logical * self.scale_factor / 256.0).ceil().max(1.0) as u32 * 256).min(4096);
        (w, (w * aspect.1 / aspect.0.max(1)).max(1))
    }

    /// 今表示すべき画像がまだなければ（または小さすぎれば）、バックグラウンドでデコードする。
    /// デコードが終わるまでは前の画像を表示しておく
    fn ensure_slide(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(aspect) = self
            .slideshows
            .get(index)
            .and_then(|s| s.config())
            .map(|c| c.aspect)
        else {
            return;
        };
        let size = self.slide_decode_size(aspect);
        let account = app::settings(cx).nextcloud.clone();
        let service = app::nextcloud(cx);
        let show = &mut self.slideshows[index];
        let Some(item) = show.current().cloned() else {
            return;
        };
        let shown = show.frame.as_ref().is_some_and(|(key, _)| *key == item.key);
        if (shown && show.frame_width >= size.0)
            || show.loading.as_ref() == Some(&(item.key.clone(), size.0))
        {
            return;
        }
        show.generation += 1;
        show.loading = Some((item.key.clone(), size.0));
        let generation = show.generation;
        let id = show.id;
        let is_jxl = item.mime == "image/jxl";
        let path = item.path.clone();
        // Nextcloud の画像は、先に取ってくる（キャッシュにあればすぐ返る）
        let fetch = item
            .remote
            .clone()
            .map(|file| service.fetch(account, file, size));
        cx.spawn(async move |this, cx| {
            let source = match fetch {
                None => Ok((path, is_jxl)),
                Some(rx) => match rx.recv().await {
                    Ok(Ok(f)) => Ok((f.path, f.is_jxl)),
                    Ok(Err(e)) => Err(anyhow::anyhow!(e)),
                    Err(_) => Err(anyhow::anyhow!("Nextcloud の通信が止まっています")),
                },
            };
            let result = match source {
                Ok((path, is_jxl)) => {
                    cx.background_executor()
                        .spawn(async move { images::decode_fitted(&path, is_jxl, Some(size)) })
                        .await
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.slide_loaded(id, generation, item, size.0, result, cx)
            });
        })
        .detach();
    }

    fn slide_loaded(
        &mut self,
        id: u64,
        generation: u64,
        item: slideshow::Item,
        width: u32,
        result: anyhow::Result<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        // 本文が変わって並びが変わっても取り違えないよう、番号で探す
        let Some(show) = self.slideshows.iter_mut().find(|s| s.id == id) else {
            return;
        };
        if show.generation != generation {
            return;
        }
        show.loading = None;
        match result {
            Ok(image) => {
                show.frame = Some((item.key.clone(), image));
                show.frame_width = width;
                // 続きから表示できるよう、表示した画像の名前を覚える（ランダムのときは覚えない）
                if show.config().is_some_and(|c| !c.random)
                    && let Err(e) = app::store(cx).set_slideshow_position(
                        self.note_id,
                        &show.line.text,
                        &item.name,
                    )
                {
                    tracing::warn!("スライドショウの位置を保存できません: {e}");
                }
                cx.notify();
            }
            Err(e) => tracing::warn!(
                "スライドショウの画像を表示できません（{}）: {e:#}",
                item.name
            ),
        }
    }

    /// 独自のブロックに渡す表示の内容と、付箋に収める計算に使う枠
    fn slide_views(&self) -> (HashMap<usize, SlideView>, Vec<FitImage>) {
        let mut views = HashMap::new();
        let mut fits = Vec::new();
        for (i, show) in self.slideshows.iter().enumerate() {
            let key = format!("{}{i}", slideshow::SCHEME);
            let width = self.image_widths.get(&key).map(|w| *w as f32);
            let view = match &show.line.parsed {
                Err(e) => SlideView::Error {
                    text: show.line.text.clone(),
                    message: e.to_string(),
                },
                Ok(config) => {
                    // 枠の幅は本文の幅いっぱい（縮めるときは他の画像と同じ割合。D-020）
                    let (aw, ah) = config.aspect;
                    fits.push(FitImage {
                        key: key.clone(),
                        width: 100_000.0,
                        height: 100_000.0 * ah as f32 / aw as f32,
                        cell: None,
                    });
                    match &config.source {
                        _ if !show.is_empty() => SlideView::Frame {
                            image: show.frame.as_ref().map(|(_, img)| img.clone()),
                            aspect: config.aspect,
                            width,
                            paused: show.paused,
                            offline: show.offline.is_some(),
                        },
                        _ => SlideView::Message {
                            aspect: config.aspect,
                            width,
                            text: show.status.clone().unwrap_or_default(),
                        },
                    }
                }
            };
            views.insert(i, view);
        }
        (views, fits)
    }

    /// 保存内容を読み直す（他の操作で変わったとき）
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
        cx.notify();
    }

    pub fn always_on_top(&self) -> bool {
        self.always_on_top
    }

    pub fn set_always_on_top_state(&mut self, on_top: bool) {
        self.always_on_top = on_top;
    }

    pub fn mark_temporarily_raised(&mut self) {
        self.temporarily_raised = true;
    }

    pub fn is_temporarily_raised(&self) -> bool {
        self.temporarily_raised
    }

    fn notify_error(&self, msg: String, window: &mut Window, cx: &mut App) {
        tracing::warn!("{msg}");
        window.push_notification(Notification::error(msg), cx);
    }

    // ------------------------------------------------------------------
    // 編集
    // ------------------------------------------------------------------

    fn start_editing(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = &self.snapshot else { return };
        if self.editing.is_some() {
            return;
        }
        let text = text.unwrap_or_else(|| n.content.clone());
        self.editing = Some(EditSession {
            base_op: n.op_id,
            attachments: n.attachments.clone(),
            last_draft: text.clone(),
        });
        self.editor.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// 編集を終えて保存する（内容が変わっていなければ版を作らない）
    pub fn finish_editing(&mut self, cx: &mut Context<Self>) {
        self.insert_menu_open = false;
        let Some(session) = self.editing.take() else {
            return;
        };
        let content = self.editor.read(cx).value().to_string();
        let store = self.store(cx);
        // 編集を始めた版の、今の番号（同期で確定番号に変わっていることがある）
        let base_rev = store
            .rev_of_op(self.note_id, session.base_op)
            .ok()
            .flatten();
        match store.save_edit(self.note_id, &content, Some(session.attachments), base_rev) {
            Ok(Some(r)) => tracing::info!("付箋 {} を保存しました（版 {}）", self.note_id, r.rev),
            Ok(None) => {}
            Err(e) => tracing::error!("付箋を保存できません: {e}"),
        }
        self.reload(cx);
        app::notes_changed(cx, self.note_id);
    }

    /// 終了時に呼ぶ（ウィンドウがなくても保存できる）
    pub fn finish_editing_without_window(&mut self, cx: &mut Context<Self>) {
        self.commit_title(cx);
        self.finish_editing(cx);
    }

    // ------------------------------------------------------------------
    // タイトル
    // ------------------------------------------------------------------

    /// タイトルの編集を始める（バーのダブルクリック・メニューから）
    fn start_title_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = &self.snapshot else { return };
        let title = n.title.clone();
        self.editing_title = true;
        self.title_input.update(cx, |state, cx| {
            state.set_value(title, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    /// タイトルを確定して保存する（同じなら版を作らない。空にするとタイトルを外す）
    fn commit_title(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.editing_title) {
            return;
        }
        let title = self.title_input.read(cx).value().to_string();
        match self.store(cx).set_title(self.note_id, &title) {
            Ok(Some(_)) => app::notes_changed(cx, self.note_id),
            Ok(None) => {}
            Err(e) => tracing::error!("タイトルを保存できません: {e}"),
        }
        self.reload(cx);
    }

    /// タイトルの編集をやめる（Esc）
    fn cancel_title(&mut self, cx: &mut Context<Self>) {
        self.editing_title = false;
        cx.notify();
    }

    fn save_draft(&mut self, cx: &mut Context<Self>) {
        let content = self.editor.read(cx).value().to_string();
        let Some(session) = &mut self.editing else {
            return;
        };
        if session.last_draft == content {
            return;
        }
        session.last_draft = content.clone();
        if let Err(e) = app::store(cx).save_draft(self.note_id, &content) {
            tracing::warn!("下書きを保存できません: {e}");
        }
    }

    /// 整形表示中のチェックボックスのクリック: すぐに `edit` 版を作る
    fn toggle_task(
        &mut self,
        checked: bool,
        marker: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(n) = &self.snapshot else { return };
        // 表示用の本文での位置なので、保存している本文の位置に戻す
        let Some(marker) = self.display.as_ref().and_then(|d| d.to_source(marker)) else {
            return;
        };
        let mut content = n.content.clone();
        if content.get(marker.clone()).is_none() {
            return;
        }
        content.replace_range(marker, if checked { "[x]" } else { "[ ]" });
        if let Err(e) = app::store(cx).save_edit(self.note_id, &content, None, Some(n.rev)) {
            tracing::error!("チェックボックスの変更を保存できません: {e}");
        }
        self.reload(cx);
        app::notes_changed(cx, self.note_id);
    }

    // ------------------------------------------------------------------
    // バーの操作
    // ------------------------------------------------------------------

    fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        self.always_on_top = !self.always_on_top;
        let store = app::store(cx);
        let p = match store.placement(self.note_id) {
            Ok(Some(p)) => p,
            _ => Placement {
                note_id: self.note_id,
                monitor_key: None,
                x: 40.0,
                y: 40.0,
                width: DEFAULT_NOTE_WIDTH,
                height: DEFAULT_NOTE_HEIGHT,
                always_on_top: false,
                visible: true,
            },
        };
        if let Err(e) = store.set_placement(&Placement {
            always_on_top: self.always_on_top,
            ..p
        }) {
            tracing::error!("配置を保存できません: {e}");
        }
        app::apply_layer(cx, self.note_id, self.always_on_top);
        cx.notify();
    }

    fn set_color(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let Err(e) = app::store(cx).set_color(self.note_id, key) {
            tracing::error!("色を変えられません: {e}");
        }
        self.reload(cx);
        app::notes_changed(cx, self.note_id);
    }

    fn move_to_trash(&mut self, cx: &mut Context<Self>) {
        self.finish_editing(cx);
        if let Err(e) = app::store(cx).trash(self.note_id) {
            tracing::error!("ごみ箱へ移動できません: {e}");
            return;
        }
        let id = self.note_id;
        cx.defer(move |cx| {
            app::close_note_window(cx, id);
            app::notes_changed(cx, id);
        });
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.finish_editing(cx);
        let id = self.note_id;
        cx.defer(move |cx| app::hide_note(cx, id));
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添付".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |this, window, cx| this.attach_paths(paths, window, cx));
            }
        })
        .detach();
    }

    /// 編集中の「＋」メニューから画像・ファイルを選んで、カーソルの位置に挿入する。
    /// 選ぶ画面にフォーカスが移っても編集を終えず、閉じたら本文の入力欄に戻す
    fn choose_files_to_insert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_menu_open = false;
        if self.editing.is_none() {
            return;
        }
        self.choosing_files = true;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("挿入".into()),
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(e)) => {
                    tracing::warn!("ファイルを選べません: {e}");
                    Vec::new()
                }
                _ => Vec::new(),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.choosing_files = false;
                if this.editing.is_none() {
                    return;
                }
                this.editor.update(cx, |state, cx| state.focus(window, cx));
                if !paths.is_empty() {
                    this.attach_paths(paths, window, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------
    // 添付
    // ------------------------------------------------------------------

    /// ファイルを添付する（ドロップ・選択・貼り付け）。取り込みはバックグラウンドで行う。
    fn attach_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let store = app::store(cx);
        let max = app::settings(cx).max_attachment_bytes();
        let note_id = self.note_id;
        let task = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .map(|p| {
                    let name = p.display().to_string();
                    store
                        .import_attachment_file(note_id, &p, max)
                        .map_err(|e| format!("{name}: {e}"))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let results = task.await;
            let _ = this.update_in(cx, |this, window, cx| this.on_imported(results, window, cx));
        })
        .detach();
    }

    fn attach_bytes(
        &mut self,
        file_name: String,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = app::store(cx);
        let max = app::settings(cx).max_attachment_bytes();
        let note_id = self.note_id;
        let task = cx.background_executor().spawn(async move {
            vec![
                store
                    .import_attachment_bytes(note_id, &file_name, &bytes, max)
                    .map_err(|e| format!("{file_name}: {e}")),
            ]
        });
        cx.spawn_in(window, async move |this, cx| {
            let results = task.await;
            let _ = this.update_in(cx, |this, window, cx| this.on_imported(results, window, cx));
        })
        .detach();
    }

    /// 取り込んだ添付を付箋に付ける。
    /// - 編集中: カーソル位置に参照を挿入し、編集終了時の版にまとめる
    /// - 整形表示中: 本文の末尾に参照を追加して `attach` 版を作る（付箋の一番下に表示される）
    /// - 一度に 2 つ以上添付したときは、本文に参照を足さない（チップにだけ出る。
    ///   スライドショウ用にまとめて添付したとき本文に画像が並ばないように。D-021）
    fn on_imported(
        &mut self,
        results: Vec<Result<AttachmentMeta, String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = app::store(cx);
        let add_reference = results.iter().filter(|r| r.is_ok()).count() <= 1;
        for r in results {
            let meta = match r {
                Ok(m) => m,
                Err(msg) => {
                    self.notify_error(format!("添付できません: {msg}"), window, cx);
                    continue;
                }
            };
            let reference = markdown::reference_for(&meta);
            if let Some(session) = &mut self.editing {
                session.attachments.push(meta.attachment_id);
                if add_reference {
                    // カーソルの位置に入れる。表の行の中なら改行を足さずにセルの中へ（D-031）
                    self.editor.update(cx, |state, cx| {
                        let text = state.value().to_string();
                        let edit =
                            snippet::insert_reference(&text, state.selected_range(), &reference);
                        state.set_selected_range(edit.range, cx);
                        state.replace(edit.text, window, cx);
                        state.set_selected_range(edit.selection, cx);
                    });
                }
            } else {
                let Ok(n) = store.note(self.note_id) else {
                    continue;
                };
                let content =
                    add_reference.then(|| markdown::append_reference(&n.content, &reference));
                if let Err(e) =
                    store.add_attachment(self.note_id, meta.attachment_id, content.as_deref())
                {
                    self.notify_error(format!("添付できません: {e}"), window, cx);
                }
            }
        }
        if self.editing.is_none() {
            self.reload(cx);
            app::notes_changed(cx, self.note_id);
        }
    }

    /// クリップボードの画像・ファイルを添付する。添付したら true
    fn paste_from_clipboard(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut handled = false;
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(img) => {
                    let ext = match img.format {
                        ImageFormat::Png => "png",
                        ImageFormat::Jpeg => "jpg",
                        ImageFormat::Webp => "webp",
                        ImageFormat::Gif => "gif",
                        ImageFormat::Svg => "svg",
                        ImageFormat::Bmp => "bmp",
                        ImageFormat::Tiff => "tiff",
                        _ => "bin",
                    };
                    let name = format!(
                        "貼り付け-{}.{ext}",
                        chrono::Local::now().format("%Y%m%d-%H%M%S")
                    );
                    self.attach_bytes(name, img.bytes.clone(), window, cx);
                    handled = true;
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.attach_paths(paths.paths().to_vec(), window, cx);
                    handled = true;
                }
                ClipboardEntry::String(_) => {}
            }
        }
        handled
    }

    fn on_paste_action(
        &mut self,
        _: &PasteAttachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_from_clipboard(&item, window, cx);
        }
    }

    /// 添付の実体のパスを得てから `f` を呼ぶ。この端末にまだなければサーバーから取得する
    /// （画像以外の添付は、開く・保存するときに取得する方針。docs/spec.md 5.2）
    fn with_blob(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        match app::store(cx).blob_path(id) {
            Ok(Some(path)) => f(self, path, window, cx),
            Ok(None) => {
                window
                    .push_notification(Notification::info("添付をサーバーから取得しています…"), cx);
                let rx = app::fetch_blob(cx, id);
                cx.spawn_in(window, async move |this, cx| {
                    let result = rx
                        .recv()
                        .await
                        .unwrap_or_else(|_| Err("取得を中断しました".into()));
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(path) => f(this, path, window, cx),
                        Err(e) => {
                            this.notify_error(format!("添付を取得できません: {e}"), window, cx)
                        }
                    });
                })
                .detach();
            }
            Err(e) => self.notify_error(format!("添付を開けません: {e}"), window, cx),
        }
    }

    fn open_attachment(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.with_blob(id, window, cx, |_, path, _, cx| cx.open_with_system(&path));
    }

    fn save_attachment_as(
        &mut self,
        meta: AttachmentMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_blob(meta.attachment_id, window, cx, move |_, src, window, cx| {
            let dir = dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("."));
            let rx = cx.prompt_for_new_path(&dir, Some(&meta.file_name));
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(dest))) = rx.await
                    && let Err(e) = std::fs::copy(&src, &dest)
                {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.notify_error(format!("保存できません: {e}"), window, cx)
                    });
                }
            })
            .detach();
        });
    }

    /// 編集中に、他の端末で付箋が更新されたか（docs/spec.md 4.4）
    fn updated_elsewhere(&self, cx: &App) -> bool {
        match (&self.editing, &self.snapshot) {
            (Some(session), Some(n)) => {
                n.op_id != session.base_op && n.edited_by != app::store(cx).device_id()
            }
            _ => false,
        }
    }

    fn remove_attachment(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(n) = &self.snapshot else { return };
        let content = markdown::remove_reference(&n.content, id);
        if let Err(e) = app::store(cx).remove_attachment(self.note_id, id, Some(&content)) {
            tracing::error!("添付を削除できません: {e}");
        }
        self.reload(cx);
        app::notes_changed(cx, self.note_id);
    }

    // ------------------------------------------------------------------
    // 描画
    // ------------------------------------------------------------------

    fn render_bar(&self, n: &NoteSnapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let color = n.color.as_str();
        let pinned = self.always_on_top;
        let view = cx.entity();
        let id = self.note_id;
        let current = color.to_string();

        // ボタンの押下がバーのドラッグ（ウィンドウ移動）にならないようにする
        // バーの上のボタン類はドラッグ移動の対象から外す（Windows ではバーを HTCAPTION にするので、
        // occlude しないとボタンの上も移動の領域になってクリックが届かない）
        let no_drag = |e: Div| {
            e.occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };

        let pin = Button::new("pin")
            .ghost()
            .xsmall()
            .icon(Icon::from(if pinned {
                Lucide::Pin
            } else {
                Lucide::PinOff
            }))
            .when(pinned, |b| b.selected(true))
            .tooltip(if pinned {
                "最前面に表示中（クリックで壁に戻す）"
            } else {
                "壁に表示中（クリックで最前面にする）"
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_pin(cx)));

        let colors = Button::new("color")
            .ghost()
            .xsmall()
            .icon(Icon::from(Lucide::Palette))
            .tooltip("色を変える")
            .dropdown_menu({
                let view = view.clone();
                move |menu, window, _| {
                    let mut menu = menu;
                    for (key, label, _) in palette::COLORS {
                        let key: &'static str = key;
                        menu =
                            menu.item(PopupMenuItem::new(*label).checked(current == key).on_click(
                                window.listener_for(&view, move |this, _, _, cx| {
                                    this.set_color(key, cx)
                                }),
                            ));
                    }
                    menu
                }
            });

        let menu = Button::new("menu")
            .ghost()
            .xsmall()
            .icon(Icon::from(Lucide::Ellipsis))
            .dropdown_menu(move |menu, window, _| {
                menu.item(PopupMenuItem::new("タイトルを編集…").on_click(
                    window.listener_for(&view, |this, _, window, cx| {
                        this.start_title_edit(window, cx)
                    }),
                ))
                .item(PopupMenuItem::new("ファイルを添付…").on_click(
                    window.listener_for(&view, |this, _, window, cx| this.choose_files(window, cx)),
                ))
                .item(PopupMenuItem::new("新しい付箋").on_click(|_, _, cx| {
                    cx.defer(app::new_note);
                }))
                .separator()
                .item(PopupMenuItem::new("履歴を見る").on_click(move |_, _, cx| {
                    cx.defer(move |cx| {
                        app::open_manager(cx, Some(crate::manager::ManagerTab::History), Some(id))
                    });
                }))
                .item(PopupMenuItem::new("管理画面を開く").on_click(|_, _, cx| {
                    cx.defer(|cx| app::open_manager(cx, None, None));
                }))
                .separator()
                .item(
                    PopupMenuItem::new("デスクトップから外す")
                        .on_click(window.listener_for(&view, |this, _, _, cx| this.hide(cx))),
                )
                .item(
                    PopupMenuItem::new("ごみ箱へ移動").on_click(
                        window.listener_for(&view, |this, _, _, cx| this.move_to_trash(cx)),
                    ),
                )
            });

        div()
            .id("bar")
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(26.))
            .px_1()
            .gap_0p5()
            .bg(palette::bar(color))
            .cursor_move()
            // バーを押したらウィンドウマネージャーの移動を始める（モニターもまたげる）。
            // ダブルクリックならタイトルの編集を始める（Windows では OS の移動の領域のダブルクリックも、
            // gpui が click_count = 2 の押下として届けてくれる。処理すれば最大化は起きない）
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if ev.click_count >= 2 {
                        cx.stop_propagation();
                        this.start_title_edit(window, cx);
                    } else {
                        window.start_window_move();
                    }
                }),
            )
            // Windows の gpui は start_window_move が未実装なので、バーを OS の移動の領域（HTCAPTION）にする
            .when(cfg!(windows), |d| {
                d.window_control_area(WindowControlArea::Drag)
            })
            .child(no_drag(div()).child(pin))
            .child(self.render_title(n, cx))
            .when(self.editing.is_some(), |d| {
                d.child(self.render_insert_button(cx))
            })
            .child(no_drag(div()).child(colors))
            .child(no_drag(div()).child(menu))
    }

    // ------------------------------------------------------------------
    // 編集中の「＋」メニュー（D-023）
    // ------------------------------------------------------------------
    //
    // 編集はフォーカスが外れると保存して終わるので、ボタンも一覧もフォーカスを取らない div で作る
    // （gpui-component の Button・PopupMenu はフォーカスを取る）。押下では prevent_default で
    // 付箋の外側の要素へのフォーカスの移動も止める。

    /// バーの「＋」
    fn render_insert_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("insert")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(rgba(0x0000001a)))
            .when(self.insert_menu_open, |d| d.bg(rgba(0x0000001a)))
            .child(Icon::from(Lucide::Plus).xsmall())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    // 開いている一覧の外側の押下として今閉じたばかりなら、開き直さない
                    let just_closed = this
                        .insert_menu_closed_at
                        .take()
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                    this.insert_menu_open = !this.insert_menu_open && !just_closed;
                    cx.notify();
                }),
            )
    }

    /// 「＋」を押すと出る一覧（付箋の右上、バーの下に重ねる）
    fn render_insert_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = [
            (
                InsertItem::Attach,
                Lucide::ImagePlus,
                "画像・ファイルを挿入",
            ),
            (
                InsertItem::Snippet(Snippet::Checkbox),
                Lucide::SquareCheck,
                "チェックボックス",
            ),
            (
                InsertItem::Snippet(Snippet::Bullet),
                Lucide::List,
                "箇条書き",
            ),
            (
                InsertItem::Snippet(Snippet::Numbered),
                Lucide::ListOrdered,
                "番号付きリスト",
            ),
            (InsertItem::Snippet(Snippet::Table), Lucide::Table, "表"),
        ];
        div()
            .id("insert-menu")
            .occlude()
            .absolute()
            .top(px(28.))
            .right(px(36.))
            .min_w(px(140.))
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgba(0x00000026))
            .bg(rgb(0xffffff))
            .shadow_md()
            .text_xs()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.insert_menu_open {
                    this.insert_menu_open = false;
                    this.insert_menu_closed_at = Some(Instant::now());
                    cx.notify();
                }
            }))
            .children(items.into_iter().map(|(item, icon, label)| {
                div()
                    .id(label)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(0x0000000f)))
                    // 添付と Markdown の挿入の間に区切り線
                    .when(item == InsertItem::Snippet(Snippet::Checkbox), |d| {
                        d.border_t_1().border_color(rgba(0x0000001a))
                    })
                    .child(Icon::from(icon).xsmall())
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            match item {
                                InsertItem::Snippet(kind) => this.insert_snippet(kind, window, cx),
                                InsertItem::Attach => this.choose_files_to_insert(window, cx),
                            }
                        }),
                    )
            }))
    }

    /// 編集中の本文のカーソルの位置に挿入する
    fn insert_snippet(&mut self, kind: Snippet, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_menu_open = false;
        if self.editing.is_none() {
            return;
        }
        self.editor.update(cx, |state, cx| {
            let text = state.value().to_string();
            let edit = snippet::insert_snippet(&text, state.selected_range(), kind);
            // 置き換える範囲を選んでから置き換える（元に戻す（Ctrl+Z）の 1 回分にまとまる）
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.selection, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    /// バーの中のタイトル。表示中はバーの一部（ドラッグで移動できる）、編集中は入力欄
    fn render_title(&self, n: &NoteSnapshot, cx: &mut Context<Self>) -> AnyElement {
        if self.editing_title {
            return div()
                .flex_1()
                .min_w_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Esc で取り消す（入力欄が使わなかった Esc はここに届く前に捕まえる）
                .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.cancel_title(cx);
                        this.focus_handle.focus(window, cx);
                    }
                }))
                .child(
                    Input::new(&self.title_input)
                        .xsmall()
                        .h(px(20.))
                        .bg(rgba(0xffffffb3)),
                )
                .into_any_element();
        }
        div()
            .flex_1()
            .min_w_0()
            .px_1()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .truncate()
            .child(n.title.clone())
            .into_any_element()
    }

    fn render_body(&self, n: &NoteSnapshot, cx: &mut Context<Self>) -> AnyElement {
        if self.editing.is_some() {
            let view = cx.entity().downgrade();
            return Editor::new(&self.editor)
                .bordered(false)
                .appearance(false)
                .h_full()
                .on_paste(move |item, window, cx| {
                    // 画像・ファイルの貼り付けは添付にする。文字は通常どおり貼り付ける
                    view.update(cx, |this, cx| this.paste_from_clipboard(item, window, cx))
                        .unwrap_or(false)
                })
                .into_any_element();
        }

        // 本文中に表示する画像（PNG / JPEG / JXL）
        let store = app::store(cx);
        let mut images: HashMap<String, Arc<RenderImage>> = HashMap::new();
        for a in &self.attachments {
            if !markdown::is_inline_image(&a.mime) {
                continue;
            }
            if let Ok(Some(path)) = store.blob_path(a.attachment_id)
                && let Some(img) = images::get_or_load(cx, a.attachment_id, &path, &a.mime)
            {
                images.insert(a.attachment_id.to_string(), img);
            }
        }

        // 付箋に収める計算に使う画像（本文に出てくる順。読み込みが終わったものだけ）
        let mut fit_images: Vec<FitImage> = self
            .image_places
            .iter()
            .filter_map(|place| {
                let key = place.url.strip_prefix(SCHEME)?;
                let size = images.get(key)?.size(0);
                let (w, h) = (size.width.0 as f32, size.height.0 as f32);
                (w > 0.0 && h > 0.0).then_some(FitImage {
                    key: place.url.clone(),
                    width: w,
                    height: h,
                    cell: place.cell,
                })
            })
            .collect();
        // スライドショウの枠（D-021）
        let (slide_views, slide_fits) = self.slide_views();
        fit_images.extend(slide_fits);
        let slide_views = Arc::new(slide_views);
        let note_id = self.note_id;
        let fit_view = cx.entity().downgrade();
        let scroll = self.body_scroll.clone();

        let toggle_view = cx.entity().downgrade();
        let link_view = cx.entity().downgrade();
        let text = match &self.display {
            _ if n.content.trim().is_empty() => "*ダブルクリックで編集*".to_string(),
            Some(d) => d.text.clone(),
            None => n.content.clone(),
        };
        div()
            // 描画のたびに本文の高さを測り、はみ出すなら画像を同じ割合で縮める（D-020）
            // （track_scroll を付けた div では、子の大きさはスクロールの側に記録される）
            .on_children_prepainted(move |_, _, cx| {
                let Some(content) = scroll.bounds_for_item(0) else {
                    return;
                };
                let measure = FitMeasure {
                    content_width: content.size.width.into(),
                    content_height: content.size.height.into(),
                    viewport_height: scroll.bounds().size.height.into(),
                };
                let images = fit_images.clone();
                let view = fit_view.clone();
                // 描画の途中なので、ビューの更新は後に回す
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| this.refit_images(measure, &images, cx));
                });
            })
            .id("note-view")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if ev.click_count == 2 {
                        this.start_editing(None, window, cx);
                    }
                }),
            )
            .child(
                TextView::markdown(ElementId::Name(format!("md-{}", self.note_id).into()), text)
                    .style(text_view_style())
                    .selectable(false)
                    .markdown_block_parser(slideshow::parse_block)
                    .markdown_block_renderer(slideshow::BLOCK_NAME, move |node, _, _| {
                        slideshow::render_block(node, &slide_views, note_id)
                    })
                    .markdown_block_parser(parse_rule)
                    .markdown_block_renderer(RULE_BLOCK, |_, _, _| render_rule())
                    .text_color(rgb(palette::TEXT))
                    .image_source(move |uri| {
                        let key = uri.as_ref().strip_prefix(SCHEME).unwrap_or_default();
                        match images.get(key) {
                            Some(img) => ImageSource::Render(img.clone()),
                            // 読み込み中（デコードが終わると描き直される）
                            None => ImageSource::Custom(Arc::new(|_, _| None)),
                        }
                    })
                    .on_task_toggle(move |ev, _, cx| {
                        let (checked, marker) = (ev.checked(), ev.marker_range());
                        let _ = toggle_view
                            .update(cx, |this, cx| this.toggle_task(checked, marker, cx));
                    })
                    .on_link_click(move |url, _, window, cx| {
                        if let Some(id) = url
                            .strip_prefix(SCHEME)
                            .and_then(|s| Uuid::parse_str(s).ok())
                        {
                            let _ = link_view
                                .update(cx, |this, cx| this.open_attachment(id, window, cx));
                        } else {
                            cx.open_url(url);
                        }
                    }),
            )
            .into_any_element()
    }

    fn render_chips(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .px_2()
            .pb_1()
            .children(self.attachments.iter().enumerate().map(|(i, a)| {
                let meta = a.clone();
                let id = a.attachment_id;
                let is_image = markdown::is_inline_image(&a.mime) || a.mime.starts_with("image/");
                let view = view.clone();
                div()
                    .id(("chip", i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .max_w_full()
                    .pl_1()
                    .rounded_md()
                    .bg(rgba(0x0000000f))
                    .text_xs()
                    .child(
                        Icon::from(if is_image {
                            Lucide::FileImage
                        } else {
                            Lucide::File
                        })
                        .xsmall(),
                    )
                    .child(
                        div()
                            .id(("chip-name", i))
                            .cursor_pointer()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("{} ({})", a.file_name, human_size(a.size)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_attachment(id, window, cx)
                            })),
                    )
                    .child(
                        Button::new(("chip-menu", i))
                            .ghost()
                            .xsmall()
                            .icon(Icon::from(Lucide::ChevronDown))
                            .dropdown_menu(move |menu, window, _| {
                                let meta = meta.clone();
                                menu.item(PopupMenuItem::new("開く").on_click(
                                    window.listener_for(&view, move |this, _, window, cx| {
                                        this.open_attachment(id, window, cx)
                                    }),
                                ))
                                .item(PopupMenuItem::new("名前を付けて保存…").on_click(
                                    window.listener_for(&view, move |this, _, window, cx| {
                                        this.save_attachment_as(meta.clone(), window, cx)
                                    }),
                                ))
                                .separator()
                                .item(
                                    PopupMenuItem::new("添付を削除").on_click(
                                        window.listener_for(&view, move |this, _, _, cx| {
                                            this.remove_attachment(id, cx)
                                        }),
                                    ),
                                )
                            }),
                    )
            }))
    }
}

impl Render for NoteWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(n) = self.snapshot.clone() else {
            return div()
                .size_full()
                .child("付箋を読み込めません")
                .into_any_element();
        };
        let font = app::settings(cx).font_family.clone();
        let editing = self.editing.is_some();

        // 右下のサイズ変更つまみ
        let grip = div()
            .id("grip")
            .absolute()
            .right_0()
            .bottom_0()
            .size(px(14.))
            .cursor_nwse_resize()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(ResizeEdge::BottomRight);
            })
            .child(
                Icon::from(Lucide::GripHorizontal)
                    .xsmall()
                    .text_color(rgba(0x00000040)),
            );

        div()
            .id("note")
            .key_context("FusenNote")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_paste_action))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(rgba(0x0000001a))
            .bg(palette::background(&n.color))
            .text_color(rgb(palette::TEXT))
            .font_family(font)
            .text_sm()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // 整形表示中にクリックしたら付箋にフォーカス（貼り付けのため）
                    if this.editing.is_none() {
                        this.focus_handle.focus(window, cx);
                    }
                }),
            )
            // ファイルのドラッグ＆ドロップ
            .drag_over::<ExternalPaths>(|s, _, _, cx| s.bg(cx.theme().drag_border.opacity(0.25)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach_paths(paths.paths().to_vec(), window, cx)
            }))
            .child(self.render_bar(&n, cx))
            .when(self.updated_elsewhere(cx), |d| {
                // 編集中の内容は上書きしない。保存すると後勝ちで自分の版が最新になり、相手の版は履歴に残る
                d.child(div().px_2().py_0p5().text_xs().bg(rgba(0xff99004d)).child(
                    "他の端末で更新されました（保存すると上書きし、相手の版は履歴に残ります）",
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .when(editing, |d| d.bg(rgba(0xffffff66)))
                    .child(self.render_body(&n, cx)),
            )
            .when(!self.attachments.is_empty(), |d| {
                d.child(self.render_chips(cx))
            })
            .child(grip)
            .when(editing && self.insert_menu_open, |d| {
                d.child(self.render_insert_menu(cx))
            })
            .into_any_element()
    }
}

/// 画像を付箋に収める計算に使う、前回の描画で測った大きさ（論理ピクセル）
#[derive(Clone, Copy, Debug, PartialEq)]
struct FitMeasure {
    /// 本文（TextView）の幅
    content_width: f32,
    /// 本文（TextView）の高さ
    content_height: f32,
    /// 本文を表示している領域の高さ
    viewport_height: f32,
}

/// 本文に表示している画像と、その元の大きさ（論理ピクセル）
#[derive(Clone, Debug, PartialEq)]
struct FitImage {
    /// 画像の URL（`attachment://..` / `fusen-slideshow:..`）
    key: String,
    width: f32,
    height: f32,
    /// 表のセルの中の画像なら、そのセル（D-031）
    cell: Option<TableCell>,
}

/// 画像を置ける幅。表のセルの中なら、本文の幅を列で等分した幅から余白を引いた幅（D-031）
fn room_for(i: &FitImage, content_width: f32) -> f32 {
    match i.cell {
        None => content_width,
        Some(c) => {
            let columns = c.columns.max(1) as f32;
            ((content_width - TABLE_FRAME_X) / columns - TABLE_CELL_PAD_X).max(1.0)
        }
    }
}

/// 画像の幅を `width_of` にしたときの、画像の部分の高さの合計。
/// 表の同じ行に並ぶ画像は横に並ぶので、行の高さは一番高いセル（セルの中は縦に積む）の高さにする
fn images_height(images: &[FitImage], width_of: impl Fn(&FitImage) -> f32) -> f32 {
    let mut total = 0.0;
    // (表, 行, 列) → セルの中の画像の高さの合計
    let mut cells: HashMap<(usize, usize, usize), f32> = HashMap::new();
    for i in images {
        let h = width_of(i) * i.height / i.width;
        match i.cell {
            None => total += h,
            Some(c) => *cells.entry((c.table, c.row, c.column)).or_default() += h,
        }
    }
    let mut rows: HashMap<(usize, usize), f32> = HashMap::new();
    for ((table, row, _), h) in cells {
        let r = rows.entry((table, row)).or_default();
        *r = r.max(h);
    }
    total + rows.values().sum::<f32>()
}

/// 本文が表示領域に収まるよう、全部の画像を同じ割合で縮めた幅を返す（D-020）。
///
/// - 文字の大きさは変えない。文字の部分の高さは「本文の高さ − 今の画像の高さ」で求める
/// - 表の外の画像は今より大きくはしない（縮める必要がなければ空＝幅を指定しない）
/// - 表のセルの中の画像は、縦横比を保って列の幅（本文の幅を列で等分）いっぱいにする（D-031）
/// - 画像の高さが `MIN_IMAGE_HEIGHT` より低くなるほどは縮めない（そのときはスクロールになる）
fn fit_image_widths(
    images: &[FitImage],
    applied: &HashMap<String, u32>,
    m: FitMeasure,
) -> HashMap<String, u32> {
    if images.is_empty() {
        return HashMap::new();
    }
    if m.content_width <= 0.0 || m.viewport_height <= 0.0 {
        // まだ測れていない
        return applied.clone();
    }
    // 縮める前の幅。表の外は付箋の幅に収まるよう縮んだ幅（大きくはしない）、
    // 表のセルの中は縦横比を保って列の幅いっぱい（小さい画像は大きくする。D-031）
    let natural = |i: &FitImage| match i.cell {
        None => i.width.min(m.content_width),
        Some(_) => room_for(i, m.content_width),
    };
    let shown = images_height(images, |i| {
        applied.get(&i.key).map_or(natural(i), |w| {
            (*w as f32).min(room_for(i, m.content_width))
        })
    });
    let natural_total = images_height(images, natural);
    let text = m.content_height - shown;
    let mut scale = ((m.viewport_height - text) / natural_total).min(1.0);
    let lowest = images
        .iter()
        .map(|i| natural(i) * i.height / i.width)
        .fold(f32::INFINITY, f32::min);
    scale = scale.max((MIN_IMAGE_HEIGHT / lowest).min(1.0));
    let width = |i: &FitImage| ((natural(i) * scale).floor() as u32).max(1);
    if scale >= 0.999 {
        // 縮めなくても収まる。表のセルの中の画像だけ、列の幅を指定する
        return images
            .iter()
            .filter(|i| i.cell.is_some())
            .map(|i| (i.key.clone(), width(i)))
            .collect();
    }
    images.iter().map(|i| (i.key.clone(), width(i))).collect()
}

/// 付箋の本文の整形表示の書式。表は付箋の色の上に描き、枠線は文字色を薄めた色にする（D-031）
fn text_view_style() -> TextViewStyle {
    let text: Hsla = rgb(palette::TEXT).into();
    let table = StyleRefinement::default()
        .bg(transparent_black())
        .rounded(px(6.));
    let code_block = StyleRefinement::default().rounded(px(6.));
    // 表のセルの中身は縦にも中央に置く（横は表示用の本文で全部の列を中央揃えにしている。D-031）
    let table_cell = StyleRefinement::default().justify_center().text_center();
    let table_head = StyleRefinement::default()
        .bg(palette::table_head())
        .text_color(text);
    TextViewStyle::default()
        .with_foreground(text)
        .with_muted_foreground(text.opacity(0.7))
        .with_border(palette::border())
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_cell(table_cell)
}

/// 画像の幅が変わったか。測った値の誤差で描き直しを繰り返さないよう、1px 以内の違いは同じとみなす
fn widths_differ(a: &HashMap<String, u32>, b: &HashMap<String, u32>) -> bool {
    a.len() != b.len()
        || a.iter()
            .any(|(id, w)| b.get(id).is_none_or(|v| v.abs_diff(*w) > 1))
}

/// バイト数を読みやすく
pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    // gpui_kit::* には gpui の test 属性マクロが含まれ、#[test] と衝突するので必要なものだけ使う
    use super::{
        FitImage, FitMeasure, TABLE_CELL_PAD_X, TABLE_FRAME_X, fit_image_widths, human_size,
        widths_differ,
    };
    use fusen_core::markdown::TableCell;
    use std::collections::HashMap;
    use uuid::Uuid;

    fn image(w: f32, h: f32) -> FitImage {
        FitImage {
            key: format!("attachment://{}", Uuid::now_v7()),
            width: w,
            height: h,
            cell: None,
        }
    }

    #[test]
    fn images_shrink_by_the_same_ratio_to_fit() {
        // 幅 200 の付箋に、400x300（→ 200x150）と 200x200 の画像。文字は 50
        let imgs = [image(400.0, 300.0), image(200.0, 200.0)];
        let m = FitMeasure {
            content_width: 200.0,
            content_height: 50.0 + 150.0 + 200.0,
            viewport_height: 225.0,
        };
        let w = fit_image_widths(&imgs, &HashMap::new(), m);
        // 画像に使えるのは 175。350 → 175 なので半分
        assert_eq!(w[&imgs[0].key], 100);
        assert_eq!(w[&imgs[1].key], 100);
        // 縮めた後に測り直しても変わらない
        let again = FitMeasure {
            content_height: 50.0 + 75.0 + 100.0,
            ..m
        };
        assert!(!widths_differ(&fit_image_widths(&imgs, &w, again), &w));
        // 付箋を広げたら元に戻る（大きくはしない）
        let bigger = FitMeasure {
            viewport_height: 1000.0,
            ..again
        };
        assert!(fit_image_widths(&imgs, &w, bigger).is_empty());
    }

    #[test]
    fn images_do_not_shrink_below_the_minimum() {
        let imgs = [image(200.0, 100.0), image(200.0, 100.0)];
        let m = FitMeasure {
            content_width: 200.0,
            content_height: 1000.0 + 200.0,
            viewport_height: 300.0,
        };
        let w = fit_image_widths(&imgs, &HashMap::new(), m);
        // 高さ 48 まで（幅 96）
        assert_eq!(w[&imgs[0].key], 96);
        // 収まっていれば何もしない
        let fits = FitMeasure {
            content_height: 250.0,
            ..m
        };
        assert!(fit_image_widths(&imgs, &HashMap::new(), fits).is_empty());
    }

    /// 2 列の表の 1 行目（見出しの次の行）の列 `column` に置いた画像
    fn in_table(mut img: FitImage, column: usize) -> FitImage {
        img.cell = Some(TableCell {
            table: 0,
            row: 1,
            column,
            columns: 2,
        });
        img
    }

    #[test]
    fn table_images_fit_their_column() {
        // 幅 402 の付箋の 2 列の表に 400x400 の画像 2 枚。列に使えるのは (402 - 2) / 2 - 25 = 175
        let room = (402.0 - TABLE_FRAME_X) / 2.0 - TABLE_CELL_PAD_X;
        let imgs = [
            in_table(image(400.0, 400.0), 0),
            in_table(image(400.0, 400.0), 1),
        ];
        let m = FitMeasure {
            content_width: 402.0,
            content_height: 50.0 + room,
            viewport_height: 1000.0,
        };
        // 縦には収まるが、列の幅に縮める
        let w = fit_image_widths(&imgs, &HashMap::new(), m);
        assert_eq!(w[&imgs[0].key], room as u32);
        assert_eq!(w[&imgs[1].key], room as u32);
        // 列より小さい画像も、縦横比を保って列の幅いっぱいにする
        let small = [in_table(image(100.0, 50.0), 0)];
        let w = fit_image_widths(&small, &HashMap::new(), m);
        assert_eq!(w[&small[0].key], room as u32);
    }

    #[test]
    fn table_row_height_is_the_tallest_cell() {
        // 横に並ぶ 2 枚（高さ 175）は 1 枚分の高さとして数える。文字 50 + 175 = 225 で収まる
        let room = (402.0 - TABLE_FRAME_X) / 2.0 - TABLE_CELL_PAD_X;
        let imgs = [
            in_table(image(room, room), 0),
            in_table(image(room, room), 1),
        ];
        let m = FitMeasure {
            content_width: 402.0,
            content_height: 50.0 + room,
            viewport_height: 50.0 + room,
        };
        let w = fit_image_widths(&imgs, &HashMap::new(), m);
        assert_eq!(w[&imgs[0].key], room as u32);
        // 表示領域が半分の画像の高さぶん足りなければ、両方を半分に縮める
        let short = FitMeasure {
            viewport_height: 50.0 + room / 2.0,
            ..m
        };
        let w = fit_image_widths(&imgs, &HashMap::new(), short);
        assert_eq!(w[&imgs[0].key], (room / 2.0) as u32);
        assert_eq!(w[&imgs[1].key], (room / 2.0) as u32);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human_size(10), "10 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }
}
