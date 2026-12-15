//! 手动启动入口：读取配置，绑定非回环监听地址，提供页面与操作接口。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;

mod runtime_data;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config_path = config_path_from_args()?;
    let config = herdr_bot::Config::load(&config_path)?;
    herdr_bot::tasks::catalog::Catalog::load(&config.tasks.metadata_file, &config.roots)
        .map_err(|error| anyhow::anyhow!(error.message()))?;
    runtime_data::prepare(&config)?;

    let static_dir = &config.static_directory;
    if !static_dir.join("index.html").is_file() {
        eprintln!(
            "[herdr-bot] 警告：未找到打包页面 {}，请先在 frontend 目录执行 npm run build。",
            static_dir.join("index.html").display()
        );
    }

    let sessions = Arc::new(herdr_bot::sessions::SessionsState::with_policy(
        config.sessions.policy(),
    ));
    let (app, state) = herdr_bot::try_app_with_state(
        &config,
        Arc::new(herdr_bot::SystemPowerOff),
        Arc::clone(&sessions),
    )?;
    let listener = tokio::net::TcpListener::bind(&config.listen_addr)
        .await
        .with_context(|| format!("绑定监听地址失败：{}", config.listen_addr))?;
    let local_addr = listener.local_addr().context("读取监听地址失败")?;

    println!("[herdr-bot] 主界面已启动");
    println!("[herdr-bot] 配置文件：{}", config_path.display());
    let (start, stop) = config.operations.selected(config.herdr.backend);
    for (label, binding) in [("启动", start), ("停止", stop)] {
        println!(
            "[herdr-bot] {label}操作：{}（工作目录 {}）",
            binding.script.display(),
            binding.working_directory.display()
        );
    }
    println!("[herdr-bot] 打包页面：{}", static_dir.display());
    if let Some(host) = &config.agent_host {
        println!("[herdr-bot] AgentHost：{}", host.active);
    } else {
        match config.herdr.backend {
            herdr_bot::HerdrBackend::Tui => println!(
                "[herdr-bot] Herdr Workspace：{}（tui：{}）",
                config.herdr.workspace_name, config.herdr.executable.display()
            ),
            herdr_bot::HerdrBackend::App => println!(
                "[herdr-bot] Herdr App Space：{}（app：{}，core：{}）",
                config.herdr.workspace_name, config.herdr.app_executable.display(), config.herdr.core_executable.display()
            ),
        }
    }
    println!(
        "[herdr-bot] 会话窗口：在线 {} 秒、离线保留 {} 秒",
        config.sessions.online_timeout_seconds.get(),
        config.sessions.offline_retention_seconds.get()
    );
    println!(
        "[herdr-bot] zone 登记文件：{}",
        config.zones.registry_file.display()
    );
    println!(
        "[herdr-bot] Task 存储文件：{}",
        config.tasks.storage_file.display()
    );
    println!(
        "[herdr-bot] Task 选项元数据：{}",
        config.tasks.metadata_file.display()
    );
    println!(
        "[herdr-bot] 单文件预览上限：{} 字节",
        config.zones.preview_limit_bytes.get()
    );
    println!(
        "[herdr-bot] Git 命令执行上限：{} 秒/条",
        config.git.command_timeout_seconds.get()
    );
    println!("[herdr-bot] 监听：http://{local_addr}/");
    println!(
        "[herdr-bot] 局域网设备请访问 http://<本机局域网 IPv4>:{}（ipconfig 查看地址）",
        local_addr.port()
    );

    // TCP 监听绑定成功后发布 mDNS：端口取实际监听端口，局域网设备于是能用固定主机名访问。
    let mdns = herdr_bot::mdns::publish(&config.mdns, local_addr.port());

    if !herdr_bot::console_available() {
        eprintln!(
            "[herdr-bot] 提示：本次启动没有连接控制台。脚本中依赖控制台输入的命令（例如现有脚本末尾的 \
             timeout）会以非交互方式失败，操作结果会如实显示为该退出码；要与手动运行脚本一致，\
             请在控制台窗口中启动 herdr-bot 主界面。"
        );
    }

    state.attach_listener(&listener).context("登记服务地址失败")?;
    // 时钟驱动的会话维护跟随进程的生命周期：句柄不保留（丢弃句柄只是让任务脱管，任务本身继续跑），
    // 服务器关停时随运行时一起结束。它同时负责「心跳过期 → 移出完成后关机监听」这一遍重判。
    herdr_bot::sessions::spawn_expiry_scan(sessions, Arc::clone(&state.shutdown));
    herdr_bot::trigger::start(state);

    // 会话事件的写入来源校验要拿到 TCP 对端地址，因此交给服务的是带连接信息的 make-service：
    // 只有它会把 `ConnectInfo<SocketAddr>` 放进请求，缺了它写入端点在运行时取不到来源。
    // 读取路径（页面与 SSE）不读连接信息，这一层装配对它们没有可见影响。
    let server = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>());
    #[cfg(windows)]
    let serve_result = {
        use tokio::signal::windows::{ctrl_break, ctrl_c};
        let mut interrupt = ctrl_c().context("监听 Ctrl+C 失败")?;
        let mut break_signal = ctrl_break().context("监听 Ctrl+Break 失败")?;
        // SSE connections are long lived. Stop accepting requests on a console
        // stop rather than waiting for clients to disconnect before exiting.
        tokio::select! {
            result = async { server.await } => result,
            _ = interrupt.recv() => Ok(()),
            _ = break_signal.recv() => Ok(()),
        }
    };
    #[cfg(not(windows))]
    let serve_result = server.await;

    // 进程正常退出时 best-effort 关闭 mDNS responder；关机路径不特殊注销记录（见 ADR 0001）。
    if let Some(mdns) = mdns {
        mdns.shutdown();
        println!("[herdr-bot] mDNS 发布已关闭");
    }

    serve_result.context("Axum 服务异常退出")
}

/// 解析 `--config <path>`；缺省使用当前目录下的 `herdr-bot.toml`。
fn config_path_from_args() -> anyhow::Result<PathBuf> {
    let mut args = std::env::args().skip(1);
    let mut config_path = PathBuf::from("herdr-bot.toml");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                let value = args.next().context("--config 需要一个文件路径参数")?;
                config_path = PathBuf::from(value);
            }
            other => anyhow::bail!("未知参数：{other}（用法：herdr-bot [--config <path>]）"),
        }
    }
    Ok(config_path)
}
