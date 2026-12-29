[English](board.md) | 日本語

# Web ボードと常駐サーバー

agent-adjutant は、複数リポジトリのタスク監視、セッション操作、差分確認、Gate への回答を行う Web ボードを提供します。

内部仕様の詳細は、次の各ドキュメントを参照してください。

- [board page](internals/board-page.md)
- [board panels](internals/board-panels.md)
- [board routes](internals/board-routes.md)
- [session logs](internals/session-logs.md)
- [PR review](internals/pr-review.md)
- [watch](internals/watch.md)
- [session handover](internals/session-handover.md)
- [personas](internals/personas.md)

---

## 概要と起動モード

ボードの起動モードは2種類あります。

1. 常駐サーバー（`adj server start`、推奨）は、状態ディレクトリごとに1つのバックグラウンドプロセスで全リポジトリを `/b/<slug>/` で配信し、統合ダッシュボードを `/` で提供します。
2. リポジトリ hub ボード（`adjutant serve` または自動 `hubServe`）は、そのリポジトリの hub MCP サーバーが起動している間だけ、そのリポジトリのタスクと worker を表示します（既定はポート 4577、使用中なら空いているポート）。

### 常駐サーバーの操作コマンド

常駐サーバーの起動、状態確認、停止、再起動に使うコマンドを示します。

```bash
adj server start [--port <port>] [--foreground] [--no-open]
adj server status [--json]
adj server stop
adj server restart [--port <port>] [--open]
```

コマンド実行時の動作とセキュリティ仕様は次のとおりです。

- **ポート**: 既定では `127.0.0.1:4577` を使います。4577 が使用中のときは空いているポートを選びます。
- **リポジトリの切り替え**: 常駐サーバーでは `/` が「いまの仕事」を開きます。左レールの「工程」には現在の組織のリポジトリと親タスク hub が並び、「すべて」（`/?view=agent`）で組織内の全ボードを表示できます。
- **自動再接続**: `adj server restart` の前後でポートが変わらなければ、開いているブラウザタブは自動で再接続します。
- **セキュリティ**: `127.0.0.1` にだけバインドします。ボードの URL はトークンを `#token=...` で渡し（従来の `?token=...` も読み込み時に受理）、ページが検証後に `localStorage`（`adj.token`、オリジン・ポート単位）へ保存してアドレスバーから消します。HTML シェル本体はトークンなしで返し、リポジトリ名・パス・状態を含まず、`Content-Security-Policy: frame-ancestors 'none'` と `X-Frame-Options: DENY` を付けて別ポートからの埋め込みを防ぎます。すべての API・アセット・アイコン・WebSocket には引き続き `~/.local/state/adjutant/dashboard-token` のトークンが必要です（API 呼び出し、状態変更リクエスト、`/api/gates/<id>/report`、`/api/sessions/<id>/markdown` は `X-Adjutant-Token` ヘッダーで渡します）。状態変更と WebSocket では、ボード自身のオリジンと一致する `Origin` ヘッダーも必要です。有効なトークンが保存されていない場合は、ボードの開き方を画面に表示します。
- **セッションログと Markdown ルート**: `GET /api/sessions/<id>/markdown`、`/talk`、`/exchange` の契約は [session logs](internals/session-logs.md) を参照してください。

### launchd による常駐化（macOS）

ログイン時に常駐サーバーを自動起動する場合は、`~/Library/LaunchAgents/adj.server.plist` を次の内容で作成します。

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>adj.server</string>
  <key>ProgramArguments</key>
  <array>
    <string>/path/to/adj</string>
    <string>server</string>
    <string>start</string>
    <string>--foreground</string>
    <string>--no-open</string>
  </array>
  <key>KeepAlive</key><true/>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key><string>/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin</string>
  </dict>
</dict>
</plist>
```

LaunchAgent の登録、解除、再起動には次のコマンドを使います。`KeepAlive` 配下では launchd と競合するため、`adj server restart` は使わないでください。

- 登録: `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/adj.server.plist`
- 解除: `launchctl bootout gui/$(id -u)/adj.server`
- 再起動: `launchctl kickstart -k gui/$(id -u)/adj.server`

### ネイティブアプリ（macOS）

`app/` には、ボードを専用ウィンドウで開く Tauri アプリがあります（macOS 14 以降が必要です）。起動時に `adj server status --json` で常駐サーバーを確認し、動いていなければ `adj server start --no-open` で起動してから、トークン付きの URL を読み込みます。アプリを終了してもサーバーは止まりません。

主な特徴は次のとおりです。

- 半透明ウィンドウ、ネイティブ通知、待ち件数を示す Dock バッジ、表示切り替えのグローバルショートカット（既定は `Ctrl+Option+Cmd+B`）、ウィンドウサイズ・位置の記憶に対応しています。赤い閉じるボタンは非表示、`Cmd+Q` が終了です。
- ボード自身のアドレス以外は既定のブラウザで開きます。
- Homebrew では v0.7.0 から `brew install syarihu/tap/agent-adjutant` で `Adjutant.app` も入ります。Spotlight がシンボリックリンクを検索対象にしないため、`/Applications` にコピーしてください。`brew upgrade` 後は `Cmd+Q` で終了し、再コピーとサーバー再起動（`adj server restart`、または launchd 配下なら `launchctl kickstart -k gui/$(id -u)/adj.server`）を行ってから開き直します。

`Adjutant.app` を `/Applications` へコピーする手順を示します。

```bash
rm -rf /Applications/Adjutant.app.new
ditto "$(brew --prefix agent-adjutant)/Adjutant.app" /Applications/Adjutant.app.new &&
  rm -rf /Applications/Adjutant.app &&
  mv /Applications/Adjutant.app.new /Applications/Adjutant.app
```

ソースからビルドするには Rust ツールチェーンが必要です。`make app` は Tauri CLI 2（`^2`）がなければ導入し（`make app-deps` で単体実行も可能。別のメジャーバージョンが入っていれば停止）、`make app-install` で `/Applications` にコピーします。署名は ad-hoc のみです。

アプリの設定は `~/Library/Application Support/dev.syarihu.adjutant/settings.json` に保存します。欠けているキーや不正な値は既定値に戻ります。

| キー | 既定値 | 説明 |
| --- | --- | --- |
| `adjPath` | ログインシェル / 標準パス | 実行する `adj` のパス（`~/.cargo/bin`、`/opt/homebrew/bin`、`/usr/local/bin` の順に探索） |
| `background` | `"material"` | ウィンドウ背景。`"material"`（ぼかし）または `"none"`。メニューの「表示 → 背景」からも変更できます。 |
| `opacity` | `0.82` | 不透明度（`0.3`〜`1` に丸められます）。未設定時は従来の `translucency` を参照します（`"off"`=1、`"weak"`=0.82、`"strong"`=0.55）。 |
| `shortcut` | `"Control+Alt+Super+B"` | グローバルショートカット。`null` または `""` で無効化できます。 |
| `zoom` | `1` | 表示倍率（`0.5`〜`3`、非正の値は 100%）。`Cmd+=`、`Cmd+-`、`Cmd+0` や表示メニューで変更できます（50〜300%）。 |

通知とウィンドウ UI の挙動は次のとおりです。

- `notification` が未設定でアプリが開いているときは、ネイティブ通知を鳴らし、サーバーとブラウザ側の通知は抑えます（[デスクトップ通知](configuration.ja.md#デスクトップ通知)、`X-Adjutant-Shell: app` ヘッダーでアプリと判別）。リポジトリ固有の `notification` コマンドや `false` を設定している場合は、その設定を優先します。通知をクリックするとウィンドウが前面に出ます。システム設定で通知を拒否すると、最大約 100 秒後にサーバー側の通知へ戻ります。アプリバンドル外（`cargo tauri dev`）では macOS の通知センターを使えません。
- アプリ内ではボードの「設定」に「ウィンドウ」セクションが加わり、背景と不透明度スライダーを変更できます。メニューの「設定…」（`Cmd+,`）からも開けます。タイトルバーは隠れ、ダブルクリックはシステム設定に従います。フルスクリーン時は通常のタイトルバーが表示されます。ブラウザタブには影響しません。

---

## 画面構成と主なビュー

左レールには、組織切り替えと「依頼する」（`＋`）の下に、**いまの仕事**、**TODO**、**レビュー**、**工程**、**見張り** が並び、その下に「検索」と「設定」があります。一覧列の幅は 240px〜560px の間でドラッグして調整でき、ビューごとに記憶します（「いまの仕事」と「レビュー」は共有）。TODO 以外の一覧列の下端には使用量（レート制限）が出ます。行の右端の `#N マージ` は PR がマージされたあとにだけ表示されます。

「設定」はボタンまたは `Cmd+,`（macOS 以外は `Ctrl+,`）で開きます。セクションは、全般（テーマ）、通知、エージェント、呼び名とチャット、レビュー、そして macOS アプリ限定のウィンドウです。単独起動のボードには「呼び名とチャット」と「レビュー」はありません。

「エージェント」では、リポジトリの hub、worker、セルフレビューに使うエージェントを選びます（[`roles`](configuration.ja.md#役割ごとのエージェントroles)）。選んだ内容は `config.json` ではなく、同じ場所の別ファイルに保存され（`GET`/`POST /api/roles`、`agent: null` または空文字で解除）、このあと起動するセッションから反映されます。その役割を実行できない選択肢は選べず、理由が下に表示されます。

### 1. いまの仕事（`?view=work`）

進行中のセッション、hub、Gate、レビュー依頼を扱う 3 カラムのビューです。内部仕様とプラグイン契約は [board panels](internals/board-panels.md) を参照してください。

- **左列**: 組織ごとに「リポジトリ → hub → セッション」の階層で並びます。リポジトリフィルタ、「依頼する」ボタン（タスク 1 件だけの[エージェント指定](configuration.ja.md#タスク1件だけ別のエージェントにする)が可能）、hub の未読依頼件数、マージ済みセッションの「片付ける」/「残す」（`POST /api/sessions/<id>/keep`）があります。
- **中央列**: 2 行の見出しが tmux ターミナルの上に固定されます。
  - 1 行目には呼び名アイコン、タイトル、呼び名、状態ピル、Issue/PR チップ、そしてチャットが使えるときだけ「チャット」/「ターミナル」の切り替えが出ます。
  - 2 行目にはリポジトリ、ブランチ、エージェント、タスク ID、操作ボタン（worker は「下読みを見る」/「下読みする」「タスク詳細」「IDE」「セッションを閉じる」、hub は「hub の詳細」「親タスクの詳細」）、そして `⋯` メニュー（紐づけ、再起動、端末で開く、パスをコピー、片付ける）があります。
  - ターミナル上部の質問帯はターミナルをリサイズせずに重なって出ます。マージ済みセッションには片付けまたは警告の行が出ます。右下には「最後のメッセージ」と「書いて送る」があり、呼び名モードがオンのときは呼び名バーに替わります。
  - ターミナル内のリンクは Cmd+クリック（macOS 以外は Ctrl+クリック）で開きます。http(s) URL は新しいタブ、`.md` パスは Markdown ビューアで開きます（判定規則は [board panels](internals/board-panels.md#terminal-md-link-detection) を参照）。
- **右端ツールウィンドウ帯**（macOS では `Option+Cmd+1`〜`9` で開閉できます。幅 720px 以下や「いまの仕事」以外では出ません）に次の 5 パネルが並びます。
  1. 質問と回答は、選んだタスクの回答済み質問を新しい順に並べ、「そのときのカード」を開けます。
  2. エミュレータは、macOS/Linux 上の Android エミュレータの画面表示、タップ・スワイプ・キー入力・クリップボード貼り付け、ヘッドレス起動・停止（同時起動は最大 4 件）を行います。gRPC と常駐サーバーが必要です。タブメニューから右に分割できます（詳細は [board panels](internals/board-panels.md#emulator-panel-internals) を参照）。
  3. レポートは、タスクの Gate に付いた HTML レポートを新しい順に一覧します。
  4. Markdown ビューアは、中央ターミナルの `.md` を Cmd+クリックして開いている間だけアイコンが出ます。読み取り専用で、上限 1 MiB、そのセッションの worktree 内に限られます。
  5. スマホ（macOS では `Option+Cmd+6`）は、Android スマホとのワイヤレスデバッグ QR ペアリング、接続中デバイス一覧からのワンボタン接続（`adb reverse` 設定＋ブラウザ起動）、端末ごとの「自動でつなぎ直す」設定（既定オフ。再接続時にブラウザを開かず・トークンを送らず reverse ルールを張り直し、「切断」ですぐにオフ。サーバー再起動後も維持）、ボード URL の QR コード表示、このポートだけの転送解除を行います（サーバー機に `adb` と常駐サーバーが必要。幅 720px 以下では非表示）。接続するとスマホからボード全体（ターミナル操作を含む）を操作できます。
- **ダイアログ**として次の 4 種類を開けます。
  - 「タスク詳細」は概要・変更・経過・詳細の目次を持ちます（回答欄はなく、ターミナル上か TODO で回答します）。
  - 「親タスクの詳細」は親 Issue リンク、進捗、子タスク一覧、離れていた間に、操作（「次を着手させる」「子タスクを足す」）を持ちます。
  - 「hub の詳細」はキュー、受信箱、待機 worktree、hub 操作を表示します。
  - 「下読みを見る」はタスクの PR の AI 下読みを 1 スクロールで表示します（詳細は [PR review page](internals/pr-review-page.md#a-tasks-pr) を参照）。

#### どのセッションが選ばれるか

セッションの選択規則は次のとおりです。

- `/` や「いまの仕事」に戻ったときは、その組織で最後に選んだセッションを開きます（なければタスク付きの先頭セッション）。
- 組織を切り替えると、その組織のタスク付き先頭セッションを選びます。
- 行をクリックするか Enter を押すと、接続後にターミナルへフォーカスが移ります。
- 「いまの仕事」と「レビュー」は別々に選択を記憶します。

#### スマホ幅（720px 以下）の表示

幅 720px 以下のウィンドウでは、次のように表示が変わります。720px を超える画面は変わりません。

- ナビゲーションレールは下部に移り、組織メニューは上方向に開きます。レールに残るのは組織切り替え・「いまの仕事」・「TODO」・「検索」で、「レビュー」・「工程」・「見張り」・「設定」は「その他」の上向きメニューに入ります（項目が 0 件のときは「その他」を隠します）。閉じている間も「レビュー」の件数バッジと同期が古い印を「その他」に表示し、中の画面を開いている間は「その他」を選択状態にします。メニューは外側タップ、Escape、項目選択、ブラウザの戻るジェスチャで閉じます。
- 「いまの仕事」「レビュー」「TODO」は 1 ペインずつ表示します。最初に一覧が出て、項目を選ぶと詳細に切り替わります。見出しの戻るボタンのほか、ブラウザの戻るジェスチャでも一覧へ戻れます。
- セッションの見出しは 1 行（戻るボタン、アイコン、タイトル、使えるときだけ「チャット」/「ターミナル」切り替え、`⋯` メニュー）に収まり、状態・リンク・メタ情報・各操作ボタンは `⋯` メニューの中に入ります。
- Android 版 Chrome では、ソフトウェアキーボードに合わせてページの高さを縮めます（`interactive-widget=resizes-content`）。チャットの入力欄、下部のレール、各種ダイアログの入力欄はキーボードの上に収まり、チャット表示中は背後のターミナルのサイズを変えません。

#### 組織・リポジトリ・階層

組織切り替えと階層の表示ルールは次のとおりです。

- 左レール上部のアバターから組織を切り替えます。バッジは他の組織での待ち件数の合計です。
- 親タスクは、その親タスクの hub が動いている間だけ独立したグループを作ります。そうでなければ子タスクはリポジトリの hub の下に並びます。
- 「依頼する」では hub へタスクを送る（Ctrl/⌘+Enter）か Backlog に置きます。未送信の入力は次に開くまで残ります。

#### 新着

新しく開いた Gate、ターミナルの許可確認や質問、Gate なしで終わったターン、失敗したセッション、対応待ちの PR が「新着」に入ります。回答、ターミナル入力、`done` / `done_all` で外れます。

#### 離れていた間に

最後に見たときや操作したとき以降に起きた、フェーズ遷移、Gate 開始、ターミナル質問、許可待ち、ターン完了を要約して表示します。

#### タスクを置く（Parking）

外部の返事待ち（PdM、デザイン、レビュー、マージ時期など）でタスクを一時的に外せます。置いたタスクは「新着」やデスクトップ通知から外れます。

- CLI: `adj task park --id <id> --reason pdm|design|review|merge-timing|other [--text <text>]` / `adj task unpark --id <id>`
- UI: タスクサマリの「置く」ボタンを押します。

### 2. レビュー（`?view=review`）

他者からレビューを頼まれた PR と同期対象リポジトリの PR を一覧します（自分のタスクの PR はターミナル見出しから開きます）。レコード契約と描画仕様は [PR review](internals/pr-review.md) と [PR review page](internals/pr-review-page.md) を参照してください。

- 一覧にはサイズ（S/M/L）、CI 状態、「依頼」チップが出ます。同期は「同期」ボタンの手動実行で、30 分以上経つと古い状態として警告します。
- 中央は 1 スクロールで、前回のレビューから、要点、行注釈（訳・解説・気になる）付きの差分、設計判断・テスト・書かれていないこと、この PR について の順に表示します。行の「＋」「コメント」「コメントにする」で下書きを追加し、「レビューを送る」で GitHub の pending review に積めます（adj はレビューを submit しません）。
- 削除ファイルと生成ファイルを除き 1 ファイルの変更行数が 1,500 行を超える PR は、読む前に「分割案」を提案できます。
- 「設定 → レビュー」で組織ごとにレビュー依頼のオン・オフを切り替えられます（ブラウザ保存。オフにした組織はレール件数から外れ、同期もスキップします）。

#### コードレビュー hub と読み手

コードレビュー hub の起動、下読み依頼、同時実行数は次のとおりです。

- 起動: `adj hub --review`（またはレビュー hub 行の「hub を起動」）
- 下読み依頼: `adj review request --pr <URL|owner/repo#N>`（または PR 行のボタン）
- 同時実行: 隔離した一時ディレクトリで最大 3 件まで並列に実行します。リポジトリの状態は変更しません。

### 3. TODO（`?view=todo`）

全リポジトリの判断待ちを集約します（レビュー依頼 PR と置いたタスクは含みません）。

- **バッジとポップオーバー**: レールのバッジに件数を表示します（未読があれば赤、すべて見たあとは灰色）。TODO 以外ではホバーまたはフォーカスで一覧が開きます。
- **並び順**は次のとおりです。
  - 「あなたの番」は、ターミナル質問（古い順）、失う変更がないマージ済みセッション、1 タップの簡易確認（古い順）の順です。
  - 「読んで決める」は、着手確認、起票の確認、調査結果・レポート、計画、質問、Jules への引き継ぎ、動作確認、差分の順で、同じ種類の中は古い順です。
- **回答済み**: 一覧の下部に折りたたみセクションがあり、過去 7 日間に回答した簡易確認以外の Gate を読み取り専用で見返せます。

### 4. 工程（`?view=agent`）

選んだ組織のボード一覧（「すべて」と各リポジトリ・親タスク hub）を左に、タスクを中央に **リスト**（既定）または **列** で表示します。

- **7 段階**: セルフレビュー（自分）、マージ待ち（承認済み PR と `merge: hub` で hub に渡した PR）、コードレビュー待ち、AIレビュー（bot・CI・セルフレビュー・検証）、計画・実装、着手前（キュー、次に Backlog）、完了（1 日より前は「以前の完了」に折りたたみ）。詳細な判定規則（`agentColOf`）は [board panels](internals/board-panels.md#selection-and-card-placement-details) を参照してください。
- **並び順**: あなたの番のカードが先（待ちが古い順）、続いてエージェントのカード（フェーズが新しい順）です。スタックや `after` 指定の兄弟タスクはまとまります。
- **スタック**: スタック内のカードや行には `stacks N/M` チップが付き、ポップオーバーから上から下への順序と各カードへの移動ができます。
- **右サイドバーのターミナル**（常駐サーバーのみ）: 作業中・待ちのカードを押すと右にターミナルが開きます（`?task=<id>&pane=term`）。単独起動のボードではタスクパネルを開きます。
- 古い `?view=human` のリンクはこのビューを開きます。

### 5. 見張り（`?view=watch`）

GitHub 検索クエリを確認したうえで、リポジトリ hub に単純な Issue を自動ピックアップさせる機能です。常駐サーバー上のリポジトリ hub だけで使えます（親タスク hub にはありません）。内部チェックと競合対策は [the watch](internals/watch.md) を参照してください。

- **登録と開始**: 「見張りを追加」でリポジトリと条件を入力し、hub が検索クエリを作成するのを待ちます。「この検索条件で確認した」にチェックを入れて「保存」または「開始」を押します。条件を変えるとクエリは消えて停止します。
- **共有 Issue リポジトリ**: 誰かがアサインされている Issue は見送るため、2 つの hub が同じ Issue を取り合うことは防げます。どの hub の担当かはラベルやマイルストーンなどで条件に書いてください。古い adjutant はアサインを見ないため、すべてのマシンを同時にアップグレードしてください。組織の切り替えは、見張り対象ではなく hub のリポジトリのオーナーで絞り込みます。
- **書き込み権限チェック**: 投稿者と全コメント投稿者の書き込み権限を要求します。`public` リポジトリと公開設定が不明なリポジトリでは常にオンで変更できません。
- **ドラフト PR 後の自動片付け**（既定はオフ）: 検証と bot レビューのあと、対象タスクの worker が確認なしで worktree の片付けを頼めるようにします。判断できないチェックがあれば人に戻ります。
- **削除**: 「削除」で見張りを停止し、記録した Issue 情報を消します（拾ったタスクは残ります）。壊れた記録の削除には `adj watch remove` を使います。
- **見送り理由**: 条件に合わない、他で着手済み、書き込み権限のない人の書き込み、bot の書き込み、書いた人が分からない、コメントが多すぎる（90 件超）、閉じられた、取得に失敗（次回再試行）があります。

---

## タスクパネルと Gate

単独起動のボードでは、作業中または判断待ちのカードを押すと次の 5 タブを持つタスクパネルが開きます。

1. タスクサマリ（Issue/PR リンク、Gate、フェーズ進捗、問題、ゴール、worktree 情報）
2. ターミナル（tmux のライブターミナル）
3. コードレビュー（レビューラウンド、指摘、差分、検証記録）
4. 動作確認（検証コマンド、手動確認項目、結果）
5. 経過（Gate、判断、フェーズ更新の時系列ログ）

### Gate（判断待ち）の仕組み

Gate はエージェントが人の判断を待つ明示的な停止点です。

- **種類**: `plan`（`steps` が必須）、`diff`、`verify`、`dispatch`、`result`（承認ではなく読み物で、了解・追加質問・タスク化の 3 択）、および 1 タップの `quick` 確認があります。待機中の Gate には質問文 `focus` が必須です。
- **添付**: 見出し付きの Markdown ブロック `sections`（`found` または `plan` 段階）と、サンドボックスフレームで開く自己完結型 HTML レポート `report` を付けられます。
- **質問カード**: 上から「あなたの依頼 → 調べたこと → 計画（計画とやったこと）→ 前に決まっていること → 質問と選択肢」の順に読みます。「広げて表示」に対応し、全差分・Issue 本文・レポートは重ねて開きます（`←` または `Esc` で 1 枚戻ります）。
- **回答**: ボード上でもターミナル上（`adj gate close --terminal`）でも回答できます。`adj gate open` は `server: up` / `down` を返すため、サーバー停止中はターミナルで直接確認します。

---

## カードの自動配置と GitHub 同期

PR の状態と「誰の番か」による配置先を次の表に示します。

| PR の状態 | 誰の番か | 工程 |
| --- | --- | --- |
| ドラフト | worker | AIレビュー |
| Ready、他のレビュアーがアサイン済み | 他のレビュアー | コードレビュー待ち |
| レビュー bot や CI 待ち | bot / CI | AIレビュー（レビュー依頼中ならコードレビュー待ち） |
| 修正依頼あり | 自分 | セルフレビュー（修正の依頼あり） |
| 承認済み | 自分（マージ） | マージ待ち（CI 失敗・実行中でも動かない） |
| CI 失敗 | 自分 | セルフレビュー（CI 失敗） |
| マージ済み | なし | 完了 |
| マージせずクローズ | 自分（判断） | セルフレビュー（閉じられた） |

常駐サーバーは `GET /notifications` を `If-Modified-Since` 付きでポーリングし、更新のあった PR を GraphQL でまとめて取得します（5 分おきのフォールバックあり）。手動更新は `adjutant task refresh` または「PR確認」です。

---

## セッションの管理

セッションの起動、検索、ショートカット、ライフサイクル操作を説明します。

### タスクなしのセッション

Issue やタスクを作らずに worker を起動できます。

- UI: hub パネルの「タスクなしのセッションを始める…」（任意のエージェントを選ぶと `chosenAgent` として渡されます）
- API: `POST /api/sessions`（`{"instruction": "...", "worktreeName": "..."}`）
- 後からの紐づけ: `POST /api/sessions/<id>/link`

### 呼び名（名前とアイコン）

「設定 → 呼び名とチャット」の「セッションに名前とアイコンをつける」をオンにすると、worker と hub に名前とアイコンが付きます（既定はオフ）。マシン共通の設定で `GET`/`POST /api/personas` に保存され、`adj personas` と同期します。名前は表示ラベルであり、GitHub ユーザーや宛先ではありません。

- 実験的なブラウザ設定として、「キャラクターのあるセッションとチャットで話す」（`prefs.personaChat`、既定はオフ）と「チャットで自分を GitHub のアカウントで表示する」（`prefs.personaChatGithub`、既定はオン）があります。
- 既知の制限として、古いバージョンで起動したタスクなし worker（`personaKey` なし）やセッションを保存しないランナーの worker は、再起動まで名前が付きません。紐づけが途中で止まると名前が変わる場合があります。
- 自分のフォルダの呼び名にはタスク詳細に「担当したタスク」ボタンが出ます（`GET /api/personas/tasks?key=`）。組み込み名は記録されません。
- 自分のフォルダやキャラクターの設定は [設定](configuration.ja.md#呼び名モードpersonadir)、内部仕様は [personas](internals/personas.md) を参照してください。

### セッションを探す（検索パレット）

**Cmd+K**（macOS）または **Ctrl+K**（その他）、あるいは左レールの「検索」から開きます。スペース区切りの全語一致（大文字・小文字を区別しない）で、タスクタイトル、Issue キー/番号、ブランチ、リポジトリ、親 Issue、worktree 名を検索します。待ちセッションが先頭に出ます。`↑`/`↓` で移動、`Enter`（IME 確定は無視）で選択、`Esc` で閉じます。停止中のセッションは選択するだけで、再開はパネルの「再開」から行います。

### キーボードショートカット

macOS 以外では `Option` を `Alt` に読み替えてください。

- `Cmd+,`（macOS 以外は `Ctrl+,`）で設定を開きます。サンドボックス内の HTML レポートにフォーカスがあるとき以外はどこからでも使えます。
- `Cmd+1`〜`Cmd+9` で組織を切り替えます（macOS ネイティブアプリのみ）。
- `Option+↑` / `Option+↓` で「いまの仕事」の前後の表示中セッションへ移ります。
- `Option+Shift+↑` / `Option+Shift+↓` で前後の未読セッションへ移ります（折り返しあり）。
- `Option+Cmd+1`〜`Option+Cmd+9` で右端ツールウィンドウ帯の各パネルを開閉します（macOS のみ、帯が表示されているとき）。
- macOS ではターミナルにフォーカスがあるときもこれらが効きます。macOS 以外では `Ctrl+,` だけがターミナルより優先されます。

### セッションの操作

内部仕様は [session handover](internals/session-handover.md) を参照してください。

- **再開**（`POST /api/sessions/<id>/resume`）: 停止した worker を既存 worktree で開き直します。
- **再起動**（`POST /api/sessions/<id>/restart`）: セッション文脈を保ってウィンドウを作り直します。
- **引き継いでリセット**（`POST /api/hubs/<id>/hand-over`）: tmux 上の hub に引き継ぎメモ（`adj hub-note write --request <id>`）を書かせてから新しい会話で起動し直します（コンテキスト 70% 以上で提案、タイムアウト 30 分、`POST /api/hubs/<id>/hand-over-cancel` で取り消し）。
- **hub を別のエージェントへ引き継ぐ**（`POST /api/hubs/<id>/move-agent`、body `{"agent", "save", "stopped"}`）: メモ付き（`save: true`、既定）または即時（`save: false`）で別エージェントへ移します。コードレビュー hub はメモなしで移動します（`POST /api/others/hub/move-agent`、body `{"agent"}`）。
- **状態を保存して閉じる**（`POST /api/sessions/<id>/checkpoint-close`）: 実行中で保存済みセッションのある worker に `adj task checkpoint` を書かせてからタブを閉じます（タイムアウト 30 分）。
- **チェックポイントから再開**（`POST /api/sessions/<id>/start-from-checkpoint`）: `.claude/adjutant-checkpoint.md` から新しい会話を始めます（CLI は `adj work --worktree <wt> --from-checkpoint`）。
- **worker を別のエージェントへ引き継ぐ**（`POST /api/sessions/<id>/move-agent`）: 未完了タスクの worker をメモ付き（`save: true`）または即時（`save: false`）で別エージェントへ移します。停止済みの codex/agy worker は `adj work --worktree <wt> --from-checkpoint --agent <name> --task <id>` で移せます。
- **外部ターミナルで開く**（`POST /api/sessions/<id>/open`）: ネイティブ端末（例: `tmux -CC attach`）で接続します。
- **片付ける**（`POST /api/sessions/<id>/cleanup`）: 変更がコミット・push 済みなら worktree とローカルブランチを削除します（未コミット変更があるときはディレクトリ名付きで `force: true` が必要）。
- **残す**（`POST /api/sessions/<id>/keep`）: マージ済みセッションの片付け確認を隠します（`cleanupKeptAt`）。不明なセッションは 404、hub は 400、書き込み失敗は 500 を返します。その worktree で worker を起動し直すと解除されます。
- **ターミナル質問への回答**（`POST /api/sessions/<id>/prompt`、body `{"id": "<fingerprint>", "key": "<digit>"}`）: 画面フィンガープリントを確認してから選択肢キー `1`〜`9` を送ります。

### ターミナル質問（権限確認・選択肢リスト）

Claude Code や `agy` が Gate を開かずにターミナル上で直接質問しているときの挙動は次のとおりです。

- TODO の先頭と、そのセッションのターミナル上部に表示します。Gate が開いているときは Gate を優先します。
- 権限確認では、1 番目が「許可」、`always allow` / `don't ask again` / `allow all` を含む選択肢が「今後は聞かない」、最後が「断る」になります。
- 選択肢リストはラベルを最大 24 文字まで表示します。確実に読めない場合は「ターミナルで答える」だけを表示します。
- キーを送る直前に画面フィンガープリントを確認し、内容が変わっていれば 409 Conflict で拒否します。
