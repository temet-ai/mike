use std::ffi::OsString;

pub fn mcp_program() -> anyhow::Result<OsString> {
    ["NEXTEST_BIN_EXE_mike-mcp", "CARGO_BIN_EXE_mike-mcp"]
        .into_iter()
        .find_map(std::env::var_os)
        .ok_or_else(|| anyhow::anyhow!("the test runner names no mike-mcp program"))
}
