# Windows x64 便携发布

在仓库运行 `node scripts/release.mjs`。构建使用 Node 24.18.0。版本来自 backend/Cargo.toml。输出 `dist/herdr-bot/` 及 `herdr-bot-<version>-windows-x64.zip` 和 `herdr-bot-<version>-windows-x64-update.zip`。

两个 ZIP 在同一层展开。公共文件为 herdr-bot.exe、herdr-bot.toml、GETTING-STARTED.md、static/、agent-host/ 下的 seams.d.mts 及 direct、herdr-tui、herdr-app 各自可编辑的 index.mts、seams.mts，以及 lib/ 下的 agent-host-sdk.mjs、agent-host-sdk.d.mts、pi-durable.mjs。App 的独立进程启动逻辑随 SDK 分发。保留开发目录布局。

安装包另含 config.toml 和初始 meta-data，包括任务、触发器、Bot、Map、Suite、脚本和文档。排除备份、认证、本机配置、运行数据和 node_modules。以 config.example.toml 生成用户配置，默认 direct、127.0.0.1:18787。系统配置引用 config.toml。升级保留用户配置、业务定义、自定义宿主和 .data。

默认读取 EXE 同目录的 herdr-bot.toml。显式 --config 仍优先。运行时不强制 Node 补丁版本，低于 22.19.0 时警告并尝试执行，能力不足时报告具体失败。Node、Bun、Pi、OMP、Herdr 和 pi-pidgin 外置。两份 README 链接同一份 docs/GETTING-STARTED.md，发布到根目录。

验收包括解压后从不同工作目录启动，显式配置覆盖，三种入口加载，独立 SDK 启动，pi-durable 无本地 npm 依赖，以及覆盖升级不改用户数据。
