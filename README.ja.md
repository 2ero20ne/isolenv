# isolenv

**並列で動かしても衝突しない開発環境マネージャ。**

タスクごとに独立したポート / env / DB / Redis / Docker Compose プロジェクトを
払い出します。**人・AI coding agent・CI が同じプロジェクトを同時に動かしても、
ポートも DB も `.env.local` も取り合いになりません。**

```bash
isolenv up issue-123    # 1 タスク = 1 環境
isolenv up issue-456    # 別タスクには別ポート / 別 DB / 別 compose project が自動で割り当たる
```

> English: [README.md](README.md)

---

## こういう問題を解決します

- 複数の dev server が同じ `3000` 番ポートを取り合う
- `.env.local` を消し忘れて staging / production DB に接続してしまう
- 並列で migration を流したら seed が混ざった
- `docker compose down -v` を直打ちして他人作業中の volume を消した
- AI agent が複数 git worktree で同時に動くとポート衝突する
- frontend と backend をホスト起動した時 `PORT=3000` が衝突する

---

## インストール

### crates.io から

```bash
cargo install isolenv
```

### ビルド済みバイナリ

[GitHub Releases](https://github.com/2ero20ne/isolenv/releases) から自分の
プラットフォーム向けアーカイブをダウンロードし、`isolenv` バイナリを
`PATH` 上に配置してください。

| プラットフォーム | アセット |
|---|---|
| macOS (Apple Silicon) | `isolenv-aarch64-apple-darwin.tar.gz` |
| macOS (Intel) | `isolenv-x86_64-apple-darwin.tar.gz` |
| Linux (x86_64) | `isolenv-x86_64-unknown-linux-gnu.tar.gz` |
| Linux (aarch64) | `isolenv-aarch64-unknown-linux-gnu.tar.gz` |
| Windows (x86_64) | `isolenv-x86_64-pc-windows-msvc.zip` |

```bash
# macOS / Linux の例（target triple は置き換えてください）
curl -L https://github.com/2ero20ne/isolenv/releases/latest/download/isolenv-aarch64-apple-darwin.tar.gz | tar xz
sudo mv isolenv /usr/local/bin/
```

### mise

[mise](https://mise.jdx.dev) からはどちらのバックエンドでもインストールできます:

```bash
# crates.io からビルド
mise use -g "cargo:isolenv"

# あるいは GitHub Releases のビルド済みバイナリを ubi 経由で取得
mise use -g "ubi:2ero20ne/isolenv"
```

### Nix

このリポジトリには flake が無いので、Rust toolchain の shell で
`cargo install` するのが一番手軽です:

```bash
nix-shell -p cargo rustc --run 'cargo install isolenv'
```

### ソースからビルド

```bash
git clone https://github.com/2ero20ne/isolenv
cd isolenv
cargo install --path .
```

---

## 30秒で試す

```bash
mkdir my-app && cd my-app
isolenv init                  # isolenv.yaml と docker-compose.isolenv.yml を生成
isolenv up issue-1            # 環境を払い出す（ポート確保・env生成・compose up）
isolenv status                # 状態を確認
isolenv exec issue-1 dev      # 設定済みコマンドを env 注入付きで実行
isolenv clean issue-1 --yes   # 後片付け（volume も含めて消す）
```

これで `.isolenv/issue-1/.env` に `FRONTEND_PORT` や `DATABASE_URL` が入っていて、
プロジェクトのコマンド (`pnpm dev` 等) は `isolenv exec issue-1 ...` 経由で
**そのタスク専用のポート・DB** に向かって走ります。

---

## 典型的なワークフロー

### 1. 同じレポを 2タスクで並列開発する

```bash
isolenv up issue-123     # → FRONTEND_PORT=3100, DB_PORT=33300, compose project = ..._issue_123
isolenv up issue-456     # → FRONTEND_PORT=3101, DB_PORT=33301, compose project = ..._issue_456

isolenv exec issue-123 dev:frontend   # PORT=3100 で起動
isolenv exec issue-456 dev:frontend   # PORT=3101 で別ターミナルから同時起動できる
```

ポートも compose project も **別個に割り当たる** ので、2つの環境が完全に並走します。
もちろん 3つ以上でも同じです。

### 2. AI coding agent と組み合わせる

`isolenv init --agents` で `AGENTS.md` と `CLAUDE.md` を追加生成すると、
**「docker compose を直接叩くな」「`.env.local` を作るな」「ポートは env file
から取れ」** といったルールが自動で書かれます。Claude Code / Codex / Cursor
等は project root のこれらを読むので、agent が事故りにくくなります。

```bash
isolenv init --agents              # 新規プロジェクトの場合
isolenv print-agents >> AGENTS.md  # 既存 AGENTS.md に追記する場合
```

既存ファイルは **絶対に上書きしません**。merge は利用者が手動で行います。

### 3. Docker を使わずに使う（CI、軽量ツール向け）

`isolenv.yaml` から `compose:` 行を消すだけ。ポート割当て / env 注入 /
state 管理だけが動き、`docker compose` は一切呼ばれません。

```yaml
version: 1
project: my-tool
env:
  output: .isolenv/{task}/.env
services:
  app:
    ports:
      APP_PORT:
        range: [3100, 3999]
```

```bash
isolenv up issue-1            # docker は起動しない
isolenv exec issue-1 ...      # ホストでそのまま実行
```

### 4. コンテナ内でコマンドを実行

`commands.<name>.container: <service>` を付けると、そのコマンドは
`docker compose exec <service> ...` 経由でコンテナ内で走ります。
compose-app 構成で migration を叩く時に便利です。

```yaml
commands:
  migrate:
    container: backend
    run: pnpm prisma migrate dev
```

```bash
isolenv exec issue-1 migrate    # コンテナ内で migrate
```

---

## 設定リファレンス: `isolenv.yaml`

```yaml
version: 1
project: my-project
compose:
  file: docker-compose.isolenv.yml    # 省略すると Docker を一切使わない
env:
  output: .isolenv/{task}/.env
  inherit: [PATH, HOME, SHELL, LANG]  # ホスト env からこの allowlist だけ引き継ぐ
services:
  app:
    ports:
      APP_PORT:
        range: [3100, 3999]           # この範囲から空きを自動選択
    env:
      APP_URL: "http://localhost:${APP_PORT}"
  mysql:
    ports:
      DB_PORT:
        range: [33300, 33999]
    env:
      DATABASE_URL: "mysql://root:password@127.0.0.1:${DB_PORT}/app"
    wait:
      tcp: "127.0.0.1:${DB_PORT}"     # `up` 時にこのポートが開くまで待つ
      timeoutSeconds: 30
commands:
  test: pnpm test
  dev:server:
    run: pnpm dev:server
    env:
      PORT: "${APP_PORT}"             # このコマンド実行時だけ PORT を注入
  migrate:
    container: app                    # docker compose exec app ... 経由
    run: pnpm prisma migrate dev
  dev:                                # 並列実行
    parallel: [dev:server, dev:worker]
guards:
  forbidEnvFiles:
    - .env.local                      # これらのファイルがあれば exec/run をブロック
    - .env.production
  forbidHostPatterns:
    - rds.amazonaws.com               # 生成 env にこの文字列があれば up をブロック
    - production
```

### サービスの readiness 待ち（wait）

`services.<name>.wait` で `up` が完了する前に readiness probe を走らせられます:

```yaml
wait:
  tcp: "127.0.0.1:${DB_PORT}"        # TCP が開いたら ready
  # または
  http: "http://localhost:${PORT}/health"  # HTTP/1.x が返れば ready
  timeoutSeconds: 30                  # default 60
```

`tcp` と `http` は排他。`https://` は非対応。500ms 間隔でポーリングします。

### 変数補間

`${VAR}` でポート変数や他の env を参照できます。再帰的に解決され、
未定義 / 循環参照は明示的にエラーになります。

### 生成される env file の中身

`.isolenv/<task>/.env` には常に以下が入ります:

- `ISOLENV_TASK` / `ISOLENV_PROJECT` / `ISOLENV_COMPOSE_PROJECT`
- 全ポート変数 (`FRONTEND_PORT=3100`、`DB_PORT=33300`、…)
- `services.*.env` の各エントリ（補間済み）

`PORT` はグローバルには **絶対に書かれません** （frontend と backend を同時に
ホスト起動しても衝突しないように）。コマンドごとに `commands.<name>.env` で
注入してください。

---

## CLI リファレンス

| コマンド | 目的 |
|---|---|
| `isolenv init [--agents]` | 設定ファイル雛形を生成。`--agents` で AGENTS.md / CLAUDE.md も。既存ファイルは上書きしない。 |
| `isolenv up <task> [--no-start]` | ports割当 / env 生成 / compose 起動。`--no-start` で compose を skip。 |
| `isolenv down <task>` | compose を停止（volume は残す）。 |
| `isolenv clean <task> --yes` | 停止 + volume + state を削除。 |
| `isolenv clean --all --yes` | このプロジェクトの全タスクを掃除。 |
| `isolenv exec <task> <name> [-- extra args]` | `commands` のコマンドをタスク env で実行。 |
| `isolenv run <task> -- <command...>` | 任意コマンドをタスク env で実行。 |
| `isolenv list-commands` | コマンド一覧と実行先 (host / container / parallel) を表示。 |
| `isolenv print-env <task> [--export]` | env file を stdout に出力（`--export` で `eval` 用 prefix 付き）。 |
| `isolenv print-agents` | AGENTS.md / CLAUDE.md スニペットを stdout に出力。 |
| `isolenv status` | 全タスクの状態。 |
| `isolenv doctor` | 設定 / Docker / guards を診断。 |

---

## 安全装置

isolenv は **隔離が破れる構成を検出したらコマンドを止めます**:

- `guards.forbidEnvFiles`: `.env.local` などのファイルが存在すると
  `exec` / `run` をブロック（フレームワークが勝手に読んで本番DBに繋ぐ事故防止）
- `guards.forbidHostPatterns`: 生成 env の値に `rds.amazonaws.com` /
  `production` などの文字列が含まれていると `up` をブロック
- compose は **必ず** `COMPOSE_PROJECT_NAME` 付きで実行され、
  `clean` も明示プロジェクト名なしには `down -v` を実行しません。
  **プロジェクト名なしで volume を消す経路は存在しません。**
- ports割当ては OS-level file lock で保護されているので、`isolenv up` を
  並列で叩いても同じポートが2タスクに割り当たることはありません。
- `up` が compose ステップで失敗してもポートはリークせず、
  `isolenv clean <task> --yes` で安全に回収できます。

`isolenv doctor` は `env.inherit` に `DATABASE_URL`、`AWS_*`、`KUBECONFIG`
など隔離を破りそうな変数が混じっていると warn を出します。

---

## ファイル配置

```
.
├── isolenv.yaml                  # 設定
├── docker-compose.isolenv.yml    # isolenv が叩く compose ファイル
├── AGENTS.md / CLAUDE.md         # `init --agents` で生成（任意）
└── .isolenv/
    ├── lock.json                 # 全タスクのポート予約（手で編集しない）
    └── <task-id>/
        ├── .env                  # タスク env
        └── state.json            # タスク状態
```

`AGENTS.md` と `CLAUDE.md` は `init --agents` で **同じ内容で両方生成** されます
（Claude Code は `CLAUDE.md`、Codex / Cursor 等は `AGENTS.md` を読むため）。
片方しか使わなければ、もう片方は削除して構いません。

---

## ライセンス

MIT OR Apache-2.0
