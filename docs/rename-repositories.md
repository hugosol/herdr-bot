# 手动将两个 GitHub 仓库更名为 Pi-Argonauts 系列名称

按 [ADR 0035](adr/0035-rename-project-to-pi-argonauts.md) 原地更名。本文使用 `hugosol` 账号下的 SSH 远端。GitHub 操作由仓库管理员手动执行。本文只操作主项目和验收项目。Pi-Babel 的仓库、目录和远端按[独立迁移指引](https://github.com/hugosol/pi-babel/blob/master/docs/rename-repository.md)处理。

## 1. 更名前准备

- [ ] 先在隔离目录完成三个仓库的配套改动和联调。核对网页和标签页标题、Agent 接入、tester 命令和旧库副本迁移。记录三个仓库各自的旧版和新版提交，保留可恢复的旧版本。不要让运行中的旧服务加载新版扩展。
- [ ] 确认 GitHub 允许使用两个新名称。检查使用旧仓库地址的 Actions、Pages、自管构建和发布任务。先暂停会自动部署的任务。GitHub 不会重定向对仓库托管 Action 的调用，项目站点地址也不在普通重定向范围内。
- [ ] 在两个本地主工作树分别运行 `git remote -v` 和 `git worktree list`，记录远端与关联工作树。确认未提交的工作已妥善保存。其他克隆需要分别更新远端。
- [ ] 安排停服窗口，结束依赖旧版接入协议的 Agent，停止旧服务和所有写入进程。备份配置、定义、完整运行数据目录及自定义数据根。备份放在待更名目录之外。未确认备份可以恢复前，不要迁移真实数据。

## 2. 在 GitHub 原地改名

在每个仓库的 **Settings → General → Repository name** 输入新名称，点击 **Rename**。不要新建空仓库，也不要删除原仓库。

1. 打开 [主仓库设置](https://github.com/hugosol/herdr-bot/settings)，把 `herdr-bot` 改为 `pi-argonauts`。确认 [新主仓库](https://github.com/hugosol/pi-argonauts) 显示原来的分支、提交和 Issue。
2. 打开 [验收仓库设置](https://github.com/hugosol/herdr-bot-tester/settings)，把 `herdr-bot-tester` 改为 `pi-argonauts-tester`。确认 [新验收仓库](https://github.com/hugosol/pi-argonauts-tester) 保留原来的历史。

如果第二个仓库无法改名，暂停发布。先解决名称或权限问题，不要在部分切换时启动服务。以后不要复用旧仓库名，否则旧链接的重定向会失效。参见 [GitHub 更名说明](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository)。

## 3. 在原目录更新 Git 远端

在包含两个仓库的父目录打开独立 PowerShell。以下命令假定本地目录仍用旧名，且 `origin` 是上述 SSH 远端。逐条执行，任何一步失败都先停下排查。

```powershell
git -C herdr-bot remote set-url origin git@github.com:hugosol/pi-argonauts.git
git -C herdr-bot-tester remote set-url origin git@github.com:hugosol/pi-argonauts-tester.git
git -C herdr-bot remote -v
git -C herdr-bot-tester remote -v
git -C herdr-bot ls-remote --exit-code origin HEAD
git -C herdr-bot-tester ls-remote --exit-code origin HEAD
```

- [ ] 核对 fetch 和 push 地址均指向新仓库，两条 `ls-remote` 均返回对应的远端 HEAD。单独配置过 `pushurl` 的克隆还需用 `git remote set-url --push origin` 指定同一新地址。
- [ ] 按各仓库原有流程提交并推送配套版本，核对远端提交。三个版本全部就绪前不要发布或恢复自动部署。无需强推，不要重写历史。

## 4. 最后移动本地目录

关闭仍占用旧目录的编辑器、终端和 Agent 会话。保持服务停止。在父目录的独立 PowerShell 中执行。若目标目录已存在，不要合并或覆盖。

```powershell
Rename-Item -LiteralPath .\herdr-bot-tester -NewName pi-argonauts-tester
Rename-Item -LiteralPath .\herdr-bot -NewName pi-argonauts
git -C pi-argonauts-tester worktree repair
git -C pi-argonauts worktree repair
git -C pi-argonauts-tester worktree list
git -C pi-argonauts worktree list
```

以上命令只移动主工作树。对照之前的清单，确认 [Git 关联工作树](https://git-scm.com/docs/git-worktree#_commands) 仍可访问。若另有同时移动的关联工作树，需把它们的新路径传给对应主工作树的 `git worktree repair`。不要用 `prune` 代替修复。

## 5. 迁移后再恢复服务

- [ ] 将启动命令改为 `pi-argonauts.exe`，主配置改用 `pi-argonauts.toml`，本机覆盖仍写在 `config.toml`。按需迁移旧主配置中的定制项，然后把旧主配置移到备份目录。检查 `core.roots.data` 等绝对路径是否仍指向原来的数据，不要提前手改 Dock ID 或新建数据库。
- [ ] 把启动脚本中的 `HERDR_BOT_*` 改为 `PI_ARGONAUTS_*`。验收命令改用 `--pi-argonauts-worktree`，路径解析程序改用 `pi-argonauts-paths`。自有接入客户端的身份头改为 `x-argo-agent-id`。Herdr 的命令和配置保持原样。
- [ ] 在新目录重新建立工具索引，检查快捷方式和防火墙规则。版本 4 之前的安装先按[升级前检查](usage.md#升级前检查)处理，不要用更名工具跳过旧升级。
- [ ] 在更名后的主仓库根目录先预览迁移。确认配套脚本已交付、服务已停止、旧库和备份均在，并核对预览中的数据根、Dock 绑定和引用。出现冲突时停止，不要直接删除任何一份数据。

```powershell
python scripts/migrate-pi-argonauts.py --root .
```

- [ ] 仅在预览符合预期后执行迁移。脚本在实际运行数据根的 `pre-adr0035-<随机后缀>/` 中保存原库和待改文件的备份。只有旧目录不存在且同级新目录确实存在时，才会更新同名仓库的目录绑定。若预览出现 `Review binding`，先核对移动结果和自定义路径。再次预览应无待改项。确认 `pi-argonauts.db` 是迁移结果，两个已登记的 Dock 指向更名后的目录。迁移未完成前不要启动新版。

```powershell
python scripts/migrate-pi-argonauts.py --root . --apply
python scripts/migrate-pi-argonauts.py --root .
```
- [ ] 同步启用配套的 `pi-babel` 和主程序。通过原端口访问主界面，局域网书签改用 `pi-argonauts.local`。检查已有 Agent、备忘和两个 Dock 的绑定，核对迁移前后的 Console 历史记录未丢失。旧 Console 会话能否恢复不作为更名验收条件。再验证一次新 Agent 接入，通过后恢复发布任务。
- [ ] 若迁移或验收失败，停止新版写入，保留失败现场及切换后新增的数据。用备份在独立目录恢复旧版配置、定义、数据及配套程序。核对旧版路径和接入后再恢复使用。恢复旧程序不要求立即改回 GitHub 仓库名。
