# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "10-external-nodemd-913d5b2f-a627-4f35-9c59-70698",
  "heads": {
    "bot": "9b1bbe72f501ad7ac41c55ae8e9d113c47e7ab61"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 10 已实现并提交 `9b1bbe72f5`，待独立集成，未操作 dev。

- **P45**：普通节点与结束节点通过当前 connect-bot 接入领取工作。分阶段提交固定原执行关联、材料和指示；已提交或结果未知均不重放。已删除 Herdr 终端输入调用。
- **P35**：结构化 Skill 与普通文本分离。14 号票可在 Map 的 `nodes.<id>.skill_args` 填入非空参数，例如 `--label "two words" 参数`，并在对应 Task 选择 `teach`。历史以 `launchOptions.skillArgs` 读回。
- **验证**：指定 Cargo 三个目标共 121 项通过；另显式运行 `external_node::real_durable_dispatch -- --ignored`，真实 durable 调用者的六组场景全部通过。受控接收端验证零次或一次提交、拒绝与未知结果、重登记、角色及历史读回。
- **构建**：Node 24.18.0、Bun 1.4.4，配套 native-workflow 取自 `501544f1`；锁定依赖、页面、宿主、安全壳及最终生产产物构建均成功。使用独占 `backend/target` 和数值回环 provider，持句柄确认所属 Node 退出。

未验证真实 Pi／OMP 原生模型输入及用户归因；本票证据止于 S2/S3 受控接收端，不替代后续原生验收。
