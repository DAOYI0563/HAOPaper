# Rubric: run-control

- [ ] 初始 run 为 `paused`。
- [ ] `Start` 后为 `queued`，`Pause` 后为 `paused`，`Cancel` 后为 `cancelled`。
- [ ] 每次控制返回 queued 回执，状态与快照一致。
