[English](README.md) | 日本語

# agent-adjutant

<img alt="agent-adjutant-logo" src="docs/images/agent-adjutant-logo.png" />

コーディングエージェントのためのタスク hub を、1つのバイナリで。

![agent-adjutant デモ](docs/images/demo.ja.gif)

`adjutant` はリポジトリの「副官」として、タスクを worker に割り振り、その報告を受け取ります。hub がタスクを選定して worktree を作成し、指示書を用意して別タブで worker を起動します。worker が作業中に関係のないバグを見つけた場合は、自ら修正や Issue 起票を行わずに hub へ差し戻します。これら一連のワークフローは手順書（プロンプト）としてバイナリに同梱されており、MCP 経由でエージェントへ配信されます。

---

## なぜプロンプトを配信するバイナリなのか

従来、エージェントへの手順書は各エージェントのコマンドディレクトリに Markdown ファイルとして配置していました。しかし、ツールのアップデートに伴いファイルが乖離し、環境ごとに古い手順書が残り続ける問題がありました。MCP 経由でバイナリから配信することで、エージェントは常に単一の最新手順を参照できます。

また、hub 名の解決や設定の読み込み、タブ操作、メッセージの受け渡しといった機械的な処理も、以前は複数の手順書に重複して記載されていました。これらを CLI コマンドとして切り出し、手順書からはそのコマンドを呼び出す構成に整理しています。

---

## インストール

### Homebrew

```bash
brew install syarihu/tap/agent-adjutant # `adjutant` と短縮版 `adj` が入ります。tmux と gh も一緒に入ります
                                        # （macOS では v0.7.0 から Adjutant.app も入ります。docs/board.ja.md を参照）
gh auth login
adjutant install-mcp                    # Claude Code に MCP サーバーを登録（user スコープ）
#   Antigravity (agy) なら: adjutant install-mcp --target agy
#   他のクライアント向けの JSON を出すなら: adjutant install-mcp --target json
adj server start                        # ボードを起動（既定は http://127.0.0.1:4577）
cd <repository> && adj hub              # そのリポジトリがボードに表示されます
```

`brew upgrade` のあとは `adj server restart` を実行してください。実行しないと、常駐サーバーは古いバイナリのまま動き続けます。

### Cargo

```bash
cargo install --git https://github.com/syarihu/agent-adjutant # `adjutant` と `adj` の両方が入ります
# またはローカルチェックアウトから:
#   cargo install --path .（`make install` でも可。`make restart` は `adj server` の再起動、`make reinstall` は両方を行います）
```

Cargo でインストールしても tmux（3.1 以上）と `gh` は入りません。パッケージマネージャーなどで自分でインストールし、`gh auth login` を実行してください。

> [!IMPORTANT]
> **登録前にバイナリへ PATH を通してください。** PATH が通っていない状態で `install-mcp` を実行するとビルドディレクトリの絶対パスで登録されるため、`cargo clean` などでバイナリが消えるとサーバーが動かなくなります。

### グローバルフックの設定

adjutant が起動した Claude Code の hub や worker には起動時に自動でフックが渡されます。自分で起動した Claude Code セッションや Codex・Antigravity（`agy`）のセッションも `adjutant agent-sessions` やボードの「いまの仕事」に反映させるには、次のコマンドでフックを登録します。

```bash
adjutant setup claude            # ~/.claude/settings.json にフックを追加
adjutant setup claude --remove   # 追加したフックのみを削除
adjutant setup codex             # ~/.codex/hooks.json にフックを追加
adjutant setup codex --remove    # 追加したフックのみを削除
adjutant setup agy               # ~/.gemini/config/hooks.json にフックを追加
adjutant setup agy --remove      # 追加したフックのみを削除
```

Antigravity（`agy`）では、ツール実行の確認待ちやモデル・コンテキスト使用率はカスタムステータスラインから受け取ります。`~/.gemini/antigravity-cli/settings.json` の `statusLine` スクリプトから標準入力を `adj hook agy --status-line` へパイプしてください（標準出力には何も出しません）。

> **短縮名について**: `adj` は `adjutant` のエイリアスです。どちらのバイナリを実行しても同じ動作になります。

---

## クイックスタート

1. **常駐ダッシュボードサーバーを起動する**:
   ```bash
   adj server start
   ```
   統合 Web ボードが `http://127.0.0.1:4577` で立ち上がります。

   起動前にマシンの状態を確認します。見るのは tmux、`gh` とそのログイン、MCP サーバーの登録、設定ファイルです。tmux バックエンドを使っているのに tmux がない場合と、設定ファイルを読めない場合は、起動せず終了コード 1 で止まります。それ以外は stderr に警告を出して起動します。確認に失敗しているあいだは、ボードにも同じ内容がバナーで出ます。`adj server status` でも一覧を見られます。リポジトリがまだ1つもないあいだは、ボードに案内が出ます。確認に失敗している項目があればチェックリストとして並べ、最後に次の手順の `adj hub` を示します。最初のリポジトリが出ると案内は消えます。

2. **リポジトリの hub を起動する**:
   リポジトリのメインチェックアウトで次のコマンドを実行します。
   ```bash
   adj hub
   ```
   hub が起動し、タスクの監視や worker への作業割り振りを担当する対話セッションが始まります。

3. **タスクを worker に割り振る**:
   ボードの新規タスク入力欄、または CLI から直接指示します。
   ```bash
   adj work --worktree feature-auth --title "OAuth2 ログインの実装"
   ```
   tmux のバックグラウンドウィンドウ（`"preset": "iterm2"` なら iTerm2 のタブ）が開き、専用の worktree で worker が実装を開始します。

4. **ボードで確認待ち（gate）に回答する**:
   worker が実装計画、差分レビュー、動作確認などで人間の判断を必要とすると、**gate** が開きます。Web ボード（`http://127.0.0.1:4577`）上で内容を確認し、回答することで worker は次の工程に進みます。

---

## ボードでの作業

ボード上での作業の流れを、機能ごとの動画で紹介します。どれも架空のリポジトリと台本どおりに動くエージェントを使い、実際のボードを録画したものです（[scripts/demo](scripts/demo)）。

### 依頼して、計画を確認する

「依頼する」にやってほしいことを書くと、hub が読んで、着手前に読み取った内容を確認してきます。着手すると worker が調べて、計画を質問カードで出します。

![依頼から計画の承認まで](docs/images/board-request-plan.ja.gif)

### 調査結果を読む

調べるだけの依頼は、結論・原因・対応策をまとめた報告で返ってきます。表やグラフは HTML レポートとして付きます。

![調査報告](docs/images/board-investigate-result.ja.gif)

### AI 下読み（エージェントが書いたコード）

worker が PR を出したら、読むだけの別の worker が先に読んで、差分の行に解説を書きます。気になるところは下書きのコメントごと worker に渡せます。

![worker の PR の AI 下読み](docs/images/board-review-own.ja.gif)

### AI 下読み（レビューを頼まれた PR）

レビューを頼まれた PR も同じように下読みできます。選んだコメントは GitHub の pending review にまとめて積みます。承認や変更依頼を決めて送るのは自分です。

![レビューを頼まれた PR の AI 下読み](docs/images/board-review-others.ja.gif)

### タスクがどこにあるかを見る

「工程」では、タスクを工程ごとに並べて、どこまで進んでいて誰を待っているかを一覧できます。自分の番を待っているタスクには、どの工程にあっても印が付きます。「列」に切り替えると、同じ工程を列に並べて見られます。

![工程のリスト表示](docs/images/board-boards-list.ja.gif)

### ⌘, で設定を開く

レールの「設定」ボタンか ⌘,（macOS 以外では Ctrl+,）で、ボードの設定を開きます。テーマ、デスクトップ通知、呼び名とチャット、レビュー依頼、デスクトップアプリではウィンドウの設定をまとめてあります。このショートカットはセッションのターミナルや入力欄からも使え、デスクトップアプリではメニューの「設定…」でも開けます。ブラウザがこのキーを自分で使う場合は、ボタンで開いてください。

### ⌘K でセッションを探す

⌘K（macOS 以外では Ctrl+K）でセッションの検索を開きます。返事を待っているセッションが先頭に並び、タイトル・キー・ブランチ・リポジトリで絞り込んで、Enter で開けます。

![⌘K でセッションを探す](docs/images/board-search-palette.ja.gif)

キーボードでは、Option+↑/↓ で「いまの仕事」の前後のセッション、Option+Shift+↑/↓ で前後の未読へ移れます。macOS のアプリでは ⌘1〜⌘9 で組織を切り替えられます。詳しくは[キーボードショートカット](docs/board.ja.md#キーボードショートカット)を参照してください。

画面ごとの説明は [Web ボードと常駐サーバー](docs/board.ja.md) にあります。

macOS では、ネイティブ通知や Dock バッジの付いた専用ウィンドウでボードを開くこともできます。[ネイティブアプリ（macOS）](docs/board.ja.md#ネイティブアプリmacos)を参照してください。

![macOS アプリ（ウィンドウの背景に壁紙が透けて見える）](docs/images/app-window.png)

### セッションの名前とキャラクター（呼び名モード）

呼び名モードは、hub と worker の各セッションに名前とアイコンをつけます。自分で用意したセットなら、あなたとチャットするときの話し方（キャラクター）もつけられます。最初からオンで、組み込みの名前を使います。`adj personas off` か、ボードの「設定」でオフにでき、オフにしたあとはオフのままです。

名前のついたセッションを選ぶと、ターミナルの代わりに、会話と送信欄のチャット画面が開きます。自分の発言には、`gh` でログインしている GitHub アカウントの名前とアイコンが出ます（オフにできます）。見出しの右端のボタンで、ターミナルとチャットを切り替えられます。エージェントの質問や許可待ちにはターミナルで答えます。ボードが会話を読み取れないエージェントのセッションは、ターミナルのままです。ボードの「設定」の「呼び名とチャット」では、セッションをターミナルで開くようにしたり、チャットをオフにしたりできます（「セッションとチャットで話す」）。どちらの設定もブラウザごとに保存します。
チャット画面には、hub と worker がやり取りしたメッセージも時刻順に、送り手の名前とアイコンつきの発言として出ます。1 つのメッセージが出るのは、多くても片方の画面だけです。hub から worker への用は worker の画面に、worker からの報告や質問は hub の画面に出て、返事は話が始まったほうに出ます（その画面を開けないときは、もう片方に出ます。ただし、引き渡し、フェーズ、質問など worker の画面のものは、worktree を削除すると一緒に見えなくなります）。キャラクターのある送り手は、その話し方で短い一言（`--chat-line`）を添えられます。吹き出しに入るのは相手へのメンションと一言（一言がなければ件名）だけで、メンションを押すと、種類、タスク、件名、本文の全文がポップオーバーで開きます。一言は表示専用で、何かの判断には使いません。
発言をピン留めすると、解除するかサイトデータを消すまで本文をこのブラウザに保存します。右端のピンアイコンでそのセッションの一覧を開き、チャットに残っている発言を選ぶと元の位置に移動できます。開けなくなった会話のピンは、同じボードの「このボードの別の会話のピンを管理」から会話IDを選んで解除できます。チャットを閉じているときは、ピンアイコンから直接会話を選べます。

自分のセットを使うには、設定に `personaDir` を書き、そのフォルダに画像と `personas.json` を置きます。

```jsonc
// config.json（最上位）
{ "personaDir": "~/.config/adjutant/personas" }
```

```text
~/.config/adjutant/personas/
├── 01.png
├── 02.png
└── personas.json
```

```json
[{"file": "01.png", "id": "kuri", "name": "くり", "nameEn": "Kuri", "character": "一人称は「ぼく」。落ち着いた口調で、短く答える。"}]
```

`02.png` は一覧にないので、名前は `02` になり、`id` やキャラクターはつきません（`id` は任意で、画像ファイル名を変えても呼び名の担当履歴を引き継ぐために使います）。

`personas.json` という名前のファイルは 2 つあります。画像のフォルダにあるものは名前とキャラクターの一覧で、あなたが書きます。adjutant の状態ディレクトリにあるものは、モードのオン・オフと各セッションの名前の割り当てを持つ adjutant 用のファイルです。adjutant が書くので、編集しないでください。詳しくは[呼び名モード](docs/configuration.ja.md#呼び名モードpersonadir)を参照してください。

---

## 基本概念

### Hub と Worker
- **Hub**: メインチェックアウトで動作します。受信箱の監視、タスクの優先度判断、独立した worktree の作成、worker への指示出しを担当します。
- **Worker**: タスク専用の git worktree で動作します。一連のフェーズ（`plan` → `implement` → `self-review` → `verify` → `pr`）に沿って実装を進め、人間の判断が必要な箇所で gate を開きます。

### Gate（判断待ちの仕組み）
エージェントが誰も見ていない端末タブで待たされるのを防ぐため、判断が必要なポイントで構造化された **gate** を作成してターンを終了します。
- 確認すべきポイント（計画書、コード差分、検証結果）
- すでに合意された決定事項
- エージェント自身が迷っている点や判断が必要な選択肢

gate には Web ボードから直接回答できるほか、worker のターミナル上（`adj gate close --terminal`）や CLI からも回答できます。

---

## コマンド・ツールリファレンス

### CLI コマンド（`adj` / `adjutant`）

| コマンド | 説明 |
| --- | --- |
| `adj hub [--tab] [--resume\|--new]` / `adj hub [--tab] --agent <名前> [--new\|--without-note]` | このリポジトリの hub を起動（`--resume` で前回の会話を再開、`--tab` で別タブ起動）。`--agent` は `roles.hub` を変えずに、登録済みの別のエージェントで動かします。動いている hub にはまず引き継ぎメモを頼み、resident サーバーが移します。`--without-note` を付けるとすぐに止めます |
| `adj hub-note write\|show\|ack` | 新しい会話で起動する次の hub への引き継ぎメモ。`write` で保存し（JSON を標準入力から。ボードから頼まれたときは、メッセージにある `--request <id>` を付けます）、`show` で読み、読んだら `ack --written-at <時刻>` で片付けます。ボードの「引き継いでリセット」はこのメモを hub に頼んでから起動し直します。依頼がないときや tmux の外では、`write` が起動し直し方を表示します |
| `adj work --worktree … (--title … \| --task <id> \| --resume \| --from-checkpoint)` | 新しいタブまたはウィンドウを開き、指定 worktree で worker を起動。`--agent <名前>` はこの起動だけのエージェントを指定。`--from-checkpoint` は直前のセッションが保存した状態から新しい会話を始める。`--agent` を付けると、メモがあってもなくても、そのエージェントにタスクを引き継ぐ（保存済みセッションも worker の記録もない worktree では `--task <id>` も指定する。別の hub のタスクなら `--hub` も付ける） |
| `adj worker --worktree … [--resume]` | worktree 内で自身を worker として実行（`work` の内部で使用） |
| `adj server start\|stop\|status\|restart` | 全リポジトリを横断する常駐ボードサーバーの管理。`start` と `restart` は先に tmux、`gh` とそのログイン、MCP の登録、設定ファイルを確認します（tmux バックエンドで tmux がない場合と、設定ファイルを読めない場合は止まります）。`status` は確認結果の一覧を表示します |
| `adj focus [--worktree …]` | hub または worker のターミナルタブを前面に表示 |
| `adj phase [--set …]` | worker の現在の進捗フェーズの確認・更新 |
| `adj gate open\|list\|show\|answer\|close` | 人間への判断待ち（gate）の作成・一覧・回答・クローズ |
| `adj task add\|list\|show\|update\|refresh\|park\|unpark` | タスクレコードの管理、GitHub Issue / PR との状態同期。`--agent <名前>` でタスク1件のエージェントを指定 |
| `adj task start --id <id> [--worktree …]` | タスクの worker を起動し、レコードも合わせて書き換える。新規、会話の再開、保存した状態からの開始はレコードから決まる。終了コードは、0 が起動、3 が空き枠なし（メモを付けて待ちに戻す）、1 が起動失敗か拒否 |
| `adj task checkpoint --id <id>` | worker 専用。ボードに頼まれたあと、続きに必要な状態をタスクレコードへ書く（JSON を標準入力から）。そのあとボードがセッションを閉じる |
| `adj pr check-base --pr <n>` | worker の PR の base が brief の Base branch と違うときに付け替える。できないときは理由を出して exit 1 |
| `adj pr merge-check --message <name> [--json]` | 受信箱にある `done` や `draft-cleanup` の PR をどうするかを `merge`、`merged`、`worker`、`person`、`pending`、`cleanup`、`draft-clear` のどれかで答える。理由と、調べた head も出す。何も変更しない。答えを出せないときは exit 1 |
| `adj worktree add [--repo …] [--name …] [--branch …]` | 解決された base から worktree とブランチを作成（`git worktree` の代わりに使用） |
| `adj worktree add --pr <n\|URL> [--path …]` | 別のPCなどで開かれた PR を引き継ぎ（PR のブランチをチェックアウトし、`origin` の同じ名前を上流にする。worker はブランチ名を指定して push する。fork、マージ済み、クローズ済みの PR は拒否。引き継いだタスクは `merge` や `autopilot` の設定にかかわらず人がマージ） |
| `adj worktree ls [--repo …] [--json]` | リンクされた worktree（メインチェックアウトを除く）をタスクや削除可能状態とともに一覧表示 |
| `adj worktree rm --path <p> [--branch <b>]` | worktree を安全に削除し実行中セッションを終了。未コミット・未追跡・未プッシュの変更がある場合は削除を拒否 |
| `adj personas [on\|off] [--json]` | 呼び名モードがオンのとき、hub と worker にadjutant がつけた名前の一覧（`adjutant_personas` も同じ）。`on` / `off` でこのマシン全体のモードを切り替える（ボードの「設定」にあるスイッチと同じ） |
| `adj emulator ls [--json]`、`launch <avd> [--no-wait] [--timeout <s>]`、`wait <avd> [--timeout <s>] [--json]`、`stop <id>` | 動いているエミュレータ（id、adb のシリアル、AVD）と AVD を一覧表示。AVD を起動して boot 完了まで待つ（終了コード 0 は `booted`、boot を確認できないときは `running` なので、出力された状態を読む。1 は拒否か失敗、3 は待ち時間切れでまだ起動中。既定の待ち時間は 90 秒。`--no-wait` は起動した時点で 0 を返す）。起動中のものを待つ。エミュレータの終了を依頼する。起動はボードと共有 |
| `adj jules prepare --issue <n> \| --id <task>` | Jules に渡すタスクの計画前に、issue のアサイン・detached worktree の作成・record の作成をして、計画用エージェントに必要な情報を出す(複数まとめて可) |
| `adj jules hand-over --id <task> [--discard]` | 計画の承認後に、計画用 worktree が clean かつ detached かを確かめて Jules のセッションを始め、worktree を消す(`--discard` はセッションなしで消す) |
| `adj collect [--parent <key>] [--repo <owner/name>] [--json]` | github / github-project のタスクソースから Dashboard（または親タスク配下）の行を集める。jira / linear のソースは収集エージェントに回す分として返す |
| `adj watch add\|edit\|propose-query\|confirm\|set-query\|start\|stop\|remove\|list\|show\|fetch\|candidates\|decide\|advance` | リポジトリの Issue の watch。`--role prs` を付けると PR を受け取る watch になり、hub が take した PR をボードの TODO と「レビュー」に出す。`--start-worker true` にすると、PR ごとに worktree へ引き継ぎ、指示を待つ worker も立ち上げる。以下は Issue の場合。人が条件を書き（`add`、`edit`）、hub がそこから GitHub 検索クエリを作り（`propose-query`）、人が確認して（`confirm`。ふつうはボードの「見張り」画面で）から始まる。始まった watch は、常駐サーバーが 5 分ごとに `fetch` と `advance` を動かす。`fetch` は該当する open な Issue を安全確認（bot の作者、書き込み権限、担当者と古い版の claim コメント）つきで読み（1 回に判定するのは 30 件まで）、`candidates` は通ったあと hub の判断を待つものを一覧し、`decide` が hub の take / skip を記録し、`advance` が take した Issue を、PR をドラフトで作るタスクとして始める（1 リポジトリにつき稼働中は 2 件、未完了は 10 件まで）。`add`・`edit` で `--cleanup-after-draft true` を指定すると、以降に拾うタスクは検証と bot レビューが済んだら worktree を自動で片付ける（既定は `false`）。`--ready-when-done true` を指定すると、作業が終わったときに worker が PR を ready for review にする（既定は `false` でドラフトのまま。どちらの PR も hub はマージしない）。片付け後は未完了の枠が空き、ドラフト PR のタスクはマージまで PR に残る。`set-query` と `start` は人がコマンドラインで使うもので、確認を通らないため hub は使わない。`confirm` は、案を見せたときの `--generation` も受け取る。`remove` は watch を止めて、記録ごと消す。その watch が拾ったタスクは残る。同じリポジトリをまた見張ると世代（generation）は消した watch の続きから始まるので、消した watch に向けた判断が新しい watch に当たることはない |
| `adj agent-sessions [--json] [--migrate]` | 各エージェントセッションの稼働状態、ツール実行、トークン使用量を一覧表示（`--migrate` で旧フラット配置の `agent-sessions/` をリポジトリ別ディレクトリへ移行） |
| `adj send --subject … --body …` | リポジトリ hub の受信箱へメッセージを送信 |
| `adj tell --worktree … --subject …` | 特定 worker の outbox へメッセージを送信 |
| `adj close --worktree …` | worker のターミナルタブを終了 |
| `adj ide --worktree …` | worktree を設定されたエディタで開く |

### MCP ツールとプロンプト

エージェント環境（`adjutant mcp`）内では、以下のプロンプトとツールが提供されます。

- **プロンプト**: `adj-hub`（hub 実行）、`adj-worker`（タスク着手〜完了）、`adj-report`（作業中のバグ報告）、`adj-review-hub`、`adj-reviewer`。
- **ツール**: `adjutant_config`、`adjutant_hub_status`、`adjutant_send`、`adjutant_pending`、`adjutant_tell`、`adjutant_outbox`、`adjutant_gate_open`、`adjutant_gate_close`、`adjutant_refresh`、`adjutant_skill`、`adjutant_work`、`adjutant_gate_read`、`adjutant_reviews`、`adjutant_request`、`adjutant_gate_answer`、`adjutant_pr_check_base`、`adjutant_collect`、`adjutant_jules_prepare`、`adjutant_jules_hand_over`、`adjutant_worktree`、`adjutant_emulator`、`adjutant_personas`。

---

## 設定

設定ファイルは `~/.config/adjutant/config.json` です（`$XDG_CONFIG_HOME` および `$ADJUTANT_CONFIG` に対応）。各項目の詳細は [`config.example.json`](config.example.json) を参照してください。

### 主な設定項目

| キー | 既定値 | 説明 |
| --- | --- | --- |
| `terminal.preset` | `"tmux"` | 既定は組み込み tmux バックエンドで、tmux のインストールが必要です。`"iterm2"` を指定すると iTerm2 バックエンドになります（macOS のみ） |
| `agents` | `claude`、`codex`、`agy` | 名前を付けて登録するコーディングエージェントです。コマンド、既定のモデル、追加の引数を指定できます（[設定](docs/configuration.ja.md#名前で指定するエージェントagents)を参照） |
| `roles` | `claude`（セルフレビューは `auto`） | hub、worker、セルフレビューを任せるエージェント。ボードの設定でも選べます（[設定](docs/configuration.ja.md#役割ごとのエージェントroles)を参照） |
| `agentRunner` | `claude ...` | worker エージェントを起動するコマンドテンプレート |
| `hubRunner` | `claude ...` | リポジトリ hub を起動するコマンドテンプレート |
| `reviewerRunner` | `claude ...` | PR の読み手（AI 下読み）を起動するコマンドテンプレート |
| `notification` | 開いているアプリかボードの画面、なければ `terminal-notifier` | デスクトップ通知のコマンドテンプレート。未設定のときは、デスクトップアプリかボードの画面が開いていればそちらが鳴らし、なければ `terminal-notifier`（入っていれば）、それも無ければ通知しません |
| `maxWorkers` | 制限なし | チェックアウトごとの同時稼働 worker の上限数 |
| `hubAutoResumeHours` | `3` | `adj hub` 実行時に前回の会話を自動再開する有効時間（時間単位） |
| `stuckAfterMinutes` | `120` | worker が同一フェーズにとどまっている場合にカードを赤色表示するまでの分数 |
| `readerIdleMinutes` | `60` | 下読みを提出した PR の読み手（AI 下読み）に誰も話しかけないまま、この分数が過ぎたらセッションを閉じる。`0` で無効 |
| `language` | なし | gate やメモ、要約にエージェントが使用する言語（例: `"ja"`） |
| `personaDir` | なし | 呼び名モードの名前とアイコンを、組み込みのものの代わりにする画像（png / jpeg / webp、1 枚 1 MiB まで、200 枚まで）のフォルダ（設定ファイルの最上位にだけ書く。絶対パスか `~/…`）。フォルダの `personas.json` で名前、履歴用の任意の `id`、話し方（キャラクター）をつけられる（[設定](docs/configuration.ja.md#呼び名モードpersonadir)を参照） |

tmux との連携やカスタムランナーテンプレート、環境変数の解決順序については、[設定とランタイム詳細](docs/configuration.ja.md) を参照してください。

**iTerm2 が既定だった環境からの移行:** 新しい worker は tmux のウィンドウで開くようになります。iTerm2 のままにするには `"terminal": {"preset": "iterm2"}` を設定し、常駐サーバーを新しいバージョンで動かすため `adj server restart` を実行してください(以降の設定変更は、再起動しなくても次のボードへのリクエストから反映されます)。すでに動いているセッションは、起動時のバックエンドのまま扱われます。詳しくは [iTerm2 既定からの移行](docs/configuration.ja.md#iterm2-既定からの移行) を参照してください。

---

## 権限（自動実行モード）

MCP 経由で配信される手順書ではツールの個別許可リストを指定できません。そのため、**hub も worker も既定では自動実行モード（`--permission-mode auto`）で起動します**。これにより、ビルドやバックグラウンド確認がダイアログで停止するのを防ぎます。

実装計画の承認や Issue 起票、差分レビューなどの重要ポイントは、手順書内の gate や `AskUserQuestion` によって安全に確認されます。日常的なコマンドに対しても確認を要求したい場合は、`--permission-mode auto` を外したランナーを設定し、`~/.claude/settings.json` で必要なツールを事前許可してください。

---

## ドキュメント一覧

詳細な機能ガイドは [`docs/`](docs/) 配下に用意されています。

- [**Web ボードと常駐サーバー**](docs/board.ja.md) ([English](docs/board.md)): ボードの各ビュー、「いまの仕事」、「レビュー」（AI 下読み、PR レビュー支援）、REST API、launchd による常駐化設定。
- [**Jules へのタスク委譲**](docs/jules.ja.md) ([English](docs/jules.md)): Google Jules へのタスク割り当て、サブエージェントによる設計書作成、レビュー指摘の自動転送。
- [**設定とランタイム詳細**](docs/configuration.ja.md) ([English](docs/configuration.md)): tmux 連携の詳細、wake の仕組み、ランナーテンプレート、セッションのライフサイクル管理。
- [**アーキテクチャとレイヤ構成**](docs/architecture.md): クレートの内部モジュール構成、レイヤ規則、状態保存の仕組み。
- [**レビューチェックリスト**](docs/review-checklist.md): セルフレビューおよび自動コードレビューで確認すべき観点一覧。

---

## 開発

```bash
cargo test                    # 単体テストおよび結合テストの実行
./scripts/check-layering.sh   # レイヤ境界規則の検証
cargo fmt --check && cargo clippy --all-targets -- -D warnings
```

---

## ライセンス

MIT — 詳細は [LICENSE](LICENSE) を参照してください。
ボードの内蔵ターミナルには xterm.js およびそのアドオン（MIT）が含まれています。ライセンス表記は `src/ui/vendor/xterm/` にあります。
差分のシンタックスハイライトには highlight.js（`@highlightjs/cdn-assets`、BSD 3-Clause）が含まれています。ライセンス表記は `src/ui/vendor/highlight/` にあります。
