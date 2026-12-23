fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let ended = runtime.block_on(proxy_forward::cli::run_cli(
        std::env::args().skip(1).collect(),
    ));
    runtime.shutdown_background();
    ended
}
