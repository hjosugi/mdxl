# mdxl 先行事例調査

調査日: 2026-11-28。

凡例:
- 無印: 該当ページまたはソースを開いて確認した事実。
- 「※検索要約」: 検索結果の要約だけで、本文は開けていない。
- 「未確認」: 本調査で裏付けが取れていない。
- 「コード読解」: ソースを読んだだけで、動作確認はしていない。

## 0. 要約

- **往復変換の先例は見当たらない。** 「Markdown を正本にして Excel レイアウトを往復させる」ツールは本調査の範囲で見つかりませんでした。既存の xlsx→Markdown 変換はすべて LLM 入力向けの一方向・非可逆で、miku-xlsx2md は「Excel の見た目の厳密再現は非対応」と明記しています。
- **最大のリスクは IronCalc のレイアウト層。** main(4b72c35, 2026-11-26)のコード読解では次のとおりです。
  - フォントサイズが整数(`Font.sz: i32`)で、インポータは `parse::<i32>().unwrap_or(11)`。10.5pt は 11 になる。
  - `BorderStyle` は 9 種のみ。インポータは未知の値を `Thin` に落とす。
  - `Alignment` は horizontal / vertical / wrap_text のみ(回転・インデント・縮小なし)。
  - `Worksheet` にページ設定・図形・画像・入力規則のフィールドがない。
  - 表示形式の字句解析はロケール修飾 `[$-...]` を無視し、和暦・DBNum のトークンがない。
- **含意:** IronCalc は計算専用と割り切り、方眼紙に必要なレイアウト情報は mdxl 側のモデルと独自の OOXML 読み書きで持つ必要があります。
- **数式記法に事実上の標準はない。** セル内に `=SUM(B2:B4)` を直接書く mdxl の方式は Obsidian 系プラグインと同じ方向です。TBLFM は md-advanced-tables のサブセットなら安く受理できます。
- **PDF 側(Typst)の穴は 2 つ。** 二重線ストロークがなく、縦書きは RFC(#5908)が open のままです。

### この調査を受けた mdxl 側の対応

- IronCalc は計算エンジンとしてのみ使い、エンジンが持てない書式（罫線 13 種、小数のフォントサイズ、縦書き・回転・インデント・縮小表示、ページ設定、オブジェクト）は mdxl 独自の層で保持する。
- xlsx の読み書きは IronCalc 任せにせず、スタイル・列幅・印刷設定・図形/画像を OOXML から直接扱う。
- 改ページの別名（`<div class="page-break">`、`{{< pagebreak >}}`、`\newpage`、`\pagebreak`）は受理済み。
- TBLFM / `%%=...%%` の取り込み、和暦・DBNum 表示形式、論理セルへの畳み込み（キャンバスモード）、Excel 実機 PDF との差分回帰テストは Issue で追跡する。

## 1. Markdown/プレーンテキスト表 + 数式

| ツール | 数式の置き場所と記法 | 参照 | 書式 |
|---|---|---|---|
| [org-mode](https://orgmode.org/manual/The-Spreadsheet.html) | 表直後の `#+TBLFM:` 行。Calc 式(`vsum` `vmean`)か Emacs Lisp。列数式とフィールド数式 | `@行$列`、`$1`、`@<` `@>`、`@I`(横線基準)、相対 `@-1$+2`、範囲 `..`、`$name`、`remote(NAME,REF)`。`B3` 形式は入力時のみ受理([References](https://orgmode.org/manual/References.html)) | `;%.2f` と、`N` `E` `p20` などのモード([Calc 式](https://orgmode.org/manual/Formula-syntax-for-Calc.html)) |
| [Obsidian Advanced Tables](https://github.com/tgrosinger/advanced-tables-obsidian) | 表直後の `<!-- TBLFM: @>$2=sum(@I..@-1) -->`。`::` で連結、複数行可([formulas.md](https://github.com/tgrosinger/md-advanced-tables/blob/main/docs/formulas.md)) | org 互換のサブセット | `;%.2f` `;dt` `;hm` |
| [Markdown Spreadsheets](https://community.obsidian.md/plugins/markdown-spreadsheets) | セル内に「値 + コメント化した数式」: `22 140 %%=SUM(B2:B3)%%` | A1 形式。別表は `Table2!B3`(表の出現順) | 条件付き書式を `%%cf F2:F9 > 1000 bold%%` で保持 |
| [Simple Table Formulas](https://github.com/maxcohn/obsidian-simple-table-formulas) | セルに `=SUM(B2:B4)` → 計算値に置換し、数式を `%%...%%` に退避 | A1 形式 | なし |
| [MarkdownFormula](https://github.com/cescript/MarkdownFormula)(VS Code) | リンク記法 `[24](#C1*C2)`。`#` が `=` の代わり | A1 形式。表の直前の `<!-- NAME -->` でシート名を付け、`table1!C3` で参照 | 計算は HyperFormula |
| [mdutils](https://github.com/zamlz/mdutils)(Rust) | 表直後の `<!-- md-table: ... -->` | A1 範囲、表 ID による表間参照 | なし |
| [omasheet](https://github.com/librasteve/omasheet)(Rust) | 独自の `.omx`。列数式 `Change := (Warm/Cold-1).Percent`、セルは `*` | 列名 | 単位・型付き。Excel 互換ではない |
| [MultiMarkdown 6](https://fletcher.github.io/MultiMarkdown-6/syntax/tables.html) | 数式なし | — | 末尾の余分な `\|` で colspan、`[caption]`、空行で tbody 分割 |
| [Markdeep](https://casual-effects.com/markdeep/features.md.html) | 数式なし | — | 表キャプション、ASCII 図 → SVG |

補足:
- Advanced Tables の関数は `sum` と `mean` だけです。四則演算は括弧が必須で、`if` があります。公式ドキュメントは「org-mode に近いがそこまで強力ではない」と書いています。
- ライセンスはプラグイン本体が GPL-3.0、ライブラリの [md-advanced-tables](https://github.com/tgrosinger/md-advanced-tables) が MIT です。

mdxl が借りられるもの:
- **TBLFM の取り込み(安い)。** `<!-- TBLFM: -->` と `#+TBLFM:` を読み、`@r$c` を A1 に変換してセル内数式へ展開する。対象を Advanced Tables のサブセットに限れば安く済みます。org の Calc / Elisp、`remote()`、`@I` の完全互換は高コストです。
- **`%%=...%%` の取り込み。** Obsidian 系プラグインのファイルをそのまま開けるようになります。
- **「値 + 数式」の二重表現。** 素の Markdown ビューアでも計算結果が読めます。標準 Markdown へのエクスポートやキャッシュ値の保存に使えます。
- **表の直前コメントでの命名。** `<!-- NAME -->` を表間参照のシート名に使う方式です。

## 2. エンジン/OSS スプレッドシート

詳細は比較表 A に載せ、ここでは設計に効く点だけ挙げます。

- **[IronCalc](https://github.com/ironcalc/IronCalc)**: v0.9.1(2026-10-21)。README は自らを初期段階と位置づけています。
  - 公式の[非対応一覧](https://docs.ironcalc.com/features/unsupported-features.html)は、共同編集(作業中)、チャート(1.0 では予定なし)、ピボット(予定あり)の 3 つです。
  - セル結合は Issue [#61](https://github.com/ironcalc/IronCalc/issues/61) が 2024-04 から open です。データ構造 `merged_cells` とインポート処理は存在します。
  - 入力規則は読み書きで破棄されます([#1490](https://github.com/ironcalc/IronCalc/issues/1490))。
  - 行高・列幅のインポートがずれる不具合が open です([#468](https://github.com/ironcalc/IronCalc/issues/468)、#1036)。
  - コメント機能([#295](https://github.com/ironcalc/IronCalc/issues/295))とチャート([#348](https://github.com/ironcalc/IronCalc/issues/348))も open です。
- **[formualizer](https://github.com/PSU3D0/formualizer)**: Rust コアに Python と WASM のバインディング。README は関数 400 以上、動的配列、LET / LAMBDA を掲げています。`formualizer recalc` は「数式・スタイル・パッケージの残りを保持したまま再計算する」とあり、計算エンジンの代替や検算役の候補になります。
- **ライセンス上の地雷:**
  - HyperFormula は GPLv3 か商用。
  - Univer はコアが Apache-2.0 ですが、xlsx 入出力・図形・チャート・ピボットは別配布の商用です。
  - Quadratic は 2026 年 3 月からクローズドソースです([同社ブログの注記](https://quadratichq.com/blog/2024-08-05-top-open-source-spreadsheets))。公式リポジトリは GitHub API で 404 でした。
  - Luckysheet はアーカイブ済みです。
- **Rust の xlsx 読み書き候補**(メタデータのみ確認、機能範囲は未確認): [umya-spreadsheet](https://github.com/MathNya/umya-spreadsheet)(MIT、読み書き)、[rust_xlsxwriter](https://github.com/jmcnamara/rust_xlsxwriter)(書き込み)、[calamine](https://github.com/tafia/calamine)(MIT、読み取り)。

## 3. Excel ⇄ Markdown / PDF 変換で失われるもの

| ツール | 仕組み | 残るもの | 失われるもの・既知の問題 |
|---|---|---|---|
| [MarkItDown](https://github.com/microsoft/markitdown) | `pd.read_excel(engine="openpyxl")` → HTML → Markdown、シートごとに 1 表([ソース](https://github.com/microsoft/markitdown/blob/main/packages/markitdown/src/markitdown/converters/_xlsx_converter.py)) | セルの値 | 結合・罫線・幅・図形・印刷設定は対象外。`Unnamed: N` 列と NaN([#2124](https://github.com/microsoft/markitdown/issues/2124))、NA / NULL 文字列の NaN 化(#2498)、エラー値の欠落(#2728)、非表示シートの除外不可(#1073)、通貨書式(#53)、画像(#1292) |
| [pandoc](https://pandoc.org/MANUAL.html) | xlsx は入力形式のみ。シート → 見出し + 表、1 行目をヘッダとみなす([Sheets.hs](https://github.com/jgm/pandoc/blob/main/src/Text/Pandoc/Readers/Xlsx/Sheets.hs)) | 結合(RowSpan / ColSpan)、太字・斜体、チャート(ブロック化) | 列幅は `ColWidthDefault`。罫線・印刷設定の処理はソースに見当たらない |
| [docling](https://github.com/docling-project/docling/blob/main/docling/backend/msexcel_backend.py) | openpyxl で表領域を検出 | 結合スパン、画像(セル内画像を含む)、チャート(分類 + 表として再構成) | 方眼紙では表が細分化される。Markdown 出力は列の繰り返しになり、rowspan / colspan が残るのは HTML 出力だけ([Zenn の比較記事](https://zenn.dev/ougotti/articles/houganshi-excel-to-markdown))。チャートの画像化には LibreOffice が必要 |
| [miku-xlsx2md](https://github.com/igapyon/miku-xlsx2md)(旧 [xlsx2md](https://github.com/igapyon/xlsx2md)) | ブラウザ内で完結。罫線と値のまとまりから表領域を検出(`--table-detection-mode border`) | 地の文、表、画像、リッチテキスト、図形(SVG)、チャート(意味情報) | 見た目の再現は明示的に非対応 |
| [excel2md](https://pypi.org/project/excel2md/) | 印刷範囲を表として検出 | 表、画像、図形 → Mermaid(オプション) | 結合の扱いは詳細不明(未確認) |
| [exstruct](https://github.com/harumiWeb/exstruct) | COM / LibreOffice / OOXML 直読みの 3 経路で JSON 化 | セル、図形、コネクタ、SmartArt、チャート、結合範囲、印刷範囲、自動改ページ領域 | 完全な抽出は Windows + Excel(COM)が前提。他は best-effort |
| [VS Code Excel to Markdown table](https://marketplace.visualstudio.com/items?itemName=csholmq.excel-to-markdown-table) | クリップボードから貼り付け | 値、配置(`^l` `^c` `^r`) | 結合・書式の記載なし |
| LibreOffice headless | Calc で開いて PDF 化 | 大半の書式 | フォントが無いと列幅が変わる(tdf#116738)、headless と GUI で結果が違う、ページが割れる(いずれも※検索要約。[ask 128604](https://ask.libreoffice.org/t/excel-to-pdf-conversion-on-linux-splits-into-multiple-pages/128604)、[ask 60452](https://ask.libreoffice.org/t/libre-office-app-pdf-export-and-headless-mode-different-result/60452)、[tdf#116738](https://lists.freedesktop.org/archives/libreoffice-bugs/2018-April/090030.html) はボット対策で本文を開けず) |
| [Aspose.Cells](https://docs.aspose.com/cells/java/configuring-fonts-for-rendering-spreadsheets/)(商用) | 独自レンダラ | 高忠実 | 公式が「忠実度を最大にするにはフォントを OS のフォントディレクトリに置く」と明記。無ければ代替し、最終的に Arial |
| [Spire.XLS](https://www.e-iceblue.com/Introduce/excel-for-net-introduce.html)(商用) | — | — | ページが 403 で未確認 |

## 4. Excel 方眼紙/「ネ申 Excel」の先行事例

- **奥村晴彦「『ネ申 Excel』問題」**(情報教育シンポジウム 2013、[PDF](https://okumuralab.org/~okumura/SSS2013.pdf)、[CiNii](https://cir.nii.ac.jp/crid/1050855522055934976)): Excel を「柔軟な罫線の引ける DTP ソフト」として使う慣行を整理した論文です。
  - 方眼紙は、罫線を自由に引くためにセルを正方形にしておく技法として説明されています。
  - 図 1 は科研費の様式です。
  - 図 2 は法務省の登記事項証明書の申請書で、「文字はすべてテキストボックスになっている」例です。
  - 図 3 は 1 文字 1 セルの「Excel 原稿用紙」です。
  - 図 5 は図形の楕円で選択肢に○を付けるアンケートです。
  - 解決策としてデータと見せ方の分離を提案しています。
- **変換が難しい理由**([Zenn 全手法比較](https://zenn.dev/ougotti/articles/houganshi-excel-to-markdown)): 記事は「表現モデルの不一致」と呼んでいます。Markdown に colspan が無いため、結合を展開すると同じ値が 50 列以上繰り返されます。
- **各手法の実測と評価:**
  - pandas と MarkItDown は NaN と Unnamed で埋まります。別の検証では 1,504 行中 NaN が 1,418 個でした([クラスメソッド](https://dev.classmethod.jp/articles/markditdown-claude-code-excel-reformat/))。
  - VLM(画像入力)は OCR の誤読があり、色情報も落ちます。
  - 上記 Zenn 記事の結論は、LLM のテキストモードが現実解というものです。
- **使われている技法:**
  - 結合セルマップを作り、アンカー値を復元する。
  - 罫線と値のまとまりから表領域を検出する(miku-xlsx2md)。
  - 罫線・背景・フォントを CSS にした HTML と、数式・表示形式を LLM に渡す。[kami_excel_extractor](https://github.com/chottokun/kami_excel_extractor) の方式で、作者は「画像より罫線付き HTML が効いた」と報告しています([ブログ](https://bwgift.hatenadiary.jp/entry/2026/03/29/234425))。
  - 「氏　名」のようなレイアウト用の空白を除去する(kami)。
  - 印刷範囲で対象を絞る(excel2md、exstruct)。
  - OOXML を展開して図形と矢印の向きを取る([Zenn / Accenture](https://zenn.dev/acntechjp/articles/35b8608e72dd4f)、exstruct)。
  - いったん JSON にしてから Markdown にする 2 段階変換。
- **逆方向(Markdown → 方眼紙)**: [Claude in Excel の検証](https://dev.classmethod.jp/articles/claude-in-excel-excel-markdown/)では、印刷範囲とセル幅をプロンプトで指示するのが難しく、テンプレートを手で用意しています。表示形式で付けた単位(MB / GB)は Markdown 側に出ませんでした。
- **[SpreadsheetLLM](https://arxiv.org/abs/2407.09025)**: 構造アンカー、逆インデックス、書式集約によるトークン圧縮の研究です(※検索要約)。

## 5. Markdown → ページ付き PDF の慣習記法

| 由来 | 改ページ | ページ設定 |
|---|---|---|
| [Marpit](https://marpit.marp.app/markdown) / Marp | `---`(`___` `***` `- - -` も可)、`headingDivider` | [ディレクティブ](https://marpit.marp.app/directives): HTML コメント `<!-- paginate: true -->` か front-matter。`header` `footer` `paginate`、`_` 接頭辞でそのページだけに適用。Marp Core は [`size: 4:3`](https://github.com/marp-team/marp-core/blob/main/themes/README.md) |
| [md-to-pdf](https://github.com/simonhaenisch/md-to-pdf) | `<div class="page-break"></div>` | front-matter `pdf_options:` の `format: a4`、`margin: 30mm 20mm`、`printBackground`、`headerTemplate`、`footerTemplate` |
| [Quarto](https://quarto.org/docs/authoring/markdown-basics.html) | `{{< pagebreak >}}`(形式ごとにネイティブ改ページへ変換、その他は `\f`) | [typst 形式](https://quarto.org/docs/output-formats/typst.html): `papersize`、`margin: {x, y}`、`columns`、`fontsize`、`mainfont`、`page-numbering` |
| [Pandoc](https://pandoc.org/MANUAL.html) | docx は raw openxml `<w:br w:type="page"/>`。`\newpage` の扱いは未確認 | Typst 用変数: `papersize`、`margin`(x / y / top / bottom / left / right)、`mainfont`、`fontsize`、`columns`、`page-numbering` |
| [Markdeep](https://casual-effects.com/markdeep/features.md.html) | `\pagebreak`、`\newpage`、`+` 5 個の行 | CSS |
| [Vivliostyle VFM](https://github.com/vivliostyle/vfm/blob/main/docs/vfm.md) | 専用記法は仕様に無い(CSS 側で指定) | front-matter `title` `lang` `class` `theme` と `vfm:` オプション。ルビは `{漢字\|かんじ}` |
| [Typst](https://typst.app/docs/reference/layout/pagebreak/) | `#pagebreak(weak:, to:)` | [`page`](https://typst.app/docs/reference/layout/page/): `paper` `width` `height` `flipped` `margin` `columns` `numbering` `header` `footer` `background` `foreground` |

mdxl への提案:
- 改ページは次を別名として受理する: `<div class="page-break"></div>`、`{{< pagebreak >}}`、`\newpage`、`\pagebreak`。
- `---` は通常の水平線と衝突するので、オプトインにする。
- ページ設定キーは `papersize`(別名 `paper` `format` `size`)、`margin`(x / y / top / bottom / left / right)、`flipped`(別名 `orientation`)、`header`、`footer`、`paginate`(別名 `page-numbering`)を受ける。

## A. 比較表

| ツール | 分類 | ファイル形式 | 数式 | Excel レイアウト忠実度 | プラットフォーム | ライセンス | mdxl への示唆 |
|---|---|---|---|---|---|---|---|
| [org-mode](https://orgmode.org/manual/The-Spreadsheet.html) | テキスト表 | `.org` + `#+TBLFM` | Calc / Elisp | なし | Emacs | GPL(未確認) | 参照記法の元祖。サブセットだけ取り込む |
| [Advanced Tables](https://github.com/tgrosinger/advanced-tables-obsidian) | テキスト表 | Markdown + `<!-- TBLFM -->` | sum / mean / if / 四則 | なし | Obsidian(ライブラリはエディタ非依存) | GPL-3.0(ライブラリ MIT) | TBLFM 互換の現実的な対象 |
| [Markdown Spreadsheets](https://github.com/ondreu/markdown-spreadsheets) | テキスト表 | Markdown(値 + `%%式%%`) | Excel 風 30 関数ほど | 条件付き書式のみ | Obsidian | MIT | 二重表現と条件付き書式コメント |
| [MarkdownFormula](https://github.com/cescript/MarkdownFormula) | テキスト表 | Markdown(リンク記法) | HyperFormula | なし | VS Code | GPL-3.0 | コメントによる表の命名 |
| [mdutils](https://github.com/zamlz/mdutils) | テキスト表 | Markdown + `<!-- md-table -->` | sum / avg / min / max / count / prod、行列 | なし | CLI(Rust) | MIT | 末尾コメント方式の Rust 先例 |
| [omasheet](https://github.com/librasteve/omasheet) | テキスト表 | `.omx` | 独自(単位・型付き) | なし | macOS / Windows / Linux | MIT | 「Markdown 的な表計算」の競合。Excel 互換ではない |
| [MultiMarkdown](https://fletcher.github.io/MultiMarkdown-6/syntax/tables.html) | 表拡張 | Markdown | なし | colspan のみ | — | 未確認 | colspan 記法は GFM と非互換。結合はコメント側が無難 |
| [Markdeep](https://github.com/morgan3d/markdeep) | 表拡張 | `.md.html` | なし | なし | ブラウザ | BSD-2-Clause | 改ページ記法の別名 |
| [IronCalc](https://github.com/ironcalc/IronCalc) | エンジン | xlsx 入出力 + 独自バイナリ | Excel 互換(関数数は未確認) | 低〜中(0 節・B 表参照) | Rust、WASM、Python、Node、Web アプリ | MIT か Apache-2.0(README) | 計算専用にして、レイアウトは自前で持つ |
| [formualizer](https://github.com/PSU3D0/formualizer) | エンジン | xlsx 読み込み、再計算 CLI | 400 以上、動的配列、LET / LAMBDA | レイアウト層なし | Rust、Python、WASM | MIT / Apache-2.0 | 代替エンジン、検算役 |
| [HyperFormula](https://github.com/handsontable/hyperformula) | エンジン | なし(ヘッドレス) | 400 以上 | なし | ブラウザ、Node | GPLv3 か商用 | 組み込み不可(ライセンス) |
| [Univer](https://github.com/dream-num/univer) | フル UI | スナップショット JSON | あり(数は未確認) | Canvas 描画で高いが、xlsx 変換は商用 | デスクトップブラウザ、Electron(モバイルは未確認) | Apache-2.0 + 商用プラグイン | UI の参考。xlsx は使えない |
| [FortuneSheet](https://github.com/ruilisi/fortune-sheet) / [Luckysheet](https://github.com/dream-num/Luckysheet) | フル UI | JSON(xlsx は別プラグイン) | あり | 結合、罫線、はみ出し、回転、条件付き書式 | Web(モバイル対応済みと記載) | MIT(Luckysheet はアーカイブ済み) | セル描画挙動の参考実装 |
| [Jspreadsheet CE](https://github.com/jspreadsheet/ce) | グリッド UI | 配列 / JSON | あり | 低 | Web | MIT | 特になし |
| [x-spreadsheet](https://github.com/myliang/x-spreadsheet) | グリッド UI | JSON | あり | 結合、罫線、印刷 | Web | MIT([wolf-table](https://github.com/wolf-table/table) へ移行、2024-08 以降更新なし) | 特になし |
| [Quadratic](https://quadratichq.com/blog/2024-08-05-top-open-source-spreadsheets) | フル UI | 独自 | 数式、Python など | — | Web(Rust、WASM、WebGL) | 2026-03 からクローズド | 技術構成の参考のみ |
| [Grist](https://github.com/gristlabs/grist-core) | 関係 DB 型 | SQLite ベース | Python + Excel 関数 | 自由グリッドではない | Web、デスクトップ、静的 | Apache-2.0 | 対象外(方眼紙に不向き) |
| [sc-im](https://github.com/andmarti1424/sc-im) | 端末 | `.sc` テキスト。xlsx / ods 取り込み、Markdown 出力 | あり(詳細未確認) | なし | 端末 | BSD 4 条項型 | テキスト正本の先例 |
| [VisiData](https://github.com/saulpw/visidata) | 端末 | 多形式(xlsx、markdown、org のローダあり) | Python 式 | なし | 端末 | GPL-3.0 | 対象外 |
| [TreeSheets](https://github.com/aardappel/treesheets) | 階層表 | 未確認 | 未確認 | なし | Windows / macOS / Linux | zlib | 対象外 |
| [MarkItDown](https://github.com/microsoft/markitdown) | 変換 | xlsx → Markdown | 値のみ | なし | Python | MIT | 標準 Markdown 出力の反面教師 |
| [pandoc](https://pandoc.org/MANUAL.html) | 変換 | xlsx → 各種 | 値のみ | 結合スパンのみ | CLI | GPL-2.0 系 | 結合を AST のスパンに落とす設計 |
| [docling](https://github.com/docling-project/docling) | 変換 | xlsx → Markdown / HTML / JSON | 値のみ | 結合、画像、チャート | Python | MIT | セル内画像は rich value という知見 |
| [miku-xlsx2md](https://github.com/igapyon/miku-xlsx2md) | 変換 | xlsx → Markdown + assets | キャッシュ値優先 | 明示的に非対応 | ブラウザ、Node | Apache-2.0 | 罫線ベースの領域検出、図形 → SVG |
| [excel2md](https://github.com/elvezjp/excel2md) | 変換 | xlsx → Markdown | — | 低 | Python | MIT | 印刷範囲起点、図形 → Mermaid |
| [exstruct](https://github.com/harumiWeb/exstruct) | 抽出 | xlsx → JSON / YAML | 数式マップ | 構造情報のみ | Python(完全版は Windows + Excel) | BSD-3-Clause | 図形・印刷範囲・改ページの抽出項目一覧 |
| [kami_excel_extractor](https://github.com/chottokun/kami_excel_extractor) | LLM パイプライン | xlsx → HTML → JSON / Markdown | 数式・表示形式を注入 | CSS 化して LLM へ渡す | Docker、Python | MIT(README) | 方眼紙向け前処理の具体例 |
| LibreOffice headless | PDF 変換 | xlsx → PDF | 再計算 | 中(フォントと環境に依存、※検索要約) | デスクトップ、サーバ | 未確認 | 正解データには使えない |
| [Aspose.Cells](https://docs.aspose.com/cells/java/configuring-fonts-for-rendering-spreadsheets/) | PDF 変換 | xlsx → PDF | あり | 高(フォント必須) | 各言語 | 商用 | フォント代替の連鎖と警告 API の設計 |
| [Marp](https://github.com/marp-team/marp-cli) | Markdown → PDF | Markdown | — | — | CLI、VS Code | MIT | `---` と HTML コメントのディレクティブ |
| [Vivliostyle](https://github.com/vivliostyle/vivliostyle-cli) | Markdown → PDF | VFM + CSS | — | — | CLI | AGPL-3.0 | ルビ記法。組み込みは不可 |
| [md-to-pdf](https://github.com/simonhaenisch/md-to-pdf) | Markdown → PDF | Markdown + front-matter | — | — | Node | MIT | 改ページ用の div |
| [Quarto](https://quarto.org/docs/output-formats/typst.html) / Pandoc + Typst | Markdown → PDF | Markdown + YAML | — | — | CLI | 未確認 / GPL-2.0 系 | ページ設定キーの名前 |
| [Typst](https://github.com/typst/typst) | 組版 | `.typ` | — | 表の colspan / rowspan、辺ごとのストローク | Rust | Apache-2.0 | 二重線と縦書きは自前で補う |

## B. Excel 方眼紙に完璧に対応するための要件チェックリスト

優先度は次の基準です。
- P0: 外すと帳票として成立しない。
- P1: 頻出で、外すと目に見えて崩れる。
- P2: 情報を落とさないために必要。

仕様の出典:
- [Column](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.column)
- [BorderStyleValues](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.borderstylevalues)
- [Alignment](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.alignment)
- [PageSetup](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.pagesetup)
- [openpyxl の印刷設定](https://openpyxl.readthedocs.io/en/stable/print_settings.html)

IronCalc の行は、[types.rs](https://github.com/ironcalc/IronCalc/blob/main/base/src/types.rs)、[import/styles.rs](https://github.com/ironcalc/IronCalc/blob/main/xlsx/src/import/styles.rs)、[import/worksheets.rs](https://github.com/ironcalc/IronCalc/blob/main/xlsx/src/import/worksheets.rs)、[formatter/lexer.rs](https://github.com/ironcalc/IronCalc/blob/main/base/src/formatter/lexer.rs) のコード読解です。

| # | 優先 | 項目 | 方眼紙で重要な理由 | 落とし穴・実装メモ |
|---|---|---|---|---|
| 1 | P0 | 列幅(文字数単位 ⇔ px) | 全列を同じ狭い幅にしてマス目を作る。1 列 1px の誤差が 50〜100 列で累積し、1 ページに収まるかと改ページ位置が変わる | `width` は標準スタイルのフォントの最大数字幅(MDW)が基準。px = `Truncate(((256*w + Truncate(128/MDW))/256)*MDW)`。余白 4px + 枠線 1px。例は Calibri 11pt で MDW = 7px(96dpi)。日本語版の既定フォントは Excel 2016 から游ゴシック、以前は MS P ゴシック([窓の杜](https://forest.watch.impress.co.jp/docs/serial/exceltips/1431430.html))。フォントが無い環境では MDW が変わる。対策は、文字数幅 + 標準フォント名と解決済みの絶対幅(pt)を両方保存すること。画面倍率 100% と 125% でも崩れる(※検索要約) |
| 2 | P0 | 行高 | マス目の縦方向。行高の累積が自動改ページを決める | 単位は pt(※検索要約: [Microsoft サポート](https://support.microsoft.com/ja-JP/Excel/change-the-column-width-and-row-height))。既定の行高は標準フォントに依存(具体値は未確認)。IronCalc は行高・列幅のインポートずれが open(#468、#1036) |
| 3 | P0 | セル結合 | 見出しも入力欄もほぼすべて結合で作られる | Markdown に colspan が無い(4 節)ので、結合は mdxl コメント側に持つ。アンカーセルだけが値を持つ。外周の罫線は周辺セルが持つ。内部の辺は描かない。IronCalc は #61 が open |
| 4 | P0 | 罫線 13 種 | 極細線・点線・二重線を帳票の意味づけに使う | 値は thin、medium、dashed、dotted、thick、double、hair、mediumDashed、dashDot、mediumDashDot、dashDotDot、mediumDashDotDot、slantDashDot(と none)。IronCalc の列挙は 9 種で、hair、dashed、dashDot、dashDotDot が無い。インポータは小文字の `"mediumdashed"` などと比較し、未知の値を Thin にする。OOXML は camelCase なので、これらも Thin に落ちるように読める(実ファイルでは未確認)。Typst は破線パターンは豊富だが[二重線が無い](https://typst.app/docs/reference/visualize/stroke/)ので、線を 2 本描く。斜線と各線種の実 px 幅は未確認 |
| 5 | P0 | 罫線の競合解決 | 隣り合うセルが同じ辺に別の罫線を持ちうる。マス目では全辺が共有辺になる | Excel 97 の KB は「最後に適用した線種・色が優先」、Excel 5 / 7 は「線種の序列 → 色」([KB188503](https://ftp.zx.net.nz/pub/archive/ftp.microsoft.com/MISC/KB/en-us/188/503.HTM))。現行 Excel で両側に定義があるファイルを開いたときの優先規則は未確認(実機での検証が必要)。辺ごとに 1 回だけ描く。二重に描くと線が太る |
| 6 | P0 | 文字のはみ出しとクリップ | 結合せず、狭いセルから右の空セルへ文字を流す書き方が多い | 条件は、折り返しなし、隣が完全に空(空白文字でも遮る)、結合でないこと(※検索要約: [Ablebits](https://www.ablebits.com/office-addins-blog/stop-text-spilling-over-excel/))。右寄せ・中央寄せ時のはみ出し方向と、数値の `####` 表示は未確認。行ごとに空セルの連続区間を計算する |
| 7 | P0 | 折り返しとセル内改行 | 備考欄や長文の欄 | 折り返し位置はフォントメトリクスと列幅で決まる。行数が変わると行高と改ページが変わる。禁則処理の挙動は未確認 |
| 8 | P0 | フォントと端数サイズ | MS P ゴシック(プロポーショナル)、游ゴシック、メイリオ。10.5pt が頻出 | IronCalc は `sz: i32` で 10.5 → 11。フォントが無いとメトリクスが変わる。Aspose も「フォントを入れるのが最大忠実」としている。MS フォントの再配布可否と、メトリクス互換の代替フォントは未確認 |
| 9 | P0 | 印刷範囲、用紙、向き | 方眼紙は紙の 1 枚が完成形 | `print_area`。`paperSize` は 8 = A3、9 = A4、12 = B4、13 = B5。仕様の寸法表記は 250×353 と 176×250(ISO 寸法)。日本の帳票は JIS B 判が多いので、実寸の解釈は実機確認が必要(未確認)。`usePrinterDefaults` と DPI 属性があり、プリンタ依存がある |
| 10 | P0 | 拡大縮小とページ合わせ | 「1 ページに収める」を多用する | `scale` は 10〜400。`fitToWidth` / `fitToHeight` を使うと上書きされる。自動縮小率は幅と高さの合計に依存するので、#1 と #2 の誤差が縮尺に波及する |
| 11 | P0 | 余白と中央寄せ | 枠が紙の端に合うように調整されている | `print_options.horizontalCentered` / `verticalCentered`。余白の単位と既定値は未確認 |
| 12 | P0 | 手動改ページと自動改ページ | 複数ページの様式 | 改ページ要素の詳細は未確認。exstruct は自動改ページ領域も抽出対象にしている。mdxl の改ページ記号や `1.md`、`2.md` との対応付けが必要 |
| 13 | P1 | 縮小して全体を表示 | 狭い欄に長い値を入れる | `shrinkToFit`。仕様上、複数行のセルには適用されない。縮小率はメトリクス依存 |
| 14 | P1 | 縦書きと回転 | 縦長の見出しセル(「摘要」など) | `textRotation` は 0〜180。91〜180 は下向きで、角度 = 90 − 値。縦書きを表す値(255 とされる)は未確認。Typst の縦書きは [RFC #5908](https://github.com/typst/typst/issues/5908) が open なので、文字を積む実装が要る |
| 15 | P1 | インデント | 項目の字下げ | `indent` の 1 は標準フォントの空白 3 個分。フォント依存。left、right、distributed でのみ有効 |
| 16 | P1 | 均等割り付けと両端揃え | 「氏　名」「住　所」の体裁 | `distributed` と `justifyLastLine`(仕様に「東アジアで典型的」と注記)。縦方向にも distributed / justify がある。全角空白で手動調整した文書も混在する(kami が空白除去で対処) |
| 17 | P1 | 選択範囲内で中央、繰り返し | 結合を使わない見出し | `centerContinuous` と `fill`。#6 のはみ出し計算と統合する |
| 18 | P1 | 図形、テキストボックス、コネクタ、グループ | 奥村論文の図 2(全文字がテキストボックス)と図 5(楕円で○囲み) | セル上に重ねた絶対配置なので、自動レイアウトの Mermaid では位置を保持できない(推測)。SVG か座標つきのレイヤが別に要る。グループの座標変換、重なり順、アンカー種別は未確認。抽出項目は exstruct が参考になる |
| 19 | P1 | 画像のセルアンカー | 印影、ロゴ、写真欄 | セル内画像は図形ではなく rich value として保存される(docling ソースのコメント)。アンカー種別と、行・列サイズ変更時の追従は未確認 |
| 20 | P1 | タイトル行・列の繰り返し | 複数ページの明細 | `print_title_rows` / `print_title_cols`。Typst の `table.header(repeat: true)` は 1 つの表の中だけ。方眼紙全体を 1 表にするかで設計が変わる |
| 21 | P1 | ヘッダーとフッター | ページ番号、様式番号 | 奇数・偶数・先頭 × 左・中央・右。`&P` などのコードは未確認 |
| 22 | P1 | 非表示の行・列・シート | 作業用の列やマスタシートを隠している | `hidden` 属性。印刷と PDF には出さず、データとしては保持する。MarkItDown は非表示シートを除外できない(#1073) |
| 23 | P1 | 表示形式(和暦、DBNum) | 申請書の日付と金額 | `ggge`、`[$-ja-JP]`(2016 以降)と `[$-411]`(2013 以前)。`[DBNum1]` 漢数字、`[DBNum2]` 大字、`[DBNum3]` 全角([@IT](https://atmarkit.itmedia.co.jp/ait/articles/1911/14/news017.html))。元年表記と日付条件つきの書式例は [Microsoft サポート](https://support.microsoft.com/ja-JP/Excel/japan-era-changes-and-gannen)。`[$-ja-JP-x-gannen]` は※検索要約。IronCalc はロケール修飾を無視し、和暦・DBNum のトークンが無い |
| 24 | P1 | 塗りつぶし、網掛け | 記入不要欄のグレー、網掛け | IronCalc の `Fill` は色だけ。パターン塗りの扱いは未確認 |
| 25 | P2 | ふりがな | 氏名欄 | 列に `phonetic`(ふりがな表示)属性がある。文字列側の要素は未確認。行高に影響する。Markdown の表現は VFM の `{漢字\|かんじ}` を借りられる |
| 26 | P2 | フォームコントロール、チェックボックス | 選択式の欄 | 保存形式は未確認。□ や ☑ の文字、図形の○での代用も多い(奥村論文の図 5) |
| 27 | P2 | セルのコメント、メモ | 記入上の注意 | IronCalc は `Comment` 構造体を持つが、機能は #295 が open。印刷時の扱いは `pageSetup` の `cellComments` |
| 28 | P2 | 入力規則(リスト) | 選択肢の定義。意味情報として価値が高い | IronCalc は読み書きで破棄する(#1490) |
| 29 | P2 | 条件付き書式 | 未記入の強調など。印刷結果に影響する | IronCalc は入出力を実装済みだが、open のバグが複数ある(#1166、#1168、#1237) |
| 30 | P2 | 枠線の表示と印刷 | 方眼紙は枠線を消して罫線だけにすることが多い(未確認) | IronCalc に `show_grid_lines` がある。印刷時の枠線オプションは未確認 |

## C. 差別化アイデアとリスク

1. **(リスク・最重要)IronCalc 任せではレイアウトが落ちる。** 10.5pt、罫線 4 種、回転・インデント・縮小、ページ設定、図形、入力規則が現状のモデルに乗りません。IronCalc は計算専用にし、mdxl が独自のレイアウトモデルと OOXML 読み書きを持つ構成を推奨します。上流に貢献するなら、`sz` の小数化と罫線の列挙・インポート修正が小さく切り出せます。
2. **(差別化)往復可能でレイアウトを保持する Markdown。** 既存の変換は一方向かつ非可逆です。「標準 Markdown でも読め、mdxl コメントを足すと Excel に戻る」二層構造は未踏の領域です。
3. **(リスク)方眼紙を GFM 表にそのまま落とすと「50 列繰り返し」問題になる。** 等幅の狭い列を検出したら、結合範囲を論理セルとして表を畳み、元のグリッド座標をコメントに持つ「キャンバスモード」が必要です。数式の A1 参照は元の座標を指すので、論理セルとの対応表が必須になります。
4. **(設計)列幅は単位系ごと保存する。** 文字数幅、標準フォント、解決済みの pt を併記します。主要フォントとサイズの MDW 表を同梱すれば、フォントの無いモバイルや Web でも同じ px に解決できます。フォント自体の同梱可否は未確認です。
5. **(リスク)Typst の穴。** 二重線が無く、縦書きは RFC が open です。罫線の競合解決と結合の外周処理を mdxl 側で済ませ、Typst には辺単位の描画命令を渡すのが安全です。
6. **(リスク)Mermaid では方眼紙の図形を表せない。** テキストボックスや○囲みは絶対配置の重ね描きです。Mermaid は本物のフローチャートに限り、セルアンカーつきの図形レイヤ(SVG または mdxl コメント内の図形記述)を別に持つべきです。
7. **(差別化)安い互換性。** `<!-- TBLFM: -->` のサブセットと `%%=式%%` を取り込み、改ページとページ設定の別名(5 節)を受理します。パーサの追加だけで既存ユーザーの資産を読めます。
8. **(差別化)LLM 向けの意味的エクスポート。** 標準 Markdown 出力に、罫線ベースの領域検出、空白の除去、入力規則の選択肢、印刷範囲での絞り込みを取り入れます。MarkItDown の NaN 問題への明確な優位になります。
9. **(リスク)正解データは Excel 実機しかない。** LibreOffice はフォントと環境で結果が変わります(※検索要約)。奥村論文が挙げる公的様式(科研費、法務省など)をコーパスにし、Excel 実機の PDF とピクセル差分を取る回帰テストが必要です。
10. **(リスク)ライセンス。** HyperFormula(GPLv3)と Vivliostyle CLI(AGPL-3.0)は組み込めません。Univer の xlsx 入出力は商用で、Quadratic はクローズド化しました。IronCalc、formualizer、Typst、Dioxus はいずれも Apache-2.0 または MIT 系です。

## 付記: 未確認・要追試の項目

- 現行 Excel で、隣接セルの両側に罫線定義があるときの優先規則(実機検証が必要)。
- 各線種の実 px 幅、斜線の扱い。
- 縦書きを表す `textRotation` の値。
- 既定行高の具体値、禁則処理、右寄せ・中央寄せ時のはみ出し方向。
- B 判用紙コードの実寸(ISO か JIS か)。
- 改ページ要素、ヘッダーコード、余白の単位。
- 図形アンカーの種別、グループの座標変換、フォームコントロールとセル内チェックボックスの保存形式。
- 文字列側のふりがな要素。
- IronCalc の罫線インポートの実ファイルでの挙動(コード読解のみ)。IronCalc の PDF 出力は、Issue #678 がクローズ済みですが、リポジトリのファイル名検索では PDF・印刷関連のコードが見当たりませんでした。
- LibreOffice の列幅差の一次情報(ボット対策で開けず)。
- Spire.XLS(403)、TreeSheets のファイル形式、Univer のモバイル対応、MultiMarkdown と Quarto のライセンス。
- MS フォントの再配布可否と、メトリクス互換の代替フォント。
