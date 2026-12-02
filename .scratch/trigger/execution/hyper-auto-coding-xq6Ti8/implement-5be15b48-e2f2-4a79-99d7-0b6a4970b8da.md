# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "04-scheduled-botmd-234ff3ba-e3d9-4589-961e-ae719",
  "heads": {
    "bot": "6d917345e1748c7a5fbb76c458de6a7bc40d8509"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已实现票据 04，提交 `6d917345e1`，未合入 `dev`。

- **P6/P7：** 真实后端进程无浏览器连接时，在未来时刻发起了配置的 Bot；受控时钟验证了上海 09:00 对应 01:00 UTC，以及正常唤醒延迟不丢失该次调用。
- **P3/P8/P9：** 非法条件整条拒绝并记录规则身份和原因，合法对照继续执行。重复观察和回拨不重发，前跳和模拟休眠不补跑；两次真实后端启动均未执行过期的一次性规则。
- **P33：** 第一轮仍受外部输入闸门阻挡时，下一到期点已发起独立 Chat 并成功提交输入，无 Trigger 排队或重试。

定向验证通过：`trigger` 11 项、`time_rules` 8 项、Chat 发起不排队回归 2 项。跳时与休眠使用受控时钟验证，未实际改变系统时钟或挂起机器。
