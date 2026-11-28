---
title: 申請書
mdxl:
  page: A4
  margin: 10mm
  header: "&L様式第1号&R&D"
  footer: "&C&P / &N"
  scale: fit-page
  center: horizontal
  font: MS PGothic
  font-size: 10.5
  default-col: 18
  default-row: 18
  names:
    TaxRate: 見積!$B$1
---

# 申請書

| 申請書 | | | | | | | | | | | |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 氏名 | | | | 山田 太郎 | | | | | | | |
| 摘要 | | | | 2 行目<br>折り返し | | | | | | | |
| | | | | 12345 | | | | TRUE | #N/A | '007 | 2024-01-15 |

<!-- mdxl
rows: 1=36 2:3=27
merge: A1:L1 A2:D2 A3:D3 E2:L2 E3:L3
gridlines: off
hide-cols: N:P
hide-rows: 9
tab: #FF0000
print-area: A1:L40
repeat-rows: 1:1
breaks: 20
A1:L1 { bold; size: 16; align: center; valign: middle; border-bottom: double #000000 }
A2:D3 { fill: #D9D9D9; align: distributed; valign: middle; border: hair #000000 }
E2:L2 { shrink; valign: middle; border: dotted #000000 }
E3:L3 { wrap; valign: top; border-top: dashed #FF0000; border-right: medium #000000; border-bottom: thick #000000; border-left: dash-dot #000000 }
A4 { vertical; valign: top; diagonal-up: thin #000000 }
E4 { format: "#,##0"; indent: 1; align: left; underline: double; italic; strike; color: #FF0000; font: "Meiryo"; size: 9 }
I4 { rotate: 45; border: medium-dash-dot-dot #0000FF }
J4 { rotate: -30; diagonal-down: slant-dash-dot #000000; diagonal-up: slant-dash-dot #000000 }
-->

+++

# 見積

| 税率 | 10% |
|---|---|
| 単価 | 1200 |
| 税込 | `=B2*(1+TaxRate)` |
| 参照 | `=申請書!E4*2` |

<!-- mdxl
default-col: 80
cols: A=120
freeze: B2
state: hidden
page: landscape
scale: 85%
B:B { format: "#,##0.00" }
3:3 { fill: #FFF2CC }
B1 { format: "0%" }
-->
