[English](configuration.md) | 日本語

# 設定とランタイム詳細

agent-adjutant の高度な設定項目、コマンドテンプレート、環境変数、ターミナルバックエンド、セッションのライフサイクル管理について説明します。

コメント付きの完全な JSON スキーマについては [`config.example.json`](../config.example.json) を参照してください。

---

## 設定ファイルの配置と優先順位

設定ファイルの配置場所: `~/.config/adjutant/config.json`（`$XDG_CONFIG_HOME` および `$ADJUTANT_CONFIG` に対応）。

設定の解決順序（より具体的な指定が優先されます）:
1. リポジトリ個別設定（`repos["owner/name"]`）
2. リポジトリの既定設定（`defaults`）
3. `config.json` のトップレベル設定
4. 組み込みの既定値

未知のキーや不正な形式があっても設定の読み込みでエラー終了はせず、`adjutant config` で確認できる警告（`warnings`）を出力したうえで安全にフォールバックします。

---

## コマンドテンプレートとプレースホルダ

`config.json` に記述するコマンド群はテンプレートとして展開されます。プレースホルダは**あらかじめシェルクォートされた状態で**挿入されるため、テンプレート側で引用符を付ける必要はありません。

```jsonc
// プレースホルダをダブルクォートで囲まないでください
"terminal": {
  "spawn": "my-terminal --title {title} -- {command}"
}
```

### 長いコマンドラインの退避（ステージング）
展開後のコマンドラインが900バイトを超える場合（`agentEnv` で長い `PATH` を渡す場合など）、adjutant は内容をシステムの一時ディレクトリ（`TMPDIR`、未設定ならプラットフォームの既定）の `adjutant-spawn-*.sh` に書き出し、`sh <そのスクリプト>` を実行します。ターミナルに長い行を入力させると途中が欠けて別のコマンドとして実行されることがあるため、短い行で済ませてこれを防ぎます。なお `--dry-run` 時は中身を確認できるよう退避を行いません。

---

## 環境変数

- `ADJUTANT_CONFIG`: 独自の設定ファイルパスを指定します。`adj hub --tab` や `adj work` が開くタブへ自動で引き継がれます。
- `ADJUTANT_STATE_DIR`: 独自の状態保存ディレクトリを指定します（既定: `~/.local/state/adjutant`）。相対パスで渡された場合はメインチェックアウトを基準とした絶対パスに変換して渡されます。
- `ADJUTANT_HUB`: 対象の hub を指定します。`adj work` は起動した worktree に hub の識別子を書き込むため、worker からの報告は正しい hub へ確実に届きます。

---

## ターミナルバックエンド

### 1. 既定: 組み込み tmux バックエンド
`terminal.preset` を指定しない場合（または `"terminal": { "preset": "tmux" }` の場合）、tmux が標準バックエンドになります。tmux のインストールが必要で、入っていないと `adj work`、`adj hub --tab`、ボードからの hub 起動は、tmux が見つからないことを伝える1行のエラーで止まります。未知の `preset` の値は `adj config` の警告になり、tmux にフォールバックします。`terminal.spawn` テンプレートがある場合は、これまでどおり preset より優先されます。
- **バックグラウンドウィンドウ起動**: worker をデタッチウィンドウ（`tmux new-window -d`）として起動するため、作業中のフォーカスが奪われません。起動後の約3秒間プロセスを監視し、即座に終了した場合はスロットを解放してエラーを出力します。
- **ペインへの自動解決**: PID、TTY、プロセス階層を自動探索して tmux ペインを特定するため、専用のラッパースクリプトが不要です。
- **画面確認を伴う wake（入力通知）**: tmux ペインに入力する前に画面（`tmux capture-pane`）を確認します。エージェントが空の入力欄で待機しているときだけキーを送信します。質問、許可確認、メニュー、入力途中の文字がある場合は入力を保留し、デスクトップ通知へ切り替えます。
- **フォーカスと終了**: `adj focus` で対象のウィンドウとペインを選択し、`adj close` でウィンドウを終了します（`kill-window`）。
- **接続（アタッチ）**: `tmux attach -t adjutant` や iTerm2 経由の `tmux -CC attach -t adjutant` でいつでもセッションに接続できます。
- **CLI サブコマンド**: `adj tmux`（`pane`, `spawn`, `wake`, `focus`, `close`）から tmux セッションを直接確認・操作できます。
- **環境変数**: `$ADJUTANT_TMUX_SESSION`（既定の `"adjutant"` を上書き）および `$ADJUTANT_TMUX_SOCKET`（`tmux -L <socket>` に対応）に対応しています。

tmux の外で `adj hub` だけを実行した場合も、hub はそのターミナルで動きます。ただしボードからはそのターミナルを開けないため、tmux セッション内で hub を起動するには `adj hub --tab` を使ってください。

### 2. iTerm2（`terminal.preset: "iterm2"`、macOS）
AppleScript を使ってタブの作成、タイトルの設定、テキスト入力を行います。テンプレートに渡される `{pid}` と `{tty}` は OS の識別子（`ttys004` など）であり、ターミナルのペイン番号ではありません。macOS 以外でも指定は有効ですが、iTerm2 は macOS でしか動かないため `adj config` が警告を出します。

### iTerm2 既定からの移行
`terminal.preset` を指定していないとき、以前は iTerm2 が使われていました。アップグレード後は、新しい worker が tmux のウィンドウで開きます。従来どおりにするには次を設定します。

```json
{ "terminal": { "preset": "iterm2" } }
```

`terminal.spawn` だけを設定している場合、タブの起動はそのテンプレートのままですが、focus、close、wake は tmux バックエンドに向くようになります。iTerm2 のままにするには `"preset": "iterm2"` を追加してください。すでに動いているセッションは、記録されたバックエンドのまま扱われるため、close、focus、wake はこれまでどおり届きます。常駐サーバーは設定ファイルが変わると次のボードへのリクエストで読み直しますが、起動時のバイナリのまま動き続けるので、アップグレード後に `adj server restart` を実行してください。

---

## ランナーテンプレートとセッション再開

### 各種ランナー
- `agentRunner`: タスク worker を起動するコマンドテンプレート。
  - 既定値: `claude --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `hubRunner`: リポジトリ hub を起動するコマンドテンプレート。
  - 既定値: `claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `reviewerRunner`: PR の読み手（AI 下読み）を起動するテンプレート。
  - 設定ファイルと MCP の読み込みを無効化し（`--setting-sources '' --strict-mcp-config --permission-mode dontAsk`）、許可するツールを自ディレクトリの読み取り・`./read-through.json` の書き込み・`adj review check`（手元での検証のみ）・`adj skill` に絞って動作させます。
  - PR の資料と `context-summary.json` はエージェント起動前に `adj review run` が取得して配置し、読み手の終了後に `./read-through.json` をサンドボックス外で回収・検証します（読み手自身はネットワーク通信や `~/.local/state/adjutant/` への書き込みを必要としません）。同じプレースホルダ（`{name}` / `{sessionId}` / `{prompt}` / `{settings}`）を使うカスタムテンプレートや、フック無しのランナーも引き続き動作します（`read-through.json` の更新停止またはプロセス終了後に回収）。
- `agentResumeRunner` / `hubResumeRunner`: `--resume` 指定時に既存の会話を再開するためのテンプレート。

### 名前で指定するエージェント（`agents`）

`agents` には、コーディングエージェントを名前をキーにして登録します。`claude`、`codex`、`agy` は組み込みなので、何も書かなくても使える状態で登録されています。エントリを書くと、組み込みのエージェントを変更したり、独自のエージェントを追加したりできます。

```json
"agents": {
  "claude":  { "model": "opus", "workerArgs": ["--append-system-prompt", "Keep planning here."] },
  "myagent": { "runner": "myagent run {sessionId} {prompt}", "resumeRunner": "myagent resume {sessionId} {prompt}" }
}
```

hub、worker、セルフレビューをどのエージェントに任せるかは、[`roles`](#役割ごとのエージェントroles) で選びます。何も選んでいなければ、セッションは `claude` で起動します。

エントリに書けるフィールドは次のとおりです。

| フィールド | 内容 |
| --- | --- |
| `runner` | worker を起動するコマンド。追加するエージェントで必須なのはこのフィールドだけです |
| `resumeRunner` | worker を再開するコマンド。`{sessionId}` が必要です |
| `hubRunner`、`hubResumeRunner` | hub 用の起動コマンドと再開コマンド。`hubRunner` がない追加エージェントは hub にできません |
| `selfReviewRunner` | セルフレビューで差分をレビューするコマンド（[コマンドでレビューする](#コマンドでレビューするselfreviewrunner)を参照）。`claude` と `agy` には組み込みであります |
| `model` | 両方の役割で使う既定のモデル。`--model` の指定、セッションに保存されたモデル、この値の順に優先します |
| `args` | worker と hub に渡す追加の引数。文字列の配列で、1 要素が 1 引数です |
| `workerArgs`、`hubArgs` | 片方の役割だけに渡す引数。`args` の後ろに並びます |

`agents` はトップレベル、`defaults`、リポジトリのエントリに書けます。設定はフィールドごとにマージし、リポジトリのエントリ、`defaults`、トップレベルの順に優先します。

- **配列**: 下の階層の配列を置き換えます。`[]` は「引数なし」です。
- **フィールドの `null`**: 下の階層から引き継いだ値を消します。組み込みのエージェントは、組み込みの値に戻ります。
- **エージェントの `null`**: その名前で引き継いだ内容をすべて捨てます。追加したエージェントはなくなり、組み込みのエージェントは初期状態に戻ります。
- **空白だけの文字列**: 未指定と同じ扱いで、引き継いだ値が残ります。
- **名前**: `a-z`、`0-9`、`_`、`-` の 1〜32 文字で、先頭は英数字にします。`auto`、`generic`、`claude-code`、`antigravity` は予約済みです。
- **コメント**: `//` で始まるキーは無視します。

追加の引数とコマンドは次のように扱います。

- **クォート**: 各要素は adjutant がシェル用にクォートします。プレースホルダとして解釈しないので、引用符、改行、`{prompt}` という文字列も書いたまま渡ります。`""` は空の引数になります。文字列以外を含む配列は無視します。
- **引数の位置**: `agents` のコマンドでは、`{args}` の位置に引数が入ります。`{args}` がないコマンドは、プログラムが `claude` なら `claude` の直後に引数を入れます。それ以外のプログラムには渡しません。
- **モデルの指定**: `claude`、`codex`、`agy` では、`--model`、`-m`、`--model=…`、`-m=…` を含む配列を無視します。モデルは `model` に書いてください。
- **`--settings`**: Claude Code への `--settings` 引数はそのまま渡します。この場合、adjutant はフックのファイルを渡しません。

組み込みの `claude` は、[各種ランナー](#各種ランナー)の既定値を使います。`codex` と `agy` のコマンドは次のとおりです。

- `codex` の起動は `codex {args} --no-daemon --model {model} --approve-for-me {prompt}`、再開は `codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}`
- `agy` の起動は `agy --mode auto --model {model} {args} -i {prompt}`、再開は `agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}`

役割のエージェントを [`roles`](#役割ごとのエージェントroles) でもボードでも選んでいないときは、ランナーのキーを指定すると、その役割では `agents` を使いません。どの階層であっても、`agentRunner` か `agentResumeRunner` があれば worker が、`hubRunner` か `hubResumeRunner` があれば hub が対象です。コマンドは上で説明したランナーのとおりになり、適用されない `model` や `args` は `warnings` に出ます。ランナーのキーに書いた `{args}` は置き換えません。`hubRunner` と `hubResumeRunner` の `{model}` も同じです。

`agents` から起動したセッションは、名前を `agentName` に記録します。あとでランナーのキーを指定しても、記録した名前のエントリで再開します。例外は、役割のエージェントを選ばずに起動した `claude` のセッションです。`agentResumeRunner` や `hubResumeRunner` があり、そのプログラムが `codex` でも `agy` でもなければ、そちらで再開します。名前が登録されていないセッションは再開できません。起動したときと違うプログラム（`claude`、`codex`、`agy` のいずれか）で再開する内容に、エントリやランナーのキーが変わった場合も同じです。再開コマンドがこの 3 つのどれかを実行する場合は、そのプログラムが再開先のセッションを読む位置に `{sessionId}` を置いてください（`claude --resume {sessionId}`、`codex resume {sessionId}`）。`agents` から起動した hub は、起動時のモデルで再開します。名前の記録がないセッションは、これまでどおり再開します。

再開できるかどうかは、次の 3 通りです。

- **保存した ID で再開できる**: 起動コマンドが `{sessionId}` を受け取る場合です（`claude` と、そのように書いた追加エージェント）。`adj work --resume` と `adj hub --resume` が使えます。
- **実行中の再起動だけができる**: `codex` と `agy` の worker は自分で ID を決め、フックで報告します。実行中の worker はボードから再起動できますが、先に停止すると再開できません。
- **再開できない**: `codex` と `agy` の hub（ID を保存しません）、`resumeRunner`（hub では `hubResumeRunner`）がない追加エージェント、起動コマンドに `{sessionId}` がないほかのプログラムの追加エージェント、再開コマンドに `{sessionId}` がない場合、起動コマンドが `codex` なのに再開コマンドが `claude` というように `claude`、`codex`、`agy` のうち別のプログラムを使う場合、組み込みエージェントの起動コマンドを変えて対応する再開コマンドを書いていない場合です。

`adj work` と `adj hub` は、起動するエージェントに足りないものを標準エラー出力に表示します。調べるのは、`PATH` 上のプログラム、ログイン（`claude`、`codex`）、adjutant のフック（`codex`、`agy`）、MCP サーバー、`agy` の `mcp(adjutant/*)` の許可です。足りないものがあっても起動し、dry run では何も表示しません。`adj server status` は、実行したリポジトリの worker と hub のエージェントについて、できないことも含めて一覧にします（`--json` では `agents`）。コマンドや `agentEnv` で別の設定ディレクトリを指定したエージェントは、ログイン、フック、MCP サーバーを調べません。コマンド自体がエージェント向けの変数を設定している場合、ログインは確認できないものとして表示します。Claude Code のコマンドに `--mcp-config` がある場合の MCP サーバーも同じです。

マージした結果は `adj config` で確認できます。出力の `capabilities` はエントリから算出した値なので、設定には書けません。

### 役割ごとのエージェント（`roles`）

`roles` には、hub、worker、セルフレビューを任せるエージェントを、登録名で書きます。書ける場所はトップレベル、`defaults`、リポジトリのエントリです。

```json
"roles": { "hub": "claude", "worker": "codex", "selfReview": "claude" }
```

| 役割 | 指定できる値 |
| --- | --- |
| `hub` | `agents` にあって `hubRunner` を持つ名前 |
| `worker` | `agents` にある名前 |
| `selfReview` | `auto`、`claude`、`codex`、`agy`、または `selfReviewRunner` を持つエージェント |

**優先順位。** 役割ごとに、次の順で先に見つかったものを使います。

1. ボードでそのリポジトリに選んだもの
2. リポジトリのエントリの `roles.<役割>`。なければ、そこに書いた従来のキー
3. `defaults`（同じ順）
4. トップレベル（同じ順。`reviewEngine` はここでは読みません）
5. どこにもなければ、hub と worker は `claude`、セルフレビューは `auto`

従来のキーは、hub が `hubRunner`、worker が `agentRunner`、セルフレビューが `reviewEngine` です。そのため、リポジトリに書いた `agentRunner` は `defaults.roles.worker` より優先され、同じ階層では名前がコマンドより優先されます。ここで数えるのは起動コマンド（`hubRunner`、`agentRunner`）だけです。再開コマンドだけがある場合や、起動コマンドが `null` か空文字の場合は、下の階層の名前がそのまま使われます。`roles` を書かず、ボードでも選んでいなければ、動作はこれまでと変わりません。選んだエージェントは `agents` のエントリから起動し、その役割のランナーのキーは使いません。

**`null` と空文字。** 空文字は、書かないのと同じです。`null` は「ここでは選ばず、下の階層からも引き継がない」という指定で、従来のキーはこれまでどおり適用されます。`roles` がオブジェクトでない場合や、役割の値が文字列でない場合は警告し、起動を断ります。役割でないキーは警告するだけです。`//` で始まるキーはコメントです。

`roles` は、登録していないリポジトリと、設定ファイルのないマシンでも使えます（後者で使えるのはボードの選択だけです）。登録していないリポジトリでは、`reviewEngine` と `reviewModel` はこれまでどおり読みません。コードレビュー hub は、`defaults` とトップレベルの `hub` に従います。

**断る場合。** 登録されていない名前、`hubRunner` のないエージェントを hub にした場合、レビューできないエージェントをレビューに指定した場合、ボードのファイル（後述）が読めない場合は、`warnings` に出し、枠の確保やタブ、claim、記録を作る前に新規起動を断ります。worker の起動では `selfReview` も確認するので、何時間も後になって分かることはありません。ほかのエージェントに置き換えて起動することもありません。

**動いているセッションと再開。** 変更は、このあと起動するセッションから反映されます。起動したときの選択はセッションと一緒に記録し、動いているあいだはその記録に従います。wake、手順の方言、`adj review-engine` が答える worker とレビュー担当が対象です。そのため、ボードや設定ファイルを変えても、ボードのファイルが読めなくなっても、動いている worker の、`roles.selfReview` で選んだレビュー担当は変わりません。ただし、そのレビュー担当が `agents` から削除されたか、`selfReviewRunner` がなくなった場合は断ります（`claude` と `agy` は組み込みのコマンドに戻ります）。`roles.worker` か `roles.selfReview` を選んでいるときに、worker の記録が読めないか、プロセスが動いているか判断できない場合も、`adj review-engine` は現在の選択で代用せずに断ります。`roles.selfReview` を選ばずに起動した worker は、これまでどおり `reviewEngine` に従うので、このキーを変えると次のレビューから反映されます。再開は、そのセッションを起動したエージェントで開き直すので、`roles` を見ません。素の `adj hub` は、hub に選んだものと違うエージェントのセッションには自動で戻りません。新しく始めて、前のセッションのエージェントと会話の ID を伝えます。

**hub ひとつにエージェントを指定する。** `adj hub --agent <名前>`（またはボードの「別のエージェントに引き継ぐ…」）は、`roles.hub` を書き換えずに、登録済みの別のエージェントで hub を動かします。指定した名前は hub と一緒に記録し（`oneOffAgent` と、そのとき `roles.hub` が選んでいたものを表す `oneOffOver`）、設定の選択が変わらず、そのエージェントが hub になれるあいだは、リセットと、引数なしの `adj hub` が再開するかの判断に使います。codex と agy の hub は会話を保存しないため、いったん止まると、次の引数なしの起動は設定のエージェントになります。`--new --agent <名前>` は起動するだけで、動いている hub があれば、何で動いていてもそのタブを手前に出します。`--new` なしで別のエージェントの hub が動いていると、引き継ぎメモを頼みます（移すのは resident サーバーなので、hub を移せるサーバーが動いている必要があります。動いていなければ `adj server restart` を実行してください。ターミナルは tmux が必要です）。このとき `--dashboard`、`--no-dashboard`、エージェントへの追加の引数はサーバーから渡せないため、受け付けません。`--without-note` を付けると、代わりにすぐ止めます。コードレビュー hub には引き継ぐメモがないため、直接移します。resident サーバーは使いません。ターンの実行中は `--without-note` を付けないかぎり断ります。ボードのボタンは、実行中でも止めて移します。同じリポジトリの別のクローンで動いている hub には、メモを頼むことも止めることもしません。表示されるチェックアウトで実行してください。`roles.hub` を変えると、記録した名前はリセットでも使わなくなります。変更前に頼んだリセットも同じです。

**ボードでの選択。** ボードの設定の「エージェント」で選んだものは、リポジトリごとに、設定ファイルと同じ場所の `<設定ファイル名>.roles.json`（`config.json` なら `config.roles.json`）に保存します。`config.json` は書き換えません。`config.json` がリンクの場合も、リンクと同じ場所に置きます。中身は次の形です。

```json
{ "repos": { "acme/widget": { "worker": "codex" } } }
```

知らないキーは残します。このファイルが読めないときは書き換えません。直すか削除するまで、hub と worker の新規起動と、worker が動いていない場所での `adj review-engine` を、ファイル名を示して断ります。再開、動いている worker、ボードはそのまま使えます。

#### タスク1件だけ別のエージェントにする

設定を変えずに、1件のタスクだけを worker の選択とは別のエージェントで動かせます。指定するのは登録名です。

- タスクの記録に指定するときは、`adj task add --agent <名前>` か `adj task update --id <id> --agent <名前>`（`''` で取り消し）を使います。ボードのフォームでも選べます。hub に「これは agy で」のように伝えると、hub が記録に書きます
- 1回の起動だけに指定するときは、`adj work --agent <名前>` を使います。タスクの記録には書きません
- 作業の途中で替えるときは worker を引き継ぎます。ボードの「別のエージェントに引き継ぐ…」（[ボード](board.ja.md)）を使うか、停止中の worker なら `adj work --worktree <wt> --from-checkpoint --agent <名前>` を使います。指定した名前はタスクの記録のエージェントになります

新しい worker が登録されるまで、`adj task start` と `adj work --from-checkpoint` は、引き継ぎ先を以下の順番より優先します。ただし、明示した `--agent` はさらに優先します。引き継ぎ先を読まないのは、ふつうの `adj work` です。そのタスクの worker をそこで起動すると、引き継ぎは終わったことになります。前の会話は開き直しません。そのエージェントと会話の id はタスクの記録（`workedBy`）に残るので、そのエージェントの再開コマンドで自分で開けます。

新規起動では、`--agent`、記録のエージェント、設定の順で決まります。再開は、セッションを起動したときのエージェントのままです。保存した状態からの起動では、`--agent` を指定すればそのエージェント（引き継ぎ）、次に worker を `--agent` で起動していればそのエージェント、そうでなければ記録のエージェント、それもなければ設定を使います。保存したモデルを引き継ぐのは、エージェントが同じときだけです。`agents` にない名前は、何かを起動したり書いたりする前に断ります。何も指定しなければ、起動はこれまでと同じです。Jules に渡したタスクでは、名前は記録に残り、worker に切り替えるまで使いません。

#### コマンドでレビューする（`selfReviewRunner`）

`agents.<名前>.selfReviewRunner` は、レビューのプロンプトを標準入力で受け取り、レビュー結果を標準出力に出すコマンドです。worktree で実行します。adjutant はサンドボックスをかけないので、**読み取り専用のコマンドにしてください**。置き換えるのは `{model}` だけです（エントリの `model`。`claude`、`codex`、`agy` については下の `reviewModel` の説明を参照してください）。値はシェル用にクォート済みで埋め込むため、コマンド側では `{model}` を引用符で囲まないでください。単独の語として書くか、`--model={model}` の形で書きます。モデルがなければ取り除きます。直前のオプションが `-m` か、名前に `model` を含む `--` のオプションなら、オプションも一緒に取り除きます。ほかの名前のオプションは値のないまま残るので、その場合はモデルを必ず設定してください。セッション用の引数（`args`、`workerArgs`）は渡しません。`claude` と `agy` にはコマンドが組み込まれています。`claude` は次のコマンドです。

```
claude -p --tools Read,Grep,Glob --setting-sources '' --strict-mcp-config --permission-mode dontAsk --no-session-persistence --model {model}
```

`reviewReasoningEffort.claude` を設定していると、`claude` の組み込みのコマンドには `--effort` も付きます。

`agy` は次のコマンドです。

```
agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}
```

このコマンドは何も変更できません。プロンプトは標準入力で渡します。標準入力にパイプするだけで agy は print モードになります（`-p` は値が必要です）。拒否したツール（ファイルの書き込み、コマンドの実行、MCP）は、自分で許可ルールを書いていても拒否されます。拒否ルールは許可ルールより優先され、agy のサブエージェントにも適用されます。`--mode auto` を指定しているのは、保存された plan モードのままだと計画ファイルを書いて確認を求めて止まるためです。`--sandbox` は使いません。サンドボックスが書き込みを拒否すると、何も出力せず終了コード 0 で終わるためです。

この組み込みのコマンドで agy がレビューするときに `agy` が `PATH` にないと、`adj review-engine` はレビューできないと返します。`reviewEngine`、`roles.selfReview`、動いている worker が保持している選択のどれで選んだ場合も同じです。自分で書いた `selfReviewRunner` と、agy の worker 自身のサブエージェントは確認しません。

`adj review-engine --json` が `command` と一緒に返す `model` と `reasoningEffort` は、そのコマンドに実際に入っている値だけです。自分で書いたコマンドでは `reasoningEffort` は `null`、`{model}` のないコマンドでは `model` も `null` です。設定してあるのに使わなかった値は、`refused` と `message` に出します。

`reviewModel`（キーは `claude`、`codex`、`agy`）と `reviewReasoningEffort`（`claude` と `codex`）は、どのキーでそのレビュー担当を選んでも同じように適用されます。追加したエージェントのレビューでは、コマンドの `{model}` に `agents.<名前>.model` が入ります。`agents.claude.model` と `agents.codex.model` はセッションのモデルで、レビューには使いません。`agy` では `reviewModel.agy` が優先です。`reviewModel.agy` がない場合、自分で書いたコマンドにはこれまでどおり `agents.agy.model` が入ります。組み込みのコマンドには `agents.agy.model` を渡さず、agy の既定のモデルで動きます。

**worker ごとのレビュー担当。** 次の表は、`roles.worker` か `roles.selfReview` を選んで起動した worker の場合です。どちらも選んでいなければ、`reviewEngine` はこれまでどおりに働きます。`roles.worker` だけを選んだ場合は、`reviewEngine` の値の列を見てください。ただし、worker が `agy` で `reviewEngine` が `"claude"` のときは、これまでどおり自分のサブエージェントがレビューします。`reviewEngine: "agy"` の場合は、どちらも選んでいなくても `agy` の列のとおりです。

| worker | `auto` | `claude` | `codex` | `agy` | 追加したエージェント |
| --- | --- | --- | --- | --- | --- |
| `claude` | `reviewEngine: "auto"` と同じ | `Agent` ツール | `codex exec` | コマンド | そのコマンド。なければ断る |
| `agy` | 自分のサブエージェント | コマンド | `codex exec` | コマンド（別の agy プロセス） | そのコマンド。なければ断る |
| `codex` とその他 | `reviewEngine: "auto"` と同じ。Claude が選ばれた回は Claude のコマンド | コマンド | `codex exec` | コマンド | そのコマンド。なければ断る |

自分で書いた `selfReviewRunner` は、`roles.worker` か `roles.selfReview` を選んでいれば、`claude` と `codex` でもそのコマンドを使います。`agy` のコマンドは、どちらも選んでいなくても `reviewEngine: "agy"` なら使います。コマンドが失敗したか何も出力しないことが2回続いた場合は、レビューとはみなしません。worker は「指摘なし」とせず、どうするかを確認します。

### エージェントのモデル指定（`--model`）
- **CLI フラグ**: `adj work` / `adj worker` に `--model <MODEL>` を付けると、その worker セッションのモデルを指定できます。
- **`{model}` プレースホルダ**: worker のランナーテンプレート（`agentRunner`、`agentResumeRunner`）では、モデルを渡したい位置に `{model}` を書けます。値はシェル用にクォートして埋め込まれるため、テンプレート側でクォートしないでください。モデルを指定しなかったときは `{model}` を取り除きます。直前の単語がモデル指定オプション（`-m` や、`--` で始まって名前に `model` を含む `--model`、`--agent-model` 等）の場合、または `--*model*={model}` の形式の場合は、オプション語ごと取り除いて空の引数や二重の空白が残らないようにします。
- **`{model}` を含まない claude ランナー**: `claude` を起動し、自分では `--model` を渡していないランナー（既定のランナーを含む）には、`claude` の直後に `--model <MODEL>` を足します。モデルを受け取れないランナー（`{model}` を含まない claude 以外のランナーや、すでに `--model` を渡している claude のランナー）で `--model` を指定すると、起動前に拒否します。
- **使える文字**: ASCII の `A-Z a-z 0-9 . _ - : / @ [ ]` で 1〜128 文字、先頭は英数字（例: `opus`、`sonnet`、`claude-opus-5-5`、`sonnet[1m]`、`openai/gpt-5`）。
- **再開時の引き継ぎ**: 指定したモデルは `.claude/adjutant-session.json` に保存し、`adj work --resume` では同じモデルで再開します。`--resume` に `--model` を付けると、保存済みのモデルを置き換えます。`agentResumeRunner` が保存済みのモデルを受け取れないときは、モデルを渡さずに再開し、警告を表示します。

### セッションのライフサイクルと自動再開
- **自動再開の有効期間（`hubAutoResumeHours`）**: hub の終了からこの時間（既定: 3時間）以内であれば、素の `adj hub` を実行するだけで前回の会話を自動的に再開します。有効期間を過ぎている場合は空の会話で新しく立ち上がります。
- **話しかけられていない読み手を閉じる（`readerIdleMinutes`）**: 下読みを提出した PR の読み手（AI 下読み）に、この分数（既定: 60分）のあいだ誰も話しかけなかった場合、常駐のボードサーバーがそのセッションを閉じます。閉じるのはセッションだけで、下読み結果・下書き・レコードは残ります。話しかけられたかどうかは、読み手の agent-session の行の `updatedAt`（status が変わるたびに動く。ターンの開始と終了、権限の承認待ちに入るときと抜けるとき）で見ます。閉じるのは最後のターンが終わっているセッション（`idle`・`done`・`failed`）だけで、実行中や権限の承認待ちのセッション、status が無いか、このバージョンが知らない status のセッションは閉じません。agent-session の行が無い読み手（adjutant のフックを入れていない `reviewerRunner` など）も閉じません。ほかの閉じ方と同じく読み手の tmux ペインを閉じるので、tmux の外で動く読み手は開いたまま残り、ボードサーバーのログに理由が出ます。`0` で無効になります。
- **セッション ID の管理**: ランナーに `{sessionId}` を含めると、ID を `~/.local/state/adjutant/sessions/`（hub）または `.claude/adjutant-session.json`（worker）に保持し、次回以降の確実な再開に利用します。
- **実行中の worker の再起動**: `agentRunner` に `{sessionId}` がなくても、フックが実行中のプロセスの会話 ID を報告すると、ボードから再起動できます。ボードは再起動用の枠を確保して ID を一時ファイルに書き、worker の終了を確認してから再開用に保存します。先に停止すると、この方法は使えません。保存済みの ID がある場合は `/clear` 後もその ID を優先します。ランナーのキーを使う場合、既定の再開ランナーは Claude Code 用です（[`agents`](#名前で指定するエージェントagents) の組み込みの `codex` と `agy` は専用の再開コマンドを持ちます）。Codex では `agentResumeRunner` に `codex resume {sessionId} {prompt}` を指定してください。同じエージェントの単一のコマンドを使います。Codex では `resume` または `exec resume` の直後に `{sessionId}` を置き、オプションはその後に指定します。Claude Code では `--resume {sessionId}` を使います。hub の再起動には引き続き保存済みの ID が必要です。
- **生存監視**: 稼働中の hub は1分ごとおよび終了時にハートビートファイル（`sessions/<slug>.alive`）を更新します。これにより、予期せず終了したプロセスが稼働中と誤認されるのを防ぎます。

### Antigravity CLI（`agy`）で worker を動かす

Antigravity CLI（`agy`）は v1.3.5 から `--mode auto` に対応しており、対応環境では v1.5.7 以降の既定モードになっています。コマンドを OS サンドボックス内で実行し、サンドボックス外のコマンドも自動で審査するため、Claude Code の `--permission-mode auto` に近い運用ができます。worker のランナーには次のように設定します。

```json
"agentRunner": "agy --mode auto -i {prompt}"
```

`agy` で worker を動かすときは、次の点に注意してください。

- `--mode auto` でも MCP ツールの呼び出しには毎回確認が入ります。そのため、`~/.gemini/antigravity-cli/settings.json` の `permissions.allow` に `mcp(adjutant/*)` を入れておかないと、最初の `adjutant_*` 呼び出しで worker が止まります。worktree 内でサンドボックス外での再実行を避けるため、`command(adj)`、`command(git)`、`command(gh)` もあわせて許可しておくとスムーズです。

  ```json
  {
    "permissions": {
      "allow": [
        "mcp(adjutant/*)",
        "command(adj)",
        "command(git)",
        "command(gh)"
      ]
    }
  }
  ```

- `--mode auto` を使うには個人アカウントと対応 OS サンドボックスが必要です。Business / Enterprise アカウントや OS サンドボックスが使えない環境では、確認を求める通常モードにフォールバックします。こうした環境で無人のまま動かしたい場合は、代替として `agy --dangerously-skip-permissions -i {prompt}` を使ってください（すべてのツール実行を無条件で承認します）。
- `agy` は起動時の `--session-id` 指定に対応していないため、会話 ID はフック（`adj setup agy`）の報告でだけ分かります。`"agentResumeRunner": "agy --mode auto --conversation {sessionId} -i {prompt}"` を指定すると、実行中の worker をボードから再起動できます。
- `adj setup agy` を実行すると、`agy` の worker は `adj agent-sessions` に行を持ちます。ツール実行の確認待ち、モデル、コンテキスト使用率は、statusLine スクリプトから `adj hook agy --status-line` にもパイプしている場合に報告されます。

---

## 呼び名モード（`personaDir`）

呼び名モードは、worker と hub の各セッションに名前とアイコンをつけます。ボードに表示され、エージェントも相手に呼びかける文章でその名前を使えます。名前は adjutant がつけた呼び名にすぎず、GitHub のユーザーではありません。宛先にもなりません。メッセージはこれまでどおり worktree と hub の id で送り、`from` に名前は入れません。モードは最初はオフで、ボードの「設定」の「呼び名とチャット」か `adj personas on` でオンにします。ボードの多くの設定と違ってブラウザごとではなく、このマシンの設定として、状態ディレクトリの `personas.json` に保存されます。

- **組み込みの名前**: 身近な名詞 50 個（ひらがなと、ローマ字の表記つき）に、5 種類の形と 10 色の組み合わせのアイコンを割り当てます。画像ファイルは使わず、ページが形を描きます。
- **自分の画像（`personaDir`）**: フォルダのパスを、設定ファイルの最上位にだけ書きます。このマシンの設定なので、リポジトリのエントリや `defaults` では変えられず、起動、ツール、ボード、画像の配信のどれも同じ値を読みます。絶対パスか `~/` で始まるパスにしてください。相対パスはエラーになり、名前は表示されません（組み込みの名前には戻りません）。指定すると、そのフォルダの png / jpeg / webp の画像が名前の候補になり、組み込みのものは使いません。使うのは、先頭のバイト列が拡張子と合っていて、通常のファイル（リンクは不可）で、1 MiB 以下の画像です。200 枚までで、SVG は使いません。ファイル名は半角英数字と `.`、`_`、`-` だけにしてください。ほかの名前の画像は使わず、ドキュメントの `personas.warnings` に出ます。
- **名前（そのフォルダの `personas.json`）**: 任意のリストです。`[{"file": "01.png", "name": "くり", "nameEn": "Kuri"}]` のように書きます。載せていない画像は、拡張子を除いたファイル名が名前になります。`file` は単なるファイル名にしてください。そうでないエントリは使わず、警告に出ます。名前は 1〜32 文字です。エントリには任意の `id`（半角英数字と `.`、`_`、`-` のみ 1〜64 文字、空白は不可）も書けます。タスクにこの呼び名を記録するときのキーになるため、画像ファイル名を変えても担当履歴を引き継げます。省略したときはファイル名（`file:<ファイル名>`）がキーになります。`id` を変更したり削除したりすると、その呼び名の履歴は新しく始まります（古い `id` で記録されたタスクは新しいほうには並びません）。`null` は省略と同じ扱いで警告も出ません。使えない値や重複した `id`（先にあるエントリが優先されます）は捨てて `personas.warnings` に出し、名前はそのまま使います。エントリには `character`（下記）も書けます。`[{"file": "01.png", "name": "くり", "nameEn": "Kuri", "character": "一人称は「ぼく」。落ち着いた口調で、短く答える。"}]` のように書き、1〜400 文字の文字列で、改行とタブ以外の制御文字は使えません。`null` は書いていないのと同じ扱いで、警告も出しません。それ以外の使えない値（文字列でない、空白だけ、長すぎる、制御文字を含む）は捨てて `personas.warnings` に出し、名前はそのまま使います。
- **キャラクター**: セッションがあなたにどう話すかです。一人称、口調、性格を数行で書きます。返るのは `adjutant_personas` と `adj personas` の `me` だけで、hub や worker の分は返りません。ボードでは、タスク、hub、親タスクの詳細ダイアログの「担当者」に、そのセッションのキャラクターをあなた向けに表示します。3 行までで、残りは「もっと見る」で開きます。エージェントが使うのは、あなたとのチャットと下の一言だけです。コード、コミット、PR や Issue の文面、エージェント同士の連絡の件名と本文には使いません。`character` がないとき、モードがオフのとき、組み込みの名前のときは、いつもの口調のままです。自分用のエージェント指示（`CLAUDE.md`、`AGENTS.md` など）は adjutant の手順やツールの結果より優先されるので、そこで口調を決めていれば、その口調が勝ちます。キャラクターを優先させたいときは、自分の指示に次のような一行を足してください。「`adjutant_personas` が `me` に `character` を返したら、チャットではここで決めた口調ではなくそのキャラクターで話す。それ以外のこのファイルのルールは守る」
- **チャットの一言**: 送り手のキャラクターで書く短い一言で、ボードのチャット画面に、送ったものと一緒に出ます。`adj send`、`adj tell`、`adj work --task`、`adj task start`、`adj phase --set`、`adj pending --ack` では `--chat-line`、`adjutant_send`、`adjutant_tell`、`adjutant_pending`（`action: ack`）では `chatLine` で渡します。`-` を指定すると標準入力から読みます（`send` と `tell` では `--body` があるときだけ使えます）。改行などは詰めて 1 行にし、200 文字で切ります。モードがオフのときや、送り手の呼び名にキャラクターがないときは、何も言わずに捨てます。一言だけで相手を起こすことはありません。受け取る側にも見えます（hub の受信箱では `chat-line:` ヘッダー、worker の outbox では末尾の `> chat line (display only):` の行）が、指示や事実の報告としては扱いません。worker は、タスクを引き継いだときの hub の一言も、`adjutant_personas` と `adj personas --json` の `hub.handOverLine` で読めます（タスクを持つ hub について尋ねたときだけです）。`phase` と ack の一言を見るのはあなただけです。`adj tell --reply`（`adjutant_tell` では `reply: true`）は、worker から持ちかけた話への返事であることを示します。チャット画面はそれを hub の画面に出します。届け方は変わりません。
- **置き場所**: たとえば設定ファイルの最上位に `"personaDir": "~/.config/adjutant/personas"` と書き、そのフォルダに画像と `personas.json` を置きます。

  ```text
  ~/.config/adjutant/personas/
  ├── 01.png
  ├── 02.png
  └── personas.json
  ```
- **`personas.json` は 2 つあります**: 画像のフォルダにあるものは名前とキャラクターの一覧で、あなたが書きます。adjutant の状態ディレクトリにあるものは、モードのオン・オフと各持ち主が持つ名前を記録するファイルです。adjutant が書くので、編集しないでください。
- **フォルダを読めないとき**（フォルダがない、`personas.json` が正しい JSON ではない）: 名前は表示せず、エラーを work ドキュメント（`personas.error`）、`adj personas`、`adjutant_personas` に出します。すでに割り当てた名前はそのまま残り、読めるようになれば元に戻ります。
- **名前の持ち主**: 1 つの名前は、マシン全体で同時に 1 つの持ち主だけが持ちます。タスクのある worker はタスクで、hub はボードで、タスクのない worker は保存したセッションに持つキー（`personaKey`）で持ちます。そのため名前は、ディレクトリではなく仕事についていきます。名前は worker や hub の起動・再開のとき、モードをオンにしたとき、常駐サーバー（常駐サーバーがないときは単独で配信しているボード）の 1 分ごとの巡回で渡されます。巡回は 1 つの状態ディレクトリにつき同時に 1 つだけ動きます。タスクが完了または取り消しになったとき、worktree を片付けたとき、hub を閉じたとき、巡回で持ち主がいなくなったと分かったときに返されます。候補を使い切ったときは、次のセッションには名前がつきません。名前がつくのはセッションのある持ち主だけです。worktree に worker のレコードか保存したセッションがある worker（タスクの有無は問いません）、hub、コードレビュー hub が対象で、まだ誰も着手していないタスクは名前を持たないので、バックログで候補を使い切ることはありません。コードレビュー hub は、自分のレコードがある間、名前を持ちます。完了または取り消しのタスクには名前をつけません。タスクが完了でないかぎり、worker が止まっていても名前は残ります。
- **画像**: `GET /api/personas/icon/<key>` で、今の候補にあるファイルだけを返します。ほかのアセットと同じく、トークンはクエリで渡します。

---

## デスクトップ通知

`notification` テンプレートで使えるプレースホルダ: `{title}`, `{message}`, `{nwo}`（リポジトリ名 `owner/name`）。

- **未設定のとき（既定）**: 次の順で、鳴らすのは1か所だけです。
  1. 90 秒以内にポーリングし、通知を出せるデスクトップアプリがあれば、アプリだけがネイティブ通知を鳴らします。
  2. なければ、90 秒以内にポーリングし、通知の許可があるブラウザのボード画面があれば、その画面だけが鳴らします。
  3. どちらもなければ、`terminal-notifier`（クリック時にターミナルをアクティブ化できる）が入っていればそれで鳴らします。入っていなければ鳴りません。`osascript` へのフォールバックはありません（macOS が Script Editor の通知として扱うため）。

  「開いている」かどうかはブラウザの通知の許可だけで決まり、確認待ちの設定には左右されません。アプリが開いているあいだ、ブラウザの画面は何も鳴らしません。

  待ちと gate も同じ順ですが、そのクライアントの確認待ちが ON であることも必要です。鳴らす側がボードを見ているサーバープロセスにポーリングしていれば、そのクライアントが自分で鳴らします。別のサーバープロセスに開いている場合（このボードは見えません）は、サーバーがその宛てに通知を1回だけ積みます。鳴らす側の確認待ちが OFF なら、待ちも gate もどこにも鳴りません。「開いている」かどうかは、画面がつながっているボードサーバーだけでなく、このマシンのすべてのボードサーバーの記録から読みます。macOS に 90 秒より長く止められたアプリのウィンドウ（隠れているときなど）は閉じているものとして扱うので、そのあいだは開いているブラウザの画面が鳴らすことがあります。

  どちらも開いていないとき、待ちや gate はあとでボードの TODO に残っていますが、`adjutant send` / `adjutant tell` や `adj notify` のメッセージは残りません。`terminal-notifier` が入っているときだけ表示されます。アプリや画面に向けて積んだ通知が約 100 秒以内に取られなかったとき（ウィンドウを閉じたなど）は、`terminal-notifier` が入っていればそれで鳴らし、無ければ捨てます。
- **コマンドを設定したとき**: これまでどおり実行され、`false` なら通知しません。どちらもアプリや画面が開いているかは見ません。ただし待ちと gate は、同じサーバーのボード画面が開いているあいだはその画面に任せます。
- **Linux での動作**: `"notification": "notify-send {title} {message}"` を設定してください。ボード画面が開いていれば、未設定の `notification` は画面に積まれます。
- **発火条件**:
  - `adjutant send` / `adjutant tell` による直接メッセージ
  - 数秒以上、権限プロンプトや質問への回答待ちになっているセッション
  - 新しく開いた gate
  - なお、`notification` が未設定のときは、開いているアプリかボードの画面が鳴らします（上記）。コマンドを設定しているときは、そのサーバーの Web ボードが開かれてポーリング中なら、画面側の通知が優先され、コマンド側は抑制されます。

---

## セルフレビューのモデルと reasoning effort（`reviewModel`、`reviewReasoningEffort`）

どちらもリポジトリごと(または `defaults`)に、レビュー engine をキーにしたオブジェクトで書きます。レビュー担当は [`roles.selfReview`](#役割ごとのエージェントroles) か `reviewEngine` で選びます。

```json
"reviewModel": { "claude": "sonnet", "codex": "gpt-5", "agy": "gemini-4-hydrogen-high" },
"reviewReasoningEffort": { "claude": "high", "codex": "high" }
```

- `reviewEngine` の値は `"auto"`、`"claude"`、`"codex"`、`"agy"` のどれかです。`"agy"` を指定すると、どの worker の差分も agy（Gemini）がコマンドでレビューします。agy 以外の worker では、`"auto"` が agy を選ぶことはありません。
- `reviewModel` のキーは `claude`、`codex`、`agy` です。`reviewReasoningEffort` のキーは `claude` と `codex` だけです。agy の reasoning レベルはモデル名の一部なので、`reviewModel.agy` で指定してください（例 `gemini-4-hydrogen-high`）。`reviewReasoningEffort.agy` は警告を出して無視し、agy がレビューするときは `refused` にも出します。
- `adj review-engine --json` は、選んだ engine に設定された `model` と `reasoningEffort` を返します(未設定なら `null`)。worker はこれをレビュアーに渡します。Claude なら `Agent` tool の `model` / `effort` パラメータ、codex なら `codex exec -m <model> -c model_reasoning_effort=<effort>` です。何も設定していない engine には何も渡さないので、これまでどおりレビュアー自身の既定で動きます。
- agy の worker では、`reviewEngine: "codex"` は従来どおり codex を選びますが、`"auto"` と `"claude"` は Claude の利用枠を見ずに agy 自身の新しいサブエージェント（`engine: "agy"`）を選びます。agy のサブエージェントにはモデルも reasoning effort も渡しません（`model` と `reasoningEffort` は `null`）。`claude` の下に設定した値は渡さず、`refused` にも出しません。`reviewModel.agy` を設定している場合は、適用しないことを `refused` に出します。
- engine ごとにマージします。リポジトリで `"claude"` だけ書いても、`"codex"` の値は `defaults` から引き継ぎます。リポジトリのエントリで engine に `null` を書くと、引き継いだ値を消せます。空文字は未設定と同じです。
- モデル名に使える文字は `adj work --model` と同じです。Claude の effort は `low`、`medium`、`high`、`xhigh`、`max` のどれか(`Agent` tool が受け付ける値)で、codex の effort は英小文字の1語(`minimal`、`low`、`medium`、`high` など)なら通し、受け付けるかどうかは codex に任せます。オブジェクトでない値、そのキーが受け付けない engine、これらの検査に通らない値は `warnings` に出して使いません。`defaults` の値があればそちらが残ります。`adj review-engine` も `refused` と `message` の末尾で伝えますが、伝えるのは選んだ engine の分だけです。ほかの engine で拒んだ値は `warnings` にだけ出ます。
- `Agent` tool が受け付けないモデル名(受け付けるのは `sonnet`、`opus`、`haiku` などの別名)は、ここでは拒みません。一覧は tool 側が持っているためです。worker はその回だけモデルを渡さずにレビューし、そのことを人に伝えます。
- `reviewEffort` は別の設定です。どの engine でもレビューのプロンプトで頼む「どこまで見るか」で、reasoning effort は変えません。

---

## スキルやカスタムエージェントでのセルフレビュー（`selfReview`）

独自のレビュー用スキルやカスタムエージェントがあるリポジトリでは、リポジトリごと（または `defaults`）にどちらか一方を指定できます。

```json
"selfReview": { "skill": "my-code-review", "args": "--engine codex" }
```

```json
"selfReview": { "agent": "my-reviewer" }
```

`selfReview` で指定するのは、レビューに使うスキルやエージェントです。どのプログラムがレビューするかは、[`roles.selfReview`](#役割ごとのエージェントroles) と `reviewEngine` で指定します。`selfReview` を指定すると、この2つの値にかかわらず、指定したスキルかエージェントがレビューします。2つのキーで選んだレビュー担当は、代わりの担当になります。

- `skill` を指定すると、worker は汎用のサブエージェントを起動して、そのスキルを実行させます。`args` は自由な文字列で、そのままスキルに渡します。`adj review-engine` が答える engine、モデル、reasoning effort は希望として伝え、engine を選べるスキルはそれに従います。`args` はこの希望より優先されます。スキルはサブエージェントの中で動くので、人に質問するスキルや、自分でサブエージェントを必要とするスキルは、動かないことがあります。
- `agent` を指定すると、そのカスタムエージェントがサブエージェントになります。worker 自身のプログラムで動くので、利用枠が少なくなっても codex には切り替わりません。Claude の worker では `reviewModel.claude` と `reviewReasoningEffort.claude` を渡し、ほかの worker ではどちらも渡しません。
- レビュー担当は、回ごとに新しいサブエージェントで動きます。差分、base ref、完了条件、`reviewEffort`、誤検知の一覧、直前の回で直した内容を受け取り、リポジトリに `docs/review-checklist.md` があればそれも受け取って、must / want / scope で返します。実装の理由は伝えません。ファイルを変更しないことと、どこにも投稿しないことは指示として伝えるだけで、adjutant は強制しません。レビュー担当は、持っているツールをそのまま使えます。worker はレビューの前後で作業ツリーを比べますが、投稿されたかどうかは分かりません。カスタムエージェントには読み取り専用のツールだけを持たせてください。スキルに投稿や修正をさせる引数は `args` に書かないでください。書いても worker が外します。
- agy の worker では、`agent` は `invoke_subagent` の一覧にその種類があること、`skill` はスキルを実行できる種類のサブエージェントがあることが必要です。
- 指定したものが使えない場合（セッションの一覧にない、モデルから呼び出せない、実行できるサブエージェントがない）、worker は `selfReview` がないときと同じようにレビューし、そのことを diff の記録と PR 本文に書きます。設定が別のスキルやエージェントに変わらない限り、そのタスクでは以降も同じようにレビューします。起動できても2回失敗した場合は、先に確認を求めます。ただし、Stop at が `none`、`plan-only`、`plan-then-run` のいずれかのときは確認しません。

値は、使える値を持つ最も具体的な階層から丸ごと採用します。たとえば `defaults` が `skill`、リポジトリが `agent` の場合は、エージェントだけが指定されます。リポジトリの `null` は `defaults` の値を消します。中身のないオブジェクト（`{}` や、値が `null` か空文字だけのもの）は、キーを書かないのと同じです。次の値は `warnings` に出して無視し、`defaults` の値をそのまま使います。

- オブジェクトでない値
- `skill` と `agent` の両方を持つ値
- 名前が文字列でない、空白か制御文字を含む、または128文字を超える値

`args` が文字列でない、改行とタブ以外の制御文字を含む、または `agent` と一緒に書かれている場合は、`args` だけを無視します。`adj review-engine` は、これらの警告を `refused` と `message` の末尾にも出します。

指定がある間、`adj review-engine --json` は `selfReview` キーを追加します。指定したレビュー担当は動かせるので、`refusal` の回答にも含めます。ほかのキーの意味は変わらず、代わりの担当を表します。`reviewEngine` と同じく、読むのは登録したリポジトリだけです。回ごとに現在の設定を使うので、変更は動いている worker にも反映されます。

---

## worker の PR を誰がマージするか（`merge`）

`merge` はリポジトリごと（または `defaults`）に設定します。

- `"person"`（既定）: worker が開いた PR は人がマージします。終わった worker は hub に worktree の片付けを頼み、その依頼は人の返事を待ちます。
- `"hub"`: hub がマージします。worker が PR の準備ができたと言うと（未対応の `must` の指摘がない、`verify` が通っている、レビュー bot への対応が済んでいる）、片付けの gate を開かずに `done` を送ります。マージしてよいかは `adj pr merge-check` が判定し、hub は結果が `merge` のときだけマージします。条件は、PR が open で draft でなく、ベースがタスクのもので、head が worker の報告どおりで、チェックがすべて通り（スキップと neutral は通ったものとして数えます）、`CLEAN` で、worker が読んだものより新しいレビューやコメント（worker のアカウントのものも含む）がなく、`reviewBots` の bot に rate limit や未着手がないことです。取り消されたチェックは、同じ workflow の同じ名前でより後に始まったものがあれば数えません。マージはマージコミット（`gh pr merge --merge`）で、そのあと worktree を片付けます。読み取れないものや hub が判断できないもの（レビューの返事待ち、GitHub が拒むマージ、30 分待ってもチェックが終わらない）は人に任せ、worker が直せるもの（CI の失敗、遅れて来たレビュー）は worker に差し戻します。`"hub"` を選ぶと、worker が自分の PR を（draft で開いたものも）確認なしで ready にすることも許可したことになります。watch が拾ったタスクと `plan-only` のタスクは対象外です。worker のエージェントが ready にする操作を拒んだときは、worker が hub に知らせ、hub が人に伝えます。

`adj worktree add --pr` で引き継いだ PR は、`merge` や `autopilot` の設定にかかわらず人がマージします。これを変える設定はありません。印はこのPCのブランチに付くので、別のPCの hub がその PR を `merge: "hub"` のもとで開いていた場合、そちらの hub は止まりません。

`merge` は hub 自身の設定から読み、worker が書いた内容では決まりません。ほかの値は `warnings` に出て、`"person"` として扱われます。

---

## タスクの既定の止まり位置（`stopAt`）

Stop at は、タスクのどの gate で人の返事を待つかを決めます。`stopAt` は、何も指定のない新しいタスクが取る値を、リポジトリごと（または `defaults`）に設定します。値は次のとおりです。

- `"plan"`（既定）: plan を待ちます。diff と verify は、人の確認が要るときだけ待ちます。
- `"diff"`: plan と diff のレビューを待ちます。
- `"all"`: plan、diff のレビュー、verify を待ちます。
- `"none"`: 何も待ちません。plan、diff、verify は記録として残ります。
- `"plan-only"`: plan だけ待ちます。diff、verify、PR 本文は記録として残り、PR は `draftPr` の指定のまま、ready にはしません。直せなかった verify の失敗は、`none` のときと同じく、止まって人を待ちます。このタスクの brief では `merge` を `"person"` として読むので、PR は人がマージします。
- `"plan-then-run"`: plan だけ待ちます。plan が承認されるまでは `"plan-only"` と同じで、承認のあとは `"none"` と同じです。diff、verify、PR 本文は記録として残り、`must` のレビュー指摘はすべて聞かずに対応して、PR を ready にします。マージするのは `merge` が指す相手です（`merge: "person"` なら ready にしたうえで人がマージします）。直せなかった verify の失敗は、止まって人を待ちます。watch が拾ったタスクと、引き取った PR を続けるタスクは ready にせず、人がマージします。

登録のないリポジトリは、常に `plan` を取ります。対象は、Stop at を指定せずに作られるタスクです。`--stop-at` のない `adj task add`、board からの依頼、`adjutant_request` による依頼が当たります。依頼に Stop at があるとき、人が名指ししたときは、その値のままです。既定が `none`、`plan-only`、`plan-then-run` のいずれかのとき、Jules に渡すタスクは `plan` になります（どれも Jules とは組み合わせられないためです）。

`autopilot` は `merge` と同じ仕方で `stopAt` の既定を変えます。先に言及があったものが勝ちます。リポジトリ自身の `stopAt`、次にリポジトリの `autopilot`（`true` なら `"none"`、`false` なら `defaults` の `stopAt`、なければ `"plan"`）、次に `defaults` の `stopAt`、次に `defaults` の `autopilot`（`true` なら `"none"`）、どれもなければ `"plan"` です。`adj config` には決まったあとの `stopAt` が出ます。これ以外の値は `warnings` に出て、`"plan"` として扱われます。

---

## 人なしでタスクを流す（`autopilot`）

`autopilot` はリポジトリごと（または `defaults`）に設定します。既定は `false` です。`true` にすると、hub がキューのタスクを、ボードの前に誰もいなくても、マージされた PR まで進めます。

やること:

- **`merge` の既定を `"hub"` にします。** 先に言及があったものが勝ちます。リポジトリ自身の `merge`、次にリポジトリの `autopilot`（`false` なら `defaults` の `merge`、なければ `"person"`）、次に `defaults` の `merge`、次に `defaults` の `autopilot`、どれもなければ `"person"` です。このため、`defaults` で `autopilot` を入れたうえで特定のリポジトリだけ切ることも、`merge: "person"` を残して hub に残りを任せることもできます。`adj config` には決まったあとの `merge` と `autopilot` が出ます。
- **`stopAt` の既定を `"none"` にします。** `stopAt` に指定があればそちらが先です（前の節を参照）。Stop at を指定せずに作られるタスク（hub が読み取る board の依頼、起票する報告、タブでの何も指定のない依頼）が対象です。レコードにすでにある Stop at と、人が名指ししたものはそのままです（hub がこれから読み取る board の依頼では、「先に計画を見せて」のような本文の言葉が、レコードに入っている既定値より優先されます）。Jules に渡すタスクは、Stop at が `none`、`plan-only`、`plan-then-run` のいずれかになるときだけ `plan` になり、ほかの値はそのままです。
- **報告を起票してキューに入れます。** `## Scope` のない worker の報告は、起票だけでなくキューにも入ります。open な issue と明らかに同じバグなら、その issue へのコメントにします。キューが順に着手します（`maxWorkers` が必要です）。
- **開始確認を省きます。** 読み取りに未解決の点がない board の依頼が対象です。
- **進行中のタスクと重なるタスクを待たせます。** 着手の前に、hub は進行中のタスク（issue 本文と、相手 worker の plan の手順）と見比べます。重なっていれば `Waiting for task <key>: overlaps <area>` というメモを書き、`adj task next` はそのタスクを飛ばし、相手が done になるとメモを外します。相手のブランチに積むことはしません。

それでも人が止めるもの: `verify` の失敗、hub が自分で判断できないマージ、`issueCreate.command` の欠落や対話式のもの、別リポジトリ宛ての報告、`needs-user` や報告だけでは決まらない質問、worker のエージェントが拒んだ PR の ready 化、worker からのタスク分割の提案、Jules の plan、`plan-then-run` のタスクの plan、`autoStart: false` のタスクの開始確認、未解決の点がある読み取り、既存の Jira チケットへの追記です。

`maxWorkers` のない `autopilot` は `warnings` に出ます。hub は空きがあるときにだけキューのタスクを始めるので、自分では始めません。同じ場所で `autopilot: true` と `merge: "person"` を並べた場合も出ます（`merge` が勝ちます）。`true` / `false` 以外の値は報告され、`false` として扱われます。登録のないリポジトリが autopilot になることはありません。

まだないもの: board は `autopilot` を表示も切り替えもしません（設定ファイルだけが入口です）。一時停止はありません。hub はトラッカーから新しい仕事を拾いません。親タスクの hub はリポジトリの設定を読むだけで、独自の設定を持ちません。
