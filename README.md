# mdxl

**Excel のように使えて、中身はぜんぶ Markdown** の表計算ソフトです。

- 表は GFM の表、セルには Excel と同じ数式（`=SUM(B2:B4)`）。関数もショートカットも Excel のまま。
- 列幅・結合・罫線・表示形式・ページ設定は、表の直後の `<!-- mdxl ... -->` コメントに記録。どの Markdown ビューアでも普通に読めます。
- 図形・グラフは Mermaid、画像は `image/` に配置。
- 長い文書は改ページ記号 `+++`、またはディレクトリ + `1.md`, `2.md`, … に分割。
- Excel (xlsx)・PDF・標準 Markdown と相互変換。日本特有の「Excel 方眼紙」も崩さないことを目標にしています。
- Rust 製。デスクトップ・モバイル・Web で動きます。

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

> 開発初期です。現在の対応状況は [Issues](https://github.com/hjosugi/mdxl/issues) を参照してください。

## ドキュメント

- [フォーマット仕様](docs/FORMAT.md)
- [先行事例調査と Excel 方眼紙の要件](docs/RESEARCH.md)

## 構成

| crate | 役割 |
|---|---|
| `mdxl-core` | フォーマットの読み書き、数式エンジン（[IronCalc](https://www.ironcalc.com/)）、編集操作、HTML 描画 |
| `mdxl-xlsx` | Excel (xlsx) との変換 |
| `mdxl-pdf` | PDF との変換 |
| `mdxl-cli` | 変換コマンド `mdxl` |
| `mdxl-app` | エディタ本体 |

## ライセンス

MIT
