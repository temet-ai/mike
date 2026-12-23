use super::install::{World, context};
use super::{Fake, nothing_listens, specs_in};
use crate::service::error::ServiceError;
use crate::service::exec::{RETRY_PAUSE, activity, run_retrying};
use crate::service::install::install;
use crate::service::platform::Platform;
use crate::service::restart::restart;
use crate::service::spec::ServiceKind;
use crate::service::state::Activity;

const RUNNING: [&str; 2] = ["ai.temet.mike.proxy", "ai.temet.mike.forward"];

async fn installed_with_exit_time(seconds: Option<u64>) -> anyhow::Result<World> {
    let world = World::new(Platform::Launchd)?;
    let out = |_: &str| {};
    install(
        &context(&Fake::new(), &world, &out, nothing_listens),
        &specs_in(world.path()),
    )
    .await?;
    for kind in ServiceKind::ALL {
        let path = world.file(kind);
        let limit = seconds.map_or_else(String::new, |s| {
            format!("<key>ExitTimeOut</key>\n  <integer>{s}</integer>\n  ")
        });
        let text = std::fs::read_to_string(&path)?;
        let without = match text.split_once("<key>ExitTimeOut</key>") {
            Some((before, after)) => {
                let rest = after
                    .split_once("</integer>\n  ")
                    .map_or("", |(_, rest)| rest);
                format!("{before}{rest}")
            }
            None => text,
        };
        let text = without.replacen(
            "<key>KeepAlive</key>",
            &format!("{limit}<key>KeepAlive</key>"),
            1,
        );
        std::fs::write(&path, text)?;
    }
    Ok(world)
}

#[tokio::test(start_paused = true)]
async fn restart_old_process_ends_after_forty_seconds_starts_the_new_one() -> anyhow::Result<()> {
    let world = installed_with_exit_time(Some(80)).await?;
    let fake = Fake::new().with_loaded(&RUNNING).ending_after(40);
    let out = |line: &str| world.lines.borrow_mut().push(line.to_string());

    restart(&context(&fake, &world, &out, nothing_listens)).await?;

    let said = world.said();
    assert!(said.contains("proxy: restarted under launchd"), "{said}");
    assert!(said.contains("sidecar: restarted under launchd"), "{said}");
    assert_eq!(
        said.matches(
            "proxy: launchd does not start it yet (Bootstrap failed: 5: Input/output error)"
        )
        .count(),
        1,
        "{said}"
    );
    assert!(said.contains("it gives that one 80s"), "{said}");
    assert!(said.contains("Trying for up to 100s"), "{said}");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_old_process_ends_at_its_limit_starts_the_new_one() -> anyhow::Result<()> {
    for (limit, ends) in [(Some(80), 99), (None, 39)] {
        let world = installed_with_exit_time(limit).await?;
        let fake = Fake::new().with_loaded(&RUNNING).ending_after(ends);
        let out = |line: &str| world.lines.borrow_mut().push(line.to_string());

        restart(&context(&fake, &world, &out, nothing_listens)).await?;
        assert!(
            world.said().contains("proxy: restarted"),
            "{}",
            world.said()
        );
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_old_process_never_ends_says_the_proxy_is_not_running() -> anyhow::Result<()> {
    let world = installed_with_exit_time(None).await?;
    let fake = Fake::new().with_loaded(&RUNNING).ending_after(3600);
    let out = |line: &str| world.lines.borrow_mut().push(line.to_string());

    let Err(error) = restart(&context(&fake, &world, &out, nothing_listens)).await else {
        anyhow::bail!("a restart that starts nothing must fail");
    };

    let text = error.to_string();
    assert!(text.contains("the proxy is not running"), "{text}");
    assert!(text.contains("after 40s"), "{text}");
    assert!(text.contains("run `mike service restart`"), "{text}");
    assert_eq!(fake.count_containing("ai.temet.mike.forward"), 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_bootout_reports_a_slow_stop_still_starts_the_new_one() -> anyhow::Result<()> {
    let world = installed_with_exit_time(Some(80)).await?;
    let fake = Fake::new()
        .with_loaded(&RUNNING)
        .ending_after(5)
        .complaining_at_bootout();
    let out = |line: &str| world.lines.borrow_mut().push(line.to_string());

    restart(&context(&fake, &world, &out, nothing_listens)).await?;

    let said = world.said();
    assert!(said.contains("Operation now in progress"), "{said}");
    assert!(said.contains("proxy: restarted under launchd"), "{said}");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_systemd_refuses_says_the_proxy_is_not_running() -> anyhow::Result<()> {
    let world = World::new(Platform::Systemd)?;
    let out = |_: &str| {};
    install(
        &context(&Fake::new(), &world, &out, nothing_listens),
        &specs_in(world.path()),
    )
    .await?;
    let fake = Fake::new().failing_on("restart mike.service");

    let Err(error) = restart(&context(&fake, &world, &out, nothing_listens)).await else {
        anyhow::bail!("a refused restart must fail");
    };
    assert!(
        error.to_string().contains("the proxy is not running"),
        "{error}"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_old_process_stays_loaded_does_not_say_it_is_stopped() -> anyhow::Result<()> {
    let world = installed_with_exit_time(Some(80)).await?;
    let fake = Fake::new()
        .with_loaded(&RUNNING)
        .ending_after(3600)
        .refusing_bootout();
    let out = |_: &str| {};

    let result = restart(&context(&fake, &world, &out, nothing_listens)).await;

    assert!(
        matches!(result, Err(ServiceError::CommandFailed { .. })),
        "{result:?}"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_systemd_cannot_be_asked_does_not_say_it_is_stopped() -> anyhow::Result<()> {
    let world = World::new(Platform::Systemd)?;
    let out = |_: &str| {};
    let ready = Fake::new();
    let ctx = context(&ready, &world, &out, nothing_listens);
    install(&ctx, &specs_in(world.path())).await?;
    let fake = Fake::new().failing_on("systemctl");

    let result = restart(&context(&fake, &world, &out, nothing_listens)).await;

    assert!(
        matches!(result, Err(ServiceError::CommandFailed { .. })),
        "{result:?}"
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn restart_launch_file_allows_too_little_time_says_so() -> anyhow::Result<()> {
    for (limit, warned) in [(None, true), (Some(80), false)] {
        let world = installed_with_exit_time(limit).await?;
        let fake = Fake::new().with_loaded(&RUNNING);
        let out = |line: &str| world.lines.borrow_mut().push(line.to_string());

        restart(&context(&fake, &world, &out, nothing_listens)).await?;

        let said = world.said();
        assert_eq!(said.contains("Set ExitTimeOut to 80 in "), warned, "{said}");
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn start_bootout_reports_a_slow_stop_still_bootstraps() -> anyhow::Result<()> {
    let world = installed_with_exit_time(Some(80)).await?;
    let fake = Fake::new()
        .with_loaded(&RUNNING)
        .ending_after(30)
        .complaining_at_bootout();
    let kind = ServiceKind::Proxy;
    let stuck = Activity::Stopped("spawn scheduled".to_string());

    for call in world.manager.start_calls(kind, &stuck) {
        run_retrying(&fake, &call, RETRY_PAUSE, 80, |_| {}).await?;
    }

    assert!(activity(&fake, &world.manager, kind).await?.is_running());
    Ok(())
}
