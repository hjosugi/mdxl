# 発注

| 品目 | 状態 | 数量 | 金額 |
|---|---|---|---|
| 東京 | 確認中 | 3 | `=C2*1400` |

<!-- mdxl
cols: A:B=100 C:D=80
when D2 > 4000 { fill: #FFC7CE }
list: B2 ["確認中","確定"]
note: A2 {"author":"担当","text":"本社分"}
rich: A2 {"runs":[{"text":"東京","bold":true,"color":"#225588"}],"ruby":[{"start":0,"end":2,"text":"とうきょう"}]}
pattern: C2 {"kind":"lightDown","fg":"#225588","bg":"#FFFFFF"}
-->

+++

# 集計

| 項目 | 合計 |
|---|---|
| 発注金額 | `=発注!D2` |
