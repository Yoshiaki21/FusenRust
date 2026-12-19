# FusenRust Android 版 仕様書

> 置き場所: `docs/android-spec.md`。作業前に `CLAUDE.md`・`docs/spec.md`・`docs/decisions.md` も読むこと。
> 実装中の判断は今までどおり `docs/decisions.md` に D-024 から追記する。
> フェーズ（11 章）ごとに完了を報告し、ユーザーの許可を得てから次へ進む。

## 1. 概要

FusenRust の付箋を Android（Pixel 11 Pro Fold・Pixel Tablet）で見る・書くためのアプリ。
見た目と操作は **Google Keep** に寄せる（色付きカードのグリッド一覧 → タップで全画面の編集）。

デスクトップ版にない Android 版の中心機能は、**付箋を「どの端末に貼ってあるか」で絞り込む一覧**。
これを実現するため、サーバーとデスクトップ版にも小さな変更を入れる（4 章・5 章）。

### 1.1 決まっていること（ユーザー回答）

| 項目 | 決定 |
|---|---|
| サーバーに送る「貼る」情報 | **貼ってあるかどうかだけ**（付箋 ID の集合）。座標・サイズ・最前面は今までどおり端末内だけ |
| Android から他の端末への貼る / 外す | **しない**（見て絞り込むだけ。将来の候補として 12 章に置く） |
| Android 自身の「貼る」 | **ピン留め**。Android でピン留めした付箋 = 「Android に貼ってある」として他の端末からも見える |
| データ層 | **fusen-core を UniFFI で Kotlin から使う**（版・同期・競合・Markdown 補助をデスクトップと共通にする） |

### 1.2 用語の追加

| 用語 | 意味 |
|---|---|
| 貼ってある集合（placed set） | ある端末に貼ってある付箋 ID の集合。端末（トークン）ごとに 1 つ。サーバーに送って全端末で共有する |
| ピン留め | Android での「貼る」。一覧の上の「固定」欄に出る |
| 端末キー | 貼ってある集合の持ち主を表す ID。サーバーのトークン ID（`token_id`）を使う |

## 2. リポジトリ構成（追加分）

```
FusenRust/
├── crates/
│   ├── fusen-client/     # 新規: 同期サービス（HTTP の Transport・WebSocket・再接続）。desktop から切り出す
│   └── fusen-ffi/        # 新規: UniFFI のファサード。Android から使う API だけを公開する
├── android/              # 新規: Gradle プロジェクト（Kotlin + Jetpack Compose）
│   ├── app/
│   └── (rust のビルドは Gradle のタスクから cargo-ndk を呼ぶ)
└── docs/
    └── android-spec.md   # この仕様書
```

- `fusen-client` は gpui に依存しない。desktop と ffi の両方から使う（同期の処理を二重に持たないため）。
- `fusen-ffi` 以外のクレートに UniFFI の属性を入れない（core の API を FFI の都合で歪めないため）。

### 2.1 同じリポジトリに Android アプリを置くときの決まり

- Android アプリのコードはすべて `android/` の下に置く（Gradle のルートは `android/`）。Cargo のワークスペースには入れない。
- `.gitignore` に追加する:
  - `android/.gradle/`、`android/**/build/`、`android/.idea/`、`android/local.properties`（SDK の場所。端末ごとに違う）
  - `android/app/src/main/jniLibs/`（cargo-ndk が作る .so。ビルドのたびに作り直す）
  - UniFFI が作る Kotlin のバインディング（生成先を `build/` の下にして、コミットしない）
  - 署名の鍵（`*.jks`・`*.keystore`）と、そのパスワードを書いた設定ファイル
- Gradle Wrapper（`gradlew`・`gradle/wrapper/`）はコミットする（コンテナでも同じ版の Gradle で動かすため）。
- `.dockerignore` / `.containerignore` に `android/` を足す（サーバーのイメージのビルドに Android のファイルを送らないため）。
- Rust の `target/` はリポジトリのルートのものを共用する（cargo-ndk もルートのワークスペースでビルドする）。
- コミットメッセージの scope に `android` を使う（例: `feat(android): 一覧の絞り込みチップ`）。
- CLAUDE.md の Critical Paths に `android/` の主なファイル（画面・ViewModel・FFI の呼び出し口・Gradle の Rust ビルドのタスク）を追記する。

## 3. 技術スタック

- Kotlin、Jetpack Compose、Material 3。単一 Activity。ViewModel ＋ StateFlow。
- 画面の大きさへの対応は WindowSizeClass と `ListDetailPaneScaffold`（Material 3 Adaptive）。
- Rust → Android: UniFFI（proc-macro 方式）、cargo-ndk、JNA。ターゲットは `aarch64-linux-android`（実機）と `x86_64-linux-android`（エミュレーター用。任意）。
- TLS: Android では OS の証明書ストアを rustls から直接読めないので、`webpki-roots` を使う（本番は公開の証明書のため）。
  `cfg(target_os = "android")` で切り替える。
  本番（https://fusen.gskraft.com）は Let's Encrypt（ECDSA: YE1 ← Root YE ← ISRG Root X2 ← X1 のクロス署名）で、
  サーバーは中間証明書まで返しているので webpki-roots で検証できる。webpki-roots は依存の更新時に最新にする。aws-lc-rs が NDK でビルドしにくければ ring に替えてよい（判断は decisions.md に書く）。
- バージョン: Gradle・AGP・Compose BOM・UniFFI などは**着手時点の最新安定版を確認して固定**し、CLAUDE.md に書く。
- minSdk 31 / targetSdk は最新。対象端末は Pixel だけなので古い OS は考えない。
- 開発環境: CachyOS 上の podman コンテナ（Android SDK・NDK・adb・Rust・Claude Code 入り）。実機とは Wi-Fi のワイヤレスデバッグで接続。
  ホスト側に SDK などを入れないこと。
- 署名: デバッグ・リリースとも**ユーザーの個人用の鍵**で署名する（コンテナを作り直しても実機に上書きインストールできるように）。
  - コンテナには鍵のフォルダが `/keys` に読み取り専用でマウントされ、環境変数 `ANDROID_SIGNING_PROPERTIES`（= `/keys/keystore.properties`）が設定されている。
  - `keystore.properties` のキー: `storeFile`・`storePassword`・`keyAlias`・`keyPassword`。
  - `app/build.gradle.kts` はこのファイルを読んで `signingConfigs` を作り、`debug` と `release` の両方に使う。
    環境変数がない・ファイルがないときは、Android の既定のデバッグ用の鍵にフォールバックする（ビルドを止めない）。
  - 鍵・パスワードをリポジトリやログに出さない。

## 4. サーバーの変更（fusen-server / fusen-proto）

### 4.1 DB

```sql
-- 端末（トークン）ごとの貼ってある集合
CREATE TABLE placed_sets (
  token_id    TEXT NOT NULL,
  note_id     TEXT NOT NULL,
  PRIMARY KEY (token_id, note_id)
);

-- 集合の更新日時（集合が空でも行を残すため別にする）
CREATE TABLE placed_set_meta (
  token_id    TEXT PRIMARY KEY,
  updated_at  TEXT NOT NULL      -- サーバーの時刻（RFC3339）
);
```

- マイグレーションで追加する。既存の版・トークンのテーブルは変えない。
- トークンを revoke・削除したら、その端末の集合も消す（無効な端末を絞り込みに出さないため）。
- 付箋を完全に削除（D-014）したら、全端末の集合からその付箋を消す。

### 4.2 API（すべて `/api/v1` の下）

| メソッド | パス | 内容 |
|---|---|---|
| PUT | `/placed` | 呼び出した端末（トークン）の貼ってある集合を**丸ごと置き換える**。本文 `{ "note_ids": [...] }` |
| GET | `/devices` | 有効な全端末の一覧と、それぞれの貼ってある集合 |

`GET /devices` の応答（型は `fusen-proto` に追加）:

```json
{
  "devices": [
    {
      "device_key": "<token_id>",
      "device_name": "cachyos-main",
      "is_self": false,
      "placed_note_ids": ["...", "..."],
      "placed_updated_at": "2026-12-19T12:00:00Z",   // 一度も送っていなければ null
      "last_seen_at": "2026-12-19T12:05:00Z"
    }
  ]
}
```

- 集合は差分ではなく丸ごと送る（付箋の数は多くても数百なので十分小さい。順序や取りこぼしを考えなくてよい）。
- サーバーが知らない付箋 ID（まだ版が届いていない）も受け付けてそのまま保存する。
- 集合が変わったら WebSocket で `{"type":"placed_changed"}` を全端末に送る。
  `WsMessage` に `PlacedChanged` を足し、**知らない種類を受け取っても止まらないよう `#[serde(other)] Unknown` も足す**
  （今のデスクトップ版は `if let Ok(...)` で読むので、古い版は新しい通知を無視するだけで壊れない）。
- 結合テスト（`tests/api.rs`）に、置き換え・他端末からの取得・revoke での消去・完全削除での消去・WebSocket の通知を足す。

## 5. デスクトップ版の変更（fusen-desktop / fusen-core）

- 同期の処理（`fusen-desktop/src/sync/`）を `fusen-client` に移す。gpui との橋渡し（イベントを gpui に渡す部分）だけ desktop に残す。
  動きは変えない（移動だけのコミットと、機能を足すコミットを分ける）。
- 「貼ってある」の定義: `placements` に行があり `visible = 1` の付箋（D-022 の一時的に隠している間も貼ってある扱い）。
  ごみ箱の付箋も集合に含めてよい（表示側で除く）。
- 送るタイミング: 貼る・外す・ごみ箱・復元・完全削除で集合が変わったとき（2 秒ほどまとめてから）、および接続・再接続のたび。
  オフライン中は「未送信」の印（`sync_state` の `placed_dirty`）だけ立て、つながったら送る。
- 他の端末の集合の取得: 接続時と `placed_changed` を受けたときに `GET /devices` を呼び、core の DB に保存する（5.1）。
- 管理画面の一覧の「この端末に貼ってある付箋だけ」の絞り込みを、端末を選べる絞り込みに広げるのは**任意**（Android 版を優先）。

### 5.1 core の追加（Android と共用）

```sql
-- 他の端末を含む、全端末の貼ってある集合の写し（サーバーから取得。オフラインでも絞り込めるように）
CREATE TABLE remote_devices (
  device_key   TEXT PRIMARY KEY,
  device_name  TEXT NOT NULL,
  is_self      INTEGER NOT NULL,
  placed_updated_at TEXT,
  last_seen_at TEXT
);
CREATE TABLE remote_placed (
  device_key  TEXT NOT NULL,
  note_id     TEXT NOT NULL,
  PRIMARY KEY (device_key, note_id)
);
```

- `Store` に「自分の貼ってある集合を返す」「`GET /devices` の結果で写しを置き換える」「端末キーで付箋を絞り込む」関数を足す。
- `Transport` トレイトに `put_placed` / `get_devices` を足す（core のテストの仮サーバーにも実装する）。

## 6. Android のデータ層（fusen-ffi）

### 6.1 方針

- Kotlin からは `fusen-ffi` の公開 API だけを使う。Kotlin 側で SQLite・版・同期を持たない。
- データの場所はアプリの内部ストレージ（`filesDir/fusen/`。fusen.db と blobs/）。
- FFI の呼び出しは重いものがあるので、Kotlin 側では必ず `Dispatchers.IO` から呼ぶ。
- 同期サービスは FFI の中の tokio ランタイムで動かし、状態やイベントは UniFFI のコールバックインターフェースで Kotlin に知らせる。

### 6.2 公開する API（目安。名前は実装で決めてよい）

| 分類 | 内容 |
|---|---|
| 開く | データの場所・端末名を渡して Store を開く |
| 一覧 | 付箋の要約一覧（ID・タイトル（`display_title`）・本文の先頭の抜粋・色・更新日時・更新した端末・添付の数・最初の画像の添付 ID・ピン留めか・貼ってある端末キーの一覧）。検索語・端末キーでの絞り込みつき |
| 付箋 | 1 枚の全状態、版の作成（編集・色・タイトル・添付の追加/削除・ごみ箱・復元・revert） |
| 下書き | 保存・取得・消去 |
| ピン留め | ピン留め / 解除（＝ この端末の placements の行を作る / `visible = 0` にする。座標は 0 でよい） |
| ごみ箱・完全削除 | 一覧・復元・完全削除（D-014） |
| 履歴 | 版の一覧・1 版の内容 |
| 添付 | ファイル・バイト列の取り込み、実体のパス（なければ取得を要求）、上限サイズ |
| 画像 | PNG / JPEG / JXL を縮小済みの PNG（またはRGBA）にして返す。**JXL は Android で表示できないので jxl-oxide で変換する** |
| Markdown | 表示用の本文への変換（D-019 の改行・D-020 の画像）、`attachment://` の参照の抽出、`insert_snippet`（D-023） |
| 端末 | 端末の一覧（名前・自分か・貼ってある数・最終接続） |
| 同期 | 開始・停止・今すぐ同期・状態（接続中 / オフライン / 未送信の件数 / 最後のエラー）・イベント（付箋の変更、端末の変更） |
| 設定 | サーバー URL・トークン・接続の確認 |

## 7. 画面（Keep 風）

### 7.1 全体

- ナビゲーションドロワー（Keep と同じ位置）: **付箋** / **ごみ箱** / **設定**。
- 色は付箋のパレット（黄・ピンク・青・緑・紫・灰。`palette.rs` と同じキー）。ダークテーマでは Keep のように彩度を落とした色にする（色の対応表を決めて decisions.md に書く）。
- 内側の画面（Fold を開いたとき）・Tablet では一覧と編集を左右に並べる（`ListDetailPaneScaffold`）。外側の画面・縦の小さい画面では編集は全画面。

### 7.2 一覧（メイン画面）

- 上部: Keep のような角丸の検索バー（左にドロワーのボタン、右にグリッド / リストの切り替えと同期の状態のアイコン）。
  検索はタイトル・本文・添付ファイル名（core の `search` と同じ範囲）。
- 検索バーの下に **端末の絞り込みチップ**（横にスクロール）:
  - `すべて` / 端末ごと（例 `cachyos-main 12`・`win-desk 5`・`このAndroid 3`。数は貼ってある枚数）/ `どこにも貼っていない`
  - 複数選んだときは**いずれかに貼ってある付箋**（OR）。`すべて` を押すと解除。
  - 選んだ状態はアプリを閉じても覚えておく。
  - 一度も集合を送っていない端末（古いデスクトップ版など）はチップに「?」を付け、絞り込みの結果が不完全かもしれないと分かるようにする。
- 本体: `LazyVerticalStaggeredGrid`（列数は幅で変える。目安: 外側の画面 2 列、内側の画面・Tablet 3〜4 列）。リスト表示では 1 列。
- 「固定」（この Android にピン留め）と「その他」の 2 つの見出しに分ける（Keep と同じ）。
- カード:
  - 付箋の色で塗った角丸のカード。タイトル（あれば太字）、本文の抜粋（整形表示を数行で切る。チェックボックスは表示だけ）、
    最初の画像の縮小画像（カードの上部）、添付の数のチップ。
  - **カードの下端に、貼ってある端末の小さなバッジ**（端末名の頭文字など。多ければ `+2`）。
  - 競合あり（最新版の `conflict`）は小さな印を出す。
- 操作:
  - タップで編集画面を開く。
  - 長押しで選択モード（複数選択）。上部のバーで: ピン留め / 解除、色の変更、ごみ箱へ。
  - 下に引っ張ると今すぐ同期。
  - 右下の FAB「＋」で新しい付箋。Keep の下部バーと同じく、FAB の横に「チェックリストで始める」「画像で始める」の小さなボタン。
- 空のとき: 絞り込み中なら「この端末に貼ってある付箋はありません」など、状況に合った文を出す。

### 7.3 編集画面

- 上部のバー: 戻る、**ピン留めの切り替え**、貼ってある端末の表示（タップで一覧を出すだけ。遠隔操作はしない）。
- 本体: タイトル（1 行）、本文。本文の下に添付のチップの一覧。
- 本文の表示と編集:
  - 開いたときは**整形表示**（デスクトップと同じ Markdown の見た目）。本文をタップすると編集（Markdown のテキスト）に切り替わる。
  - 整形表示のチェックボックスはタップで切り替えられ、そのとき `edit` 版を作る（デスクトップと同じ）。
  - 編集中は簡単な色分け（見出し・リスト・チェックボックス・コード程度）があると望ましい。
  - Markdown の描画は Compose のライブラリを使ってよい（候補: multiplatform-markdown-renderer）。
    GFM（表・チェックボックス・取り消し線）、段落内の改行（D-019）、`attachment://` の画像（6.2 の画像変換を通す）に対応できるものを選び、選定結果を decisions.md に書く。
  - スライドショウの命令（D-021）は Android では実行せず、その行をそのまま文字として出す。
- 下部のバー（Keep と同じ配置）:
  - 左「＋」: 写真を選ぶ（Photo Picker）、カメラで撮る、ファイルを選ぶ（SAF）、チェックボックス・箇条書き・番号付きリスト・表（D-023 の `insert_snippet`）
  - 色のパレット
  - 「︙」: ごみ箱へ、履歴、共有（本文のテキストを他のアプリへ送る）
  - 右端に最終更新の日時と端末名（「12:30 cachyos-main で更新」）
- 保存のタイミング（デスクトップの「フォーカスが外れたら保存」に相当）:
  - 編集画面を閉じたとき、整形表示に戻したとき、アプリがバックグラウンドに回ったとき（`onStop`）に版を作る。
  - 本文が変わっていれば `edit` 版（同時に変えたタイトルも含める）、タイトルだけなら `title` 版。何も変わっていなければ作らない。
  - 編集中は数秒ごとに下書きを保存し、起動時に下書きが残っていたら、その付箋を編集状態で開き直す（spec.md 4.2 と同じ）。
- 編集中に他の端末で更新されたら、上部に「他の端末で更新されました」の帯を出す（内容は上書きしない。spec.md 4.4）。

### 7.4 添付

- 画像（PNG / JPEG / JXL）は本文中と一覧のカードに画像として表示する。それ以外はファイル名・サイズ・アイコンのチップ。
- チップのタップ: 実体がなければ取得（進み具合を表示）→ `FileProvider` 経由で `ACTION_VIEW` の Intent で開く。
- チップの長押し: 「保存」（SAF の CreateDocument）、「添付を削除」。
- 1 ファイルの上限はデスクトップと同じ設定（既定 500 MB）。超えたら追加時にエラー。
- 実体の先読みは、**ピン留めした付箋の画像だけ**（`missing_blobs_of_pasted` を使う。モバイル回線の節約）。
  それ以外は表示するときに取得する。設定で「Wi-Fi のときだけ先読み」を切り替えられる。

### 7.5 共有から付箋を作る

- 他のアプリの「共有」から受け取れるようにする（`ACTION_SEND` / `ACTION_SEND_MULTIPLE`。テキスト・画像・任意のファイル）。
- 受け取ったら新しい付箋を作って編集画面を開く。テキストは本文に、ファイルは添付にして本文に参照を挿入する。

### 7.6 ごみ箱

- ごみ箱の付箋のグリッド。タップで中身を見る（編集不可）。「復元」「完全に削除」「ごみ箱を空にする」（確認あり）。
- **Android のトークンも完全削除の票に数えられる**（D-014）。Android で完全削除しないと、サーバーからは消えないことを確認ダイアログに書く。

### 7.7 履歴

- 版の一覧（日時・端末名・操作の種類・競合の印）。選ぶとその版を整形表示、「この版に戻す」で `revert` 版。

### 7.8 設定

- サーバー URL、トークン（接続の確認ボタン付き）、端末名（表示用。サーバーの端末名はトークン発行時の名前）、
  添付の上限、画像の先読み（Wi-Fi のときだけ）、テーマ（システム / ライト / ダーク）、一覧の表示（グリッド / リスト）、
  同期の状態の詳細（最後の同期・未送信の件数・最後のエラー）。
- トークンは Android Keystore の鍵で暗号化して保存する。ログや画面に全文を出さない。

## 8. 同期の動き（Android）

- アプリが前面にある間: WebSocket をつなぎ、`changed`・`placed_changed` を受けたら取りに行く（デスクトップと同じ）。
- バックグラウンド: WorkManager の定期実行（15 分・ネットワークあり）で 1 回同期して終わる。常駐はしない。
- 起動時・前面に戻ったとき・下に引っ張ったとき: すぐ同期する。
- 自分の貼ってある集合（ピン留め）は 5 章と同じく、変わったら少しまとめて送る。

## 9. 範囲外（今回は作らない）

- 他の端末への貼る / 外すの遠隔操作
- ホーム画面ウィジェット
- スライドショウの実行・Nextcloud の連携
- 履歴の差分表示
- ラベル・リマインダー・共同編集など、FusenRust にない Keep の機能
- 音声入力（koe との連携は別途）

## 10. 未決事項（実装中に必要になったらユーザーに確認）

- アプリ ID（パッケージ名）とアプリ名（仮: `com.gskraft.fusen` /「Fusen」）
- ダークテーマでの付箋の色
- 本文を開いたときに整形表示から始めるか、すぐ編集から始めるか（仮: 整形表示から）
- カードの端末バッジの見た目（頭文字か、端末ごとの色か）

## 11. フェーズ

各フェーズの終わりに `cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test --all` を通し、
Android 側は `./gradlew lint test` を通してから報告する。

### Phase A1: 貼ってある集合（サーバー・proto・core）
- 4 章・5.1 の実装とテスト。
- 完了条件: 結合テストで、端末 A の集合を端末 B が取得でき、WebSocket の通知が届く。

### Phase A2: デスクトップ版の対応
- 同期の処理を `fusen-client` に移す（動きは変えない）→ 貼ってある集合の送信と他端末の集合の取得を足す。
- 完了条件: CachyOS と Windows の両方で、貼る / 外すがテスト用サーバーの `GET /devices` に反映される。

### Phase B: UniFFI と Android のビルド
- `fusen-ffi` の骨組み、cargo-ndk のビルドを Gradle から呼ぶ、Kotlin のバインディング生成。
- 完了条件: 実機（Pixel Fold）で Store を開き、テスト用サーバーと同期して付箋の数を画面に出せる。
  TLS（webpki-roots）で本番の URL にもつながる。

### Phase C: 一覧と絞り込み（読むだけ）
- 7.2 の一覧（グリッド / リスト・検索・端末の絞り込みチップ・端末バッジ）、ドロワー、同期の状態、設定の最小限（URL・トークン）。
- 完了条件: デスクトップで貼る / 外すと、数秒で Android の絞り込み結果が変わる。

### Phase D: 編集
- 7.3（添付以外）・ピン留め・色・タイトル・ごみ箱・下書き・競合の帯。
- 完了条件: Android で作った・直した付箋がデスクトップに届き、デスクトップの変更も Android に届く。ピン留めがデスクトップから「このAndroid」として見える。

### Phase E: 添付と共有
- 7.4・7.5（JXL の表示を含む）。
- 完了条件: Android で撮った写真を添付した付箋がデスクトップで表示でき、デスクトップで添付した JXL が Android で見える。

### Phase F: 仕上げ
- 7.6 ごみ箱・完全削除、7.7 履歴、7.8 設定の残り、内側の画面・Tablet の左右 2 列、WorkManager の定期同期。
- `docs/使い方.md` に Android 版の章を足す（トークンの発行から最初の同期まで）。

## 12. 将来の候補

- ホーム画面ウィジェット（ピン留めした付箋を表示）
- Android から他の端末への貼る / 外すの遠隔操作（サーバーに命令を置き、対象の端末が受け取って実行する）
- サーバーの管理画面でトークンを QR コードで表示し、Android で読み取って設定する
