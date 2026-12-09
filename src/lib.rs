//! Sakka: ユーザーと対話しながら Daihon v2 の台本を書くエージェントの、スキルと CLI。
//!
//! 台本の形式は自前で解釈しない。読み込み・形式チェック・差分・仕様の本文は daihon-core を使う。

pub mod add;
pub mod agent;
pub mod answer;
pub mod autocommit;
pub mod brief;
pub mod busy;
pub mod context;
pub mod install;
pub mod prompt;
pub mod skill;
pub mod summary;
pub mod writing;
