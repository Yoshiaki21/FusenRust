# CLAUDE.md

> このファイルはプロジェクトの進行に合わせて Claude Code 自身が更新していく「生きたドキュメント」です。
> 新規プロジェクト開始時はほぼ空の状態で構いません。実装が進むにつれて、下記のルールに従って自動的に育てていってください。

---

## Claude Codeへの指示（自己更新ルール）

あなたはこのプロジェクトで作業するたびに、以下のルールに従って本ファイル（CLAUDE.md）を更新してください。

### 更新すべきタイミング
- 新しいファイル/モジュール/ディレクトリを作成したとき
- 既存のアーキテクチャや設計方針を変更したとき（例: ライブラリの乗り換え、レイヤー構成の変更）
- 「今後も同じ説明をユーザーにさせそうだ」と感じたとき
- ユーザーから明示的に「CLAUDE.mdに書いて」と言われたとき

### 更新時の振る舞い
- 該当する章（下記「## 構成」参照）に、簡潔な箇条書きで追記する。長文の説明文は書かない。
- 「Critical Paths（ファイル所在表）」は特に優先して最新化する。何かを追加/変更したら、まずここを疑う。
- 迷ったら、ユーザーに聞かずにいったん追記し、後で「CLAUDE.mdのここを追記しました」と一言報告する。
- 冗長な履歴は残さない。古い情報は書き換える（変更履歴セクション以外は追記ではなく上書き優先）。
- コード規約・設計判断の「理由」も一言添える（例: 「認証は express-session を採用（JWT不要な単一サーバー構成のため）」）。

### 書かないこと
- 実装の詳細なロジック説明（コード自体やdocstringに書くべきもの）
- 一時的なタスクの進捗（TODOリストや作業ログはここに書かない）
- 憶測・未確定の設計（決まったことだけを書く）

---

## 構成

### 1. プロジェクト概要
（何を作るソフトか、1〜3行で。決まり次第すぐ埋める）

- 目的: 複数PC（CachyOS / Windows 11）間で文字・ファイルを共有するデスクトップ付箋アプリ。自宅サーバー経由で同期し、全履歴を保存。Android 版（Pixel）も作成中
- Android 版: 仕様は `docs/android-spec.md`（フェーズ A1〜F）。アプリ ID `com.gskraft.fusen`、アプリ名「FusenRust」（D-025）
- 想定ユーザー: 作者本人（自宅の複数PC）
- 作業指示: `FusenRust指示書.md`（ルール）、`docs/spec.md`（仕様）、`docs/phases.md`（フェーズ順）を必ず読む。実装中の判断は `docs/decisions.md`（D-001〜）
- 仕様からの大きな変更: 付箋は layer-shell ではなく普通のウィンドウ＋KWin スクリプト（D-003。spec.md 5.5 を置き換え）

### 2. 技術スタック
（決定した技術要素を都度追記。バージョンも明記）

- 言語: Rust stable（開発 PC は 1.100。edition 2024）、Cargo ワークスペース（proto / core / client / ffi / server / desktop）
- UI: `gpui-kit`（gpui + gpui-component）を git rev `48e53b1` に固定。gpui は gpui-kit が要求する `gpui-pre =0.3.12`（D-001）。編集時の色分けに `tree-sitter-markdown` を有効化
- DB: SQLite（rusqlite 0.37、bundled。端末・サーバーとも）
- core: uuid（v7）、chrono、sha2、mime_guess、thiserror、markdown 1.0.0（表示用の変換。TextView と同じパーサー）。テストは tempfile・futures-lite
- server: axum 0.8（ws）、tokio、tokio-util、clap、getrandom。テストは reqwest 0.13（json, stream）・tokio-tungstenite
- 同期（fusen-client。desktop と Android で共用）: 専用スレッドの tokio、reqwest 0.13（rustls / aws-lc-rs）、tokio-tungstenite 0.30（rustls、OS の証明書）
- desktop の Linux 固有: zbus 5（KWin スクリプト・単一インスタンス・位置の通知）、ksni（トレイ。D-002）、signal-hook（SIGTERM で保存終了）
- desktop の Windows 固有: windows-sys 0.60（Win32 API。付箋ウィンドウ・単一インスタンス・自動起動）、tray-icon 0.26（トレイ。D-002, D-011）
- その他: jxl-oxide（JXL）、image（PNG/JPEG/WebP/GIF）、quick-xml（Nextcloud の WebDAV の応答）、async-channel、dirs、tracing
- Android: Kotlin 2.5.0（AGP 9.5.3 の組み込み）、Gradle 9.9.4、Compose BOM 2026.12.00・Material 3、WorkManager 2.12.0、compileSdk 37.2 / minSdk 31、UniFFI 0.33（proc-macro）・JNA 5.19.1、cargo-ndk、NDK r30。TLS は webpki-roots（D-025）。版の一覧は `android/gradle/libs.versions.toml`
- 配備: podman（テスト、Quadlet）/ Docker（本番、Proxmox VE の専用 LXC 内。compose に fusen-server と Caddy 2 を入れる。D-017）

### 3. ディレクトリ構造 / Critical Paths（最重要）
（「〇〇をしたいときはここを見る」の対応表。ファイルが増えるたびに更新）

| やりたいこと | 場所 |
|---|---|
| gpui-kit の rev・共通の依存を変える | `Cargo.toml`（workspace.dependencies） |
| API の型（版・添付・差分・WebSocket） | `crates/fusen-proto/src/lib.rs` |
| 端末側 DB のスキーマ・マイグレーション | `crates/fusen-core/src/db.rs`（追加は MIGRATIONS の末尾に足すだけ） |
| 付箋・版・ごみ箱・revert・下書き・配置・同期の記録・完全削除と墓標 | `crates/fusen-core/src/store.rs`（`Store`。完全削除は `purge`。D-014） |
| 端末ごとの貼ってある集合（送信待ちの印・全端末の写し・端末での絞り込み） | `crates/fusen-core/src/store/placed.rs`（D-024。送受信は `sync.rs` の `sync_placed`） |
| 添付の実体（SHA-256・重複排除・上限） | `crates/fusen-core/src/blob.rs` |
| `attachment://` 参照の抽出・作成、一覧に出す付箋の名前（`display_title`）、表示用の本文への変換（改行を残す `with_hard_breaks`・画像の幅を指定する `display_text`。D-019, D-020）、画像が表のどのセルにあるか（`image_places`。D-031） | `crates/fusen-core/src/markdown.rs` |
| スライドショウの命令の読み取り・添付のワイルドカード・名前の自然順 | `crates/fusen-core/src/slideshow.rs`（D-021） |
| 編集中の「＋」メニューで挿入する文字の組み立て（チェックボックス・箇条書き・番号付きリスト・表）・添付の参照の挿入（表の行では改行しない） | `crates/fusen-core/src/snippet.rs`（D-023, D-031。メニューは `note_window.rs`） |
| 同期エンジン・通信のトレイト | `crates/fusen-core/src/sync.rs`（`Transport`） |
| 付箋の色のキー | `crates/fusen-core/src/color.rs`（表示色は desktop の `palette.rs`） |
| core のテスト（仮サーバーでの同期を含む） | `crates/fusen-core/tests/` |
| サーバーの API（ルーティング・認証・blob・WebSocket・`/placed`・`/devices`） | `crates/fusen-server/src/routes.rs` |
| サーバーの DB（版の受け付け・競合・冪等・トークン・完全削除の票・貼ってある集合） | `crates/fusen-server/src/db.rs` |
| サーバーの起動・設定・トークン管理コマンド | `crates/fusen-server/src/lib.rs`, `src/main.rs` |
| サーバーの管理画面（設定したときだけ別ポート 9010。ログイン・トークン管理） | `crates/fusen-server/src/admin.rs`（テストは `tests/admin.rs`。D-016） |
| サーバーの結合テスト（テスト用の HTTP の Transport を含む） | `crates/fusen-server/tests/api.rs` |
| コンテナのイメージ | `deploy/Containerfile`（ビルド時はメンバーを proto/core/server に絞る） |
| テスト用サーバー（podman Quadlet、127.0.0.1:9090） | `deploy/fusen-server.container` |
| 本番用サーバー（Docker compose）とその設定例 | `deploy/compose.yaml`（イメージは自分のレジストリ。開発 PC で build・push → LXC で pull）, `deploy/.env.example`（実際の設定は `deploy/.env`、git 管理外） |
| リバースプロキシ（compose の caddy サービスが読む。値は `.env`） | `deploy/Caddyfile`（同期は 443、管理画面は 9443。D-017） |
| デスクトップの起動・引数・単一インスタンス | `crates/fusen-desktop/src/main.rs` |
| アプリ全体の状態・命令・付箋ウィンドウの開閉・位置の保存と復元・同期イベントの反映 | `crates/fusen-desktop/src/app.rs` |
| 付箋ウィンドウ（バー・本文・編集・添付チップ・貼り付け・他端末更新の表示・画像を付箋に収める・本文の書式 `text_view_style`） | `crates/fusen-desktop/src/note_window.rs` |
| 管理画面（一覧・ごみ箱と完全削除・履歴・フォルダ（スライドショウの別名・Nextcloud のフォルダの選択）・設定（Nextcloud のアカウントを含む）・同期状態） | `crates/fusen-desktop/src/manager.rs` |
| 設定・保存場所・既定サイズ・プロファイル・スライドショウのフォルダの別名（ローカル・Nextcloud）と Nextcloud のアカウント | `crates/fusen-desktop/src/settings.rs` |
| 付箋を一時的に隠すキー（`Alt+Q` の形の読み書き・Win32 / Qt のキーコード） | `crates/fusen-desktop/src/hotkey.rs`（D-022。登録は `platform/` の `set_hotkey`、隠す状態は `app.rs` の `set_notes_hidden`） |
| 付箋の表示色 | `crates/fusen-desktop/src/palette.rs` |
| 画像のデコードとキャッシュ（EXIF の向き・縮小デコード） | `crates/fusen-desktop/src/images.rs` |
| スライドショウの状態・順番・表示（TextView の独自のブロック） | `crates/fusen-desktop/src/slideshow.rs`（D-021。命令の読み取りは core の `slideshow.rs`） |
| スライドショウの Nextcloud（PROPFIND・プレビュー・キャッシュ・接続の確認。専用スレッドの tokio） | `crates/fusen-desktop/src/nextcloud.rs`（キャッシュは `<データ>/slideshow-cache/`。D-021） |
| 同期サービス（専用スレッドの tokio・WebSocket・再接続・状態。デスクトップと Android で共用） | `crates/fusen-client/src/lib.rs`（gpui への橋渡しは desktop の `app.rs`。結合テストは `tests/service.rs`） |
| サーバーとの HTTP 通信（Transport の実装・URL の正規化） | `crates/fusen-client/src/http.rs` |
| OS 依存の共通型（命令・通知・付箋のタイトル） | `crates/fusen-desktop/src/platform/mod.rs` |
| KDE: KWin スクリプト・D-Bus（単一インスタンス・位置の通知）・KGlobalAccel（付箋を隠すキー）・トレイ・自動起動・シグナル | `crates/fusen-desktop/src/platform/linux_kde.rs` |
| Windows: 付箋ウィンドウの制御（サブクラス・層・DPI・クローク）・付箋を隠すキー（RegisterHotKey）・単一インスタンス・トレイ・自動起動 | `crates/fusen-desktop/src/platform/windows.rs` |
| Android から使う API（UniFFI の窓口。Store・同期・接続の確認） | `crates/fusen-ffi/src/`（`core.rs` が `FusenCore`、`sync.rs` が `SyncListener`。生成先のパッケージは `uniffi.toml`） |
| Android の TLS（webpki-roots）と User-Agent | `crates/fusen-client/src/tls.rs`, `lib.rs` の `set_user_agent` |
| Android の Gradle（Rust のビルド `cargoNdk`・バインディング生成 `uniffiBindgen`・署名） | `android/app/build.gradle.kts`（版は `android/gradle/libs.versions.toml`） |
| Android: FFI の呼び出し口（IO スレッド・同期の開始と停止・イベント・サーバーごとのデータの場所） | `android/app/src/main/java/com/gskraft/fusen/data/FusenRepository.kt`（データは `filesDir/fusen/servers/<URL のハッシュ>/`。D-026） |
| Android: 設定（URL・Keystore で暗号化したトークン（URL ごと）・新しい付箋の下書き） | `android/app/src/main/java/com/gskraft/fusen/data/SettingsStore.kt` |
| Android: ドロワーと画面の切り替え | `android/app/src/main/java/com/gskraft/fusen/ui/FusenApp.kt`（前面/背面での同期の開始と停止は `FusenApplication.kt`） |
| Android: 一覧（検索バー・端末の絞り込みチップ・カード・グリッド） | `android/.../ui/notes/`（`NotesScreen.kt`, `NoteCard.kt`, `NoteGrid.kt`, `NotesViewModel.kt`）。カードの抜粋は core の `excerpt.rs`、一覧の API は `crates/fusen-ffi/src/notes.rs` |
| Android: 付箋の表示・編集（整形表示・編集・下書き・ピン留め・色・＋メニュー・他端末更新の知らせ） | `android/.../ui/editor/`（`EditorScreen.kt`, `EditorViewModel.kt`, `MarkdownView.kt`）。整形表示のブロックは core の `doc.rs`（表のセルの画像は `Span.image`。D-031）、編集の API は `crates/fusen-ffi/src/edit.rs`（D-027） |
| Android: 添付（＋メニューの写真・カメラ・ファイル、画像の表示、チップで開く。FileProvider は `res/xml/file_paths.xml`） | `android/.../ui/editor/`（`AttachmentImage.kt`・`AttachmentOpener.kt`・`EditorScreen.kt`）、取り込みと画像の読み込みは `FusenRepository.kt`、Rust 側は `crates/fusen-ffi/src/attach.rs`（縮小のキャッシュは `<データ>/previews/`。D-028） |
| Android: 共有から付箋を作る（受け取りは `MainActivity.kt`、付箋にするのは `FusenApp.kt` と `FusenRepository.createFromShare`） | D-029。添付の長押しの操作（開く・保存・削除）は `ui/editor/AttachmentOpener.kt` |
| Android: ごみ箱（見る・復元・完全削除）・設定の画面（端末名・添付の上限・画像の先読み・テーマ・同期の詳細） | `android/.../ui/trash/TrashScreen.kt`, `ui/settings/`（設定の保存は `SettingsStore.kt`。D-030） |
| Android: 履歴（版の一覧・この版に戻す）と見るだけの画面 | `android/.../ui/history/`（`HistoryScreen.kt`, `NotePreview.kt`）、Rust 側は `crates/fusen-ffi/src/history.rs`（完全削除も） |
| Android: バックグラウンドの定期同期（WorkManager 15 分） | `android/.../sync/SyncWorker.kt`（登録は `FusenApplication.kt`、1 回の同期は fusen-client の `sync_once`。D-030） |
| Android: 左右 2 列（幅 700dp 以上で一覧の右に編集画面） | `android/.../ui/FusenApp.kt` |
| Android: 付箋の色（ライト / ダーク）・端末バッジの色 | `android/.../ui/theme/NoteColors.kt`（D-026）。アイコンは `res/drawable/ic_*.xml`（Material Symbols） |
| アプリのアイコン（Windows の ico・KDE の hicolor の PNG） | `icon/`（Windows は `crates/fusen-desktop/build.rs` で exe に埋め込む。Linux は `linux_kde.rs` が include_bytes して書き出し、管理画面用に `~/.local/share/applications/fusen-rust-manager.desktop` も書く。D-005） |
| Windows 版の配布用 zip を作る | `scripts/package-windows.ps1`（`target/dist/` にできる） |
| Phase 0 の検証プログラム（参考用。本体からは使わない） | `crates/fusen-desktop/examples/p0_*.rs`, `examples/common/` |
| 細かい判断の記録・Phase 0 の結果 | `docs/decisions.md` |
| 決まっているが未着手の作業（終わったら消す） | `docs/残作業.md` |
| 利用者向けの使い方（サーバー・管理画面・デスクトップ・Android） | `docs/使い方.md`（手順を変えたらここも直す） |
| 端末のデータ・設定（Linux） | `~/.local/share/fusen-rust/`（fusen.db, blobs/）、`~/.config/fusen-rust/settings.json`。`--profile X` は各 `profiles/X/` |
| 端末のデータ・設定・ログ（Windows） | `%APPDATA%\fusen-rust\`（fusen.db, blobs\, settings.json）。リリース版のログは `%LOCALAPPDATA%\fusen-rust\fusen-desktop.log` |
| gpui のソース（API 確認用） | `~/.cargo/registry/src/*/gpui-pre-0.3.12/`（examples/, src/window.rs など） |
| gpui-component のソース | `~/.cargo/git/checkouts/gpui-component-*/48e53b1/`（examples/, crates/story/, crates/component/src/） |

### 4. 設計方針・規約
（命名規則、レイヤー分離の考え方、避けているパターンなど）

- gpui の API は推測で書かず、上記ソースを確認してから書く（1.0 前で破壊的変更が多いため）
- gpui は `gpui_kit::*` 経由で使い、直接依存に書かない（バージョンの二重指定を避けるため）
- コメントは日本語。OS 依存は `cfg(target_os)` で分けて `platform/` に置く（`platform::imp` が OS ごとの実装を指す）
- fusen-proto / fusen-core / fusen-client に gpui・OS 固有の UI の依存を入れない（Android 版で UniFFI から使うため）。UniFFI の属性は fusen-ffi にだけ書く
- Android の Kotlin から FFI を呼ぶときは必ず `Dispatchers.IO`。SQLite・版・同期を Kotlin 側に持たない
- 版は追記のみ。UPDATE は仮番号→確定番号の置き換え（`store.rs` の `confirm`）だけ。未同期の版は負の仮番号（D-004）
- 同じ版の再送は op_id（UUIDv7）で冪等にする。版を後から指すとき（編集を始めた版など。Android も）も番号ではなく op_id で覚える（番号は同期で変わる。D-004, D-010, D-032）
- 貼ってある集合（付箋 ID だけ）は端末ごとにサーバーへ丸ごと送り、全端末で共有する。送信待ちの印は `set_placement` と完全削除が自動で立てる（D-024）
- 完全削除は端末ごと。墓標を残してサーバーに票を送り、有効なトークン全部の票がそろったらサーバーからも消す。行を DELETE するのはこの完全削除だけ（D-014）
- サーバーの受付番号は `meta.last_server_seq` で採番し、`MAX(server_seq)` から作らない（版を消すと番号を使い回し、端末が取りこぼす。D-015）
- 付箋を貼るかどうかは端末ごと。配置（placements、同期しない）がない付箋はこの端末には貼っていない。他の端末の付箋を自動で貼らない（D-012）
- 版に項目を足すときは、proto に `#[serde(default)]`、端末とサーバーの両方の DB にマイグレーションを足す（D-013 の title が例）
- ビューの更新中からアプリ全体の処理（`app::notes_changed` など）を呼ぶときは `cx.defer` を通す（同じエンティティの二重借用を避けるため）
- エラーは anyhow（アプリ）/ thiserror（ライブラリ）。`unwrap()` はテスト以外禁止。ログは tracing
- コミットは小さく Conventional Commits。push はユーザーの指示があるときだけ。フェーズの完了ごとに報告して許可をもらう

### 5. よく使うコマンド
（ビルド、テスト、起動などの決まり文句）

```bash
cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test --all   # コミット前に必須
cargo run -p fusen-desktop                       # 起動（--new / --show-all / --manager / --quit）
cargo run -p fusen-desktop -- --profile test     # 別の設定・データで起動（実データを汚さずに試す）
# サーバーをローカルで起動（開発 PC の 8080 は使用中なので別のポートで）
cargo run -p fusen-server -- --listen 127.0.0.1:19191 --data-dir /tmp/fusen-data
cargo run -p fusen-server -- --data-dir /tmp/fusen-data token create --device test
# テスト用サーバー（ユーザーの podman Quadlet。127.0.0.1:9090）
podman build -f deploy/Containerfile -t localhost/fusen-server:latest .
systemctl --user restart fusen-server
podman exec fusen-server fusen-server token create --device <端末名>
# 本番のイメージを作ってレジストリに送る（開発 PC。名前は compose.yaml の image）
podman build -f deploy/Containerfile -t registry.gskraft.com/fusen-server:latest .
podman push registry.gskraft.com/fusen-server:latest
# 本番（LXC の中。deploy/.env に FUSEN_DOMAIN と FUSEN_TLS を設定してから）。更新も pull → up -d
docker compose -f deploy/compose.yaml pull
docker compose -f deploy/compose.yaml up -d
docker compose -f deploy/compose.yaml exec fusen-server fusen-server token create --device <端末名>
# デスクトップを ~/.local/bin に入れる（自動起動はここから起動して管理画面の設定でオンにする。
# 登録されるのはその時の実行ファイルの場所なので target/debug からは登録しない）
cargo install --path crates/fusen-desktop --root ~/.local
# デスクトップのデータを初期化（終了してから。設定も消すなら ~/.config/fusen-rust/settings.json も）
fusen-desktop --quit && rm -rf ~/.local/share/fusen-rust/fusen.db* ~/.local/share/fusen-rust/blobs
# Android（コンテナ内。android/ で実行。Rust の .so とバインディングも Gradle が作る）
./gradlew lint test assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk && adb shell am start -n com.gskraft.fusen/.MainActivity
adb exec-out screencap -d <画面ID> -p > shot.png     # Fold は画面が 2 つ（ID は dumpsys SurfaceFlinger --display-id）
# Android の試験用サーバー（コンテナ内で起動し、実機の 127.0.0.1:19191 から届くようにする）
adb reverse tcp:19191 tcp:19191
# Caddyfile の確認
podman run --rm -e FUSEN_DOMAIN=x.example -v ./deploy/Caddyfile:/etc/caddy/Caddyfile:ro,Z docker.io/library/caddy:2 caddy validate --config /etc/caddy/Caddyfile
# 管理画面をローカルで試す（設定したときだけ起動。http://127.0.0.1:19010）
FUSEN_ADMIN_LISTEN=127.0.0.1:19010 FUSEN_ADMIN_PASSWORD=<16文字以上> cargo run -p fusen-server -- --listen 127.0.0.1:19191 --data-dir /tmp/fusen-data
```

### 6. 既知の制約・注意点
（ハマりやすい点、あえてやっていないことなど）

- 付箋は layer-shell ではなく普通のウィンドウ＋KWin スクリプト（D-003）。gpui では layer-shell の位置・層を後から変えられないため
- ピンなしの付箋は普通のウィンドウ（常に背面にしない）、ピンは常に最前面（D-033。旧「壁モード」は廃止）
- Wayland で普通のウィンドウを常に最前面・タスクバー非表示・位置指定するには KWin スクリプトを D-Bus で実行する（`platform/linux_kde.rs`）。呼び出しは専用スレッドで直列化すること
- 付箋の位置はアプリから読めないので、KWin の常駐スクリプトが `callDBus` で通知する。保存済みの位置は表示後に適用し、KWin の初期配置に上書きされるため 0.4 秒後・1.2 秒後にも再適用する（D-006）
- 新しく開いた付箋は位置が決まるまで KWin で透明（opacity 0）にし、動く様子を見せない（D-008）。この端末で作った付箋は最前面で始める（D-007）
- gpui-component の Root は Linux の CSD ウィンドウに 20px の影を付ける。KWin の位置・サイズは影の内側なので、ウィンドウは影の分大きく開く（`app.rs` の `CSD_SHADOW`。Windows は影なしで 0）
- gpui の `RenderImage` は BGRA。RGBA の画像は R と B を入れ替えて渡す
- TextView の画像（`<img>` を含む）はクリックを受け取れず、大きさは本文の書式（`<img width>`）でしか指定できない。自分で描きたいものは `markdown_block_parser` / `markdown_block_renderer` の独自のブロックにする（描く関数は `Send + Sync` なので、ビューは `app.rs` から付箋の ID で探す。D-020, D-021）
- gpui-component の `TextView` の書式には枠線の色がないので、付箋の本文は gpui-base の `TextView`（`gpui_kit::base`）に `text_view_style` を渡して表の背景・枠線を付箋に合わせる（D-031）。区切り線は独自のブロックで描いている（D-019）
- `gpui_kit::*` を glob import したモジュールのテストで `use super::*` すると gpui の `test` マクロと衝突する。必要なものだけ import する
- zbus の `Builder::name` は名前を奪われる設定。単一インスタンスには `request_name_with_flags(DoNotQueue)` を使う
- gpui は Linux / Windows で最後のウィンドウを閉じると終了するのが既定。トレイ常駐なので `app::init` で `QuitMode::Explicit` にしている（付箋がないときに管理画面を閉じても終了しない）
- 同期は gpui の実行器ではなく専用スレッドの tokio で動く（reqwest / WebSocket が tokio を必要とするため。D-010）
- 開発 PC: 8080 は llama サーバーが使用中。テスト用の fusen-server はユーザーの podman の `fusen-server` コンテナ（Quadlet、127.0.0.1:9090）。試験で同名のコンテナ（`fusen-server` / `fusen-caddy`）を起動・削除しない。試験用は別の名前・ポートで動かす
- Android の開発はコンテナ（SDK・NDK・adb 入り）で行い、ホストに SDK を入れない。実機はワイヤレスデバッグ。コンテナからホストの podman のテスト用サーバー（127.0.0.1:9090）には届かないので、試験はコンテナ内のサーバー＋`adb reverse`
- Android の通信は Rust（reqwest / tungstenite）なので、Android の network security config は効かない
- 本番のドメインは AAAA（IPv6）だけ。端末の Wi-Fi に IPv6 の既定の経路がないと本番に届かない（D-025。モバイル回線では届く）
- Android のアイコンは material-icons-extended を入れず、使う分だけ Material Symbols のベクターを `res/drawable/` に置く（APK が大きくなるため。D-026）
- 試験でアプリを起動するときは `--profile` を使い、`~/.local/share/fusen-rust` 本体（ユーザーの実データ）は消さない
- 付箋を隠すキー（D-022）: Windows は `RegisterHotKey`、KDE は KGlobalAccel の D-Bus に `NoAutoloading` で直接登録する（KWin の `registerShortcut` は KDE が覚えたキーが優先されて設定の変更が効かない）。KDE は終了時に `setInactive` でキーを放す
- 編集中の付箋は、フォーカスが外れると保存して編集を終える。編集中に押すボタン・一覧はフォーカスを取らない div で作り、押下で `prevent_default` を呼ぶ（gpui-component の Button・PopupMenu はフォーカスを取る。D-023）
- Windows: gpui の更新処理の中から ShowWindow / SetWindowPos を呼ぶとメッセージが捨てられる。付箋ウィンドウの操作は `platform/windows.rs` の `run_later` を通す（D-011）
- Windows: gpui は `start_window_move` / `start_window_resize` が未実装。バーは `window_control_area(Drag)`、右下のつまみはサブクラスの `WM_NCHITTEST`（D-011）
- Windows: PowerShell 5.1 用の .ps1 に日本語を書くときは UTF-8（BOM 付き）で保存する（BOM なしだと壊れて読まれる）
- コンテナのビルドは `.dockerignore` / `.containerignore` で target/ を除く（target は数十 GB になる）
- 管理画面はホストの 127.0.0.1:9010 にだけ公開する（テスト環境の 8081 は使用中なので 9010。D-016）。本番の compose では Caddy が別のポート 9443 で中継し、接続元を `FUSEN_ADMIN_ALLOW`（既定 private_ranges）に絞る（D-017）。外から使うときは `.env` で `0.0.0.0/0 ::/0` に広げる（D-018。そのためログインは全体で直列化・パスワード 16 文字以上）
- Caddy は IPv4・IPv6 の両方で待ち受ける（グローバル IPv6 があれば 80/443/9443 は外から届く）。fusen-server の 8080 と 9010 は IPv4 の 127.0.0.1 だけ（D-018）
- compose の caddy は `network_mode: host`（送信元の IP をそのまま見て管理画面の接続元を絞るため）。fusen-server にはホストの 127.0.0.1 でつなぐ
- 管理画面は `/login` などパスの先頭から使うので、Caddy では別のポートのサイトとして丸ごと中継する（サブパスでは動かない）
- 完全削除: 使わなくなった PC のトークンを `token revoke` しないと、サーバーからは消えない（その PC の票を待ち続ける。D-014）
- サーバーのコンテナは uid 10001 で動く。本番の bind mount のデータディレクトリは事前に chown が必要
- 自動起動は Linux では `~/.config/autostart/fusen-rust.desktop`（XDG autostart）を使い、systemd のユーザーユニットは使わない（Wayland・KWin・パネルが起動した後に動かす必要があるため。Plasma が順序を保証する）
- データを初期化しても、同期の設定が残っていればサーバーから付箋が戻る。配置は同期しないので、全部貼っていない状態になる（D-012）。トークンを作り直したら古いものを revoke する（D-014）

### 7. 変更履歴（任意）
（大きな方針転換があった場合のみ、日付と概要を1行で）

- 2026-11-23: 付箋ウィンドウを layer-shell から普通のウィンドウ＋KWin スクリプトに変更（D-003）
- 2026-11-23: gpui の固定を git rev から gpui-kit の rev 固定（gpui-pre =0.3.12）に変更（D-001。gpui-component 側の変更に合わせる）
- 2026-11-24: Windows 11 版を追加（`platform/windows.rs`。D-011）
- 2026-12-12: 本番の compose に Caddy を入れ、サーバーの管理画面も Caddy（9443）で中継する（D-017。D-016 の「中継しない」を変更）

---

**運用メモ（ユーザー向け）**
- ある程度育ってきたら、章ごとに `docs/` 配下へ分割してこのファイルからリンクする構成に移行することを検討してください（tududiのCLAUDE.mdのような形）。
- 定期的に「CLAUDE.mdを見直して、実態と合っていない箇所を修正して」とClaude Codeに依頼すると、陳腐化を防げます。
