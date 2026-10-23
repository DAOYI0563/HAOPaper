# Rubric: project-create

- [ ] `CreateProject` 返回带 id 的项目，项目标题和研究描述与输入一致。
- [ ] 工作区只存在一个项目；重复使用同一 `request_id` 不会创建第二个项目。
- [ ] 初始研究描述保存为一条 `user` 消息。
- [ ] `SendMessage` 返回 queued 回执，并创建一个 `chat` 任务。
- [ ] 项目快照中的 run 处于暂停状态，阶段为 `ProjectIntake`。
