# mdxl フォーマット仕様 (v0.1)

mdxl の文書は **ただの Markdown** です。どの Markdown ビューアでも読め、Git で差分が取れ、
mdxl で開くと Excel のように編集できます。Markdown だけでは表せない情報（列幅・結合・罫線・
表示形式・ページ設定）は、表の直後の HTML コメント `<!-- mdxl ... -->` に書きます。

```markdown
---
title: 売上レポート
mdxl:
  page: A4 landscape
  margin: 15mm
---

# 売上

| 品目 | 単価 | 数量 | 金額 |
|:--|--:|--:|--:|
| りんご | 120 | 3 | `=B2*C2` |
| みかん | 80 | 10 | `=B3*C3` |
| 合計 | | | `=SUM(D2:D3)` |

<!-- mdxl
cols: A=120 B:D=80
freeze: A2
A1:D1 { bold; color: #FFFFFF; fill: #1F4E78 }
B2:D4 { format: "#,##0" }
A4:D4 { border-top: double #000000 }
-->

```mermaid
pie title 構成
{{pie A2:A3 D2:D3}}
```
<!-- mdxl at: F2; size: 320x240 -->
```

## 1. 文書の形

| 形 | 内容 |
|---|---|
| 単一ファイル | `book.md` |
| ディレクトリ | `book/1.md`, `book/2.md`, …（番号順。ファイルの境界は改ページ） |

画像は文書と同じ場所の `image/` に置きます（`![ロゴ](image/logo.png)`）。

## 2. シート = 表

- GFM の表 1 つが 1 シートです。**表の 1 行目（見出し行）がシートの 1 行目**、左端の列が A 列です。
- シート名は次の順で決まります。
  1. コメント内の `name:`
  2. 表の直前の見出し（その見出しの下で最初の表のみ）
  3. `Sheet1`, `Sheet2`, …（文書内の表の通し番号）
- 別のシートは Excel と同じく `売上!B2` / `'My Sheet'!A1` で参照します。
- 表以外の Markdown（文章・リスト・コードなど）はそのまま保持されます。

### セルの書き方

| 書き方 | 意味 |
|---|---|
| `` `=SUM(B2:B4)` `` / `=SUM(B2:B4)` | 数式（保存時はコード記法に統一） |
| `1200` `-1.5e3` | 数値 |
| `50%` | 0.5（表示形式 `0%`） |
| `1,234.50` | 1234.5（表示形式 `#,##0.00`） |
| `¥1,200` `$3.20` | 通貨 |
| `2024-01-15` `2024/1/15` `2024-01-15 09:30` `9:30` | 日付・時刻（シリアル値） |
| `TRUE` `FALSE` | 論理値 |
| `#N/A` `#DIV/0!` … | エラー値 |
| `'00123` | 先頭に `'` を付けると文字列 |
| `a \| b`、`1 行目<br>2 行目` | `\|` は縦棒、`<br>` はセル内改行 |

読み込み時のみの糖衣: `**太字**` `*斜体*` `~~取り消し~~` `<u>下線</u>` でセル全体を囲むと書式になり、
保存時はルールに正規化されます。区切り行の `:--` `:-:` `--:` は列の配置です。

関数・数式の文法は Excel と同じです（計算エンジンは [IronCalc](https://www.ironcalc.com/)）。

## 3. `<!-- mdxl ... -->` ブロック

表・Mermaid ブロック・画像の **直後** に置くと、その要素の設定になります。
1 行に 1 項目。`キー: 値` が設定、`範囲 { 宣言 }` が書式ルールです。

### 3.1 シートの設定

| キー | 例 | 意味 |
|---|---|---|
| `name` | `name: 売上` | シート名 |
| `cols` | `cols: A=120 B:D=80` | 列幅 (px, 96dpi) |
| `rows` | `rows: 1=28 5:6=40` | 行高 (px)。未指定の行は内容に合わせて自動 |
| `default-col` / `default-row` | `default-col: 20` | このシートの既定の列幅・行高 |
| `freeze` | `freeze: B2` | ウィンドウ枠の固定（指定セルの左上を固定） |
| `merge` | `merge: A5:C5 E1:F2` | セル結合 |
| `gridlines` | `gridlines: off` | 枠線の表示 |
| `hide-cols` / `hide-rows` | `hide-cols: C E:G` | 非表示 |
| `state` | `state: hidden` | シートの非表示 |
| `tab` | `tab: #FF0000` | シート見出しの色 |
| `print-area` | `print-area: A1:H40` | 印刷範囲 |
| `repeat-rows` / `repeat-cols` | `repeat-rows: 1:2` | 印刷タイトル |
| `breaks` / `col-breaks` | `breaks: 20 40` | 手動改ページ（その行・列の後ろ） |
| ページ設定 | 4 章参照 | シート単位の上書き |

### 3.2 書式ルール

```
A1:D1, A9 { bold; fill: #EEEEEE; align: center }
B:B { format: "0.00" }          ← 列全体
3:3 { fill: #FFF2CC }           ← 行全体
```

上から順に適用され、後のルールが優先されます。

| 宣言 | 値 |
|---|---|
| `bold` `italic` `strike` `wrap` `shrink` `vertical` | 付けると有効。`bold: no` で解除 |
| `underline` | `underline` / `underline: double` |
| `font` | `font: "MS PGothic"` |
| `size` | pt。`size: 10.5` のような小数も可 |
| `color` `fill` | `#RRGGBB` / `none` |
| `align` | `left` `center` `right` `justify` `fill` `center-across` `distributed` `general` |
| `valign` | `top` `middle` `bottom` `justify` `distributed` |
| `indent` | 字下げの段数 |
| `rotate` | -90〜90（度） |
| `vertical` | 縦書き |
| `shrink` | 縮小して全体を表示 |
| `format` | Excel の表示形式コード（`"#,##0;[Red]-#,##0"`） |
| `border` | 四辺。`border: thin #000000` |
| `border-top` `-right` `-bottom` `-left` | 一辺。`none` で消去 |
| `diagonal-up` `diagonal-down` | 斜線 |

罫線の種類（Excel の 13 種すべて）:
`hair` `thin` `dotted` `dashed` `dash-dot` `dash-dot-dot` `medium` `medium-dashed`
`medium-dash-dot` `medium-dash-dot-dot` `slant-dash-dot` `thick` `double`

### 3.3 オブジェクト（Mermaid・画像）の設定

| キー | 例 | 意味 |
|---|---|---|
| `at` | `at: F2` / `at: F2+12,4` | 左上を合わせるセル（＋px オフセット） |
| `size` | `size: 480x320` | 大きさ (px) |

`at` が無いオブジェクトは表の下に順に並びます。オブジェクトは、同じファイル内で直前にある表（シート）に属します。

Mermaid ブロックの中では `{{...}}` でシートの値を参照できます（グラフがデータに追従します）。

| 記法 | 展開結果 |
|---|---|
| `{{B2}}` `{{売上!B2}}` | セルの表示値 |
| `{{B2:B5}}` | `[10, 20, 30, 40]` |
| `{{pie A2:A5 B2:B5}}` | 行ごとの `"ラベル" : 値`（円グラフ用） |

## 4. ページ設定

文書全体はフロントマターの `mdxl:` に、シート単位は 3.1 のブロックに同じキーで書きます。

| キー | 例 | 意味 |
|---|---|---|
| `page` | `A4 landscape` / `B5` / `210x297mm` | 用紙と向き |
| `margin` | `20mm` / `20mm 15mm` / 上 右 下 左 | 余白（mm, cm, in, pt） |
| `header` / `footer` | `"&L見積書&C&P / &N&R&D"` | Excel と同じコード（`&L` `&C` `&R` `&P` `&N` `&D` `&T` `&A` `&F`） |
| `header-margin` / `footer-margin` | `8mm` | |
| `scale` | `85%` / `fit-width` / `fit-page` / `fit 2x0` | 拡大縮小・ページに合わせる |
| `center` | `horizontal` / `vertical` / `both` | ページ中央 |
| `print-gridlines` / `print-headings` | `on` | |

フロントマターのみのキー: `font`（既定フォント）、`font-size`、`default-col`、`default-row`、
`names:`（名前の定義。`TaxRate: Sheet1!$B$1`）。

## 5. 改ページ

行に `+++` だけを書くと改ページです。次も同じ意味で読み込みます:
`<!-- pagebreak -->`、`\newpage`、`\pagebreak`、`{{< pagebreak >}}`、
`<div style="page-break-after: always"></div>`、`<div class="page-break"></div>`。

長い文書はディレクトリ形式（`1.md`, `2.md`, …）に分けられます。`mdxl split` / `mdxl join` で相互変換できます。

## 6. 互換性の方針

- 知らないキーや、どの要素にも付かない `<!-- mdxl -->` ブロックは、消さずにそのまま書き戻します。
- 保存結果は決定的です（同じ内容なら同じテキスト）。開いて保存しても、正規形の文書は 1 バイトも変わりません。
- 標準 Markdown への書き出しでは、数式は計算結果に、`{{...}}` は値に置き換わり、`<!-- mdxl -->` は取り除かれます。
