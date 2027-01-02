[English](configuration.md) | 日本語

# 設定とランタイム詳細

コメント付きの完全な JSON スキーマは [`config.example.json`](../config.example.json) を参照してください。内部仕様の詳細は、次の各ドキュメントにあります。

- [agents](internals/agents.md)
- [personas](internals/personas.md)
- [session handover](internals/session-handover.md)
- [task records](internals/task-records.md)

---

## 設定ファイルの配置と優先順位

設定ファイルのパスは `~/.config/adjutant/config.json` です（`$XDG_CONFIG_HOME` と `$ADJUTANT_CONFIG` を参照します）。

優先順位は高い順に次のとおりです。

1. リポジトリ固有エントリ（`repos["owner/name"]`）
2. 既定リポジトリ設定（`defaults`）
3. `config.json` 最上位のキー
4. 組み込み既定値

不明なキーや不正な値があってもエラーで停止せず、`adjutant config` に警告を出して安全にフォールバックします。

---

## コマンドテンプレートとプレースホルダ

`config.json` のコマンドオプションはすべてテンプレートです。プレースホルダは**すでにシェルクォート済み**で展開されるため、テンプレート側で引用符を付けないでください。

テンプレートの記述例を示します。

```jsonc
"terminal": {
  "spawn": "my-terminal --title {title} -- {command}"
}
```

### 長いコマンドラインの退避（ステージング）

展開後のコマンドラインが 900 バイトを超えると、途中欠落を防ぐため `TMPDIR`（または OS の一時ディレクトリ）に `adjutant-spawn-*.sh` を書き出し、`sh <スクリプト>` を実行します。ドライランでは退避しません。

---

## 環境変数

主な環境変数は次のとおりです。

- `ADJUTANT_CONFIG`: 別設定ファイルのパス（`adj hub --tab` と `adj work` が開くタブへ自動転送）
- `ADJUTANT_STATE_DIR`: 状態ディレクトリ（既定: `~/.local/state/adjutant`）。相対パスはメインチェックアウト基準で解決
- `ADJUTANT_HUB`: hub セッションの識別子。worker の報告を正しい hub に届けるために使う

---

## ターミナルバックエンド

使用するターミナルバックエンドの選択と移行手順を説明します。

### 1. 既定: 組み込み tmux バックエンド

`terminal.preset` が未設定または `"tmux"` のときに使われます（不明な値は `adj config` で警告し tmux に戻ります）。tmux が未インストールだと `adj work`、`adj hub --tab`、ボードからの hub 起動がエラーになります。`terminal.spawn` テンプレートはプリセットより優先されます。

- worker をデタッチウィンドウ（`tmux new-window -d`）で起動し、3 秒間監視します（即終了したら枠を解放）。
- PID、TTY、プロセス親子関係からペインを特定します。
- wake 前に `tmux capture-pane` で画面を確認し、質問・メニュー・入力中を検出したら入力を控えてデスクトップ通知を出します。
- フォーカス/終了は `adj focus`（`select-window` / `select-pane`）/ `adj close`（`kill-window`）、直接操作は `adj tmux`（`pane`、`spawn`、`wake`、`focus`、`close`）を使います。
- 接続は `tmux attach -t adjutant`（iTerm2 制御モードは `tmux -CC attach -t adjutant`）です。
- 環境変数 `$ADJUTANT_TMUX_SESSION`（既定 `"adjutant"`）と `$ADJUTANT_TMUX_SOCKET`（`tmux -L <socket>`）で上書きできます。
- tmux 外で素の `adj hub` を実行するとボードからターミナルを開けません。`adj hub --tab` を使ってください。

### 2. iTerm2（`terminal.preset: "iterm2"`、macOS）

AppleScript でタブ作成、タイトル設定、入力送信を行います（`{pid}` / `{tty}` は `ttys004` などの OS 識別子）。macOS 以外では `adj config` が警告を出します。

### iTerm2 既定からの移行

以前の iTerm2 既定動作を維持したい場合は、次の設定を追加します。

```json
{ "terminal": { "preset": "iterm2" } }
```

`terminal.spawn` だけを設定している場合も、フォーカス・終了・wake は tmux を使うようになったため、iTerm2 のままにするには `"preset": "iterm2"` を足してください。実行中セッションは起動時のバックエンドを維持します。アップグレード後は `adj server restart` で常駐サーバーを新バイナリへ切り替えてください。

---

## ランナーテンプレートとセッション再開

各エージェントの起動コマンド、登録、役割割り当て、モデル指定を説明します。

### 各種ランナー

主なランナーテンプレートは次のとおりです。

- `agentRunner`: `claude --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `hubRunner`: `claude -n {name} --session-id {sessionId} --permission-mode auto {settings} {prompt}`
- `reviewerRunner`: サンドボックス化された PR 読み手（AI 下読み）。`--setting-sources '' --strict-mcp-config --permission-mode dontAsk` で動き、資料取得と `./read-through.json` 回収はサンドボックス外で行います（詳細は [read-through pipeline](internals/pr-review-read-through.md) を参照）。
- `agentResumeRunner` / `hubResumeRunner`: `--resume` でのセッション再開に使います。

### 名前で指定するエージェント（`agents`）

`agents` はコーディングエージェントを名前で登録するレジストリです（`claude`、`codex`、`agy` は組み込み）。マージ規則、引用規則、チェックの詳細は [agents internals](internals/agents.md) を参照してください。

`agents` の設定例を示します。

```json
"agents": {
  "claude":  { "model": "opus", "workerArgs": ["--append-system-prompt", "Keep planning here."] },
  "myagent": { "runner": "myagent run {sessionId} {args} {prompt}", "resumeRunner": "myagent resume {sessionId} {args} {prompt}" }
}
```

各フィールドの意味を次の表に示します。

| フィールド | 意味 |
| --- | --- |
| `runner` | worker 起動コマンド（追加エージェントで唯一の必須フィールド） |
| `resumeRunner` | worker 再開コマンド（`{sessionId}` が必要） |
| `hubRunner`、`hubResumeRunner` | hub 用（`hubRunner` がないと hub になれません） |
| `selfReviewRunner` | 読み取り専用の差分レビューコマンド（`claude` と `agy` は組み込み） |
| `model` | worker / hub 共通の既定モデル（`--model` と保存済みモデルが優先） |
| `args`、`workerArgs`、`hubArgs` | 追加引数の配列。要素ごとにシェルクォート（`[]` で継承クリア、`null` でフィールド・エージェント削除）。Claude 以外のテンプレートには `{args}` が必要（Claude は省略時に `claude` 直後へ挿入） |

`codex` と `agy` の組み込みコマンドは次のとおりです。

- `codex`: `codex {args} --no-daemon --model {model} --approve-for-me {prompt}` / `codex resume {sessionId} {args} --no-daemon --model {model} --approve-for-me {prompt}`
- `agy`: `agy --mode auto --model {model} {args} -i {prompt}` / `agy --mode auto --conversation {sessionId} --model {model} {args} -i {prompt}`

注意点は次のとおりです。

- 名前は英小文字・数字・`_`・`-` の 1〜32 文字（先頭は英数字）。`auto`、`generic`、`claude-code`、`antigravity` は予約語です。`//` 始まりはコメント扱いです。
- `roles` やボードで役割未選択のとき、`agentRunner`/`agentResumeRunner` を書くと worker 側、`hubRunner`/`hubResumeRunner` を書くと hub 側で `agents` が無効になります。
- 再開可否は 3 パターンです。保存 ID から再開可能（`claude` や `{sessionId}` をもつ追加エージェント）、実行中のみ再起動可能（`codex`/`agy` worker）、再開不可（`codex`/`agy` hub、再開コマンドや `{sessionId}` のない追加エージェント）。
- `adj work`、`adj hub`、`adj server status [--json]` は、コマンド欠如・ログイン・フック・MCP サーバー・`agy` の `mcp(adjutant/*)` 権限不足を警告しますが起動は拒否しません。
- `adj config` でマージ後の内容を確認できます（`capabilities` は算出値で設定不可）。

### 役割ごとのエージェント（`roles`）

最上位、`defaults`、リポジトリごとに役割別のエージェントを指定できます。

`roles` の設定例を示します。

```json
"roles": { "hub": "claude", "worker": "codex", "selfReview": "claude" }
```

各役割に指定できる値を示します。

| 役割 | 指定できる値 |
| --- | --- |
| `hub` | `hubRunner` をもつ `agents` の名前 |
| `worker` | `agents` の任意の名前 |
| `selfReview` | `auto`、`claude`、`codex`、`agy`、または `selfReviewRunner` をもつエージェント |

優先順位は役割ごとに次の順で決まります。

1. ボードの設定（`config.json` 隣の `<設定ファイル stem>.roles.json` に保存。例: `config.roles.json`。`config.json` は変更しない）
2. リポジトリの `roles.<役割>`、なければ従来のキー（`hubRunner`、`agentRunner`、`reviewEngine`）
3. `defaults`（同じ順序）
4. 最上位（同じ順序。`reviewEngine` は最上位では読まない）
5. 既定: hub/worker は `claude`、セルフレビューは `auto`

- 空文字は未指定と同じです。`null` はその役割の継承を切り、従来のキーへ戻します。
- 未登録名、`hubRunner`/`selfReviewRunner` 欠如、読めない `.roles.json` は警告を出して新規起動を拒否します。
- 実行中セッションは起動時の `roles` を維持します。再開は常に元のエージェントで開きます。
- 1 回限りの hub エージェント指定には `adj hub --agent <名前>`（またはボードの「別のエージェントに引き継ぐ…」）を使います。`--without-note` は即時停止です。

#### タスク1件だけ別のエージェントにする

設定を変えずにタスク 1 件だけ別の登録済みエージェントで動かせます。

- `adj task add --agent <名前>` / `adj task update --id <id> --agent <名前>`（`''` で解除）、またはボードの「依頼する」フォーム
- `adj work --agent <名前>`（1 回限り。タスク記録には書かない）
- 作業途中の切り替え: ボードの「別のエージェントに引き継ぐ…」または `adj work --worktree <wt> --from-checkpoint --agent <名前>`（タスク記録を更新）

新規起動の優先順位は `--agent` > タスク記録 > 設定、チェックポイント再開は明示 `--agent` > 前回の `--agent` > タスク記録 > 設定です。未登録名は副作用の前に拒否します。

#### コマンドでレビューする（`selfReviewRunner`）

`agents.<名前>.selfReviewRunner` は標準入力からプロンプトを読み、標準出力にレビュー結果を返す読み取り専用コマンドです（adjutant はサンドボックス化しません）。置換されるのは `{model}` だけです（クォート済みのため引用符不要）。`args`/`workerArgs` は渡されません。

- 組み込み `claude`: `claude -p --tools Read,Grep,Glob --setting-sources '' --strict-mcp-config --permission-mode dontAsk --no-session-persistence --model {model}`（`reviewReasoningEffort.claude` があれば `--effort` を付与）
- 組み込み `agy`: `agy --mode auto --disable-slash-commands --settings '{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)"]}}' --model {model}`（プロンプトは標準入力）

worker とレビュー指定の組み合わせを次の表に示します。

この表は `roles.worker` または `roles.selfReview` を指定している場合の動作です（両方未指定で `reviewEngine: "claude"` のみの場合、`agy` worker ではコマンドではなく自身のサブエージェントを使います）。

| Worker | `auto` | `claude` | `codex` | `agy` | 追加エージェント |
| --- | --- | --- | --- | --- | --- |
| `claude` | `reviewEngine: "auto"` と同じ | `Agent` ツール | `codex exec` | コマンド | そのコマンド（なければ拒否） |
| `agy` | 自身のサブエージェント | コマンド | `codex exec` | 別プロセスの `agy` コマンド | そのコマンド（なければ拒否） |
| `codex` / その他 | `reviewEngine: "auto"` と同じ（Claude 選択時はコマンド） | コマンド | `codex exec` | コマンド | そのコマンド（なければ拒否） |

コマンドが 2 回連続で失敗または空出力の場合は「指摘なし」とみなさず、確認を求めます。

### エージェントのモデル指定（`--model`）

モデル指定の挙動は次のとおりです。

- `adj work --model <MODEL>` または `adj worker --model <MODEL>` で指定できます。
- テンプレート内の `{model}` はシェルクォートされます。未指定時は `{model}` と直前の `-m` または `--*model*`（あるいは `--*model*={model}`）ごと削除します。
- `{model}` も `--model` もない `claude` ランナーには `claude` 直後へ `--model <MODEL>` を挿入します。それ以外の `{model}` なしランナーは明示 `--model` を拒否します。
- 使用可能な文字は `A-Z a-z 0-9 . _ - : / @ [ ]` の 1〜128 文字（先頭は英数字。例: `opus`、`sonnet`、`claude-opus-5-5`、`sonnet[1m]`、`openai/gpt-5`）です。
- `.claude/adjutant-session.json` に保存され、`--resume` 時に再利用します（明示 `--model` で上書き可能）。

### セッションのライフサイクルと自動再開

ライフサイクル関連の主な設定は次のとおりです。

- `hubAutoResumeHours`（既定: `3`）は、素の `adj hub` が前回セッションを自動再開する期間（時間）です。
- `readerIdleMinutes`（既定: `60`、`0` で無効）は、提出済みで最終ターン終了（`idle`/`done`/`failed`）から指定分経過した PR 読み手の tmux ペインを閉じます。下読み・下書き・記録は残ります。
- セッション ID は `~/.local/state/adjutant/sessions/`（hub）または `.claude/adjutant-session.json`（worker）に保存します。
- `{sessionId}` をもたない実行中 worker でも、フックから会話 ID が届いていればボードから再起動できます（先に停止すると使えません）。
- 稼働中 hub は `sessions/<slug>.alive` を 1 分ごととパイプ終了時に更新します。

### Antigravity CLI（`agy`）で worker を動かす

`agy` は `--mode auto` に対応しています（v1.3.5 以降、v1.5.7 以降は対応環境で既定）。設定例を示します。

```json
"agentRunner": "agy --mode auto -i {prompt}"
```

運用上の注意点は次のとおりです。

- `~/.gemini/antigravity-cli/settings.json` の `permissions.allow` に `mcp(adjutant/*)`（必要に応じて `command(adj)`、`command(git)`、`command(gh)` も）を追加すると、MCP 呼び出しで停止しません。
- Business / Enterprise アカウントや OS サンドボックス非対応環境で無人実行したい場合は、`agy --dangerously-skip-permissions -i {prompt}` を使います。
- 会話 ID の把握とボード表示のため、`adj setup agy` を実行してください。ツール確認・モデル・コンテキスト使用量は statusLine スクリプトから `adj hook agy --status-line` へ流すと表示されます。

---

## 呼び名モード（`personaDir`）

worker と hub に表示用の名前とアイコンを付ける機能です（既定はオン。ボード設定または `adj personas off` でオフにできます）。名前はラベルであり、GitHub ユーザーや宛先ではありません。内部仕様と検証規則は [personas internals](internals/personas.md) を参照してください。

- 組み込みプールは、ひらがな名詞 50 種と「5 形状 × 10 色」のアイコンです。
- `personaDir`（設定ファイル最上位のみ。絶対パスまたは `~/`）を指定すると、組み込みの代わりにフォルダ内の `png`/`jpeg`/`webp` 画像を使います（1 枚 1 MiB まで、最大 200 枚、SVG 不可、ASCII ファイル名）。

`personaDir` のフォルダ構成例を示します（例: `"personaDir": "~/.config/adjutant/personas"`）。

```text
~/.config/adjutant/personas/
├── 01.png
├── 02.png
└── personas.json
```

- 画像フォルダの `personas.json` は任意で、`[{"file": "01.png", "id": "kuri", "name": "くり", "nameEn": "Kuri", "character": "Calm and short."}]` の形式で名前（1〜32 文字）、履歴用の `id`（1〜64 文字の ASCII）、話し方の `character`（1〜400 文字）を設定できます。状態ディレクトリにある adjutant 用の `personas.json` は編集しないでください。
- `character` は `adjutant_personas` / `adj personas` の `me` にだけ返り、チャット対話だけに適用します（コード・コミット・PR・Issue には持ち込みません）。`CLAUDE.md` / `AGENTS.md` で口調を固定している場合はそちらが優先されます。
- 短い表示行は `--chat-line`（MCP は `chatLine`）で `send`、`tell`、`work --task`、`task start`、`phase --set`、`pending --ack` に付けられます（最大 200 文字）。`adj tell --reply`（`reply: true`）は hub 側チャンネルに返信を留めます。

---

## デスクトップ通知

テンプレートのプレースホルダは `{title}`、`{message}`、`{nwo}` です。

- 未設定（既定）のときは、次の順で 1 チャンネルだけ鳴らします。
  1. macOS ネイティブアプリ（90 秒以内にポーリング済みで通知許可あり）
  2. 開いているブラウザのボードタブ（90 秒以内にポーリング済みで通知許可あり）
  3. インストール済みの `terminal-notifier`（`osascript` フォールバックはなし）
- 待ちや Gate の通知には「確認待ち」設定もオンである必要があります。約 100 秒以内に回収されなかったキュー通知は `terminal-notifier` へフォールバックするか破棄されます。
- カスタムコマンドまたは `false` を指定するとその設定が優先されます。Linux では `"notification": "notify-send {title} {message}"` のように設定します。
- 通知トリガーは、`adjutant send` / `tell`、数秒以上続く許可確認・質問、新しく開いた Gate です。

---

## セルフレビューのモデルと reasoning effort（`reviewModel`、`reviewReasoningEffort`）

リポジトリごとまたは `defaults` に、エンジン別のオブジェクトで設定します（エンジン単位でマージ、`null` で継承解除、空文字は未指定と同じ）。

設定例を示します。

```json
"reviewModel": { "claude": "sonnet", "codex": "gpt-5", "agy": "gemini-4-hydrogen-high" },
"reviewReasoningEffort": { "claude": "high", "codex": "high" }
```

- `reviewEngine` は `"auto"`、`"claude"`、`"codex"`、`"agy"` を受け付けます。`"auto"` は `agy` 以外の worker に `agy` を選びません。
- `reviewReasoningEffort` は `claude`（`low`/`medium`/`high`/`xhigh`/`max`）と `codex`（任意の英小文字語。例: `minimal`、`low`、`medium`、`high`）だけです。`agy` の推論強度は `reviewModel.agy` のモデル名に含めます。
- Claude では `Agent` ツールの `model`/`effort`、codex では `codex exec -m <model> -c model_reasoning_effort=<effort>` として渡ります。
- `agents.claude.model` と `agents.codex.model` はセッション用モデルであり、レビューには渡りません。`agy` では `reviewModel.agy` が優先され、未指定時はカスタムの `selfReviewRunner` なら `agents.agy.model` を使い、組み込みの `agy` コマンドは `{model}` を指定せず agy の既定モデルで動きます。追加エージェントは `agents.<名前>.model` を `{model}` に使います。
- `agy` worker では `"auto"` と `"claude"` のどちらも `agy` サブエージェントを使います（`model`/`effort` は渡りません）。
- `reviewEffort` は別設定で、レビュープロンプトで求める丁寧さを表します。

---

## スキルやカスタムエージェントでのセルフレビュー（`selfReview`）

リポジトリごとまたは `defaults` に、独自のレビュースキルまたはカスタムエージェントを 1 つ指定できます（もっとも具体的な階層の値を丸ごと採用、`null` で解除）。

レビュースキルを指定する例を示します。

```json
"selfReview": { "skill": "my-code-review", "args": "--engine codex" }
```

カスタムエージェントを指定する例を示します。

```json
"selfReview": { "agent": "my-reviewer" }
```

- `roles.selfReview` や `reviewEngine` より優先され、それらは利用できない場合のフォールバックになります。
- 各ラウンドで新しいサブエージェントに差分、ベース ref、受け入れ条件、`reviewEffort`、誤検知リスト、前回修正内容、および `docs/review-checklist.md`（あれば）を渡します。
- adjutant はサンドボックス化しないため、カスタムエージェントには読み取り専用ツール（投稿する場合はそのためのツールを含む）を与え、`args` にはファイル修正・コミット・プッシュを行う引数を入れないでください。投稿するかどうか・投稿先・タイミングはスキルやエージェント自身に任せます。
- 登録済みリポジトリのみ対象で、毎ラウンド現在の設定を読みます。

---

## worker の PR を誰がマージするか（`merge`）

リポジトリごとまたは `defaults` で設定します。

- `"person"`（既定）: 人がマージします。完了した worker は Gate で片付けを依頼します。
- `"hub"`: worker が `done` を送ると、`adj pr merge-check` がオープン・非ドラフト・正しいベース・報告済み head・チェック通過・`CLEAN`・未読のレビュー/コメントなし・`reviewBots` 完了を確認します。`merge` 判定のとき hub が `gh pr merge --merge` でマージし worktree を削除します。判断できない場合は人に戻します。また、picked-up と `plan-only` を除き、worker は確認なしで PR を ready にできます（picked-up には[見張りごとの設定](board.ja.md#5-見張りviewwatch)があります）。

`adj worktree add --pr` で引き取った PR は常に人がマージします。不正な値は警告を出して `"person"` として扱います。

---

## タスクの既定の止まり位置（`stopAt`）

Stop at を指定せずに作られた新規タスクの既定値を設定します（リポジトリごとまたは `defaults`。未登録リポジトリは常に `"plan"`）。

| 値 | 人の確認を待つもの |
| --- | --- |
| `"plan"`（既定） | 計画のみ待つ。差分・検証はチェックで必要なときだけ待つ |
| `"diff"` | 計画と差分レビューを待つ |
| `"all"` | 計画・差分レビュー・検証をすべて待つ |
| `"none"` | 何も待たない（計画・差分・検証は記録として残す） |
| `"plan-only"` | 計画のみ待つ。PR は `draftPr` のまま人がマージする |
| `"plan-then-run"` | 計画のみ待つ。承認後は `"none"` と同じように進む（引き取った PR は ready にせず人がマージ。watch が拾ったタスクも、見張りの「作業が終わったらドラフトを外す」がオンのときだけ ready にし、マージは人） |

修正できない `verify` の失敗は常に人で止まります。Jules へ渡すタスクは、既定が `"none"` / `"plan-only"` / `"plan-then-run"` のとき `"plan"` になります。

---

## 人なしでタスクを流す（`autopilot`）

リポジトリごとまたは `defaults` で設定します（既定は `false`。未登録リポジトリでは無効）。

`true` のときの動作は次のとおりです。

- `merge` を `"hub"`、`stopAt` を `"none"` に設定します。それぞれの優先順位は、リポジトリ固有の値 → リポジトリの `autopilot`（`true` は `"hub"` / `"none"`、`false` は `defaults` へフォールバック）→ `defaults` の値 → `defaults` の `autopilot`（`true` は `"hub"` / `"none"`）→ `"person"` / `"plan"` の順です。
- `## Scope` のないバグ報告を起票してキューに入れます（自動着手には `maxWorkers` が必要です）。
- 未解決の質問がないボード依頼の着手確認を省略します。
- 進行中のタスクと重なるタスクを保留します（`Waiting for task <key>: overlaps <area>`）。

それでも人で止まるものは、失敗した `verify`、hub が判断できないマージ、未設定や対話式の `issueCreate.command`、別リポジトリの報告、`needs-user` や未解決の質問、`gh pr ready` の拒否、タスク分割の提案、Jules の計画、`plan-then-run` の計画、`autoStart: false`、既存 Jira チケットの編集です。

`maxWorkers` なしの `autopilot: true` と、`merge: "person"` と並んだ `autopilot: true` は警告に出ます。ボード上にはまだ表示・切り替え UI がないため、`config.json` で設定します。
