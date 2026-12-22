//! 手动启动入口：读取配置，绑定监听地址，提供页面与操作接口。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;

mod runtime_data;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config_path = config_path_from_args()?;
    let config = match pi_argonauts::Config::load_for_startup(&config_path)? {
        pi_argonauts::config::Startup::Normal(config) => config,
        pi_argonauts::config::Startup::ConfigOnly(page) => {
            let listener = tokio::net::TcpListener::bind(page.listen_addr).await
                .with_context(|| format!("绑定监听地址失败：{}", page.listen_addr))?;
            println!("[pi-argonauts] 仅配置模式，修正配置后重启。监听：http://{}/", listener.local_addr()?);
            return serve(listener, page.into_router()).await;
        }
    };

    let static_dir = &config.static_directory;
    if !static_dir.join("index.html").is_file() {
        eprintln!(
            "[pi-argonauts] 警告：未找到打包页面 {}，请先在 frontend 目录执行 npm run build。",
            static_dir.join("index.html").display()
        );
    }

    let sessions = Arc::new(pi_argonauts::sessions::SessionsState::with_policy(
        config.sessions.policy(),
    ));
    let (app, state) = match pi_argonauts::try_prepared_app(
        &config, Arc::new(pi_argonauts::SystemPowerOff), Arc::clone(&sessions), |config| {
            pi_argonauts::tasks::catalog::Catalog::load(&config.tasks.metadata_file, &config.roots)
                .map_err(|error| anyhow::anyhow!(error.message()))?;
            runtime_data::prepare(config)
        },
    ) {
        Ok(app) => app,
        Err(error) if error.is::<pi_argonauts::config::NodeStartupError>() => {
            eprintln!("[pi-argonauts] {error:#}");
            return serve_config(config.node_failure_page(error)?).await;
        }
        Err(error) => return Err(error),
    };
    let listener = tokio::net::TcpListener::bind(&config.listen_addr)
        .await
        .with_context(|| format!("绑定监听地址失败：{}", config.listen_addr))?;
    let local_addr = listener.local_addr().context("读取监听地址失败")?;

    println!("[pi-argonauts] 主界面已启动");
    println!("[pi-argonauts] 配置文件：{}", config_path.display());
    println!("[pi-argonauts] 打包页面：{}", static_dir.display());
    println!("[pi-argonauts] AgentHost：{}", config.agent_host.active);
    println!(
        "[pi-argonauts] 会话窗口：在线 {} 秒、离线保留 {} 秒",
        config.sessions.online_timeout_seconds.get(),
        config.sessions.offline_retention_seconds.get()
    );
    println!(
        "[pi-argonauts] Dock 登记文件：{}",
        config.docks.registry_file.display()
    );
    println!(
        "[pi-argonauts] Task 存储文件：{}",
        config.tasks.storage_file.display()
    );
    println!(
        "[pi-argonauts] Task 选项元数据：{}",
        config.tasks.metadata_file.display()
    );
    println!(
        "[pi-argonauts] 单文件预览上限：{} 字节，HTML 文件浏览上限：{} 字节",
        config.docks.preview_limit_bytes.get(),
        config.docks.html_preview_limit_bytes.get()
    );
    println!(
        "[pi-argonauts] Git 命令执行上限：{} 秒/条",
        config.git.command_timeout_seconds.get()
    );
    println!("[pi-argonauts] 监听：http://{local_addr}/");
    if !local_addr.ip().is_loopback() {
        println!(
            "[pi-argonauts] 局域网设备请访问 http://<本机局域网 IPv4>:{}（ipconfig 查看地址）",
            local_addr.port()
        );
    }

    // TCP 监听绑定成功后发布 mDNS：端口取实际监听端口，局域网设备于是能用固定主机名访问。
    let mdns = pi_argonauts::mdns::publish(&config.mdns, local_addr.port());

    if !pi_argonauts::console_available() {
        eprintln!(
            "[pi-argonauts] 提示：本次启动没有连接控制台。脚本中依赖控制台输入的命令（例如现有脚本末尾的 \
             timeout）会以非交互方式失败，操作结果会如实显示为该退出码；要与手动运行脚本一致，\
             请在控制台窗口中启动 Pi-Argonauts 主界面。"
        );
    }

    state.attach_listener(&listener).context("登记服务地址失败")?;
    // 时钟驱动的会话维护跟随进程的生命周期：句柄不保留（丢弃句柄只是让任务脱管，任务本身继续跑），
    // 服务器关停时随运行时一起结束。它同时负责「心跳过期 → 移出完成后关机监听」这一遍重判。
    pi_argonauts::sessions::spawn_expiry_scan(sessions, Arc::clone(&state.shutdown));
    pi_argonauts::trigger::start(state);

    let result = serve(listener, app).await;
    if let Some(mdns) = mdns {
        mdns.shutdown();
        println!("[pi-argonauts] mDNS 发布已关闭");
    }
    result
}

async fn serve_config(page: pi_argonauts::config::ConfigOnly) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(page.listen_addr).await?;
    println!("[pi-argonauts] 仅配置模式，修正配置后重启。监听：http://{}/", listener.local_addr()?);
    serve(listener, page.into_router()).await
}

async fn serve(listener: tokio::net::TcpListener, app: axum::Router) -> anyhow::Result<()> {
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

    serve_result.context("Axum 服务异常退出")
}

/// 显式路径优先；仅当可执行文件旁没有配置时，才查找启动目录。
fn config_path_from_args() -> anyhow::Result<PathBuf> {
    let mut args = std::env::args().skip(1);
    let mut config_path = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                let value = args.next().context("--config 需要一个文件路径参数")?;
                config_path = Some(PathBuf::from(value));
            }
            other => anyhow::bail!("未知参数：{other}（用法：pi-argonauts [--config <path>]）"),
        }
    }
    if let Some(path) = config_path { return Ok(path); }
    let name = "pi-argonauts.toml";
    let beside_exe = std::env::current_exe().context("读取可执行文件路径失败")?.with_file_name(name);
    if beside_exe.try_exists().with_context(|| format!("检查配置文件失败：{}", beside_exe.display()))? {
        return Ok(beside_exe);
    }
    let local = std::env::current_dir().context("读取当前工作目录失败")?.join(name);
    anyhow::ensure!(local.try_exists().with_context(|| format!("检查配置文件失败：{}", local.display()))?,
        "找不到配置文件：{} 或 {}", beside_exe.display(), local.display());
    Ok(local)
}
