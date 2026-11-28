# mdxl

**Excel のように使えて、中身はぜんぶ Markdown** の表計算ソフトです。

- 表は GFM の表で、セルには `=SUM(B2:B4)` などの Excel 形式の数式を書けます。F2 でセルを編集でき、Enter や Tab で選択範囲を移動できます。
- 列幅・結合・罫線・表示形式・ページ設定は、表の直後の `<!-- mdxl ... -->` コメントに記録。どの Markdown ビューアでも普通に読めます。
- 図形・グラフは Mermaid、画像は `image/` に配置。
- 長い文書は改ページ記号 `+++`、またはディレクトリ + `1.md`, `2.md`, … に分割。
- Excel (xlsx)・PDF・標準 Markdown と相互変換。日本特有の「Excel 方眼紙」も崩さないことを目標にしています。
- Rust 製。Windows・macOS・Linux で動くネイティブエディタと CLI、ブラウザ用エディタを用意しています。

```markdown
# 売上

| 品目 | 単価 | 数量 | 金額 |
|:--|--:|--:|--:|
| りんご | 120 | 3 | `=B2*C2` |
| みかん | 80 | 10 | `=B3*C3` |
| 合計 | | | `=SUM(D2:D3)` |

<!-- mdxl
cols: A=120 B:D=80
A1:D1 { bold; color: #FFFFFF; fill: #1F4E78 }
B2:D4 { format: "#,##0" }
-->
```

## 使い始める

OS に合うアーカイブを展開して使います。[リリースと配布ファイル](https://github.com/hjosugi/mdxl/releases)

| 環境 | 起動方法 |
|---|---|
| Windows x86_64 | `mdxl-app.exe` がエディタ、`mdxl.exe` が CLI です。エディタは Microsoft Edge WebView2 Runtime を使用します。 |
| macOS（Apple Silicon / Intel） | Mac の CPU に合う ZIP を展開し、`mdxl.app` を開きます。同じディレクトリの `mdxl` が CLI です。配布用アプリにはアドホック署名を使っています。 |
| Linux x86_64 | `mdxl-app` または `mdxl` を起動します。エディタは GTK 3 と WebKitGTK 4.1 を使用します。 |
| ブラウザ | Web 版の ZIP を展開し、そのディレクトリで `python3 -m http.server 8000 --bind 127.0.0.1` を実行して `http://127.0.0.1:8000` を開きます。 |

エディタの「ファイル」から Markdown、Excel ブック、PDF を開けます。名前ボックスに `C2` と入力するとそのセルへ移動できます。「メモ」で注記を編集でき、リスト入力規則があるセルには選択肢が表示されます。Web 版の PDF 出力にはブラウザの印刷機能を使います。

```sh
mdxl convert examples/order.md order.xlsx
mdxl get order.xlsx '集計!B2'
mdxl convert order.xlsx order.pdf
mdxl convert order.pdf restored.md
mdxl convert examples/form.md compact.md --compact
```

上の例の集計結果は `4200` です。CLI が出力する PDF は元の Markdown と画像を添付するため、再度開くと数式も復元できます。外部の PDF では文字と罫線の位置からセルを推定します。スキャンだけのページは画像として取り込みます。

### 任意のモデルで一部のセルを補う

`mdxl assist` は通常の変換後、指定したシートの最大 32 セルだけをチャット補完 API に渡します。ローカルの互換サーバーにロードしたモデル名を指定してください。

```sh
mdxl assist input.pdf review.md --sheet 'Page 1' --range A2:B4 \
  --model local-model --endpoint http://127.0.0.1:11434/v1
```

同じコマンドで中断位置から再開できます。補助変換のメモと途中結果は出力の Markdown に保存されます。PDF の一部を OCR にかける場合は `--ocr 1:30,60,480,120 --lang jpn` を追加します。座標と幅・高さは 144 dpi のピクセルで、Poppler と Tesseract の指定言語データを使います。

### ソースから実行する

```sh
cargo run --locked -p mdxl-app
cargo run --locked -p mdxl-cli -- convert examples/form.md form.xlsx
cargo test --locked --workspace
rustup target add wasm32-unknown-unknown
cargo xtask web --release
```

Web の成果物は `dist/` に生成されます。`node tests/browser.mjs dist /path/to/mdxl /path/to/chromium` で Excel の読み書き、再計算、PDF の読み戻しを検証できます（Node.js 26.13.1 で確認）。Excel で出力された公的様式との比較方法は [印刷回帰テスト](tests/excel/README.md) にあります。

## ドキュメント

- [フォーマット仕様](docs/FORMAT.md)
- [先行事例調査と Excel 方眼紙の要件](docs/RESEARCH.md)
- [エディタの画面・操作検証と、Excel・Google スプレッドシート・Calc との比較](docs/EDITOR-REVIEW.md)

## 構成

| crate | 役割 |
|---|---|
| `mdxl-core` | フォーマットの読み書き、数式エンジン（[IronCalc](https://www.ironcalc.com/)）、編集操作、HTML 描画 |
| `mdxl-xlsx` | Excel (xlsx) との変換 |
| `mdxl-pdf` | PDF との変換 |
| `mdxl-cli` | 変換コマンド `mdxl` |
| `mdxl-app` | エディタ本体 |

## コードを探す

開発時は `uv tool install graphifyy==0.9.121` で Graphify を導入できます。
`graphify extract . --code-only --cargo` で Rust のシンボルと crate 間の依存関係をローカルに索引化します。
`graphify query export_xlsx --seed crates_mdxl_xlsx_src_lib_export_xlsx --context call --depth 1` で Excel 書き出しの入口と直接の呼び出し先を表示します。クエリの既定値は 900 トークンです。`rg -n 'fn export_xlsx' crates` で実装を開けます。索引は `graphify-out/` に生成されます。
`cargo tree -p mdxl-cli --depth 1` で CLI の直接依存、`mdxl convert 帳票.xlsx 入力用.md --compact` で帳票の表示値だけを取り出せます。

端末の出力を短くしたいときは、RTK の OSS 版をプロジェクト用に導入できます。次の例では Git 履歴を要約します。[RTK v1.2.1](https://github.com/rtk-ai/rtk/releases/tag/v1.2.1)

```sh
cargo install --locked --git https://github.com/rtk-ai/rtk --tag v1.2.1 --no-default-features --root target/tools rtk
target/tools/bin/rtk git log -3
```

コードをまとめて読むときは、リポジトリのルートで Repomix を使えます。Node.js 22 以降で次のコマンドを実行すると、各 crate の入口 6 ファイルから関数のシグネチャや型定義を抜き出し、`target/mdxl-context.xml` に保存します。[Repomix のコード圧縮](https://repomix.com/guide/code-compress)

```sh
npm install --prefix target/tools --no-save --package-lock=false repomix@1.19.0
npm exec --offline --prefix target/tools -- repomix --token-budget 4000
```

Excel 変換を調べる場合は、対象を 1 crate に絞れます。下の例では Rust の 19 ファイルが全文の 56,706 トークンから 11,014 トークンになりました（`o200k_base`）。実装の詳細は出力にあるファイル名から元の Rust コードを開いてください。`--token-budget` を超えるとコマンドが失敗するため、その時点で対象をさらに絞れます。

```sh
npm exec --offline --prefix target/tools -- repomix crates/mdxl-xlsx --include 'src/**/*.rs' --token-budget 12000 --output target/xlsx-context.xml
```

## ライセンス

MIT
