# Rubric: message-idempotency

- [ ] 两次相同 `request_id` 的 `SendMessage` 返回相同 `object_id` 和 `state`。
- [ ] 项目消息总数只增加一次。
- [ ] `chat` 任务只有一个。
