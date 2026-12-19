//! 管理画面（`docs/spec.md` 5.3）。通常のウィンドウ 1 つにタブで並べる。
//!
//! - 一覧: 全付箋（タイトル（なければ本文の 1 行目）・色・更新日時・更新した端末・この端末に貼ってあるか）。検索。クリックでデスクトップに表示して前面に出す
//! - ごみ箱: 削除した付箋と復元・完全に削除（D-014）
//! - 履歴: 選んだ付箋の版を時系列で表示し、「この版に戻す」で revert 版を作る
//! - フォルダ: スライドショウの `local:` / `nextcloud:` の別名（D-021）
//! - 設定: サーバー URL・トークン・端末名、フォント、添付の上限、Nextcloud のアカウント、自動起動

use fusen_core::{NoteSnapshot, Revision, RevisionKind};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    notification::Notification,
    tab::{Tab, TabBar},
    text::TextView,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use uuid::Uuid;

use crate::platform::imp;
use crate::settings::{FolderAlias, NextcloudAccount, Settings};
use crate::{app, palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagerTab {
    List,
    Trash,
    History,
    /// スライドショウのフォルダ（ローカル・Nextcloud）の別名（D-021）
    Folders,
    Settings,
}

impl ManagerTab {
    const ALL: [ManagerTab; 5] = [
        Self::List,
        Self::Trash,
        Self::History,
        Self::Folders,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::List => "一覧",
            Self::Trash => "ごみ箱",
            Self::History => "履歴",
            Self::Folders => "フォルダ",
            Self::Settings => "設定",
        }
    }
}

/// 設定画面の入力欄
struct SettingsForm {
    server_url: Entity<InputState>,
    token: Entity<InputState>,
    device_name: Entity<InputState>,
    font_family: Entity<InputState>,
    max_attachment_mb: Entity<InputState>,
    autostart: bool,
    /// スライドショウの `local:別名` のフォルダ（D-021）
    folders: Vec<FolderRow>,
    /// スライドショウの `nextcloud:` のアカウント（D-021）
    nc_url: Entity<InputState>,
    nc_user: Entity<InputState>,
    nc_password: Entity<InputState>,
    /// 「接続を確認」の最中
    nc_checking: bool,
    /// スライドショウの `nextcloud:別名` のフォルダ
    nc_folders: Vec<FolderRow>,
    /// Nextcloud のフォルダを選んでいる最中の状態
    nc_browser: Option<NcBrowser>,
}

/// スライドショウのフォルダの 1 行（別名の入力欄と、選んだフォルダ）
struct FolderRow {
    name: Entity<InputState>,
    path: String,
}

/// フォルダの種類（ローカル・Nextcloud）
#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderKind {
    Local,
    Nextcloud,
}

/// Nextcloud のフォルダを選ぶ欄（フォルダタブの中に出す）
struct NcBrowser {
    /// 変える行（`None` なら行を足す）
    row: Option<usize>,
    /// 見ているフォルダ（`/Photos` の形）
    path: String,
    /// サブフォルダ（`None` は読み込み中）
    dirs: Option<Result<Vec<String>, String>>,
    /// 読み込みの番号（古い応答を捨てるため）
    request: u64,
}

/// 入力欄の別名を集める。名前が空・重複していれば理由を返す（`label` はエラーに出す種類の名前）
fn collect_aliases(rows: &[FolderRow], label: &str, cx: &App) -> Result<Vec<FolderAlias>, String> {
    let mut out: Vec<FolderAlias> = Vec::new();
    for row in rows {
        let name = row.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return Err(format!("{label}の名前を入力してください"));
        }
        if out
            .iter()
            .any(|a| a.name.to_lowercase() == name.to_lowercase())
        {
            return Err(format!("{label}の名前「{name}」が重複しています"));
        }
        out.push(FolderAlias {
            name,
            path: row.path.clone(),
        });
    }
    Ok(out)
}

pub struct ManagerWindow {
    tab: ManagerTab,
    search: Entity<InputState>,
    notes: Vec<NoteSnapshot>,
    trash: Vec<NoteSnapshot>,
    history_note: Option<NoteSnapshot>,
    history: Vec<Revision>,
    selected_rev: Option<i64>,
    form: SettingsForm,
    /// 一覧を「この端末に貼ってある付箋」だけに絞るか
    only_pasted: bool,
    /// 付箋を隠すキーを記録している（D-022）
    recording_hotkey: bool,
    /// キーの記録中に押されたキーが使えなかった理由
    hotkey_message: Option<String>,
    /// キーの記録欄（キー入力を受け取るため）
    hotkey_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ManagerWindow {
    pub fn new(
        tab: ManagerTab,
        note_id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("タイトル・本文・添付ファイル名で検索")
        });
        let s = app::settings(cx).clone();
        let input = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let form = SettingsForm {
            server_url: input(s.server_url.clone(), window, cx),
            token: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value(s.token.clone())
            }),
            device_name: input(s.device_name.clone(), window, cx),
            font_family: input(s.font_family.clone(), window, cx),
            max_attachment_mb: input(s.max_attachment_mb.to_string(), window, cx),
            autostart: s.autostart,
            folders: s
                .slideshow_folders
                .iter()
                .map(|a| FolderRow {
                    name: input(a.name.clone(), window, cx),
                    path: a.path.clone(),
                })
                .collect(),
            nc_url: input(s.nextcloud.url.clone(), window, cx),
            nc_user: input(s.nextcloud.user.clone(), window, cx),
            nc_password: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value(s.nextcloud.app_password.clone())
            }),
            nc_checking: false,
            nc_folders: s
                .nextcloud_folders
                .iter()
                .map(|a| FolderRow {
                    name: input(a.name.clone(), window, cx),
                    path: a.path.clone(),
                })
                .collect(),
            nc_browser: None,
        };

        let hotkey_focus = cx.focus_handle();
        let subscriptions = vec![
            cx.subscribe(&search, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            // キーの記録欄からフォーカスが外れたら記録をやめる
            cx.on_blur(&hotkey_focus, window, |this, _, cx| this.cancel_hotkey(cx)),
            cx.on_release(|this, cx| {
                // 記録中に閉じたら、外していたキーを登録し直す
                if this.recording_hotkey {
                    app::register_hotkey(cx);
                }
                app::forget_manager(cx);
            }),
        ];

        let mut this = Self {
            tab,
            search,
            notes: Vec::new(),
            trash: Vec::new(),
            history_note: None,
            history: Vec::new(),
            selected_rev: None,
            form,
            only_pasted: false,
            recording_hotkey: false,
            hotkey_message: None,
            hotkey_focus,
            _subscriptions: subscriptions,
        };
        this.select(tab, note_id, cx);
        this
    }

    /// タブ（と履歴の付箋）を選ぶ
    pub fn select(&mut self, tab: ManagerTab, note_id: Option<Uuid>, cx: &mut Context<Self>) {
        self.tab = tab;
        if let Some(id) = note_id {
            self.history_note = app::store(cx).note(id).ok();
            self.selected_rev = None;
        }
        self.refresh(cx);
    }

    /// 保存内容を読み直す
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let store = app::store(cx);
        let query = self.search.read(cx).value().to_string();
        self.notes = store.search(&query).unwrap_or_else(|e| {
            tracing::error!("一覧を読めません: {e}");
            Vec::new()
        });
        if self.only_pasted {
            self.notes.retain(|n| app::is_on_desktop(cx, n.note_id));
        }
        self.trash = store.list_trash().unwrap_or_default();
        if let Some(n) = &self.history_note {
            let id = n.note_id;
            self.history_note = store.note(id).ok();
            self.history = store.history(id).unwrap_or_default();
            // 新しい版を上に
            self.history.reverse();
        } else {
            self.history.clear();
        }
        cx.notify();
    }

    fn device_label(&self, device_id: Uuid, cx: &App) -> String {
        if device_id == app::store(cx).device_id() {
            "この端末".to_string()
        } else {
            // 他の端末の名前は同期しない（版には端末 ID だけがある）ので、ID の先頭で見分ける
            format!("端末 {}", &device_id.to_string()[..8])
        }
    }

    // ------------------------------------------------------------------
    // 操作
    // ------------------------------------------------------------------

    fn restore(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Err(e) = app::store(cx).restore(id) {
            tracing::error!("復元できません: {e}");
        }
        self.refresh(cx);
        cx.defer(move |cx| {
            // 隠しているときは、隠すのをやめて全部を戻す（D-022）
            app::set_notes_hidden(cx, false);
            app::open_note(cx, id, None);
            app::notes_changed(cx, id);
        });
    }

    /// 完全に削除する前に確認する（D-014）
    fn confirm_purge(&mut self, ids: Vec<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let synced = app::server_config(app::settings(cx)).is_some();
        let title = if ids.len() == 1 {
            "付箋を完全に削除しますか？".to_string()
        } else {
            format!("ごみ箱の付箋 {} 件を完全に削除しますか？", ids.len())
        };
        let mut desc = "この端末から履歴・添付ごと削除します。元に戻せません。".to_string();
        if synced {
            desc.push_str(
                "\n他の端末ではごみ箱に残ります。すべての端末で完全に削除すると、サーバーからも削除されます。",
            );
        }
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let ids = ids.clone();
            alert
                .title(title.clone())
                .description(desc.clone())
                .confirm()
                .ok_text("完全に削除")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let ids = ids.clone();
                    let _ = this.update(cx, |m, cx| m.purge(ids, window, cx));
                    true
                })
        });
    }

    fn purge(&mut self, ids: Vec<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let store = app::store(cx);
        // サーバーと同期していない端末では、未送信の版があっても消してよい
        let allow_unsent = app::server_config(app::settings(cx)).is_none();
        let (mut done, mut unsent) = (0, 0);
        for id in ids {
            match store.purge(id, allow_unsent) {
                Ok(()) => {
                    done += 1;
                    if self.history_note.as_ref().is_some_and(|n| n.note_id == id) {
                        self.history_note = None;
                        self.selected_rev = None;
                    }
                    cx.defer(move |cx| app::close_note_window(cx, id));
                }
                Err(fusen_core::CoreError::UnsentRevisions(_)) => unsent += 1,
                Err(e) => {
                    tracing::error!("完全に削除できません: {e}");
                    window.push_notification(
                        Notification::error(format!("完全に削除できません: {e}")),
                        cx,
                    );
                }
            }
        }
        if done > 0 {
            window.push_notification(
                Notification::success(format!("{done} 件を完全に削除しました")),
                cx,
            );
            // 削除の票をサーバーに送る
            app::kick_sync(cx);
        }
        if unsent > 0 {
            window.push_notification(
                Notification::warning(format!(
                    "{unsent} 件はサーバーに送っていない変更があるため、削除しませんでした。同期が終わってから削除してください"
                )),
                cx,
            );
        }
        self.refresh(cx);
    }

    fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(n), Some(rev)) = (&self.history_note, self.selected_rev) else {
            return;
        };
        let id = n.note_id;
        match app::store(cx).revert(id, rev) {
            Ok(_) => window.push_notification(Notification::success("この版に戻しました"), cx),
            Err(e) => window.push_notification(Notification::error(format!("戻せません: {e}")), cx),
        }
        self.selected_rev = None;
        self.refresh(cx);
        app::notes_changed(cx, id);
    }

    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = &self.form;
        let read = |e: &Entity<InputState>, cx: &App| e.read(cx).value().trim().to_string();
        let max_mb = match read(&f.max_attachment_mb, cx).parse::<u64>() {
            Ok(v) if v > 0 => v,
            _ => {
                window.push_notification(
                    Notification::error("添付の上限は 1 以上の整数（MB）で入力してください"),
                    cx,
                );
                return;
            }
        };
        let folders =
            match collect_aliases(&f.folders, "スライドショウのフォルダ", cx).and_then(|local| {
                collect_aliases(&f.nc_folders, "Nextcloud のフォルダ", cx).map(|nc| (local, nc))
            }) {
                Ok(v) => v,
                Err(msg) => {
                    window.push_notification(Notification::error(msg), cx);
                    return;
                }
            };
        let font = read(&f.font_family, cx);
        let new = Settings {
            server_url: read(&f.server_url, cx),
            token: f.token.read(cx).value().to_string(),
            device_name: read(&f.device_name, cx),
            font_family: if font.is_empty() {
                crate::settings::DEFAULT_FONT.to_string()
            } else {
                font
            },
            max_attachment_mb: max_mb,
            autostart: f.autostart,
            slideshow_folders: folders.0,
            nextcloud: self.nextcloud_account(cx),
            nextcloud_folders: folders.1,
            // キーは記録したときに保存済み（この「保存」では変えない）
            hide_hotkey: app::settings(cx).hide_hotkey.clone(),
        };

        let fusen = cx.global::<app::FusenApp>();
        let path = fusen.paths.settings_file.clone();
        let profile = fusen.paths.profile.clone();
        if let Err(e) = new.save(&path) {
            window.push_notification(
                Notification::error(format!("設定を保存できません: {e:#}")),
                cx,
            );
            return;
        }
        if let Err(e) = imp::set_autostart(profile.as_deref(), new.autostart) {
            window.push_notification(
                Notification::error(format!("自動起動を設定できません: {e:#}")),
                cx,
            );
        }
        cx.global_mut::<app::FusenApp>().settings = new;
        // 同期の接続先を更新する（URL・トークンが空なら同期を止める）
        app::apply_settings(cx);
        // フォントなどを付箋に反映する。スライドショウのフォルダも読み直す
        app::reload_note_windows(cx);
        cx.refresh_windows();
        window.push_notification(Notification::success("設定を保存しました"), cx);
    }

    // ------------------------------------------------------------------
    // 付箋を隠すキー（D-022）
    // ------------------------------------------------------------------

    /// キーの記録を始める（登録中のキーも押せるよう、登録を外しておく）
    fn start_hotkey_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_hotkey = true;
        self.hotkey_message = None;
        app::suspend_hotkey(cx);
        self.hotkey_focus.focus(window, cx);
        cx.notify();
    }

    /// キーの記録をやめて、今のキーを登録し直す
    fn cancel_hotkey(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.recording_hotkey) {
            return;
        }
        self.hotkey_message = None;
        app::register_hotkey(cx);
        cx.notify();
    }

    /// 付箋を隠すキーを変えて、すぐに保存・登録する（空なら使わない）
    fn change_hotkey(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_hotkey = false;
        self.hotkey_message = None;
        match app::set_hide_hotkey(cx, key.clone()) {
            Ok(()) => {
                let msg = if key.is_empty() {
                    "付箋を隠すキーを使わないようにしました".to_string()
                } else {
                    format!("付箋を隠すキーを {key} にしました")
                };
                window.push_notification(Notification::success(msg), cx);
            }
            Err(e) => window.push_notification(
                Notification::error(format!("設定を保存できません: {e:#}")),
                cx,
            ),
        }
        cx.notify();
    }

    /// キーの記録欄でキーが押された
    fn on_hotkey_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.recording_hotkey {
            return;
        }
        cx.stop_propagation();
        let k = &ev.keystroke;
        let m = k.modifiers;
        // 修飾キーだけの押下は、組み合わせが決まるまで待つ
        if matches!(
            k.key.as_str(),
            "alt" | "control" | "shift" | "platform" | "super" | "cmd" | "win" | "function" | "fn"
        ) {
            return;
        }
        if k.key == "escape" && !m.modified() {
            self.cancel_hotkey(cx);
            return;
        }
        match crate::hotkey::Hotkey::from_gpui(&k.key, m.control, m.alt, m.shift, m.platform) {
            Ok(hk) => self.change_hotkey(hk.to_string(), window, cx),
            Err(e) => {
                self.hotkey_message = Some(e);
                cx.notify();
            }
        }
    }

    fn render_hotkey(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = app::hotkey_status(cx);
        let muted = cx.theme().muted_foreground;
        let current: AnyElement = if self.recording_hotkey {
            div()
                .id("hotkey-recorder")
                .track_focus(&self.hotkey_focus)
                .on_key_down(cx.listener(Self::on_hotkey_key))
                .px_3()
                .py_2()
                .rounded_md()
                .border_2()
                .border_color(cx.theme().ring)
                .child("割り当てるキーを押してください（Esc で取り消し）")
                .when_some(self.hotkey_message.clone(), |d, m| {
                    d.child(div().text_xs().text_color(cx.theme().danger).child(m))
                })
                .into_any_element()
        } else {
            let label = if status.key.is_empty() {
                "使わない".to_string()
            } else {
                status.key.clone()
            };
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(cx.theme().muted)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(match &status.error {
                    Some(e) => div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(e.clone()),
                    None if status.key.is_empty() => div(),
                    None => div()
                        .text_xs()
                        .text_color(muted)
                        .child(if app::notes_hidden(cx) {
                            "登録済み（いまは付箋を隠しています）"
                        } else {
                            "登録済み"
                        }),
                })
                .into_any_element()
        };
        let default_key = crate::hotkey::DEFAULT_HIDE_HOTKEY;
        v_flex()
            .gap_2()
            .child(div().text_sm().child("付箋を一時的に隠すキー"))
            .child(current)
            .child(
                h_flex()
                    .gap_2()
                    .child(if self.recording_hotkey {
                        Button::new("hotkey-cancel")
                            .small()
                            .label("取り消し")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_hotkey(cx)))
                    } else {
                        Button::new("hotkey-record")
                            .small()
                            .label("キーを記録")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_hotkey_recording(window, cx)
                            }))
                    })
                    .child(
                        Button::new("hotkey-default")
                            .small()
                            .ghost()
                            .label(format!("既定（{default_key}）に戻す"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.change_hotkey(default_key.to_string(), window, cx)
                            })),
                    )
                    .child(
                        Button::new("hotkey-off")
                            .small()
                            .ghost()
                            .label("使わない")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_hotkey(String::new(), window, cx)
                            })),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(
                "押すと付箋を全部隠し、もう一度押すと同じ場所に戻します（管理画面は隠しません）。\
                 トレイのメニューからも切り替えられます。キーは記録するとすぐに保存され、この画面を開いたまま試せます",
            ))
            .into_any_element()
    }

    /// 入力欄の Nextcloud のアカウント（保存前のものを含む）
    fn nextcloud_account(&self, cx: &App) -> NextcloudAccount {
        let f = &self.form;
        NextcloudAccount {
            url: f.nc_url.read(cx).value().trim().to_string(),
            user: f.nc_user.read(cx).value().trim().to_string(),
            app_password: f.nc_password.read(cx).value().trim().to_string(),
        }
    }

    /// 「接続を確認」: 入力中のアカウントで Nextcloud につないでみる（保存はしない）
    fn check_nextcloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.nextcloud_account(cx);
        if !account.is_configured() {
            window.push_notification(
                Notification::error("URL・ユーザー名・アプリパスワードを入力してください"),
                cx,
            );
            return;
        }
        self.form.nc_checking = true;
        cx.notify();
        let rx = app::nextcloud(cx).check(account);
        cx.spawn_in(window, async move |this, cx| {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err("Nextcloud の通信が止まっています".into()));
            let _ = this.update_in(cx, |this, window, cx| {
                this.form.nc_checking = false;
                let note = match result {
                    Ok(()) => Notification::success("Nextcloud に接続できました"),
                    Err(e) => Notification::error(format!("Nextcloud に接続できません: {e}")),
                };
                window.push_notification(note, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// スライドショウのフォルダを選ぶ。`row` が `None` なら行を足す（名前はフォルダ名）
    fn pick_folder(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("選ぶ".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let path = dir.to_string_lossy().to_string();
                match row.and_then(|i| this.form.folders.get_mut(i)) {
                    Some(r) => r.path = path,
                    None => {
                        let name = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
                        this.form.folders.push(FolderRow { name, path });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn folder_rows(&self, kind: FolderKind) -> &Vec<FolderRow> {
        match kind {
            FolderKind::Local => &self.form.folders,
            FolderKind::Nextcloud => &self.form.nc_folders,
        }
    }

    fn folder_rows_mut(&mut self, kind: FolderKind) -> &mut Vec<FolderRow> {
        match kind {
            FolderKind::Local => &mut self.form.folders,
            FolderKind::Nextcloud => &mut self.form.nc_folders,
        }
    }

    /// フォルダを選ぶ（ローカルは OS のダイアログ、Nextcloud はタブの中の欄）
    fn choose_folder(
        &mut self,
        kind: FolderKind,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            FolderKind::Local => self.pick_folder(row, window, cx),
            FolderKind::Nextcloud => {
                let start = row
                    .and_then(|i| self.form.nc_folders.get(i))
                    .map_or_else(|| "/".to_string(), |r| r.path.clone());
                self.open_nc_browser(row, start, window, cx);
            }
        }
    }

    /// Nextcloud のフォルダを選ぶ欄で `path` を開く（入力中のアカウントを使う。保存はしない）
    fn open_nc_browser(
        &mut self,
        row: Option<usize>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.nextcloud_account(cx);
        if !account.is_configured() {
            window.push_notification(
                Notification::error(
                    "先に「設定」タブで Nextcloud の URL・ユーザー名・アプリパスワードを入力してください",
                ),
                cx,
            );
            return;
        }
        let path = crate::settings::normalize_remote_path(&path);
        let request = self.form.nc_browser.as_ref().map_or(0, |b| b.request) + 1;
        self.form.nc_browser = Some(NcBrowser {
            row,
            path: path.clone(),
            dirs: None,
            request,
        });
        cx.notify();
        let rx = app::nextcloud(cx).folders(account, path);
        cx.spawn(async move |this, cx| {
            let result = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err("Nextcloud の通信が止まっています".into()));
            let _ = this.update(cx, |this, cx| {
                if let Some(b) = this.form.nc_browser.as_mut()
                    && b.request == request
                {
                    b.dirs = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Nextcloud のフォルダを選ぶ欄で「このフォルダを選ぶ」
    fn select_nc_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.form.nc_browser.take() else {
            return;
        };
        match b.row.and_then(|i| self.form.nc_folders.get_mut(i)) {
            Some(r) => r.path = b.path,
            None => {
                // 名前の初期値はフォルダ名（最上位は「Nextcloud」）
                let name = b
                    .path
                    .rsplit('/')
                    .find(|s| !s.is_empty())
                    .unwrap_or("Nextcloud")
                    .to_string();
                let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
                self.form.nc_folders.push(FolderRow { name, path: b.path });
            }
        }
        cx.notify();
    }

    fn render_folder_rows(&self, kind: FolderKind, cx: &mut Context<Self>) -> AnyElement {
        let prefix = match kind {
            FolderKind::Local => "folder",
            FolderKind::Nextcloud => "nc-folder",
        };
        let browsing = kind == FolderKind::Nextcloud && self.form.nc_browser.is_some();
        v_flex()
            .gap_2()
            .children(self.folder_rows(kind).iter().enumerate().map(|(i, row)| {
                h_flex()
                    .gap_2()
                    .child(div().w(px(140.)).child(Input::new(&row.name).small()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .child(row.path.clone()),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-change-{i}")))
                            .small()
                            .label("変更…")
                            .disabled(browsing)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_folder(kind, Some(i), window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-remove-{i}")))
                            .small()
                            .label("削除")
                            .disabled(browsing)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let rows = this.folder_rows_mut(kind);
                                if i < rows.len() {
                                    rows.remove(i);
                                }
                                cx.notify();
                            })),
                    )
            }))
            .child(
                h_flex().child(
                    Button::new(SharedString::from(format!("{prefix}-add")))
                        .small()
                        .label("フォルダを追加…")
                        .disabled(browsing)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_folder(kind, None, window, cx)
                        })),
                ),
            )
            .into_any_element()
    }

    /// Nextcloud のフォルダを選ぶ欄（上へ・サブフォルダに入る・選ぶ・やめる）
    fn render_nc_browser(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.form.nc_browser.as_ref()?;
        let path = b.path.clone();
        let parent = (path != "/").then(|| {
            let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            parts.pop();
            format!("/{}", parts.join("/"))
        });
        let row = b.row;
        let muted = cx.theme().muted_foreground;
        let list: AnyElement = match &b.dirs {
            None => div()
                .text_sm()
                .text_color(muted)
                .child("読み込んでいます…")
                .into_any_element(),
            Some(Err(e)) => div()
                .text_sm()
                .text_color(rgb(0xc62828))
                .child(format!("読めません: {e}"))
                .into_any_element(),
            Some(Ok(dirs)) if dirs.is_empty() => div()
                .text_sm()
                .text_color(muted)
                .child("サブフォルダはありません")
                .into_any_element(),
            Some(Ok(dirs)) => v_flex()
                .items_start()
                .children(dirs.iter().enumerate().map(|(i, name)| {
                    let target = format!("{}/{name}", path.trim_end_matches('/'));
                    Button::new(("nc-dir", i))
                        .ghost()
                        .small()
                        .label(format!("📁 {name}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_nc_browser(row, target.clone(), window, cx)
                        }))
                }))
                .into_any_element(),
        };
        Some(
            v_flex()
                .gap_2()
                .p_2()
                .border_1()
                .border_color(cx.theme().border)
                .rounded_md()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .truncate()
                                .child(format!("Nextcloud: {path}")),
                        )
                        .when_some(parent, |d, parent| {
                            d.child(
                                Button::new("nc-up")
                                    .small()
                                    .label("↑ 上のフォルダ")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_nc_browser(row, parent.clone(), window, cx)
                                    })),
                            )
                        }),
                )
                .child(
                    div()
                        .id("nc-dirs")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .child(list),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("nc-select")
                                .primary()
                                .small()
                                .label("このフォルダを選ぶ")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_nc_folder(window, cx)
                                })),
                        )
                        .child(Button::new("nc-cancel").small().label("やめる").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.form.nc_browser = None;
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------------
    // 描画
    // ------------------------------------------------------------------

    fn render_note_row(
        &self,
        i: usize,
        n: &NoteSnapshot,
        in_trash: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = n.note_id;
        let title = n.display_title();
        // この端末のデスクトップに出ているか（貼るかどうかは端末ごと。D-012）
        let pasted = !in_trash && app::is_on_desktop(cx, id);
        let mut meta = vec![
            n.updated_at
                .with_timezone(&chrono::Local)
                .format("%Y/%m/%d %H:%M")
                .to_string(),
            self.device_label(n.edited_by, cx),
        ];
        if !n.attachments.is_empty() {
            meta.push(format!("添付 {}", n.attachments.len()));
        }
        if n.pending {
            meta.push("未送信".into());
        }
        if n.conflict {
            meta.push("競合あり".into());
        }

        h_flex()
            .id(("row", i))
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(!in_trash, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(cx.theme().accent))
                    .on_click(move |_, _, cx| cx.defer(move |cx| app::show_note(cx, id)))
            })
            .child(
                div()
                    .size(px(14.))
                    .flex_shrink_0()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgba(0x00000033))
                    .bg(palette::background(&n.color)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(div().truncate().child(title))
                            .when(pasted, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1()
                                        .rounded_sm()
                                        .text_xs()
                                        .bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                        .child("貼ってある"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(meta.join(" ・ ")),
                    ),
            )
            .when(!in_trash, |d| {
                d.child(if pasted {
                    Button::new(("unpaste", i))
                        .small()
                        .ghost()
                        .label("外す")
                        .tooltip("この端末のデスクトップから外す（付箋は消えません）")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.defer(move |cx| app::hide_note(cx, id));
                        })
                } else {
                    Button::new(("paste", i))
                        .small()
                        .outline()
                        .label("貼る")
                        .tooltip("この端末のデスクトップに貼る")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.defer(move |cx| app::show_note(cx, id));
                        })
                })
            })
            .child(
                Button::new(("history", i))
                    .small()
                    .ghost()
                    .label("履歴")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select(ManagerTab::History, Some(id), cx)
                    })),
            )
            .when(in_trash, |d| {
                d.child(
                    Button::new(("restore", i))
                        .small()
                        .outline()
                        .label("復元")
                        .on_click(cx.listener(move |this, _, _, cx| this.restore(id, cx))),
                )
                .child(
                    Button::new(("purge", i))
                        .small()
                        .danger()
                        .label("完全に削除")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_purge(vec![id], window, cx)
                        })),
                )
            })
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| self.render_note_row(i, n, false, cx))
            .collect();
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .gap_2()
                    .p_2()
                    .child(div().flex_1().child(Input::new(&self.search)))
                    .child(
                        Checkbox::new("only-pasted")
                            .label("この端末に貼ってある付箋だけ")
                            .checked(self.only_pasted)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.only_pasted = *checked;
                                this.refresh(cx);
                            })),
                    )
                    .child(
                        Button::new("new-note")
                            .primary()
                            .label("新しい付箋")
                            .on_click(|_, _, cx| cx.defer(app::new_note)),
                    ),
            )
            .child(
                div()
                    .id("list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(rows.is_empty(), |d| d.child(empty("付箋はありません")))
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_trash(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .trash
            .iter()
            .enumerate()
            .map(|(i, n)| self.render_note_row(i, n, true, cx))
            .collect();
        let all: Vec<Uuid> = self.trash.iter().map(|n| n.note_id).collect();
        v_flex()
            .size_full()
            .child(
                h_flex().p_2().justify_end().child(
                    Button::new("empty-trash")
                        .danger()
                        .label("ごみ箱を空にする")
                        .disabled(all.is_empty())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_purge(all.clone(), window, cx)
                        })),
                ),
            )
            .child(
                div()
                    .id("trash")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(rows.is_empty(), |d| d.child(empty("ごみ箱は空です")))
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(note) = &self.history_note else {
            return empty("一覧の「履歴」から付箋を選んでください").into_any_element();
        };
        let rows: Vec<AnyElement> = self
            .history
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let rev = r.rev;
                let selected = self.selected_rev == Some(rev);
                let mut tags = vec![kind_label(r.kind).to_string()];
                if r.server_seq.is_none() {
                    tags.push("未送信".into());
                }
                v_flex()
                    .id(("rev", i))
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(cx.theme().accent))
                    .hover(|s| s.bg(cx.theme().accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_rev = Some(rev);
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                r.edited_at
                                    .with_timezone(&chrono::Local)
                                    .format("%Y/%m/%d %H:%M:%S")
                                    .to_string(),
                            )
                            .when(r.conflict, |d| {
                                d.child(
                                    div()
                                        .px_1()
                                        .rounded_sm()
                                        .text_xs()
                                        .bg(cx.theme().danger)
                                        .text_color(cx.theme().danger_foreground)
                                        .child("競合"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{} ・ {}",
                                self.device_label(r.device_id, cx),
                                tags.join(" ・ ")
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        let selected = self
            .selected_rev
            .and_then(|rev| self.history.iter().find(|r| r.rev == rev));
        let preview: AnyElement = match selected {
            Some(r) => v_flex()
                .size_full()
                .child(
                    h_flex()
                        .p_2()
                        .gap_2()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(div().flex_1().text_sm().truncate().child(format!(
                            "タイトル: {} ・ 色: {}",
                            if r.title.is_empty() {
                                "（なし）"
                            } else {
                                r.title.as_str()
                            },
                            color_label(&r.color)
                        )))
                        .child(
                            Button::new("revert")
                                .primary()
                                .small()
                                .label("この版に戻す")
                                .disabled(Some(r.rev) == Some(note.rev))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.revert(window, cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("preview")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_3()
                        .bg(palette::background(&r.color))
                        .text_color(rgb(palette::TEXT))
                        .child(TextView::markdown(
                            ElementId::Name(format!("rev-{}-{}", r.note_id, r.rev).into()),
                            r.content.clone(),
                        )),
                )
                .into_any_element(),
            None => empty("版を選ぶと、その時点の内容を表示します").into_any_element(),
        };

        v_flex()
            .size_full()
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .truncate()
                    .child(format!("履歴: {}", note.display_title())),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("revs")
                            .w(px(300.))
                            .h_full()
                            .flex_shrink_0()
                            .overflow_y_scroll()
                            .border_r_1()
                            .border_color(cx.theme().border)
                            .children(rows),
                    )
                    .child(div().flex_1().h_full().min_w_0().child(preview)),
            )
            .into_any_element()
    }

    /// フォルダタブ: スライドショウの `local:` / `nextcloud:` の別名
    fn render_folders_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let local = self.render_folder_rows(FolderKind::Local, cx);
        let remote = self.render_folder_rows(FolderKind::Nextcloud, cx);
        let browser = self.render_nc_browser(cx);
        let muted = cx.theme().muted_foreground;
        let note = |text: &'static str| div().text_xs().text_color(muted).child(text);
        div()
            .id("folders")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .gap_4()
                    .p_4()
                    .max_w(px(640.))
                    .child(note(
                        "付箋の本文に slideshow(local:名前) / slideshow(nextcloud:名前) と書くと、\
                         ここで名前を付けたフォルダの画像をスライドショウで表示します。\
                         名前は全部の PC で同じにし、フォルダは PC ごとに選びます（この PC だけの設定）",
                    ))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("ローカルフォルダ（local:名前）"),
                    )
                    .child(local)
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Nextcloud のフォルダ（nextcloud:名前）"),
                    )
                    .child(note(
                        "「フォルダを追加…」で Nextcloud のフォルダをたどって選びます（アカウントは「設定」タブで登録します）。\
                         名前を付けずに slideshow(nextcloud:/Photos/家族) のようにパスで書くこともできます",
                    ))
                    .child(remote)
                    .children(browser)
                    .child(
                        h_flex().child(
                            Button::new("save-folders")
                                .primary()
                                .label("保存")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_settings(window, cx)
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// サーバーに登録されている端末と、それぞれに貼ってある付箋の数（D-024。表示だけ）
    fn render_devices(&self, cx: &mut Context<Self>) -> Div {
        let store = app::store(cx);
        let devices = store.remote_devices().unwrap_or_default();
        let unsent = store.is_placed_dirty().unwrap_or(false);
        let muted = cx.theme().muted_foreground;
        let mut list = v_flex().gap_1().text_sm();
        if devices.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("サーバーに接続すると表示します"),
            );
        }
        for d in devices {
            let mut line = format!("{}　貼ってある付箋 {} 枚", d.device_name, d.placed_count);
            if d.is_self {
                line.push_str("（この端末");
                if unsent {
                    line.push_str("・未送信あり");
                }
                line.push('）');
            } else if d.placed_updated_at.is_none() {
                // 古い版のアプリなど、集合を一度も送っていない端末
                line.push_str("（貼ってある付箋の情報なし）");
            }
            list = list.child(div().child(line));
        }
        v_flex()
            .gap_1()
            .child(div().text_sm().child("端末"))
            .child(list)
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let hotkey = self.render_hotkey(cx);
        let devices = self.render_devices(cx);
        let f = &self.form;
        let field = |label: &str, input: &Entity<InputState>, note: Option<&str>| {
            v_flex()
                .gap_1()
                .child(div().text_sm().child(label.to_string()))
                .child(Input::new(input))
                .when_some(note, |d, n| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(n.to_string()),
                    )
                })
        };
        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .gap_4()
                    .p_4()
                    .max_w(px(560.))
                    .child(div().font_weight(FontWeight::BOLD).child("同期"))
                    .child(field(
                        "サーバー URL",
                        &f.server_url,
                        Some("例: https://fusen.example.com"),
                    ))
                    .child(field("トークン", &f.token, None))
                    .child(field("端末名", &f.device_name, None))
                    .child(devices)
                    .child(div().font_weight(FontWeight::BOLD).child("表示"))
                    .child(field(
                        "フォント",
                        &f.font_family,
                        Some("既定: Noto Sans CJK JP"),
                    ))
                    .child(hotkey)
                    .child(div().font_weight(FontWeight::BOLD).child("添付"))
                    .child(field("1 ファイルの上限（MB）", &f.max_attachment_mb, None))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Nextcloud のアカウント"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                "スライドショウの slideshow(nextcloud:…) で使います。\
                                 アプリパスワードは Nextcloud の「個人設定」→「セキュリティ」で作ります",
                            ),
                    )
                    .child(field(
                        "URL",
                        &f.nc_url,
                        Some("例: https://cloud.example.com"),
                    ))
                    .child(field("ユーザー名", &f.nc_user, None))
                    .child(field("アプリパスワード", &f.nc_password, None))
                    .child(
                        h_flex().child(
                            Button::new("check-nextcloud")
                                .small()
                                .label(if f.nc_checking {
                                    "確認しています…"
                                } else {
                                    "接続を確認"
                                })
                                .disabled(f.nc_checking)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.check_nextcloud(window, cx)
                                })),
                        ),
                    )
                    .child(div().font_weight(FontWeight::BOLD).child("起動"))
                    .child(
                        Checkbox::new("autostart")
                            .label("ログイン時に自動起動する")
                            .checked(f.autostart)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.form.autostart = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex().child(
                            Button::new("save-settings")
                                .primary()
                                .label("保存")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_settings(window, cx)
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ManagerWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let index = ManagerTab::ALL
            .iter()
            .position(|t| *t == self.tab)
            .unwrap_or(0);
        let body = match self.tab {
            ManagerTab::List => self.render_list(cx),
            ManagerTab::Trash => self.render_trash(cx),
            ManagerTab::History => self.render_history(cx),
            ManagerTab::Folders => self.render_folders_tab(cx),
            ManagerTab::Settings => self.render_settings(cx),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(app::settings(cx).font_family.clone())
            .child(
                TabBar::new("tabs")
                    .w_full()
                    .underline()
                    .selected_index(index)
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.tab = ManagerTab::ALL[*ix];
                        this.refresh(cx);
                    }))
                    .children(ManagerTab::ALL.iter().map(|t| Tab::new().label(t.label()))),
            )
            .child(div().flex_1().min_h_0().child(body))
            .child(
                // 同期の状態（接続中 / オフライン / 未送信の件数）
                h_flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(app::sync_status(cx).label())
                    .child(div().flex_1())
                    .child(format!("この端末: {}", app::settings(cx).device_name)),
            )
    }
}

fn empty(msg: &str) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_8()
        .text_color(rgba(0x80808099))
        .child(msg.to_string())
}

fn kind_label(k: RevisionKind) -> &'static str {
    match k {
        RevisionKind::Edit => "編集",
        RevisionKind::Color => "色の変更",
        RevisionKind::Attach => "添付の追加",
        RevisionKind::Detach => "添付の削除",
        RevisionKind::Delete => "ごみ箱へ移動",
        RevisionKind::Restore => "復元",
        RevisionKind::Revert => "版を戻す",
        RevisionKind::Title => "タイトルの変更",
        RevisionKind::Other => "その他",
    }
}

fn color_label(key: &str) -> &'static str {
    palette::COLORS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, l, _)| *l)
        .unwrap_or("不明")
}
