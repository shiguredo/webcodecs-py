//! webcodecs_core の Property-Based Testing
//!
//! テストは tests/ に置き、webcodecs_core の公開 API に対してだけ書く。

/// 再現用のシードを指定する環境変数
///
/// 失敗したテストを同じシードで再実行するときに設定する。
pub const SEED_ENV: &str = "WEBCODECS_CORE_PBT_SEED";

/// 各カバレッジゲートで、検証した箇所に 1 回以上到達したことを確かめる
///
/// `gates` の要素は、検証した箇所に到達した回数を数える `Cell` と、失敗したときに示すゲートの名前の組。
/// 1 回も到達していないゲートがあれば、`runner` の再現情報とともに panic する。
pub fn assert_gates(gates: &[(&std::cell::Cell<usize>, &str)], runner: &noprop::Runner) {
    for (cases, name) in gates {
        assert!(
            cases.get() > 0,
            "ケースが実行されていない: {name}\n{runner}"
        );
    }
}
