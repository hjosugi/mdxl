# Excel の印刷結果と比較する

厚生労働省「マイジョブ・カード」の履歴書 A3・A4 について、同じ配布ページの XLSX と PDF を対にして使います。参照 PDF の作成アプリは Microsoft Excel 2016 です。初回は 4 ファイルを取得し、以降はキャッシュを使います。公開様式の更新を検出するため、元ファイルの SHA-256 を検証します。[様式のダウンロード](https://www.job-card.mhlw.go.jp/guidance/download_blank)

CLI、Python 3.10 以降、Pillow、Poppler の `pdftoppm` と日本語フォントを用意して実行します。

```sh
cargo build --locked -p mdxl-cli
python3 tests/excel/compare.py --mdxl "${CARGO_TARGET_DIR:-target}/debug/mdxl" \
  --cache /tmp/mdxl-corpus --diff-dir /tmp/mdxl-diffs
```

テストは各ページを 72 dpi のグレースケールに変換します。用紙の各辺は丸め誤差 1 ピクセルまで、ページ数は完全一致を要求します。さらにインク領域の平均輝度差（`ink_diff`）、インクの総量比（`ink_ratio`）、8 ピクセル単位での位置ずれ（`layout_diff`）をページごとの基準値と比較します。空白ページや余分な改ページも失敗になります。差分画像では白い部分ほど明るさの差が大きくなります。

`baseline.json` は現状のレイアウトの退行を検出するための基準です。Excel と同じピクセルを要求するには `--strict` を付けます。配布 PDF と XLSX には原資料の違いもあります。例えば A4 の PDF には XLSX の印刷範囲（51 行目まで）の外側にある注記が載っています。

Noto CJK の代替フォントと Poppler 26.11.0 を使った Linux での測定結果です。

| 様式 | ページ | インク領域の平均差 | インク総量比 | 8 px 単位の位置ずれ |
|---|---:|---:|---:|---:|
| A3 | 1 / 1 | 0.775 | 0.989 | 0.781 |
| A4 | 1 / 2 | 0.758 | 0.976 | 1.137 |
| A4 | 2 / 2 | 0.764 | 0.978 | 0.983 |
