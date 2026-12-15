# 20: 按原生身份选择恢复工作目录

**What to build:** Resume 只恢复所选记录；在进入宿主前确定可靠目录并说明降级原因，不让用户临时挑目录。

**Delivers:** P10, P15

**Blocked by:** 17, 19

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S1、S2、S3、S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] P10：OMP 同目录无歧义 continuationOf 链最多 64 个身份。覆盖 64 与超限、循环、普通 fork、跨目录、歧义及文件冲突；合法结果保存实际身份、新登记及新凭据，保留旧记录和原分组。
- [ ] 按原始 cwd、已核实文件头 cwd、可靠主工作树、原 zone 当前绑定、全局缺省的顺序选择。跳过不可证明候选，目录降级不放宽身份核验；保留原始 cwd 和归属。
- [ ] P15：前四档无效时分别测试全局缺省未配置与已失效；页面显示原因，宿主请求和新进程均为零，不弹选目录步骤。
- [ ] 用历史实际发起选项读取原 Suite 当前定义；缺选项时保留原降级、connect-bot 和角色约束；恢复不重放业务。31、32 负责最终真实恢复矩阵。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_resume --test chat_resume_pi --test chat_resume_omp --test chat_resume_environment --test chat_resume_timeout --test session_history`。前端用 `npm --prefix frontend test -- -t AH20` 和 `npm --prefix frontend run test:browser:build -- --grep AH20 --workers=1`。本票给相应用例加 AH20 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
