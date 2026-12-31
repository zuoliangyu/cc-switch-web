# CC Switch Web

[中文](README.md) | [English](README_EN.md) | 日本語

## 概要

CC Switch Web は [cc-switch](https://github.com/farion1231/cc-switch) の Web ブランチ用リポジトリで、CC Switch の Web 向け実装とブランチ固有のカスタマイズを管理します。

CC Switch Web はプロバイダーのスポンサー・パートナーのタグ、バッジ、星、ハート、特別な強調表示や優先配置を行いません。保存済みプロバイダーの一覧は表示名の A–Z 順（大文字・小文字を区別しない）とし、ドラッグによる手動順位付けは提供しません。プロバイダー追加時のプリセットはログイン、ベンダー、サードパーティ、クラウド、ローカル、プラグインに分類し、各グループ内は表示名の A–Z 順、同じプロバイダーのリージョンとプランは 1 行にまとめます。フェイルオーバーキューは実際のルーティング優先順位を維持します。

アーキテクチャと位置付け:

- フロントエンド: Web
- バックエンド: ローカル Rust サービス
- アクセス方法: ブラウザで `http://localhost:xxxx` を開く
- 対象: Windows、macOS、Linux、およびデスクトップのない Linux サーバー

## 使い方

CC Switch Web はローカルで Rust サービスを起動し、Claude、Claude Desktop、Codex、Gemini、Grok Build、OpenCode、OpenClaw、Hermes、Pi、MiniMax Code などの AI コーディングツールのプロバイダー設定をブラウザから管理・ワンクリック切替できます。

Web ブランチで既に利用できる機能:

- Claude、Claude Desktop、Codex、Gemini、Grok Build、OpenCode、OpenClaw、Hermes、Pi、MiniMax Code の Provider 管理
- MiniMax Code の Provider/モデル（ネイティブ `custom_provider`）、MCP、Skills、グローバル指示（`AGENTS.md`）、読み取り専用のセッション履歴、使用量の取り込み。セッション削除は MiniMax Code 本体で行う
- Pi の Provider、Prompts、Skills、Sessions、Usage。Pi の `/login`、`auth.json`、デフォルト Provider/Model、プロキシ、フェイルオーバー、OAuth 管理は Pi 本体が所有
- Kimi Code、Antigravity、Oh My Pi、DeepSeek Harness の Provider、MCP、セッション、使用量の取り込み。Antigravity の公式アカウント切替はサーバー側のシステム資格情報ストア（macOS キーチェーン、Windows 資格情報マネージャー、Linux ではデスクトップセッションの Secret Service）に依存
- Step Code の Provider、MCP、Skills、プロンプト、セッション、使用量の取り込みと、Step Plan 公式アカウントの切替・クォータ表示
- 使わないアプリや機能は無効にできます。無効にしたアプリの設定は読み書きせず、既存のデータは残ります
- GitHub Copilot CLI の Provider、ターミナル起動、MCP、Skills、指示ファイル、セッション、使用量の取り込み。公式アカウントのカードはターミナルを開くためだけに使い、トークンは環境変数経由でのみターミナルプロセスに渡します。独自モデルのカードは「追加」すると Copilot 自身の `providers.json` に書き込まれ、Copilot から直接選べます
- セッション本文の全文検索（既定はオフ。インデックスはサーバー側の Web データディレクトリに作成）
- プライバシーフィルター（既定はオフ）：ルーティング／集約モードで、リクエスト内の個人情報と秘密情報をプレースホルダーに置き換えてから転送
- Claude、Codex、Gemini の公式サブスクリプションクォータ表示
- ChatGPT（Codex OAuth）の管理アカウントセンター、Claude プリセット、クォータ表示
- Claude → Codex ルーティングの組み込み WebSearch と Codex ルートの Alpha Search パススルー
- 環境変数競合の検出と整理入口
- `?deeplink=...` または手動入力した `ccswitch://...` による Deep Link 取り込み
- About ページから GitHub の最新リリースページを開く入口
- Provider、Settings、Skills、Sessions の各ページをワークスペース型 UI へ統一

Pi の設定所有権、同期ルール、モデル能力、UI 制約は [Pi ネイティブ契約と実装境界](docs/pi-native-contract-zh.md) および同じディレクトリの Pi 関連文書を参照してください。

### クイックスタート

#### 方法 1：ビルド済み Release

1. [GitHub Releases](https://github.com/zuoliangyu/cc-switch-web/releases/latest) を開き、お使いのシステム向けの最新ビルド済みパッケージをダウンロードします。

   | システム | ダウンロードファイル |
   | --- | --- |
   | Windows x64 | `cc-switch-web-windows-x64.zip` |
   | macOS（Intel / Apple Silicon） | `cc-switch-web-macos-universal.zip` |
   | Linux x64 | `cc-switch-web-linux-x64.tar.gz` |
   | Linux ARM64 | `cc-switch-web-linux-arm64.tar.gz` |

2. アーカイブを展開し、バイナリを含むディレクトリへ移動して、そのまま実行します。

   ```powershell
   # Windows
   .\cc-switch-web.exe
   ```

   ```bash
   # Linux/macOS
   chmod +x ./cc-switch-web
   ./cc-switch-web
   ```

   リリース版ではフロントエンド静的配信と Web API が同じポートを共有し、デフォルトの優先ポートは `8890` です。ポートが使用中・権限拒否の場合は、自動的に後続ポートを試し、実際にバインドしたポートを出力します。

3. ターミナルに表示されたアドレスをブラウザで開けば利用開始です。Docker、systemd、またはソースからのビルドについては、下記「開発」を参照してください。

   Windows と macOS のパッケージは、起動すると通知領域 / メニューバーに CC Switch のトレイアイコンを表示します。メニューにはアプリごとのプロバイダーが並び、現在のモード（直接、ルート、フェイルオーバー、集約、累加）に沿ってそのまま切り替えられ、現在のプロバイダーのクォータと対応が必要な問題も表示します。ほかに「ブラウザーで CC Switch を開く」と「終了」があります（終了すると、CC Switch が引き継いだクライアントを元に戻してからサービスを停止します。ターミナルで Ctrl+C を押したときと同じです）。Windows ではアイコンを左クリックしてもブラウザーが開きます。Windows で `cc-switch-web.exe` をダブルクリックして起動した場合はコンソールウィンドウを残さず、ログはデータディレクトリの `logs/cc-switch-web.log` に書き込みます。開いているターミナルから実行した場合は、これまでどおりターミナルにログを出力します。トレイが不要な場合は `--no-tray` を付けるか、環境変数 `CC_SWITCH_WEB_TRAY=0` を設定してください。Linux パッケージと Docker イメージにはトレイは含まれません。

4. データ保存先: ローカル Web サービスモードでは、Web データは独立したディレクトリに保存されます。

   ```text
   ~/.cc-switch-web
   ```

   ここには `settings.json`、`cc-switch.db`、バックアップ、統一 Skills ストレージなどが含まれます。初回起動時にこのディレクトリが存在せず、`~/.cc-switch/cc-switch.db` が見つかった場合は、読み取り専用で移行します。Web が移行元データベースを変更することはありません。CC Switch データベースが見つからない場合は移行をスキップし、新しい Web データを初期化します。旧 `config.json` は現在の Web ランタイムの主データ経路には含まれません。データベースは WAL モードで動作するため、サービスの実行中は隣に `cc-switch.db-wal` と `cc-switch.db-shm` の 2 ファイルがあります。データディレクトリ（Docker volume を含む）を手動でバックアップまたは移動する場合は、先にサービスまたはコンテナを停止するか、この 2 ファイルも一緒にコピーしてください。そうしないと直近の変更が失われることがあります。アプリ内のバックアップ、エクスポート、WebDAV 同期には影響しません。

#### 方法 2：Docker

```bash
docker pull ghcr.io/zuoliangyu/cc-switch-web:latest
docker run -d --name cc-switch-web \
  -p 127.0.0.1:8890:8890 \
  -v cc-switch-web-data:/data \
  --restart unless-stopped \
  ghcr.io/zuoliangyu/cc-switch-web:latest
```

[http://localhost:8890](http://localhost:8890) を開くと利用できます。Web データは `cc-switch-web-data` volume に永続化され、新しい volume では新規 Web データが初期化されます。現在の GHCR ランタイムイメージは `linux/amd64` のみ対応しているため、ARM64 では Release パッケージを使用してください。デフォルトでは、コンテナは volume 内のデータのみを管理します。CC Switch データの移行、ホスト側の CLI 設定管理、または LAN / 公開ネットワークへのデプロイについては、下記「Docker 実行」「アクセスキー」「Linux systemd サンプル」を参照してください。

## 現在のバージョン

現在のバージョンは **`3.9.0`** です。上流の v4.0.65、v4.0.66 とプロバイダー別プロキシの変更 `ccd2bb8d6` を取り込みました。91 件を Web 向けに移植し、15 件を対象外としました。

- 「使用量 → 使用量の設定 → エクスポート」から Excel レポートまたは CSV 形式のリクエストログをダウンロードできます。料金が未設定の場合はリクエスト詳細から登録できます。
- 「設定 → データ → プライバシーフィルター」でキーワードや正規表現を追加し、保存前にマスク結果を確認できます。
- アプリ画面で CLI とデスクトップ版のインストールをまとめて管理できます。「非表示のみ」では同期を継続し、「無効」では設定の読み書きと使用量の取り込みを停止します。Windows ではローカルからアクセスすると、優先ターミナルでセッションを再開できます。

**アップグレード時の注意**

- ループバック宛ての通信は直接接続します。それ以外はグローバルプロキシ、サードパーティのプロバイダー別プロキシ、システム設定の順に適用します。公式アカウントにはプロバイダー別プロキシを適用しません。
- Grok Build Desktop のアカウント、MCP、プラグインに対応しました。サードパーティのキーの書き込みと使用量の記録は既定で無効です。キーの書き込みを有効にするとリクエストはベンダーのサーバーを経由し、使用量の記録を有効にするとサービスホストの `~/.cursor/hooks.json` が変更されます。
- データベースのスキーマは v30 のままです。データベースの破損で起動できない場合は、サービスを停止し、バックアップの日時を確認してから `cc-switch-web --restore-damaged-db <バックアップファイル名>` を実行してください。

Windows と Docker での検証、および Linux x64 イメージのヘルスチェックに合格しました。ARM64 はクロスコンパイルとパッケージの確認を行い、実機では未検証です。[CHANGELOG](CHANGELOG.md) と[移行台帳](docs-dev/web-parity-post-a26b7be87-2026-12.md)を参照してください。

バージョン `3.8.0` では、アップストリーム `b0950d3d..a26b7be87`（v4.0.51–v4.0.64）の Web 移行を完了しました。443 コミットのうち 350 件を移植、6 件は Web に既存、87 件を対象外としました。Step Code アプリと WorkBuddy 国際版を追加しました。使わないアプリや機能は無効にできます。公式アカウントはそれぞれ独立したカードになります。アプリページではインストール方法を選べ、複数の場所にインストールされている場合は個別に管理できます。ローカルでページを開いているときは、Codex / Claude / Antigravity のデスクトップ版をワンクリックで再起動できます。Codex の Fast と長いコンテキストは実際の料金区分で計算され、関連する過去の費用は再計算されます。Web API にはリクエスト元のチェックを追加しました。**別のドメインやリバースプロキシ経由でアクセスし、アクセスキーを設定していない環境では、アップグレード後に `CC_SWITCH_WEB_ACCESS_KEY` または `CC_SWITCH_WEB_ALLOWED_ORIGINS` の設定が必要です**。データベーススキーマは v30 に上がります（起動時に自動移行）。処置と検証は[移行台帳](docs-dev/web-parity-post-b0950d3d-2026-12.md)、すべての変更とアップグレード時の注意は [CHANGELOG](CHANGELOG.md) を参照してください。

バージョン `3.7.0` では、Windows と macOS のパッケージのシステムトレイに、アップストリームのトレイの残りの機能（アプリごとのプロバイダー切り替え、クォータ表示、問題の通知、サードパーティ製トレイホストへの対応）を追加しました（3.6.0 から：ブラウザーで開く、終了時はサービスを正常に停止、Windows でダブルクリック起動してもコンソールウィンドウを残さない）。Linux パッケージと Docker イメージは変わりません。設計は[トレイ設計](docs-dev/web-tray-design-2026-12.md)を参照してください。バージョン `3.5.0` では、アップストリーム `5eeac32c..b0950d3d`（v4.0.45–v4.0.50）の Web 移行を完了しました。200 コミットのうち 146 件を移植、6 件を部分移植（トレイ部分または意図的な Web との差異）、2 件は Web に既存、46 件を対象外（トレイ、ウィンドウ、WebKitGTK、アップストリームの README / マニュアル / CI、トラッキング用短縮リンクなど）としました。Qoder CLI アプリ（国際版 / 中国版）を追加しました。Antigravity は `config.json` の Enterprise Gateway でプロバイダーを切り替えるようになり、ルートモードと集約モード、Gemini 4 の思考レベルとプリセットを追加し、アカウント追加はブラウザーで認可を完了できます（`acp --login`）。初回チュートリアルを追加し、Skills ページはフラットなタブになり、WebDAV 同期はクライアント側暗号化を選べ、残りのアプリも設定ディレクトリをカスタマイズできます。データベーススキーマは v29 に上がります（起動時に自動移行）。検証：Windows でフロントエンド 3987 件、Rust 4823 件が成功、Linux（Docker 厳格モード）でフロントエンド 3987 件、Rust 4899 件が成功、リリースイメージのスモークテストも成功、コンパイル警告 0 件。処置と検証は[移行台帳](docs-dev/web-parity-post-5eeac32c-2026-12.md)、すべての変更とアップグレード時の注意は [CHANGELOG](CHANGELOG.md) を参照してください。

前バージョン `3.2.0` では、アップストリーム `a3eafa40..5e9812e0`（v4.0.26–v4.0.28 以降）の Web 移行を完了しました。108 コミットのうち 80 件を移植、4 件を部分移植、24 件を対象外としました。GitHub Copilot CLI、セッション全文検索、サーバーイベント通知を追加し、データベースは schema v23 になりました。処置と検証は[移行台帳](docs-dev/web-parity-post-a3eafa40-2026-11.md)を参照してください。

それ以前のバージョン `3.1.0` では、アップストリーム `a189980f..a3eafa40`（v4.0.1–v4.0.25）の Web 移行を完了しました。758 コミットのうち 560 件を移植または適応、17 件を部分移植、181 件を対象外としました（3.2.0 で基盤を補った後、563 / 15 / 180 に再判定）。Kimi Code、Antigravity、Oh My Pi、DeepSeek Harness を追加し、Web のテーマを保ったまま UI をアップストリームの最終レイアウトに揃え、使用量画面に通貨換算と為替レートの自動取得、全体フィルター、成功率・速度・初回トークン時間、サイドバーの今日の数値を加えました。処置と検証は[移行台帳](docs-dev/web-parity-post-a189980f-2026-11.md)を参照してください。

それ以前のバージョン `3.0.0` はメジャーアップデートで、主要フィールドの設定書き込みと競合解決、直結／ルーティング／集約モード、グローバルナビゲーションとアカウント管理、構造化セッション閲覧、使用量分析、リソース管理を導入し、アップストリーム `f8788719..a189980f`（v4.0.0）の適用可能な変更の Web 移行を完了しました。195 コミットのうち 176 件を移植または Web 向けに適応し、19 件はデスクトップ、リリース、文書レイアウト、Web 固有の制約により対象外です。処置と検証の記録は[移行台帳](docs-dev/web-parity-post-f8788719-2026-10.md)を参照してください。

`3.0.0` のアップグレード時の変更点：旧共通設定スニペットの合成や全体の書き戻しは行いません。新規リクエストには料金倍率を適用せず、過去の金額の計算基準を保持します。プロバイダーとプリセットは名前の A–Z 順に統一し、手動の並べ替えと商業上の関係を示すマークを削除しました。フェイルオーバーの実行優先順位は維持します。

Windows での検証：フロントエンドは 1385 件成功、既存のスキップ 2 件。Rust は 2480 件成功、既存の無視 5 件。TypeScript と Rust の全ターゲット検査に成功し、Rust のコンパイル警告は 0 件です。今回、リリースビルド、Docker、Linux/macOS のコンパイル、実アカウントでの結合検証は実施していません。

グローバルサイドバーから MCP、Skills、プロンプト、統一プロバイダー、セッション、使用量、アカウント、アプリ、設定を開けます。展開時も本文の幅は変わらず、モバイルではドロワーを使用します。アカウント画面は Copilot、ChatGPT、xAI のアカウント、使用枠、参照元をまとめ、削除前に影響するプロバイダーを表示します。管理 ChatGPT のモデルを直接取得できます。Copilot Enterprise ドメインのログインは未対応です。Hermes は 2 つのメモリーファイルの下書きを個別に保持します。操作と API は[グローバルページとリソース管理](docs/web-global-resources-guide-zh.md)（中国語）を参照してください。

Claude Code、Codex、Gemini、Grok Build は主要フィールド書き込みと三者間競合の編集に対応します。切替時は全体設定を保持し、全体設定の編集は保存時に反映します。旧共通スニペットの合成や live 全体の書き戻しは行いません。Codex は設定、ログイン一時保管、モデルカタログ、アカウントマーカーを同時に確定します。Gemini は OAuth ファイルを変更せず 2 ファイルを同時保存し、Grok は書き込み記録に基づいて旧モデルテーブルを削除します。Claude Desktop は独立した profile のゲートウェイ項目のみを更新します。状態と初回書き込みバックアップは Web データディレクトリ（既定 `~/.cc-switch-web`）に置きます。JSON の初回書き込みは空白やエスケープを正規化する場合があります。TOML/dotenv は未変更部分の書式とコメントを保持します。

ブラウザーは直結、ルーティング、Claude/Codex 集約に対応します。直結の選択とプロキシの既定は独立しています。正常終了時はクライアントを直結に戻し、起動時は保存したモードを復元します。Codex 公式ルートはセッション履歴の区分を維持し、圧縮要約の再利用、回数制限付き状態再試行、カタログ更新に対応します。Gemini の切替後は再起動を案内します。[ルーティングガイド](docs/claude-codex-routing-guide-zh.md)（中国語）を参照してください。

使用量画面はヒートマップ、20 行ページ分割、正確/推定出力速度、最終スキャン時刻を表示します。使用枠は残量、リセットのカウントダウン、更新結果を表示し、ChatGPT は保存されたリセット回数と期限にも対応します。新規リクエストには料金倍率を適用せず、過去の請求基準を保持します。models.dev の料金同期は既定で有効ですが、保存済みの無効設定を維持します。

MCP エディターは構造化項目、秘密情報のマスク、複数サーバーの貼り付けに対応します。MCP/Skills の一括切替は絞り込み結果だけに作用し、元に戻せます。再同期はアプリごとの結果を表示します。Skills はリポジトリの失敗と ZIP のスキップ理由を表示し、自動/シンボリックリンク/コピーを区別して、大規模リストを仮想化します。プロンプトは他のアプリへ独立した無効状態の項目としてコピーできます。

アプリ画面は 9 種の CLI のインストール/更新、インストール元の競合確認、ページ移動をまたぐ処理状態を管理します。操作対象はサービスホストです。セッションは 9 ソースの構造化ターン、ツール、差分、必要時に読む画像/出力、全文検索、Markdown ダウンロード、Token/料金集計に対応します。ブラウザーに表示するパスはサービスホストのパスです。

88API、Tu-zi、Command Code などのプリセットと GPT-6.1 Sol 料金を同期しました。MiniMax Code は識別子指定と重複拒否に対応し、Pi は構造化モデル編集と能力補完を提供します。モデル情報は API アドレスでプリセットと models.dev を照合し、空欄のみ補完します。OpenCode JSONC 編集はコメントと未知項目を保持し、外部変更を検出します。

このリポジトリでは `0.1.0` を Web ブランチの初回リリース基準として扱います。以前に引き継がれていた過去のリリース履歴は削除しており、より古い履歴はアップストリーム側を参照してください。

## アップストリームとの関係

- アップストリームプロジェクト: [cc-switch](https://github.com/farion1231/cc-switch)
- 現在の Web リポジトリ: [zuoliangyu/cc-switch-web](https://github.com/zuoliangyu/cc-switch-web)
- 作者: 左岚（[Bilibili](https://space.bilibili.com/27619688)）
- このリポジトリは CC Switch の Web ブランチ方向に焦点を当てています
- 元の CC Switch プロジェクトやアップストリームのリリース情報を確認したい場合は、上流リポジトリを直接参照してください
- プロジェクトの位置付けや外部向け説明が変わった場合は、このリポジトリ内の各言語版 README を同期して更新してください

## 開発

### コマンド早見表

| 用途 | コマンド |
| --- | --- |
| 対話メニュー（以下の主要コマンドをまとめたもの） | `.\menu.ps1` / `./menu.sh` |
| ローカル開発（`w`） | `pnpm dev` |
| Docker フォアグラウンド開発（`d`） | `pnpm dev -- d` |
| ローカル release ビルド（`w`） | `pnpm build` |
| Docker イメージビルド（`d`） | `pnpm build -- d` |
| プロジェクトチェック | `.\scripts\check.ps1` |
| ローカル CI チェック | `.\scripts\ci-check.ps1` |
| Windows 上で成果物を出力 | `.\scripts\package-artifacts.ps1` |
| Docker 全量検証（チェック/テスト + Linux パッケージ + イメージスモーク） | `pnpm verify:docker` |

スクリプト入口の方針:

- `scripts/*.mjs` は `pnpm` と CI から直接使うクロスプラットフォームの主ロジック
- `scripts/*.ps1` は PowerShell 向けの Windows ローカル入口ラッパー
- `scripts/lib/process.mjs` と `scripts/lib/entry.ps1` は Node / PowerShell 側の共通実行処理をまとめ、重複実装を避けるための共有レイヤー
- ルートの `menu.ps1` / `menu.sh` は主要コマンドを番号付きメニューで提供し、番号を渡して直接実行することもできます（例：`./menu.sh 8`）
- `pnpm verify:docker` はソースをコンテナにコピーし（ホストディレクトリはマウントしない）、CI と同じ Rust 1.96 / Node 20 で、厳格モード（警告はエラー扱い）により `pnpm check`、`vite build`、vitest、`cargo check`（Linux ネイティブ + Windows クロスチェック）、`cargo test` を順に実行し、続いて Linux x64/arm64 パッケージングとイメージの `/api/health` スモークチェックを行います。`verify`、`package`、`smoke` のみの実行も可能です

### ローカル開発

1. 依存関係をインストールします。

   ```bash
   pnpm install --frozen-lockfile
   ```

   バックエンドのビルドとチェックには Rust `1.96+` が必要です。

2. 開発モードを起動します。

   ```bash
   pnpm dev
   ```

   明示的な書き方:

   ```bash
   pnpm dev -- w
   ```

   Windows では次も使えます。

   ```powershell
   .\scripts\dev.ps1 w
   ```

   ポートを明示したい場合は次のように実行できます。

   ```bash
   pnpm dev -- --frontend-port 3300 --backend-port 8890
   pnpm dev -- w -f 3300 -b 8890 --host 127.0.0.1
   ```

   Windows:

   ```powershell
   .\scripts\dev.ps1 w -f 3300 -b 8890
   ```

3. [http://localhost:3000](http://localhost:3000) を開きます。フロントエンドはローカル Rust サービス `http://127.0.0.1:8890` に接続します。
   ローカル開発ではバックエンドポートではなくフロントエンド開発 URL を開いてください。`pnpm dev` はバックエンドの静的フロントエンド配信をデフォルトで無効化し、希望ポートが使えない場合は利用可能なポートへ自動的に繰り上げ、その結果を Vite 側にも反映します。

4. `pnpm dev` ではローカルのリクエストデバッグログがデフォルトで有効になります。
   - ブラウザの DevTools にフロントエンドのリクエスト/レスポンスログが出ます
   - Rust サービスのターミナルに Web API の method/path/status/所要時間が出ます
   - 必要に応じて `VITE_RUNTIME_DEBUG_REQUESTS=0|1` と `CC_SWITCH_WEB_DEBUG_API=0|1` で上書きできます

### ソースから Release バイナリをビルド

1. フロントエンドを埋め込んだ release バイナリをビルドします。

   ```bash
   pnpm build
   ```

   明示的な書き方:

   ```bash
   pnpm build -- w
   ```

   Windows では次も使えます。

   ```powershell
   .\scripts\build.ps1 w
   ```

2. 出力先:

   - Windows: `backend\target\release\cc-switch-web.exe`
   - Linux/macOS: `backend/target/release/cc-switch-web`

3. 対応するバイナリを直接実行し、ターミナルに表示された最終アドレスを開きます。リリース版ではフロントエンド静的配信と Web API が同じサービスポートを共有します。デフォルトの優先ポートは `8890` です。

   ```bash
   ./backend/target/release/cc-switch-web --backend-port 8890
   ```

   Windows:

   ```powershell
   .\backend\target\release\cc-switch-web.exe -b 8890
   ```

   希望ポートが使用中・OS により除外・権限拒否されている場合は、自動的に後続ポートを試し、実際にバインドしたポートを出力します。

4. ローカル Web サービスモードでは、CC Switch Web 自身のデータは独立したディレクトリに保存されます。

   ```text
   ~/.cc-switch-web
   ```

   ここには `settings.json`、`cc-switch.db`、バックアップ、統一 Skills ストレージなどが保存されます。初回起動時にこのディレクトリが存在しない場合、`~/.cc-switch` から読み取り専用で移行します。「設定 → データ」から手動で再移行する場合も、先に Web データをバックアップします。Web が CC Switch の移行元データベースを変更することはありません。旧 `config.json` は現在の Web ランタイムの主データ経路には含まれません。データベースは WAL モードで動作するため、サービスの実行中は隣に `cc-switch.db-wal` と `cc-switch.db-shm` の 2 ファイルがあります。データディレクトリ（Docker volume を含む）を手動でバックアップまたは移動する場合は、先にサービスまたはコンテナを停止するか、この 2 ファイルも一緒にコピーしてください。そうしないと直近の変更が失われることがあります。アプリ内のバックアップ、エクスポート、WebDAV 同期には影響しません。

### アクセスキー（任意）

`CC_SWITCH_WEB_ACCESS_KEY` を設定すると Web API を保護できます。キーは 16 文字以上が必要です。未設定または空の場合は、従来どおり認証なしで動作します。

```bash
CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' ./backend/target/release/cc-switch-web
```

PowerShell:

```powershell
$env:CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key'; .\backend\target\release\cc-switch-web.exe
```

認証後、ブラウザは現在のタブの `sessionStorage` にのみキーを保存します。LAN またはインターネットへ公開する場合も HTTPS リバースプロキシを使用してください。アクセスキーは認証を提供しますが、通信自体は暗号化しません。

アクセスキーを設定していない場合、サーバーは CC Switch 自身のページとコマンドラインツールからのリクエストだけを受け付けます。開いている他の Web ページから API を呼び出すことはできません。`localhost`、IP アドレス、ドットを含まないホスト名、または `.local`、`.lan`、`.internal`、`.home.arpa` で終わるドメインでアクセスする場合、設定は不要です。それ以外のドメイン（リバースプロキシ経由など）でアクセスする場合は、アクセスキーを設定するか、アドレスを `CC_SWITCH_WEB_ALLOWED_ORIGINS` に指定してください。複数ある場合は半角カンマで区切ります。

```bash
CC_SWITCH_WEB_ALLOWED_ORIGINS='https://cc.example.com' ./backend/target/release/cc-switch-web
```

フロントエンドのページと API のアドレスが異なる場合は、アクセスキーの有無にかかわらず、ページのアドレスをこの変数に指定してください。

### Docker 実行

リリースワークフローは `linux/amd64` ランタイムイメージを GitHub Container Registry へ公開します。

```bash
docker pull ghcr.io/zuoliangyu/cc-switch-web:latest
docker run -d --name cc-switch-web \
  -p 8890:8890 \
  -e CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' \
  -v cc-switch-web-data:/data \
  ghcr.io/zuoliangyu/cc-switch-web:latest
```

バージョン tag では対応する `vX.Y.Z`、`X.Y.Z`、`X.Y` のイメージタグも公開します。Registry のランタイムイメージは現在 `linux/amd64` のみです。arm64 は後述の単体静的バイナリパッケージを利用してください。

1. Docker イメージをビルドします。

   ```bash
   pnpm build -- d
   ```

   Windows では次も使えます。

   ```powershell
   .\scripts\build.ps1 d
   ```

2. Docker 構成をフォアグラウンドで起動します。

   ```bash
   pnpm dev -- d
   ```

   Windows では次も使えます。

   ```powershell
   .\scripts\dev.ps1 d
   ```

   公開ポートを変更したい場合:

   ```bash
   CC_SWITCH_WEB_PORT=8895 pnpm dev -- d
   ```

   PowerShell:

   ```powershell
   $env:CC_SWITCH_WEB_PORT=8895; .\scripts\dev.ps1 d
   ```

3. イメージビルド後にバックグラウンド実行へ切り替えたい場合は、Docker を直接使います。

   ```bash
   docker compose up -d
   docker compose logs -f
   docker compose down
   ```

   Compose でアクセスキーを有効にする場合:

   ```bash
   CC_SWITCH_WEB_ACCESS_KEY='replace-with-a-long-random-key' docker compose up -d
   ```

4. [http://localhost:8890](http://localhost:8890) または指定したポートを開きます。コンテナ内でもフロントエンドと API は同じポートを共有します。Docker モードでは、公開ポートの対応を固定するために `CC_SWITCH_WEB_PORT_SCAN_COUNT=1` をデフォルトにしています。永続データは `cc-switch-web-data` volume に保存されます。「プラグイン」ページは各アプリの公式 CLI を通じてプラグインを管理するため、CLI は CC Switch Web サービスを実行するマシンにインストールされている必要があります。公式イメージにはこれらの CLI が含まれていないため、コンテナ運用ではプラグインページに「未インストール」と表示されます。必要な場合は CLI を入れた独自イメージを作成するか、Release パッケージをホスト上で直接実行してください。

5. コンテナ内のサービスからホスト側の CLI 設定ディレクトリを直接管理したい場合は、まずサンプルファイルをコピーします。

   ```bash
   cp docker-compose.host.example.yml docker-compose.host.yml
   ```

   その後、実際の環境に合わせてパスを調整し、次を実行します。

   ```bash
   docker compose -f docker-compose.yml -f docker-compose.host.yml up -d
   ```

   このサンプルは主に Linux サーバー向けで、`$HOME` 配下の `.claude`、`.codex`、`.gemini`、`.config/opencode`、`.config/openclaw` を前提にしています。CC Switch データの自動移行または手動移行を有効にするには、`${HOME}/.cc-switch:/data/.cc-switch:ro` のコメントを解除してください。移行元はコンテナ内でも読み取り専用です。

### Docker 内で Linux 配布パッケージを出力

ホスト環境を汚さずに Linux 向け配布パッケージを作りたい場合は、Docker Buildx を直接使います。

```bash
docker buildx build --target package-linux-tar --output type=local,dest=release/docker-linux .
```

出力される圧縮ファイル:

```text
release/docker-linux/cc-switch-web-linux-x64.tar.gz
```

未圧縮ディレクトリを直接出力したい場合:

```bash
docker buildx build --target package-linux-dir --output type=local,dest=release/docker-linux .
```

出力先:

```text
release/docker-linux/cc-switch-web-linux-x64/
```

内容は単一実行ファイル `cc-switch-web` のみです。展開後はそのバイナリを直接実行してください。

#### ARM / 組み込みボード

64 ビット ARM ボード（aarch64 / arm64。64 ビット OS の Raspberry Pi 3/4/5、
RK35xx、各種 Allwinner ボードなど）向けには、専用の `Dockerfile.arm64` を使います
（`messense/rust-musl-cross` が amd64 ホスト上でクロスコンパイルするため QEMU を使わず、
数分で完了し、binfmt も不要です）。`--platform` は指定しないでください。

```bash
docker buildx build -f Dockerfile.arm64 --target package-linux-tar   --output type=local,dest=release/docker-linux .
# -> release/docker-linux/cc-switch-web-linux-arm64.tar.gz
```

`v*` タグで起動する Web Package リリースワークフローは、
`linux-x64` と `linux-arm64` の 2 つの `tar.gz` を自動で生成します。

> 32 ビット armv7 は現在提供していません。直接依存の `rquickjs-sys` が
> `armv7-unknown-linux-musleabihf` 向けの FFI バインディングを同梱しておらず、
> クロスコンパイルには追加の bindgen/libclang 環境が必要で、リリース対象に含めていません。

現在の Linux 配布バイナリはすべて静的リンク（musl）版です。x64 は
`x86_64-unknown-linux-musl`、arm64 は `aarch64-unknown-linux-musl` で、
ホスト側ランタイムライブラリの差異による問題を受けにくくしています。

### Windows で成果物をまとめて出力

Windows 上で Rust と Docker / Buildx が利用できる場合は、次を実行してください。

```powershell
.\scripts\package-artifacts.ps1
```

Windows 上で静的なプロジェクトチェックだけを行いたい場合は、次を使ってください。

```powershell
.\scripts\check.ps1
```

これは既存の Node スクリプト検証、TypeScript チェック、Rust チェックだけを実行し、Docker build は行いません。

Windows 上で CI 相当の完全なチェックフローを再現したい場合は、次を使ってください。

```powershell
.\scripts\ci-check.ps1
```

静的チェックの後に、CI と同じ Docker smoke check、つまり `docker build` + コンテナ起動 + `GET /api/health` 確認まで実行します。`8890` が使用中なら次のように変更できます。

```powershell
.\scripts\ci-check.ps1 -DockerSmokePort 8895
```

npm script で静的チェックだけを行いたい場合は、引き続き次を使えます。

```powershell
pnpm check
```

Windows の成果物出力スクリプトは、release 相当のローカル成果物を一括で生成するようになりました。

- Windows 実行ファイル: `release\local-artifacts\windows\cc-switch-web.exe`
- Linux 配布パッケージ: `release\local-artifacts\linux\cc-switch-web-linux-x64.tar.gz`
- Docker イメージアーカイブ: `release\local-artifacts\docker\cc-switch-web-docker-image.tar.gz`

内容:

- Windows 成果物はローカルの `cargo build --locked --release` から生成
- Linux 成果物は Docker Buildx の `package-linux-tar` stage から生成
- Docker イメージアーカイブは次で取り込めます。

```powershell
docker load -i .\release\local-artifacts\docker\cc-switch-web-docker-image.tar.gz
```

### Linux systemd サンプル

デスクトップのない Linux サーバーで常駐させたい場合は、リポジトリ内の次のサンプルを使ってください。

`deploy/systemd/cc-switch-web.service.example`

推奨手順:

1. Linux 上で `pnpm build` を実行してバイナリを作成するか、パッケージ済みの Linux バイナリを `/opt/cc-switch-web` に配置します。

2. サービスファイルをシステムディレクトリへコピーします。

   ```bash
   sudo cp deploy/systemd/cc-switch-web.service.example /etc/systemd/system/cc-switch-web.service
   ```

3. 実際の環境に合わせて次の項目を修正します。
   - `User`
   - `Group`
   - `WorkingDirectory`
   - `HOME`
   - `ExecStart`

4. 再読み込みして起動します。

   ```bash
   sudo systemctl daemon-reload
   sudo systemctl enable --now cc-switch-web
   ```

5. 状態とログを確認します。

   ```bash
   sudo systemctl status cc-switch-web
   sudo journalctl -u cc-switch-web -f
   ```
