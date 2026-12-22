use std::ffi::OsString;

use anyhow::Context as _;

pub fn mike_program() -> anyhow::Result<OsString> {
    ["NEXTEST_BIN_EXE_mike", "CARGO_BIN_EXE_mike"]
        .into_iter()
        .find_map(std::env::var_os)
        .context("the test runner names no mike program")
}
