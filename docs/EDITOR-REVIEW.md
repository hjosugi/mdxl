# 表計算エディタの操作と画面の検証

v0.1.1 の検証には、発注と集計の 2 シートを持つ発注書を使った。数量を 3 から 4 に変更したとき、金額と別シートの合計がともに 4200 から 5600 になり、保存後も同じセルを編集できることを確認した。[発注書の元データ](../examples/order.md)・[ブラウザ回帰テスト](../tests/browser.mjs)

## 選択と編集

| 操作 | v0.1.0 で再現した問題 | v0.1.1 の確認方法 |
|---|---|---|
| セルのメモを開いてから別のセルを押す | メモ欄がグリッドを押し下げると、画面の B2 を押しても B3 を選ぶことがあった | 320、390、1280 px 幅で、列・行の見出しから求めた B2 をクリックまたはタップし、名前ボックスと数式バーを照合 |
| 数量 C2 で書式設定を開いて Delete | ダイアログの背後で数量 3 が消えた | ダイアログに初期フォーカスを置き、Delete、Esc の後も C2 が 3 であることを検証 |
| A1:B2 を選んで Enter を 4 回 | 選択範囲が縮み、最後は範囲外へ移動した | 範囲を保持し、アクティブセルが A2 → B1 → B2 → A1 と移ることを検証 |
| リスト入力と編集中の保存 | 現在の値「確認中」が選択肢の初期表示に出ず、セル編集中の Ctrl+S が効かなかった | リストの初期値を照合し、セル編集の途中で保存した Markdown を開いて値を確認 |
| 行高・列幅・フィル | グリッドのスクロール領域がハンドルへの入力を遮った | 見出しの境界を実際にドラッグし、変更後のセル選択と相対参照のコピーを検証 |
| 右下のセルのメニュー | 項目が画面の下と右にはみ出し、Esc で閉じられなかった | メニュー全体が画面内に収まり、Esc でグリッドに戻れることを確認 |

LibreOffice Calc 26.8.3.1 でも同じ XLSX を開いた。`A1:B2` の選択範囲は Enter を 4 回押した後も維持された。C2 の書式ダイアログで Delete を押して閉じると数量は 3 のままで、D2 の数式は `=C2*1400`、値は 4200 だった。[Calc の操作仕様](https://help.libreoffice.org/latest/en-US/text/scalc/04/01020000.html)・[Calc の UI 実装](https://github.com/LibreOffice/core/tree/master/sc/source/ui)

## 画面・入力・ファイル

320 px 幅で発注書の B2 を選び、メモを開いた時の比較。数式入力欄の幅は 16 px から 120 px になった。表示切替とシートタブも同じ画面から押せる。

| v0.1.0 | v0.1.1 |
|---|---|
| ![修正前はメモと数式が同じ行で幅を取り合う](editor/note-320-v0.1.0.png) | ![修正後は数式とリストが同時に見え、メモはその下にある](editor/note-320-v0.1.1.png) |

デスクトップでは数式バー、列・行見出し、シートタブ、ステータスバーの位置を比較できる。[mdxl の初期画面](editor/desktop.png)・[同じ発注書を開いた Calc](editor/calc.png)

`node tests/browser.mjs dist /path/to/mdxl /path/to/chromium --screenshots /tmp/mdxl-screens` で、通常の回帰テストと同時にデスクトップの初期画面と 320 px のメモ表示を撮影できる。

Windows と macOS の CI は、それぞれで作った ZIP から GUI を起動してウィンドウを確認する。ランナーが画面の取得を許可し、ブックが描画されたときは、`editor-<target>` の成果物に PNG を保存する。[ネイティブ版の検証実行](https://github.com/hjosugi/mdxl/actions/workflows/native.yml)

小さい Windows デスクトップでは、初期ウィンドウの下にタスクバーが重なり、シートタブが隠れることがあった。Windows では OS の作業領域へ最大化して起動する。ウィンドウを撮影できる環境では、ブックのヘッダーとステータスバーの両方が画像内にあることも検査する。

- **画面幅**　Chromium の 320×568、390×844、768×1024、844×390、1280×800、1440×900 で撮影した。表示切替を常に見える位置に置き、狭い画面ではメモを数式バーの下に配置した。シートタブ、ステータスバー、ページ設定の適用ボタンまで操作した。Linux ネイティブ版の GTK テーマで拡大率の文字が淡くなったため、倍率欄には濃い文字色と白い背景を指定した。
- **キーボード**　F2、入力確定と取消、範囲選択、コピーと切り取り、2×2 の貼り付け、日本語の未確定文字からの確定、元に戻す・やり直すを実行した。F6 で主要領域を移動でき、シートタブは矢印、Home、End で切り替えられる。[Excel のショートカット](https://support.microsoft.com/ja-jp/accessibility/excel/keyboard-shortcuts-in-excel)・[Google スプレッドシートのショートカット](https://support.google.com/docs/answer/181110?hl=ja)
- **支援技術に渡す情報**　Chromium のアクセシビリティツリーでグリッド、行と列の見出し、セル、シートタブ、ツールバーを確認した。入力欄にはシート名、番地、表示値が入る。スクリーンリーダーでの実機読み上げは今回の対象外。[Excel の画面移動と読み上げ](https://support.microsoft.com/en-us/accessibility/excel/use-a-screen-reader-to-explore-and-navigate-excel)
- **ファイル**　発注書の XLSX 入出力、別シート再計算、ふりがな、メモ、リスト入力、条件付き書式、PDF に添付した元データの復元を試験した。画像を含まず 1 個の Markdown に収まるブックでは、ブラウザ内の自動保存から編集内容を復元できる。[フォーマット仕様](FORMAT.md)
- **印刷**　厚生労働省の履歴書について、Excel 2016 で作成した参照 PDF と出力をページ単位で比較する。A3 は 1 ページ、A4 は 2 ページ。代替フォント、文字や罫線の位置に描画差が残る。[入力資料、比較方法と許容差](../tests/excel/README.md)

Excel と Google スプレッドシートについては、公開された画面と操作説明を比較に使用した。Google の公開サンプルでも列文字・行番号・データの配置を確認した。実際に同じ発注書を開いて編集したアプリは mdxl と Linux 版 Calc。スマートフォン幅は Chromium のタッチエミュレーションで検証した。[Google スプレッドシートの画面ガイド](https://support.google.com/a/users/answer/9300022?hl=ja)・[Google の公開サンプル](https://docs.google.com/spreadsheets/d/1BxiMVs0XRA5nFMdKvBdBZjgmUUqptlbs74OgvE2upms/edit)

## 他の表計算ソフトと Rust 実装の調査

| 参考資料 | エディタの設計・検証に生かした点 |
|---|---|
| LibreOffice | Calc はセル選択、入力、書式の挙動を同じ発注書で照合できる。公式の Rustmaker は UNO 型から Rust バインディングを生成する。LibreOfficeKit の Rust ラッパーはインストール済みの LibreOffice をアプリから利用する手段になる。[LibreOffice](https://github.com/LibreOffice)・[Rustmaker](https://github.com/LibreOffice/core/tree/master/codemaker/source/rustmaker)・[LibreOfficeKit の Rust バインディング](https://github.com/undeflife/libreoffice-rs) |
| libreoffice-pure | Rust で独立した読み書き・変換を実装し、対応範囲を形式別に公開している。mdxl でもファイルを開けることと数式・書式・印刷を往復できることを個別に検証した。[プロジェクトの対応状況](https://github.com/clark-labs-inc/libreoffice-rs/blob/main/STATUS.md) |
| ibisOffice | Rust と GPUI を使うネイティブの Office エディタ。プロジェクトが公表する画面表示と PDF 書き出しの測定条件を参考に、mdxl でも画面の確認と Excel 参照 PDF の比較を分けた。[ibisOffice](https://github.com/ibisjp/ibis-office) |
| GenOffice Sheets | 表計算画面に Univer を使い、XLSX を扱うデスクトップ版を提供する。mdxl では、グリッドで編集したブックを出力し、そのファイルを独立した CLI で読み直して値を照合した。[GenOffice](https://github.com/genspark-ai/genoffice) |
| ONLYOFFICE | 書式、グラフ、フィルター、ピボットテーブル、共同編集など、一般的な表計算製品の機能範囲を確認した。今回の mdxl の互換性試験が扱う範囲は上表に示した操作とファイルに限る。[Spreadsheet Editor](https://www.onlyoffice.com/sheets) |
| Qiita の Rust・Wasm・Go と UNO の記事 | 著者が Python と LibreOffice の環境差で遭遇した問題と、解決策の構想を記している。mdxl の配布確認では、各 OS で ZIP を展開し、そこから CLI とエディタを起動する。[元記事](https://qiita.com/tonkun4os/items/3b8764b5c3e46d01f333) |
| GitHub の `microsoft-excel-free` トピック | ライセンス認証や再配布を掲げる登録も含まれる。表計算機能の評価には、開発元のソースと上記の公式ドキュメントを使用した。[指定のトピック](https://github.com/topics/microsoft-excel-free) |
