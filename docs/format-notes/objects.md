# 製品属性・アセンブリ参照・図面文字

`inspect --json` の `value.metadata` に、読み取れた文書の種類に応じて `product` または `drawing` が入る。`decode --json` では `value.document.metadata` を参照する。対応するオブジェクトが出力されない場合は `scopes` と `report.diagnostics` を確認する。

## 対象ストリーム

[外側ディレクトリの親子表](container.md)と[ストレージ宣言](metadata.md)を先に検査する。ルート直下の `CATIA1` と、その直下の `03` で始まる `CATStorageProperty` がそれぞれ一意に決まり、文書宣言が1件だけの場合に次へ進む。

| 文書宣言 | 採用する内容 |
| --- | --- |
| CATPart | `CATProdCont` のコンテナ宣言に対応する `Cont_…` |
| CATProduct | 文書宣言と同じ親の `Data` のうち、型、文書ID、所有者を検査した `CATProdCont` のブロック |
| CATDrawing | `CATDrwCont` のコンテナ宣言に対応する `Cont_…` |

CATPartとCATDrawingでは、コンテナ宣言の型と名前が一致し、識別子が1個あることを確認する。16バイトの識別子をビッグエンディアンの4語に分け、小文字16進数で `a_b_cccccccc_d` の形にする。第3語だけを8桁にゼロ埋めする。この名前のストレージ直下で宣言と内容を照合する。CATPart内に図面用コンテナの宣言があっても文書種別は変わらない。

CATProductの `Data` は8バイト単位の長さでレコードとフィールドを順に読み、各レコードの終端を検査する。対象レコードは番号1〜5の5フィールドで、型は順に `006c`、`2081`、`00f7`、`20c0`、`3ffc`。型名の組 `CATProdCont` と `CATFeatCont`、文書IDを照合する。第4フィールドは72バイトで、先頭の1と `V5USERID`、長さ11の語と `CATProdCont` を含む末尾を検査する。一意に決まったレコードの第5フィールドを読む。

## フレームと辞書

対象のOSMX形式は先頭の版バイトが `a4`、`a5`、`a7` のもの。以後の整数は特記しない限りリトルエンディアン。`7c NN` のフレームにはヘッダ6バイトを含む全長がu32で続く。

1. ヘッダの辞書位置はOSMX先頭からの相対値。`7c 0c` に続く整数を実体IDの上限とする。
2. `7c 04` 内の `7c 05` 列と終端 `de`、`7c 08` 内の `7c 09` 列を読み、同じ順番のレコードを対にする。件数、各領域の終端、実体IDの増加を検査する。対象の実体は `7c 06` の定義、`7c 07` の属性、末尾の情報を持ち、グラフ側に `7c 0a` のリンク列を持つ。
3. `7c 0b` と `fe` の直後が辞書位置と一致することを確認する。`7c 02` は個数に続いて重複のないUTF-8文字列を持つ。先頭の1バイト長は長さ自身を含み、0の場合は後続のu32を文字列のバイト数として読む。CATProductのフィールド末尾だけは8バイト境界までのゼロ詰めを許す。
4. 個数などの整数は `81..d0` なら先頭値から `81` を引く。`d1..e4` なら先頭値から `d1` を引いた値を上位バイトとし、次の1バイトを下位バイトとする。`80` の場合は次のu32を使う。
5. 辞書の参照番号は1始まり。`34..fd` なら先頭値から `33` を引き、`32` なら次のu32を使う。`fe` は文脈により値なし、または終端を表す。203番は `32 cb 00 00 00` で参照する。値なしと辞書に格納された空文字は区別する。

`CatalogText.source` は参照のバイト列、`dictionary_source` は長さを除く文字列本体を指す。`ObjectSource` の `entity` と `graph` は対になった2つのフレーム全体を指す。`record_index` は未解釈の行も含む0始まりの順番。`entity_id` は当該ストリーム内の識別子。各位置は論理範囲と、元ファイルの物理範囲列を持つ。

## 製品とアセンブリ

ルートの `ASMPRODUCT` は `_RefProduct` が自分自身を指し、`_PartNumber` が定義名と同じ辞書項目を参照する場合に採用する。これは同じ辞書内での整合性検査である。`_Revision`、`_Nomenclature`、`_DescriptionRef`、`_Definition`、`_Source` も、同じ実体の型付き属性に明示された値だけを返す。属性は先頭から型に応じて読み、バイナリ値の途中から探索を再開しない。リンクは値側の型と `fe`、グラフ側の同じ属性の参照列を照合する。たとえば `_RefProduct` は `c117`、`_Component` は `e41a` または `f41a` に限定する。

- `instances` は `_Component` の順序を保つ。各インスタンスの所属を親のリストと子の親IDで照合し、`_InstanceName` と定義名を区別する。
- 外部参照の `reference_id_hex` は16バイトの識別子。`reference_key` はグラフ内の参照に続く整数。`reference_entity_id` は参照先の実体ID。`other_components` にある名前のない下位参照も、所属インスタンスと同じ識別子・キーを持つことを確認する。
- `link_ordinal` は `links.items` の0始まりの添字。文書と同じ親のリンク表で、先頭の `GenericLocate` を除く件数が宣言数と `24` タグの索引表の長さに一致し、各キーが一意であることを確認する。索引の `i` 番にキーがあれば `items[i+1]` の `CATIA` ロケータで文書型と `03` に続く識別子も照合する。同じ識別子を持つ別ファイルがあるため、識別子の一致だけで選択しない。対応が決まらなければ `null` とする。保存されたパスを開く処理はない。
- `position_candidates` は `_BagRepsList` と親IDが一致する `PRDBAGREP` から採用する。参照するコンテナの識別子とキーも照合する。`_Position` は下限0、長さ12で、`e8` は0、`e7` は1、`e6` は後続の有限なbinary64を表す。`components` は格納順。欠落時は空の配列を返す。軸の向き、単位、親座標系と絶対座標系の区別、変換の合成は未検証。

## 図面文字

`DrwDrawing` から `SheetList`、`ViewList`、`DrwDressUp`、`DrwTextList` の順にたどる。各対象で逆向きの親IDと重複を検査する。表の `CellList`、投影などの `Operator` に付随する `Sketch`、吹き出しの `Text1` と `Text2` も対象とする。ビュー名は `Name` が指す `String` の末尾から、シート名は明示された `Alias` から読む。

`texts` は `DrwText` の実体レコード順で、同名や同じ本文の繰り返しを保持する。`view_id` からビューを、ビューの `sheet_id` からシートを引ける。表のセルは `table_id`、吹き出しの文字は `callout` を持つ。`alias` は `DrwAliasName` の明示値がある場合だけ返す。

`rtf.value` に元の `RTFString` を保持する。`text` は観測したフォント表・色表に続く書式付き文字列、改行、エスケープ、フィールドの保存済み表示値に対応する。区切りの空白を1文字だけ消費し、本文の先頭空白を残す。式の再評価や描画は行わない。認識できない書式ではその文字の `text` を `null` とし、空の本文は `""` とする。

## 診断と参照資料

所有者を特定できなければ値を割り当てない。フレーム、辞書参照、親子関係、型付き値が不正な場合は対象の出力を取り消し、ストリーム全体の範囲を保持する。旧SPEC形式と未対応のOSMX版では、格納位置を保持して `unsupported` とする。`metadata.product_link_unresolved` と `metadata.drawing_text_unsupported` では当該scopeを `incomplete` とし、確認できたローカルの情報を保持する。リソース上限を超えた場合は検査を拒否する。

フレームと辞書の調査では、cadmpeg projectの[CATIA形式資料7.2〜7.3](https://github.com/cadmpeg/cadmpeg/blob/e57c11d6f655a60b37527f41ca452715e78e974c/docs/formats/catia.md#L1735-L1752)と[辞書参照の記述](https://github.com/cadmpeg/cadmpeg/blob/e57c11d6f655a60b37527f41ca452715e78e974c/docs/formats/catia.md#L1922-L1945)を参考にした。資料のライセンスは[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。本実装は所有者・長さ・参照の照合条件を独自に検証した。図面の照合方法は [BackgroundViewTexts](https://github.com/kantoku-code/CATIA_V5-BackgroundViewTexts/blob/89842b549b52606a7ceb0bec93df8d6e2dc2a7ff/script/BackgroundViewTexts.CATScript#L94-L128) の出力に合わせている。
