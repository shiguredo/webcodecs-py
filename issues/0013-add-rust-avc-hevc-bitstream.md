# Rust コアクレートに H.264 / H.265 のビットストリーム処理を実装する

- Priority: Medium
- Created: 2026-12-16
- Completed: 2026-12-18
- Model: Opus 5.5
- Branch: feature/add-rust-avc-hevc-bitstream
- Polished: 2026-12-17
- Deps-Closed: 0008

## 目的

PyO3 + maturin への移行 (全体の計画は 0008 を参照) の一段階として、H.264 / H.265 のビットストリーム処理を Rust コアクレートに実装する。対象はパーサ、description (avcC / hvcC) の生成、Annex B と長さ前置形式の相互変換。

これらは次の 2 つに必要になる。

- 独自拡張として Python に公開しているパーサ関数の移植
- 0014 / 0015 / 0016 の H.264 / H.265 対応エンコーダー・デコーダーでの共通処理

## 現状

### Python に公開しているパーサ (docs/PYTHON_INTERFACE.md の独自拡張)

- `src/bindings/avc_parser.cpp` の `init_avc_parser` が公開している関数: `parse_avc_annexb` / `parse_avc_description` / `parse_avc_sps` / `parse_avc_pps`
- `src/bindings/hevc_parser.cpp` の `init_hevc_parser` が公開している関数: `parse_hevc_annexb` / `parse_hevc_description` / `parse_hevc_vps` / `parse_hevc_sps` / `parse_hevc_pps`
- 公開している型
  - enum: `AVCNalUnitType` / `HEVCNalUnitType`
  - 戻り値: `AVCSpsInfo` / `AVCPpsInfo` / `AVCNalUnitHeader` / `AVCAnnexBInfo` / `AVCDescriptionInfo` / `HEVCVpsInfo` / `HEVCSpsInfo` / `HEVCPpsInfo` / `HEVCNalUnitHeader` / `HEVCAnnexBInfo` / `HEVCDescriptionInfo`
  - `*AnnexBInfo` / `*DescriptionInfo` の `sps` / `pps` (H.265 では `vps` も) は、最後に解析に成功したパラメーターセットの解析結果を持つ。`nal_units` は、ヘッダーを読める NAL ユニット (H.265 では 2 バイト以上) のヘッダーの解析結果。`parse_hevc_annexb` / `parse_hevc_description` は 2 バイト未満の NAL ユニットを飛ばす。`parse_avc_description` は長さ 0 の PPS でそれ以降の読み取りをやめるが、長さ 0 の SPS では途中で切れた SPS と同じく SPS の配列を抜け、直後のバイトを numOfPictureParameterSets として読む
  - `parse_*_annexb` が使う `find_annexb_nal_units` は、4 バイト未満のデータと開始コードのないデータを NAL ユニット 0 個として扱い、最初の開始コードより前のバイトを読み飛ばし、空の NAL ユニットを捨てる。いずれも例外にしない
  - `parse_*_annexb` / `parse_*_description` は、パラメーターセットの解析に失敗しても例外を投げずに無視する (`catch (...)`)。`lengthSizeMinusOne` は検査せずに `length_size` として返し、avcC の PPS の配列より後ろの欄は読まない
  - `parse_*_annexb` / `parse_*_description` は、空のデータと、最小の長さ (avcC は 7 バイト、hvcC は 23 バイト) に満たない description を `std::invalid_argument` (Python では `ValueError`) にする。tests/test_avc_parser.py / test_hevc_parser.py は `parse_*_annexb(b"")` が `ValueError` になることを期待している
- 内部だけで使う関数: `parse_avc_nal_unit_header` / `parse_hevc_nal_unit_header`、`src/bindings/bitstream_reader.h` (Exp-Golomb を含むビット単位の読み出しと、emulation prevention byte の除去)、`src/bindings/nal_utils.h` の `find_annexb_nal_units` (`parse_avc_annexb` / `parse_hevc_annexb` だけが使う Annex B の分割)
- 関連する Python テスト: tests/test_avc_parser.py / test_hevc_parser.py / prop_avc_parser.py / prop_hevc_parser.py、tests/test_hwa.py (`parse_avc_description` などで出力を確認している)

### エンコーダー・デコーダー内部の処理

Annex B の分割と形式の変換は、エンコーダー・デコーダーごとに独自のループで書かれている。末尾のゼロの扱いもそろっていない。

- NVIDIA: `video_encoder_nvidia.cpp` の `VideoEncoder::init_nvenc_encoder` (SPS / PPS を取り出すときに末尾のゼロを除く)
- Intel VPL: `video_encoder_intel_vpl.cpp` の `VideoEncoder::build_vpl_description` 内の `extract_nalus` ラムダ
- Apple Video Toolbox のデコーダー: `video_decoder_apple_video_toolbox.cpp` の `create_format_description` (Annex B からパラメーターセットを取り出す) と `create_sample_buffer` (Annex B から長さ前置形式に変換する)
- Apple Video Toolbox のエンコーダー: `video_encoder_apple_video_toolbox.cpp` の `vt_output_callback` (長さ前置形式から Annex B に変換する)

description の生成もエンコーダーごとに分かれている。

- Apple Video Toolbox: `video_encoder_apple_video_toolbox.cpp` の `extract_description` (CMFormatDescription から Apple が生成した avcC / hvcC を取り出す)
- NVIDIA: `video_encoder_nvidia.cpp` の `VideoEncoder::build_nvenc_description` (H.264) と `VideoEncoder::build_nvenc_hevc_description` (H.265)
- Intel VPL: `video_encoder_intel_vpl.cpp` の `VideoEncoder::build_vpl_description` (H.264 / H.265)

### C++ 実装が仕様と食い違っている箇所

既存の Python テストでは見つからないが、次の不具合がある。

- H.265 の SPS の sub-layer の profile_tier_level を読み飛ばしていない
  - `hevc_parser.cpp` の `parse_hevc_profile_tier_level` は、`sub_layer_profile_present_flag` / `sub_layer_level_present_flag` を読んだ後、「サブレイヤーのプロファイル・ティア・レベルは省略」として、フラグが 1 のときに続く sub_layer_profile (88 ビット) と sub_layer_level_idc (8 ビット) を読み飛ばさない
  - `sps_max_sub_layers_minus1 = 1` で両フラグが 1 の 1920x1080 の SPS を渡すと、`width=11878406 height=0 chroma_format_idc=255` のようなずれた値になる。入力によっては `RuntimeError` (`read_ue: Exp-Golomb 符号が長すぎる`) になる。フラグが 0 なら正しい値になる
  - shiguredo_mp4 の `src/bitstream/h265.rs` の `parse_sps` は sub-layer の 88 ビットと 8 ビットを読み飛ばしている (コメントで H.265 7.3.3 を参照している)
- `ue(v)` の値を値域の検査なしに `uint8_t` に入れている
  - `sps_id` / `chroma_format_idc` / `bit_depth_*` などが該当する。仕様の値域を外れる値もそのまま返し、255 を超える値は 8 ビットに切り詰める。H.264 の SPS で `chroma_format_idc` に 257 を入れると、1 として返し、4:2:0 として寸法を計算する
- 寸法の計算で符号なし整数が桁あふれする
  - `parse_avc_sps` の `sps.width = (pic_width_in_mbs_minus1 + 1) * 16 - (frame_crop_left_offset + frame_crop_right_offset) * crop_unit_x;` と、`parse_hevc_sps` の `sps.width -= ...` が該当する
  - 幅 320 の H.264 の SPS で `frame_crop_left_offset=200` とすると、`width=4294967216` になる
  - クロップがなくても、H.264 の SPS で `pic_width_in_mbs_minus1 = 0x10000000` とすると、`(pic_width_in_mbs_minus1 + 1) * 16` が桁あふれして `width=16` になる
- H.265 の `framerate` を設定していない
  - `parse_hevc_sps` は bit depth を読んだところで解析を終えるため、`framerate` は常に `None` になる
  - docs/PYTHON_INTERFACE.md の `HEVCSpsInfo` は `framerate` を「フレームレート（VUI から取得、存在する場合）」としている。H.264 は VUI の timing info から求めている
- `parse_hevc_nal_unit_header` の `is_irap` が nal_unit_type 16 から 21 (BLA_W_LP から CRA_NUT) だけを IRAP としている
  - H.265 の IRAP ピクチャは nal_unit_type が BLA_W_LP から RSV_IRAP_VCL23 (16 から 23) のもの。FFmpeg の `libavcodec/hevc/hevcdec.h` の `IS_IRAP` も 16 から 23 としている
  - `is_key_frame` は `is_irap` または VPS / SPS で真になるため、nal_unit_type が 22 / 23 のときは `is_key_frame` も偽になる
- 個別のパース関数 (`parse_avc_sps` / `parse_avc_pps` / `parse_hevc_vps` / `parse_hevc_sps` / `parse_hevc_pps`) に途中で切れたデータを渡すと、`RuntimeError` になるか、切れた位置によっては成功する
  - `bitstream_reader.h` の `read_bit` などが `std::runtime_error` を投げる
  - H.265 の SPS は bit depth を読んだところで解析を終えるため、それより後ろで切れていても成功する。tests/test_hevc_parser.py の `HEVC_SPS` (41 バイト) を 25 バイトに切っても 1280x720 を返す
  - H.264 の SPS は VUI を `reader.has_more_data()` で確かめながら読むため、VUI の先頭や timing info の直前で切れていても成功する
  - docs/PYTHON_INTERFACE.md の「エラー処理」は「不正なデータの場合は `ValueError` を送出します」としている
- 途中で切れた description と、avcC の長さ 0 の要素を正しく扱わない
  - `parse_avc_description` は SPS の配列が途中で切れるか長さ 0 の SPS が来るとループを抜けるが、データが残っていれば、その位置の 1 バイトを numOfPictureParameterSets として読み、PPS の解析に進む。長さ 0 の SPS が配列の最後の要素なら、その位置は本来の numOfPictureParameterSets なので正しく読めるが、配列の途中にあると残りの SPS を読まず、次の SPS の長さ欄の上位バイトを numOfPictureParameterSets として読む
  - `parse_avc_description` は長さ 0 の PPS が来ると、それより後ろの PPS を読まない
  - `parse_hevc_description` は内側のループだけを抜け、外側のループが切れた NAL ユニットの中身を次の配列として読む
  - その結果、切れた SPS の中身から PPS の解析結果を作り出すことがある
- NVIDIA と Intel VPL の hvcC の欄を SPS から取っていない
  - `build_nvenc_hevc_description` と `build_vpl_description` の H.265 の分岐は、profile を `profile_byte = sps[1] & 0x1F` として NAL ヘッダーの 2 バイト目から取っている
  - general_profile_compatibility_flags (`0x60, 0x00, 0x00, 0x00`)、general_level_idc (`0x5D` = 93)、chromaFormat (`0xFD`)、bitDepthLuma / bitDepthChroma (`0xF8`) などを固定値で書いている
  - 両エンコーダーは Main10 を選べる (`NV_ENC_HEVC_PROFILE_MAIN10_GUID` / `MFX_PROFILE_HEVC_MAIN10`) ので、そのときの hvcC が誤る。tests/test_hwa.py は Apple Video Toolbox の description だけを解析し、tests/test_nvidia_video_codec.py の `test_description` は description の先頭バイトとデコードの成否だけを確かめるため、既存のテストでは見つからない
- NVIDIA と Intel VPL の avcC が、profile_idc が 66 / 77 / 88 以外のときに必要な欄を書いていない
  - `build_nvenc_description` と `build_vpl_description` の H.264 の分岐は、PPS の後で終わる
  - ISO/IEC 14496-15 の AVCDecoderConfigurationRecord は、AVCProfileIndication が 66 / 77 / 88 以外のとき、chroma_format / bit_depth_luma_minus8 / bit_depth_chroma_minus8 / numOfSequenceParameterSetExt を続ける。shiguredo_mp4 の `src/boxes_sample_entry.rs` の `AvccBox` の encode も同じ条件でこれらの欄を書く

### 既存の Rust 実装

shiguredo_mp4 の `bitstream` モジュール (`mp4-rs/src/bitstream/h264.rs` / `h265.rs` / `nal.rs`) に Annex B の分割、長さ前置形式との相互変換、SPS の解析、avcC / hvcC を含む sample entry の生成がある。ただし以下が足りないため、パーサの移植には使えない。

- PPS / VPS の解析がない
- SPS の VUI (framerate) を読まない
- 寸法の上限が u16

## 設計方針

### モジュールと公開 API

- コアクレート (`crates/webcodecs-core/`) に次のモジュールを追加する。0008 の codec 文字列のパースとは別のモジュールにする
  - `src/nal.rs`: Annex B の分割、長さ前置形式との相互変換、長さの幅 (1 / 2 / 4 バイト) を表す型
  - `src/avc.rs`: H.264 の NAL ヘッダー / SPS / PPS の解析、Annex B と avcC の解析、avcC の生成
  - `src/hevc.rs`: H.265 の NAL ヘッダー / VPS / SPS / PPS の解析、Annex B と hvcC の解析、hvcC の生成
  - ビット単位の読み出しと emulation prevention byte の除去は private なモジュールにする
- Python に公開している 9 関数に対応する関数を、コアクレートの公開 API にする。0018 で PyO3 層から呼ぶ
  - 戻り値の型は Python の戻り値の型と同じフィールド名にする。フィールドの型は、仕様の値域が入る型にする (`ue(v)` は `u32` で読み、値域を検査してから狭める)
  - NAL ヘッダーの nal_unit_type は整数で返す。`AVCNalUnitType` / `HEVCNalUnitType` は Python 向けの定数なので、0018 の PyO3 層で定義する
- エラーは 0008 で定義するコアクレートの `Error` 型で返す
- 長さ前置形式との相互変換と avcC / hvcC の生成は、長さの幅を引数で受け取る
  - 長さの幅は 1 / 2 / 4 バイトだけを表す型にする (shiguredo_mp4 の `src/bitstream/nal.rs` の `LengthSize` と同じ。同型のコメントは ISO/IEC 14496-15 の lengthSizeMinusOne で 0 / 1 / 3 が有効、2 が reserved としている。実装時に一次資料で確かめてコードコメントに書く)
  - avcC / hvcC の解析結果の `length_size` は、現行と同じく lengthSizeMinusOne + 1 を検査せずに返す。既存の tests/prop_avc_parser.py の `prop_parse_avc_description_valid_box` が lengthSizeMinusOne に 2 を含めて解析の成功を期待しているため。変換に使うときは呼び出し側で長さの幅の型に変換し、3 はそこでエラーになる

### 振る舞いの基準

- Python に返すフィールドは現行と同じにする。正しい入力に対して返す値も、下記で直す sub-layer を含む H.265 の SPS、H.265 の `framerate`、nal_unit_type が 22 / 23 のときの `is_irap` / `is_key_frame` を除いて現行と同じにする
- 「C++ 実装が仕様と食い違っている箇所」に挙げた不具合は、C++ の振る舞いを移さず、以下のとおり正しい振る舞いで実装する
  - H.265 の SPS の sub-layer の profile_tier_level は、H.265 7.3.3 どおりに読み飛ばす
  - `ue(v)` / `se(v)` の値が H.264 / H.265 の意味規定 (semantics) の値域を外れる場合はエラーにする。値域の根拠は仕様の節番号をコードコメントに書く
    - 検査するのは、意味規定が定数で示す値域と、クロップが符号化サイズに収まることと、寸法の計算が `u32` で桁あふれしないことに限る
    - 対象は、Python に返す値 (sps_id / pps_id / chroma_format_idc / bit depth など) と、後に続く構文の読み方を決める値 (pic_order_cnt_type、log2_max_pic_order_cnt_lsb_minus4、num_short_term_ref_pic_sets、num_long_term_ref_pics_sps、num_ref_frames_in_pic_order_cnt_cycle など、ループの回数やビット幅になる値)
    - レベルから決まる上限 (H.264 の MaxDpbFrames、H.265 の MaxDpbSize など) と、クロップ以外で他の構文要素の値から決まる上限 (H.265 の st_ref_pic_set の num_negative_pics / num_positive_pics など) は検査しない。レベルや参照ピクチャの数を実際より低く書いたストリームも、現行と同じく解析できるようにするため。FFmpeg の `libavcodec/h264_ps.c` / `libavcodec/hevc/ps.c` も、参照フレーム数や num_negative_pics / num_positive_pics をレベルや他の構文要素の値ではなく固定の上限 (`H264_MAX_DPB_FRAMES` / `HEVC_MAX_DPB_SIZE` / `HEVC_MAX_REFS`) と比べている
    - ループの回数になる値を上限と比べなくても、各回で 1 ビット以上を読むため、データの終わりで途中切れのエラーになって読み取りは止まる。ループの回数でメモリを事前に確保しない
  - クロップが符号化サイズ以上になる場合はエラーにする。寸法の計算は桁あふれを検査する演算で行う
  - H.265 の SPS は VUI の vui_timing_info まで読み、`framerate` を `vui_time_scale / vui_num_units_in_tick` で返す (FFmpeg の `libavcodec/hevc/hevcdec.c` も時間の単位を `vui_num_units_in_tick / vui_time_scale` としている)。VUI や timing info がない場合は `None` を返す。VUI までの構文 (scaling_list_data、st_ref_pic_set など) は値を使わなくても H.265 7.3.2.2 どおりに読む
  - `is_irap` は nal_unit_type が 16 から 23 の場合に真にする。`is_key_frame` は現行と同じく `is_irap` または VPS / SPS で真にする
  - 個別のパース関数は、読む必要のある構文要素 (H.264 / H.265 の SPS では、VUI があれば timing info まで) の途中でデータが切れていたらエラーにする。Python の例外への対応付けは 0018 で docs/PYTHON_INTERFACE.md どおり `ValueError` にする
  - 途中で切れた description は、切れた位置で解析をやめ、そこまでの結果を返す。切れた位置からずれたまま読み直さない
- `parse_*_annexb` / `parse_*_description` は現行と同じく、パラメーターセットの解析に失敗しても (上記で新たにエラーにする値域外、クロップの超過、途中で切れたパラメーターセットを含む) 無視する。avcC の PPS の配列より後ろの欄も現行と同じく読まない。拡張欄のない High 系の avcC も、既存の tests/prop_avc_parser.py が解析の成功を期待している
- `parse_*_annexb` / `parse_*_description` は現行と同じく、空のデータと最小の長さに満たない description をエラーにする
- Annex B の分割は、開始コードの前のゼロ (leading_zero_8bits) と、NAL ユニットの後ろのゼロ (trailing_zero_8bits) を NAL ユニットに含めない (H.264 / H.265 の Annex B のバイトストリームの構文)
  - それ以外は現行の `find_annexb_nal_units` と同じく、開始コードのないデータを NAL ユニット 0 個として扱い、最初の開始コードより前のバイトを読み飛ばし、空になった NAL ユニットを捨てる。エラーにはしない。既存の tests/prop_avc_parser.py の `prop_parse_avc_annexb_valid_stream` は、末尾のゼロを除くと空になる NAL ユニットを含む入力も生成し、解析の成功を期待しているため
  - この分割は `parse_*_annexb` と、Annex B から長さ前置形式への変換の両方で使う
  - `parse_hevc_annexb` / `parse_hevc_description` は、現行と同じく 2 バイト未満の NAL ユニットを `nal_units` に含めない。`parse_avc_description` は、長さ 0 の SPS / PPS を hvcC と同じく飛ばして次の要素を読む。長さ前置の並びは長さ 0 の要素があっても崩れないため。長さ 0 の SPS が配列の最後の要素なら、結果は現行と同じになる
- 入力は信頼できないバイト列なので、パースでパニックしないこと、サイズを示す値で事前にメモリを確保しないことを守る (shiguredo-rust の `Vec::with_capacity` の規約)
- C++ 実装と Python パッケージ (`src/webcodecs/`) は本 issue では変更しない。上記の振る舞いの変化は 0018 で `CHANGES.md` に記載する (0018 の「0013 から引き継ぐ作業」)

### avcC / hvcC の生成

- 入力は種別ごとのパラメーターセットのリスト (avcC は SPS / PPS、hvcC は VPS / SPS / PPS。それぞれ開始コードを含まず、NAL ヘッダーを含む EBSP) と長さの幅で、出力は AVCDecoderConfigurationRecord / HEVCDecoderConfigurationRecord のバイト列とする
  - shiguredo_video_toolbox (0014) のキーフレームの出力 (`encoder/frame.rs`) が `sps_list` / `pps_list` / `vps_list` を種別ごとのリストで持つため、同じ形で受け取る
  - どれかのリストが空の場合、要素の nal_unit_type がリストの種別と違う場合、先頭の SPS の解析に失敗した場合はエラーにする
- 欄の値は先頭の SPS から導く。固定値にしない (shiguredo_mp4 の `build_hvc1_box` が使う `build_hvcc_box_and_visual` も先頭の SPS を代表値にしている)
  - avcC: AVCProfileIndication / profile_compatibility / AVCLevelIndication は SPS の profile_idc / constraint_set フラグ / level_idc から取る。profile_idc が 66 / 77 / 88 以外なら chroma_format / bit_depth_luma_minus8 / bit_depth_chroma_minus8 も SPS から取って書き、numOfSequenceParameterSetExt は 0 とする
  - hvcC: general_profile_space / general_tier_flag / general_profile_idc / general_profile_compatibility_flags / general_constraint_indicator_flags / general_level_idc は SPS の profile_tier_level から取る。chromaFormat / bitDepthLumaMinus8 / bitDepthChromaMinus8 は SPS から取る。numTemporalLayers は `sps_max_sub_layers_minus1 + 1`、temporalIdNested は `sps_temporal_id_nesting_flag` とする
  - hvcC の min_spatial_segmentation_idc / parallelismType は 0、NAL ユニットの配列の array_completeness は 1 とする。shiguredo_mp4 の `src/bitstream/h265.rs` の `build_hvcc_box_and_visual` と `build_hvc1_box` も同じで、コメントでは min_spatial_segmentation_idc を ISO/IEC 14496-15:2022 の 8.3.2.1.1、parallelismType を 8.3.2.1.3、hvc1 の array_completeness を 8.4.1.1.1 に基づくとしている
  - hvcC の avgFrameRate / constantFrameRate は 0 とする。shiguredo_mp4 は avgFrameRate の 0 を平均フレームレートの指定なし、constantFrameRate の 0 をフレームレートが一定かどうか不明としている (同 8.3.2.1.3)。どちらもパラメーターセットからは決まらないため
  - 節番号と値の意味は、実装時に一次資料で確かめてコードコメントに書く
- このため内部の SPS の解析は、Python に返すフィールドより多くの値 (general_profile_space、general_profile_compatibility_flags、general_constraint_indicator_flags、sps_temporal_id_nesting_flag など) を読む

### shiguredo_mp4 を使わない理由

shiguredo_mp4 には依存しない。PPS / VPS の解析などを mp4-rs に追加するより、WebCodecs 用途の処理として webcodecs-py に閉じる方が依存が少ない。0008 はコアクレートの通常の依存を shiguredo_libyuv だけとしている。

### テストと Fuzzing

- 単体テストは `crates/webcodecs-core/tests/test_nal.rs` / `test_avc.rs` / `test_hevc.rs` に置き、PBT で確かめられないものだけを書く (shiguredo-rust の規約)
  - tests/test_avc_parser.py / test_hevc_parser.py の固定のテストベクタの解析結果。PBT のパラメーターセットの組み立てとは独立に作られた入力で、組み立てと解析が同じ読み違いをしていないことを確かめる
  - 意図的なエラーの経路: 値域外の値、クロップの超過、寸法の桁あふれ、途中で切れたパラメーターセット、空のデータ、最小の長さに満たない description、avcC / hvcC の生成で空のリストや種別の違う要素を渡した場合
  - `parse_*_annexb` / `parse_*_description` が、解析に失敗したパラメーターセットを無視し、途中で切れた description では切れた位置までの結果を返し、avcC の長さ 0 の SPS / PPS を飛ばして次の要素を読むこと
  - Annex B の分割が、開始コードのないデータ、最初の開始コードより前のバイト、末尾のゼロを除くと空になる NAL ユニットをエラーにせずに扱うこと
  - レベルや他の構文要素の値から決まる上限を超える値 (レベルや参照ピクチャの数を実際より低く書いた SPS) を解析できること
- PBT は `crates/webcodecs-core/pbt/tests/prop_nal.rs` / `prop_avc.rs` / `prop_hevc.rs` に置き、正しい入力の性質を確かめる。任意のバイト列でパニックしないことは PBT では確かめず、Fuzzing で確かめる (shiguredo-rust の規約)
  - NAL ヘッダー: すべてのバイト値で、各欄が仕様どおりに取り出せる (`is_irap` / `is_key_frame` を含む)
  - Annex B: サンプリングした NAL ユニットの列を開始コードでつないで分割すると、元の列に戻る。サンプラーは、空でなく、最後のバイトが 0x00 でなく、emulation prevention を施した (バイト境界で 0x000000 / 0x000001 / 0x000002 が現れない) NAL ユニットを作る。長さの幅ごとに、長さ前置形式に変換してから Annex B に戻すと、元のバイト列の NAL ユニットの列に戻る
  - SPS / PPS / VPS: サンプリングした値から組み立てたパラメーターセットを解析すると、元の値と一致する。パラメーターセットの組み立て (ビット単位の書き込みと Exp-Golomb の符号化) はテストコードに置き、公開 API には追加しない
    - サンプラーは、H.265 の sub-layer の profile_tier_level (sps_max_sub_layers_minus1 が 1 以上で各フラグが 0 / 1 の両方)、VUI の有無と timing info の有無、クロップの有無を含める
  - avcC / hvcC: 種別ごとのリストから生成した description を解析すると、パラメーターセットの解析結果が最後の要素の解析結果と一致し、NAL ヘッダーの列と長さの幅が元と一致する。生成した description のヘッダーの欄が、先頭の SPS の値と一致する
- Fuzzing は cargo-fuzz で `crates/webcodecs-core/fuzz/` に置く
  - ルートの workspace の `exclude` に入れ、`cargo test` などの対象から外す (shiguredo_mp4 と同じ構成)
  - ターゲットは公開している 9 関数と、長さ前置形式との相互変換の 2 関数とする
  - `.github/workflows/rust.yml` で、fuzz クレートの `cargo fmt --check` / `cargo check --all-targets` / `cargo clippy --all-targets -- -D warnings` を ubuntu-24.04 の runner だけで行う。fuzz のコードはプラットフォームに依存しないため、1 つの runner で確かめれば足りる。fuzz の実行 (nightly) は CI では行わない
  - CI の toolchain は `rust-toolchain.toml` の 1.95 を使う。runner の rustup は minimal プロファイルで rustfmt / clippy を入れないため、`rust-toolchain.toml` に `components = ["rustfmt", "clippy"]` を追加する

## 完了条件

- 「テストと Fuzzing」の単体テストと PBT を書き、`cargo test` が `.github/workflows/rust.yml` の全 runner で通る
- 各 fuzz ターゲットを `cargo +nightly fuzz run <target> -- -max_total_time=30` で実行し、パニックしない
- `.github/workflows/rust.yml` で fuzz クレートの fmt / check / clippy が通る
- 本 issue のコミットで pre-commit と pre-push の prek のフックが通る

## 解決方法

### 実装

- `crates/webcodecs-core/src/bitstream.rs`: ビット読み出し、`ue(v)` / `se(v)`、emulation prevention byte の除去を private に追加した
- `crates/webcodecs-core/src/nal.rs`: Annex B の分割と、長さ前置形式との相互変換、長さの幅 1 / 2 / 4 バイトの `LengthSize` を追加した
- `crates/webcodecs-core/src/avc.rs` / `hevc.rs`: NAL ヘッダー、SPS / PPS (H.265 は VPS も)、Annex B、avcC / hvcC の解析と生成を追加した。Python に公開している 9 関数に対応する
- ルートの `Cargo.toml` で `crates/webcodecs-core/fuzz` を workspace の exclude にし、fuzz 側に空の `[workspace]` を置いて親から切り離した
- `.github/workflows/rust.yml` に ubuntu-24.04 の fuzz ジョブを追加し、fmt / check / clippy だけを行う。fuzz の実行は CI に入れない
- `rust-toolchain.toml` の rustfmt / clippy は既に入っていたので変更しない
- C++ 実装と Python パッケージは変更しない。振る舞いの変化の変更履歴は 0018 に残す。この層の変更履歴は `### misc` の `[ADD]` だけにした

### 設計判断

- H.265 の sub-layer は、profile の 88 ビットと level の 8 ビットをフラグごとに読み飛ばす
- 予測した短期参照の個数は、POC 差が 0 のエントリを除いた NumDeltaPocs にする。SPS では `delta_idx_minus1` を読まない
- `profile_idc` 183 の chroma 不在時の推定は、仕様では 0 だが追加構文の対象外なので 1 のままにした
- VUI は timing info まで読み、途中で切れていたらエラーにする。H.264 のフレームレートは time_scale を 2 倍の num_units で割り、num_units が 0 のときは None にする。H.265 は vui_time_scale を vui_num_units で割り、0 はエラーにする
- avcC / hvcC の `length_size` は lengthSizeMinusOne + 1 を検査せず返す。reserved の 2 は 3 になる。変換用の `LengthSize` は 3 を拒否する
- Annex B は、開始コードの前と NAL の後ろの 0x00 を含めない。4 バイト未満と開始コードが無い入力は 0 個で、エラーにしない
- 途中で切れた description はそこで返し、切れた NAL の中身を次の配列として読み直さない。長さ 0 の SPS / PPS は飛ばして次を読む
- hvcC のプロファイル、制約、ビット深度、時間レイヤー数は先頭の SPS から書く。bit_depth_minus8 が 8 の SPS は解析できるが、hvcC の 3 ビット欄には入らないので生成でエラーにする

### テスト

- 単体テスト: `tests/test_nal.rs`、`tests/test_avc.rs`、`tests/test_hevc.rs`。固定ベクタ、途中切れ、長さ 0、sub-layer の profile と level の片方だけ、条件付きの VUI、scaling list、予測参照を確かめる
- PBT: `pbt/tests/prop_nal.rs`、`prop_avc.rs`、`prop_hevc.rs`。256 ケースで、組み立てたパラメーターセットの解析結果と avcC / hvcC のヘッダーが元の値と一致することを確かめる
- fuzz: 公開している 9 関数と長さの相互変換の 11 ターゲットを、`cargo +nightly fuzz run <target> -- -max_total_time=30` で実行し、パニックしないことを確かめた
- ローカルの `cargo test` と `cargo clippy --all-targets -- -D warnings` は通した。全 runner の `cargo test` と fuzz ジョブは、この PR の CI で確かめる

### 依存の更新

- 0014 / 0015 / 0016 の `Deps-Open` から 0013 を外し、`Deps-Closed` に移した
- 0018 の `Deps-Open` から 0013 を外し、`Deps-Closed` に加えた
