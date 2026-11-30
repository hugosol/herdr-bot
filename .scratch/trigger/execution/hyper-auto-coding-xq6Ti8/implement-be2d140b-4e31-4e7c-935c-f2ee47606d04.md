# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "03-time-rulesmd-78fe79e8-a035-403c-ae51-ee417320",
  "heads": {
    "bot": "7645970a9384fd385b02534a254855c3a51c0382"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 03 已实现并提交 `7645970a93`，未合入集成分支。

新增独立的 `herdr_bot::time_rules`，支持未来一次性时刻和显式 IANA 时区的五字段 Croner 表达式。模块只处理时间规则、时钟输入与 UTC 到期信号，不依赖 Bot、Chat、Run 或动作结果。使用说明已记录 cron 语法。

**给 04 的接线说明：** 用 `rule.schedule(started_at)` 初始化，通过 `next_deadline()` 获取计划时刻。正常计时器唤醒调用 `wake(deadline, now)`，允许普通唤醒延迟；时钟跳变或休眠恢复用 `observe(now)`，跳过已错过的时刻。两者不共享迟到阈值，`DueSignal.scheduled_for` 始终是原定 UTC 时刻，而非唤醒时间。

**实际验证：** `cargo test --manifest-path backend/Cargo.toml --locked --test time_rules` 通过 8 项。覆盖 P6 一次性到期，P7 上海 09:00 对应字面预期 01:00 UTC 及非法输入，P8 重复观察与回拨不重发，P9 跳时不补跑、一次性过期与普通唤醒延迟，以及 P10 消费成功、失败或未消费不改变计算。两个新增 Rust 文件的 `rustfmt --check` 通过。

本票 S2 验证已完成；真实后台调度和后端重启的 S1 验收由 04 负责，本次未运行。
