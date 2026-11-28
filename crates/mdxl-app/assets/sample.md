---
title: mdxl へようこそ
mdxl:
  page: A4 portrait
  margin: 15mm
  footer: "&C&P / &N"
---

# 売上

セルをクリックして入力、`=` で数式。データはぜんぶこの Markdown に保存されます。

| 品目 | 単価 | 数量 | 金額 |
|:--|--:|--:|--:|
| りんご | 120 | 3 | `=B2*C2` |
| みかん | 80 | 10 | `=B3*C3` |
| ぶどう | 450 | 2 | `=B4*C4` |
| 合計 | | `=SUM(C2:C4)` | `=SUM(D2:D4)` |

<!-- mdxl
cols: A=120 B:D=84
freeze: A2
A1:D1 { bold; color: #FFFFFF; fill: #1F6F43; align: center }
A5:D5 { bold; fill: #E8F3EC; border-top: double #1F6F43 }
B2:B5, D2:D5 { format: "\"¥\"#,##0" }
A1:D5 { border-bottom: hair #7F7F7F }
-->

```mermaid
pie title 売上構成
{{pie A2:A4 D2:D4}}
```
<!-- mdxl at: F1; size: 340x250 -->
